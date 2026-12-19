import ast
import math
import re
import sys
import types
import unittest
from pathlib import Path
from unittest.mock import patch

SOURCE = Path(__file__).resolve().parents[1] / 'src' / 'ace.py'
FUNCTIONS = {'bounded_text', 'explicit_bpm', 'vocal_intent', 'explicit_duration', 'explicit_key', 'choose_source_vocals', 'ensure_planner', 'plan_song', 'target_style', '_style_normalize', 'style_mentions', 'style_negates', 'preserves_concept', 'remix_caption_honors_request', 'fallback_remix_caption', 'valid_bpm', 'validate_conditioning'}


class ConditioningTests(unittest.TestCase):
    def setUp(self):
        source = SOURCE.read_text(encoding='utf-8')
        tree = ast.parse(source)
        data = {'REMIX_CONCEPTS', 'REMIX_GENRES'}
        subset = ast.Module(body=[node for node in tree.body if
            (isinstance(node, ast.FunctionDef) and node.name in FUNCTIONS) or
            (isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id in data for t in node.targets))
        ], type_ignores=[])
        self.ns = {'re': re, 'math': math, 'planner': object(), 'GIB': 1024 ** 3, 'memory': lambda: (32 * 1024 ** 3, 16 * 1024 ** 3), 'release_planner': lambda: None}
        exec(compile(subset, str(SOURCE), 'exec'), self.ns)
        self.ns['ensure_planner'] = lambda _: True
        self.inference = types.ModuleType('acestep.inference')
        self.inference.format_sample = lambda *a, **kw: self.result()
        self.inference.create_sample = lambda *a, **kw: self.result()
        self.modules = patch.dict(sys.modules, {'acestep': types.ModuleType('acestep'), 'acestep.inference': self.inference})
        self.modules.start()
        self.addCleanup(self.modules.stop)
        self.progress = types.SimpleNamespace(set=lambda *_: None)

    def result(self, **kw):
        values = dict(success=True, caption='A cohesive, atmospheric reinterpretation with deeper bass, fuller percussion and powerful, clearly layered guitars.', lyrics='New invented words', instrumental=False, bpm=115, duration=30, keyscale='C Major', language='en', timesignature='4', error=None, status_message='')
        values.update(kw)
        return types.SimpleNamespace(**values)

    def request(self, mode='cover', duration=300):
        return dict(task_type=mode, caption='Remix the entire song with richer bass', lyrics='[Instrumental]', instrumental=True, bpm=None, duration=duration, keyscale='A Minor', timesignature='3', vocal_language='unknown')

    def plan(self, request, query=None, source=None):
        result = self.ns['plan_song'](request, query or request['caption'], source, self.progress)
        self.ns['validate_conditioning'](request)
        return result

    def test_cover_accepts_semantic_expansion_and_preserves_metadata(self):
        r = self.request()
        self.assertEqual(self.plan(r), 'formatted')
        self.assertEqual(r['duration'], 300)
        self.assertIsNone(r['bpm'])
        self.assertEqual(r['keyscale'], '')
        self.assertFalse(r['instrumental'])
        self.assertEqual(r['lyrics'], '')
        self.assertIn('deeper bass', r['caption'].lower())
        self.assertIn('percussion', r['caption'].lower())

    def test_known_source_lyrics_preserved(self):
        r = self.request()
        self.plan(r, source=dict(instrumental=False, lyrics='Original lyrics', language='en'))
        self.assertEqual(r['lyrics'], 'Original lyrics')
        self.assertFalse(r['instrumental'])

    def test_explicit_instrumental_and_tempo(self):
        r = self.request()
        self.plan(r, 'Remix at 105 BPM in F Minor without vocals', dict(instrumental=False, lyrics='Original'))
        self.assertEqual(r['bpm'], 105)
        self.assertEqual(r['keyscale'], 'F Minor')
        self.assertEqual(r['lyrics'], '[Instrumental]')
        self.assertTrue(r['instrumental'])

    def test_text_explicit_parameters_override_planner(self):
        r = self.request('text2music', 30)
        self.assertEqual(self.plan(r, 'Create a 3-minute track at 140 BPM in D Major, no vocals'), 'planned')
        self.assertEqual((r['duration'], r['bpm'], r['keyscale']), (180, 140, 'D Major'))
        self.assertTrue(r['instrumental'])

    def test_target_direction_and_preservation_requirements_survive(self):
        r = self.request()
        query = ("Remix the entire song into an atmospheric melodic glitch hop track. "
                 "Preserve the recognizable melodies and musical progression while introducing richer bass and modern sound design.")
        self.assertEqual(self.plan(r, query), 'request_target')
        for phrase in ('atmospheric melodic glitch hop', 'preserved the recognizable melodies',
                       'musical progression', 'richer bass', 'modern sound design'):
            self.assertIn(phrase, r['caption'].lower())
        self.assertEqual(r['duration'], 300)

    def test_source_caption_and_lyrics_never_enter_formatter(self):
        r = self.request()
        seen = []
        def formatter(_, caption, lyrics, **kwargs):
            seen.append((caption, lyrics, kwargs))
            return self.result(caption='A dark, driving techno arrangement with deeper sub-bass.')
        self.inference.format_sample = formatter
        self.plan(r, 'Remix the entire song into dark techno with deep bass',
                  dict(caption='Acoustic folk', instrumental=False, lyrics='Country words', language='en'))
        self.assertEqual(seen[0][0], 'Dark techno with deep bass')
        self.assertEqual(seen[0][1], '')
        self.assertIn('driving techno', r['caption'])
        self.assertEqual(r['lyrics'], 'Country words')

    def test_semantic_constraints_reject_genre_drift_and_missing_requirements(self):
        target = 'Dark techno with deep bass, punchy drums and no vocals'
        valid = ('A dark, driving techno arrangement with deep sub-bass, '
                 'punchy syncopated drums and an instrumental, vocal-free mix.')
        self.assertTrue(self.ns['remix_caption_honors_request'](valid, target, instrumental=True))
        self.assertFalse(self.ns['remix_caption_honors_request'](
            'A dark orchestral rock arrangement with deep bass and punchy drums.', target, instrumental=True))
        self.assertFalse(self.ns['remix_caption_honors_request'](
            'A dark, driving techno arrangement with deep sub-bass and no vocals.', target, instrumental=True))
        self.assertFalse(self.ns['remix_caption_honors_request'](
            'A dark, driving techno arrangement with deep sub-bass, punchy drums and expressive vocals.', target))

    def test_semantic_expansion_accepts_synonyms_and_mood_paraphrases(self):
        target = 'A grandiose remix with more percussion, bass and guitar'
        candidate = ('An epic, monumental reinterpretation with fuller drums, '
                     'deeper low end and prominent electric guitars.')
        self.assertTrue(self.ns['remix_caption_honors_request'](candidate, target))

    def test_fallback_is_structured_and_never_truncates_user_constraints(self):
        fallback = self.ns['fallback_remix_caption']('More percussion, more bass and more guitar')
        self.assertIn('More percussion, more bass and more guitar', fallback)
        self.assertIn('balanced dynamics', fallback)
        long_target = 'dark techno ' + 'deep bass ' * 50
        self.assertEqual(self.ns['fallback_remix_caption'](long_target), long_target)

    def test_mood_structure_and_vocal_requirements_are_preserved(self):
        target = 'Dark, melancholic synthwave with warm bass. Preserve the original song structure and use no vocals.'
        valid = ('A brooding, wistful synthwave rework with warm analog bass, '
                 'the original song form intact, and a vocal-free instrumental arrangement.')
        self.assertTrue(self.ns['remix_caption_honors_request'](valid, target, instrumental=True))
        contradictory = ('An upbeat, cheerful synthwave arrangement with warm bass, '
                          'a new song form and a wordless choir.')
        self.assertFalse(self.ns['remix_caption_honors_request'](contradictory, target, instrumental=True))

    def test_explicit_vocal_preservation_cannot_be_dropped(self):
        target = 'Keep the original vocals and melody over heavier bass.'
        self.assertFalse(self.ns['remix_caption_honors_request'](
            'A heavier bass arrangement retaining the original melody.', target))
        self.assertTrue(self.ns['remix_caption_honors_request'](
            'A heavier bass arrangement retaining the original singing and melody.', target))
        self.assertFalse(self.ns['remix_caption_honors_request'](
            'A heavier bass arrangement adding new expressive singing and melody.', target))

    def test_explicit_melody_and_structure_preservation_cannot_be_dropped(self):
        target = 'Preserve the original melodies and song structure while adding heavier bass.'
        self.assertFalse(self.ns['remix_caption_honors_request'](
            'A heavier bass arrangement featuring the original melodies and song structure.', target))
        self.assertTrue(self.ns['remix_caption_honors_request'](
            'A heavier bass arrangement preserving the original melodies and song structure.', target))

    def test_semantic_expansion_is_accepted_without_word_for_word_identity(self):
        r = self.request()
        expanded = 'A richer bass arrangement with fuller percussion.'
        self.inference.format_sample = lambda *a, **kw: self.result(caption=expanded)
        self.assertEqual(self.plan(r), 'formatted')
        self.assertEqual(r['caption'], expanded)

    def test_missing_planner_source_fallback(self):
        self.ns['ensure_planner'] = lambda _: False
        r = self.request()
        self.assertEqual(self.plan(r), 'request_target')
        self.assertIn('Richer bass', r['caption'])
        self.assertIn('balanced dynamics', r['caption'])
        self.assertEqual(r['duration'], 300)
        with self.assertRaises(RuntimeError):
            self.plan(self.request('text2music', 30))

    def test_planner_exception_retains_target(self):
        def fail(*a, **kw):
            raise RuntimeError("Planner crashed")
        self.inference.format_sample = fail
        r = self.request()
        self.assertEqual(self.plan(r), 'request_target')
        self.assertIn('Richer bass', r['caption'])
        self.assertIn('balanced dynamics', r['caption'])
        self.ns['ensure_planner'] = fail
        r = self.request()
        self.assertEqual(self.plan(r), 'request_target')
        self.assertIn('Richer bass', r['caption'])
        self.assertIn('balanced dynamics', r['caption'])

    def test_conversational_remix_prefixes_are_removed(self):
        cases = {
            'Can you remix this song with dark techno and deep bass': 'Dark techno and deep bass',
            'I want you to remix this song into ambient house with more percussion': 'Ambient house with more percussion',
            'Make it grandiose, more percussionny, more bass and more guitar': 'Grandiose, more percussionny, more bass and more guitar',
        }
        for query, expected in cases.items():
            with self.subTest(query=query):
                self.assertEqual(self.ns['target_style'](query), expected)

    def test_long_target_not_silently_truncated(self):
        with self.assertRaises(ValueError):
            self.plan(self.request(), 'dark techno ' + 'deep bass ' * 60)

    def test_extension_allows_long_repaint_but_not_ordinary_repaint(self):
        validate = self.ns['validate_conditioning']
        for seconds in (240, 300, 600):
            validate(self.request('repaint', seconds), extension=True)
        with self.assertRaises(ValueError):
            validate(self.request('repaint', 300))
        with self.assertRaises(ValueError):
            validate(self.request('repaint', 601), extension=True)
        with self.assertRaises(ValueError):
            validate(self.request('text2music', 300), extension=True)

    def test_invalid_limits(self):
        for key, value in [('caption', 'x' * 513), ('lyrics', 'x' * 4097), ('duration', 601), ('bpm', 301)]:
            r = self.request()
            r[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.ns['validate_conditioning'](r)
        with self.assertRaises(ValueError):
            self.ns['explicit_duration']('Duration: 5 minutes')


if __name__ == '__main__':
    unittest.main()
