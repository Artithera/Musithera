import ast
import math
import re
import sys
import types
import unittest
from pathlib import Path
from unittest.mock import patch

SOURCE = Path(__file__).resolve().parents[1] / 'src' / 'ace.py'
FUNCTIONS = {'bounded_text', 'explicit_bpm', 'vocal_intent', 'explicit_duration', 'explicit_key', 'choose_source_vocals', 'ensure_planner', 'plan_song', 'same_caption', 'valid_bpm', 'validate_conditioning'}


class ConditioningTests(unittest.TestCase):
    def setUp(self):
        source = SOURCE.read_text(encoding='utf-8')
        tree = ast.parse(source)
        subset = ast.Module(body=[node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name in FUNCTIONS], type_ignores=[])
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
        values = dict(success=True, caption='Atmospheric glitch hop, syncopated drums and deep bass', lyrics='New invented words', instrumental=False, bpm=115, duration=30, keyscale='C Major', language='en', timesignature='4', error=None, status_message='')
        values.update(kw)
        return types.SimpleNamespace(**values)

    def request(self, mode='cover', duration=300):
        return dict(task_type=mode, caption='Remix the entire song with richer bass', lyrics='[Instrumental]', instrumental=True, bpm=None, duration=duration, keyscale='A Minor', timesignature='3', vocal_language='unknown')

    def plan(self, request, query=None, source=None):
        result = self.ns['plan_song'](request, query or request['caption'], source, self.progress)
        self.ns['validate_conditioning'](request)
        return result

    def test_cover_preserves_full_length_and_unknown_metadata(self):
        r = self.request()
        self.assertEqual(self.plan(r), 'formatted')
        self.assertEqual(r['duration'], 300)
        self.assertIsNone(r['bpm'])
        self.assertEqual(r['keyscale'], '')
        self.assertFalse(r['instrumental'])
        self.assertEqual(r['lyrics'], '')
        self.assertIn('glitch hop', r['caption'])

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

    def test_duplicate_caption_retry(self):
        r = self.request()
        query = r['caption']
        self.inference.format_sample = lambda *a, **kw: self.result(caption=query)
        self.assertEqual(self.plan(r), 'formatted')
        self.assertNotEqual(r['caption'], query)

    def test_duplicate_caption_fallback_honest(self):
        r = self.request()
        query = r['caption']
        self.inference.format_sample = lambda *a, **kw: self.result(caption=query)
        self.inference.create_sample = lambda *a, **kw: self.result(caption=query)
        self.assertEqual(self.plan(r), 'unformatted')
        self.assertEqual(r['caption'], query)

    def test_missing_planner_source_fallback(self):
        self.ns['ensure_planner'] = lambda _: False
        r = self.request()
        self.assertEqual(self.plan(r), 'unformatted')
        self.assertEqual(r['duration'], 300)
        with self.assertRaises(RuntimeError):
            self.plan(self.request('text2music', 30))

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
