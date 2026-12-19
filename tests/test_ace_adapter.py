import ast
import math
import re
import sys
import types
import unittest
from pathlib import Path
from unittest.mock import patch

try:
    import torch
except ImportError:
    torch = None

SOURCE = Path(__file__).resolve().parents[1] / 'src' / 'ace.py'
FUNCTIONS = {'bounded_text', 'explicit_bpm', 'vocal_intent', 'explicit_duration', 'explicit_key', 'choose_source_vocals', 'ensure_planner', 'plan_song', 'target_style', '_style_normalize', 'style_mentions', 'style_negates', 'preserves_concept', 'remix_caption_honors_request', 'source_style_prompt', 'source_audio_analysis_path', 'fallback_remix_caption', 'valid_bpm', 'validate_conditioning', '_mentions_any', '_negates_any', 'plan_stem_tracks', 'stem_track_caption', 'lego_instruction', '_seed_for_stem', 'recovery_profiles', 'lyrics_for_stem', 'profile_needs_decoder_diagnostics', 'ordered_profiles', 'plan_cuda_layer_prefix', 'stem_generation_settings', 'decoder_profile_family', 'decoder_vram_reserve', 'module_tensors_on_device', 'local_checkpoint_ready'}


class ProgressLoggingTests(unittest.TestCase):
    def test_progress_messages_are_emitted_to_persistent_log_stream(self):
        import contextlib
        import io
        import json
        import tempfile
        import threading
        import time

        tree = ast.parse(SOURCE.read_text(encoding='utf-8'))
        progress_class = next(
            node for node in tree.body
            if isinstance(node, ast.ClassDef) and node.name == 'Progress'
        )
        namespace = {'json': json, 'sys': sys, 'threading': threading, 'time': time}
        exec(
            compile(ast.Module(body=[progress_class], type_ignores=[]), str(SOURCE), 'exec'),
            namespace,
        )

        message = 'Selective FP32 diffusion layer 20 active'
        with tempfile.TemporaryDirectory() as directory:
            stderr = io.StringIO()
            with contextlib.redirect_stderr(stderr):
                progress = namespace['Progress'](Path(directory))
                progress.set(message)
                progress.set(message)

            events = [
                json.loads(line)
                for line in (Path(directory) / 'progress.jsonl').read_text(encoding='utf-8').splitlines()
            ]
            self.assertEqual(events, [message])
            self.assertIn(f'[Musithera progress] {message}', stderr.getvalue())
            self.assertEqual(stderr.getvalue().count(chr(10)), 1)


class ConditioningTests(unittest.TestCase):
    def setUp(self):
        source = SOURCE.read_text(encoding='utf-8')
        tree = ast.parse(source)
        data = {'REMIX_CONCEPTS', 'REMIX_GENRES', 'STEM_TRACKS', 'STEM_ALIASES', 'STEM_ROLES'}
        subset = ast.Module(body=[node for node in tree.body if
            (isinstance(node, ast.FunctionDef) and node.name in FUNCTIONS) or
            (isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id in data for t in node.targets))
        ], type_ignores=[])
        self.ns = {'re': re, 'math': math, 'planner': object(), 'GIB': 1024 ** 3, 'memory': lambda: (32 * 1024 ** 3, 16 * 1024 ** 3), 'release_planner': lambda *args, **kwargs: None, 'torch': torch, 'os': __import__('os'), 'Path': Path}
        exec(compile(subset, str(SOURCE), 'exec'), self.ns)
        self.ns['ensure_planner'] = lambda _: True
        self.ns['prepare_source_audio_codes'] = lambda *_: ""
        self.ns['understand_source_music'] = lambda *_: ""
        self.ns['local_checkpoint_ready'] = lambda _name: False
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

    def plan(self, request, query=None, source=None, source_audio_path=None, precision_setting="auto"):
        result = self.ns['plan_song'](
            request, query or request['caption'], source, self.progress,
            source_audio_path=source_audio_path, precision_setting=precision_setting,
        )
        self.ns['validate_conditioning'](request)
        return result

    def test_extension_analysis_uses_unpadded_original_audio(self):
        job = Path("job")
        self.assertEqual(
            self.ns["source_audio_analysis_path"](job, "repaint", True),
            job / "source-original.wav",
        )
        self.assertEqual(
            self.ns["source_audio_analysis_path"](job, "cover", False),
            job / "source.wav",
        )
        self.assertIsNone(self.ns["source_audio_analysis_path"](job, "text2music", False))
        self.assertIsNone(self.ns["source_audio_analysis_path"](job, "lego", False))

    def test_main_remix_and_repaint_pass_source_audio_to_the_planner(self):
        tree = ast.parse(SOURCE.read_text(encoding="utf-8"))
        functions = {
            node.name: node for node in tree.body
            if isinstance(node, ast.FunctionDef)
        }
        run_calls = [
            node for node in ast.walk(functions["run"])
            if isinstance(node, ast.Call)
            and isinstance(node.func, ast.Name)
            and node.func.id == "plan_song"
        ]
        self.assertEqual(len(run_calls), 1)
        run_keywords = {item.arg for item in run_calls[0].keywords}
        self.assertIn("source_audio_path", run_keywords)
        self.assertIn("precision_setting", run_keywords)

        stem_calls = [
            node for node in ast.walk(functions["run_stem_generation"])
            if isinstance(node, ast.Call)
            and isinstance(node.func, ast.Name)
            and node.func.id == "plan_song"
        ]
        self.assertEqual(len(stem_calls), 1)
        self.assertNotIn("source_audio_path", {item.arg for item in stem_calls[0].keywords})

    def test_source_audio_is_understood_before_planner_formatting(self):
        events = []
        source_style = (
            "A warm jazz fusion recording with piano, upright bass, brushed drums, "
            "expressive saxophone and a relaxed swing groove."
        )
        seen = []

        self.ns["local_checkpoint_ready"] = lambda _name: True
        self.ns["prepare_source_audio_codes"] = lambda path, setting, progress: (
            events.append(("encode", str(path), setting)) or "semantic-audio-codes"
        )
        self.ns["ensure_planner"] = lambda progress: events.append("planner") or True
        self.ns["understand_source_music"] = lambda codes, progress, job_dir: (
            events.append(("understand", codes)) or source_style
        )

        def formatter(_, caption, lyrics, **kwargs):
            events.append("format")
            seen.append(caption)
            return self.result(
                caption=(
                    "A grandiose jazz fusion reinterpretation with warm piano, upright bass, "
                    "brushed drums, expressive saxophone and the original melody preserved."
                )
            )

        self.inference.format_sample = formatter
        request = self.request()
        query = "Remix the entire song with a more grandiose presentation while preserving the melody"
        self.assertEqual(
            self.plan(request, query, source_audio_path=Path("source.wav"), precision_setting="cpu"),
            "formatted",
        )
        self.assertEqual(events[0], ("encode", "source.wav", "cpu"))
        self.assertEqual(events[1], "planner")
        self.assertEqual(events[2], ("understand", "semantic-audio-codes"))
        self.assertEqual(events[3], "format")
        self.assertIn("warm jazz fusion recording", seen[0])
        self.assertIn("Requested transformation:", seen[0])
        self.assertIn("jazz fusion", request["caption"].lower())
        self.assertIn("grandiose", request["caption"].lower())

    def test_explicit_target_genre_replaces_analyzed_source_genre(self):
        source_style = "A warm, laid-back jazz recording with upright bass and brushed drums."
        target = "Dark techno with deep bass and punchy drums"
        candidate = (
            "A dark, driving techno arrangement with deep sub-bass, punchy drums "
            "and a tightly controlled mix."
        )
        self.assertTrue(self.ns["remix_caption_honors_request"](
            candidate, target, instrumental=True, source_caption=source_style
        ))
        self.assertFalse(self.ns["remix_caption_honors_request"](
            "A dark jazz arrangement with deep bass and punchy drums.",
            target, instrumental=True, source_caption=source_style,
        ))

    def test_source_genre_is_required_when_user_does_not_request_a_genre_change(self):
        source_style = "A warm jazz fusion recording with expressive piano and saxophone."
        target = "A more grandiose presentation with stronger dynamics"
        self.assertTrue(self.ns["remix_caption_honors_request"](
            "A grandiose jazz fusion arrangement with expressive piano and saxophone.",
            target, source_caption=source_style,
        ))
        self.assertFalse(self.ns["remix_caption_honors_request"](
            "A grandiose orchestral arrangement with expressive piano and saxophone.",
            target, source_caption=source_style,
        ))

    def test_source_aware_fallback_preserves_the_complete_user_request(self):
        target = "Make the source song more grandiose with fuller drums, bass and guitar"
        fallback = self.ns["fallback_remix_caption"](
            target, "A warm jazz fusion recording with piano and saxophone."
        )
        self.assertIn("Source style: A warm jazz fusion recording", fallback)
        self.assertIn(target, fallback)
        self.assertIn("balanced dynamics", fallback)

        long_target = "Keep every requested musical detail " + "without changing it " * 30
        self.assertEqual(self.ns["fallback_remix_caption"](long_target, "A warm jazz recording."), long_target)

        changed_genre = self.ns["fallback_remix_caption"](
            "Dark techno with deep bass", "A warm jazz recording with piano."
        )
        self.assertIn("Dark techno", changed_genre)
        self.assertNotIn("jazz", changed_genre.lower())

    def test_source_analysis_failure_keeps_request_usable(self):
        messages = []
        progress = types.SimpleNamespace(set=messages.append)
        self.ns["local_checkpoint_ready"] = lambda _name: True
        self.ns["prepare_source_audio_codes"] = lambda *_: (_ for _ in ()).throw(RuntimeError("encoder unavailable"))
        self.ns["ensure_planner"] = lambda _: True
        request = self.request()
        result = self.ns["plan_song"](
            request, "Remix the song with dark techno and deep bass", None, progress,
            source_audio_path=Path("source.wav"), precision_setting="auto",
        )
        self.assertIn(result, ("formatted", "request_target"))
        self.assertIn("dark techno", request["caption"].lower())
        self.assertTrue(any("Source audio analysis unavailable" in message for message in messages))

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

    def test_song_planner_preserves_user_supplied_lyrics(self):
        r = self.request('text2music', 30)
        r['instrumental'] = False
        r['lyrics'] = '[Verse 1]\\nUser supplied lyrics\\n[Chorus]\\nA memorable hook'
        self.plan(r, 'Create a melodic electronic song with vocals')
        self.assertEqual(r['lyrics'], '[Verse 1]\\nUser supplied lyrics\\n[Chorus]\\nA memorable hook')
        self.assertFalse(r['instrumental'])

    def test_song_planner_respects_instrumental_control_and_explicit_vocal_intent(self):
        calls = []
        self.inference.create_sample = lambda *args, **kwargs: (
            calls.append(kwargs.get('instrumental')) or self.result()
        )

        vocal_request = self.request('text2music', 30)
        vocal_request['instrumental'] = True
        self.plan(vocal_request, 'Create an electronic song with lead vocals')
        self.assertEqual(calls[-1], False)
        self.assertFalse(vocal_request['instrumental'])
        self.assertEqual(vocal_request['lyrics'], 'New invented words')

        instrumental_request = self.request('text2music', 30)
        instrumental_request['instrumental'] = False
        self.plan(instrumental_request, 'Create an instrumental electronic song')
        self.assertEqual(calls[-1], True)
        self.assertTrue(instrumental_request['instrumental'])
        self.assertEqual(instrumental_request['lyrics'], '[Instrumental]')

        manual_choice = self.request('text2music', 30)
        manual_choice['instrumental'] = False
        self.plan(manual_choice, 'Create a melodic electronic song')
        self.assertEqual(calls[-1], False)
        self.assertFalse(manual_choice['instrumental'])

    def test_solo_instrument_requests_do_not_receive_automatic_rhythm_stems(self):
        tracks = self.ns['plan_stem_tracks'](
            'A delicate solo piano piece in C major', '', True, '[Instrumental]'
        )
        self.assertEqual(tracks, ['keyboard'])

    def test_vocal_intent_recognizes_singers_and_percussion_variants(self):
        intent = self.ns['vocal_intent']
        self.assertFalse(intent('Create an electronic song with a female singer'))
        self.assertFalse(intent('Add layered backing vocals'))
        self.assertTrue(intent('Avoid vocals and singing'))
        self.assertTrue(intent('Without lead vocals'))
        self.assertFalse(intent('Add layered backing vocals'))
        self.assertTrue(intent('Instrumental only, no singer'))
        tracks = self.ns['plan_stem_tracks'](
            'Energetic electronic music with percussionny drums and a female singer',
            '', False, '[Verse] Sing the melody'
        )
        self.assertIn('percussion', tracks)
        self.assertIn('vocals', tracks)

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

    def test_stem_planner_selects_instruments_from_full_musical_direction(self):
        tracks = self.ns['plan_stem_tracks'](
            'Grandiose electronic rock with powerful percussion, deep bass, melodic electric guitar, atmospheric synths and dramatic orchestral elements',
            'Create an instrumental track with all of those elements',
            True,
            '[Instrumental]',
        )
        self.assertEqual(
            tracks,
            ['drums', 'bass', 'guitar', 'percussion', 'strings', 'synth', 'fx', 'brass', 'woodwinds'],
        )

    def test_stem_planner_respects_negative_instrument_constraints(self):
        tracks = self.ns['plan_stem_tracks'](
            'Ambient electronic music with deep bass, no drums and no guitar',
            'Instrumental only',
            True,
            '[Instrumental]',
        )
        self.assertIn('bass', tracks)
        self.assertIn('synth', tracks)
        self.assertNotIn('drums', tracks)
        self.assertNotIn('guitar', tracks)
        self.assertNotIn('vocals', tracks)

    def test_stem_planner_adds_vocals_only_when_requested(self):
        instrumental = self.ns['plan_stem_tracks'](
            'Cinematic orchestral rock with guitar and drums', '', True, '[Instrumental]'
        )
        vocal = self.ns['plan_stem_tracks'](
            'Cinematic orchestral rock with lead vocals and backing vocals', '',
            False, '[Verse] Sing the melody'
        )
        self.assertNotIn('vocals', instrumental)
        self.assertIn('vocals', vocal)
        self.assertIn('backing_vocals', vocal)

    def test_stem_instructions_are_track_specific_and_validated(self):
        self.assertEqual(
            self.ns['lego_instruction']('guitar'),
            'Generate the GUITAR track based on the audio context:',
        )
        self.assertIn('distinct guitar arrangement', self.ns['stem_track_caption']('Rock', 'guitar').lower())
        with self.assertRaises(ValueError):
            self.ns['lego_instruction']('../drums')

    def test_stem_seed_derivation_is_stable_and_distinct(self):
        derive = self.ns['_seed_for_stem']
        self.assertEqual(derive(42, 0, 1), derive(42, 0, 1))
        self.assertNotEqual(derive(42, 0, 1), derive(42, 0, 2))
        self.assertNotEqual(derive(42, 0, 1), derive(42, 1, 1))

    def test_lego_and_extract_accept_full_song_duration(self):
        validate = self.ns['validate_conditioning']
        for task in ('lego', 'extract'):
            request = self.request(task, 300)
            request['task_type'] = task
            validate(request)
            request['duration'] = 600.1
            with self.subTest(task=task), self.assertRaises(ValueError):
                validate(request)

    def test_cached_cpu_profile_is_used_only_when_permitted(self):
        profiles = [
            ('cuda', 'float32', 'native'),
            ('cpu', 'float32', 'native'),
        ]
        cached = ['cpu', 'float32', 'native']
        order = self.ns['ordered_profiles']
        self.assertEqual(order(profiles, cached), profiles)
        self.assertEqual(order(profiles, cached, allow_cpu=True), [profiles[1]])

    def test_pascal_base_stem_tasks_use_mixed_cuda_cpu_fp32(self):
        expected = [
            ('cuda', 'float32', 'mixed-cpu-fp32'),
            ('cpu', 'float32', 'native'),
        ]
        for task in ('lego', 'extract', 'complete'):
            with self.subTest(task=task):
                for precision in ('float16', 'float32'):
                    self.assertEqual(
                        self.ns['recovery_profiles'](
                            'cuda', precision, (6, 1), 8 * self.ns['GIB'], task
                        ),
                        expected,
                    )

    def test_cuda_layer_prefix_reserves_runtime_headroom(self):
        count, used = self.ns['plan_cuda_layer_prefix']([100, 200, 300, 400], 1000, 300)
        self.assertEqual((count, used), (2, 300))
        count, used = self.ns['plan_cuda_layer_prefix']([100, 200, 300], 1000, 300, 1)
        self.assertEqual((count, used), (1, 100))

    def test_fast_and_quality_stem_modes_select_explicit_inference_parameters(self):
        select = self.ns['stem_generation_settings']
        self.assertEqual(select('fast'), (16, 1.0))
        self.assertEqual(select('quality'), (32, 7.0))
        with self.assertRaises(ValueError):
            select('invalid')

    def test_decoder_budget_targets_at_most_seven_gib(self):
        reserve = self.ns['decoder_vram_reserve']
        self.assertEqual(reserve(8 * self.ns['GIB'], 0), self.ns['GIB'])
        self.assertEqual(
            reserve(8 * self.ns['GIB'], 2 * self.ns['GIB']),
            2 * self.ns['GIB'] + 512 * 1024 ** 2,
        )
        self.assertGreaterEqual(reserve(6 * self.ns['GIB'], 0), int(6 * self.ns['GIB'] * 0.125))

    def test_mixed_profile_family_preserves_precision_identity(self):
        family = self.ns['decoder_profile_family']
        self.assertEqual(family('mixed-cpu-fp32:15'), 'mixed-cpu-fp32')
        self.assertEqual(family('mixed-cpu-fp16:9'), 'mixed-cpu-fp16')
        self.assertEqual(family('native'), 'native')

    def test_pascal_turbo_tasks_keep_guarded_lyric_recovery(self):
        self.assertEqual(
            self.ns['recovery_profiles'](
                'cuda', 'float16', (6, 1), 8 * self.ns['GIB'], 'text2music'
            ),
            [
                ('cuda', 'float16', 'lyric-tail'),
                ('cuda', 'float16', 'lyric-full'),
                ('cpu', 'float32', 'native'),
            ],
        )

    def test_only_initial_cuda_attempt_uses_decoder_diagnostics(self):
        needs_diagnostics = self.ns['profile_needs_decoder_diagnostics']
        self.assertTrue(needs_diagnostics('lyric-tail'))
        self.assertFalse(needs_diagnostics('lyric-full'))
        self.assertFalse(needs_diagnostics('native'))

    def test_instrumental_lyrics_are_cleared_after_shared_validation(self):
        request = self.request('lego', 30)
        self.ns['validate_conditioning'](request)
        self.assertEqual(request['lyrics'], '[Instrumental]')
        request['lyrics'] = self.ns['lyrics_for_stem']('drums', request['lyrics'])
        self.assertEqual(request['lyrics'], '')

    def test_non_pascal_stem_recovery_keeps_native_cuda_first(self):
        self.assertEqual(
            self.ns['recovery_profiles'](
                'cuda', 'float16', (8, 6), 8 * self.ns['GIB'], 'lego'
            ),
            [('cuda', 'float16', 'native'), ('cpu', 'float32', 'native')],
        )

    def test_instrumental_stems_skip_lyric_conditioning(self):
        select = self.ns['lyrics_for_stem']
        self.assertEqual(select('drums', '[Instrumental]'), '')
        self.assertEqual(select('bass', 'unneeded lyrics'), '')
        self.assertEqual(select('vocals', 'Keep the supplied lyrics'), 'Keep the supplied lyrics')
        self.assertEqual(select('backing_vocals', 'Harmony lyrics'), 'Harmony lyrics')
        self.assertEqual(select('vocals', None), '')

    def test_invalid_limits(self):
        for key, value in [('caption', 'x' * 513), ('lyrics', 'x' * 4097), ('duration', 601), ('bpm', 301)]:
            r = self.request()
            r[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.ns['validate_conditioning'](r)
        with self.assertRaises(ValueError):
            self.ns['explicit_duration']('Duration: 5 minutes')



@unittest.skipIf(torch is None, "PyTorch is required for decoder diagnostics tests")
class DecoderDiagnosticsTests(unittest.TestCase):
    def test_diagnostics_hook_only_transformer_layer_boundaries(self):
        tree = ast.parse(SOURCE.read_text(encoding='utf-8'))
        node = next(
            node for node in tree.body
            if isinstance(node, ast.FunctionDef) and node.name == 'install_finite_boundaries'
        )
        namespace = {'torch': torch, 'check_finite': lambda *_: None}
        exec(compile(ast.Module(body=[node], type_ignores=[]), str(SOURCE), 'exec'), namespace)

        class Decoder(torch.nn.Module):
            def __init__(self):
                super().__init__()
                self.layers = torch.nn.ModuleList([
                    torch.nn.Sequential(torch.nn.Linear(2, 2), torch.nn.ReLU()),
                    torch.nn.Sequential(torch.nn.Linear(2, 2), torch.nn.ReLU()),
                ])
                self.output = torch.nn.Linear(2, 2)

        decoder = Decoder()
        handler = types.SimpleNamespace(
            model=types.SimpleNamespace(decoder=decoder, encoder=None),
            text_encoder=None,
        )
        namespace['install_finite_boundaries'](handler, decoder_diagnostics=True)

        self.assertEqual(len(decoder._forward_hooks), 1)
        for layer in decoder.layers:
            self.assertEqual(len(layer._forward_hooks), 1)
            self.assertEqual(len(layer[0]._forward_hooks), 0)
            self.assertEqual(len(layer[1]._forward_hooks), 0)
        self.assertEqual(len(decoder.output._forward_hooks), 0)



@unittest.skipIf(torch is None, "PyTorch is required for planner residency tests")
class PlannerResidencyTests(unittest.TestCase):
    def test_module_residency_checks_all_parameters_and_buffers(self):
        tree = ast.parse(SOURCE.read_text(encoding='utf-8'))
        node = next(
            node for node in tree.body
            if isinstance(node, ast.FunctionDef) and node.name == 'module_tensors_on_device'
        )
        namespace = {'torch': torch}
        exec(compile(ast.Module(body=[node], type_ignores=[]), str(SOURCE), 'exec'), namespace)
        module = torch.nn.Sequential(torch.nn.Linear(4, 4), torch.nn.LayerNorm(4))
        self.assertTrue(namespace['module_tensors_on_device'](module, 'cpu'))
        module.register_buffer('test_buffer', torch.ones(1))
        self.assertTrue(namespace['module_tensors_on_device'](module, 'cpu'))
        self.assertFalse(namespace['module_tensors_on_device'](object(), 'cpu'))


@unittest.skipIf(torch is None, "PyTorch is required for mixed decoder tests")
class MixedDecoderDispatchTests(unittest.TestCase):
    def test_layer_dispatch_preserves_fp32_and_opaque_cache_objects(self):
        import threading

        tree = ast.parse(SOURCE.read_text(encoding='utf-8'))
        wanted = {
            '_map_tensors_to_device_dtype',
            '_is_cuda_oom',
            'install_decoder_layer_dispatch',
        }
        nodes = [
            node for node in tree.body
            if isinstance(node, ast.FunctionDef) and node.name in wanted
        ]
        namespace = {
            'torch': torch,
            'threading': threading,
            '_offload_mixed_decoder_suffix_to_cpu': lambda *_args: 0,
        }
        exec(
            compile(ast.Module(body=nodes, type_ignores=[]), str(SOURCE), 'exec'),
            namespace,
        )

        class AceStepDiTLayer(torch.nn.Module):
            def __init__(self, multiplier):
                super().__init__()
                self.multiplier = torch.nn.Parameter(torch.tensor(multiplier, dtype=torch.float32))
                self.received_cache = None

            def forward(
                self, hidden_states, position_embeddings, timestep_proj,
                attention_mask, position_ids, past_key_value, *args, **kwargs
            ):
                self.received_cache = past_key_value
                return (hidden_states * self.multiplier,)

        class Decoder(torch.nn.Module):
            def __init__(self):
                super().__init__()
                self.layers = torch.nn.ModuleList([
                    AceStepDiTLayer(2.0),
                    AceStepDiTLayer(0.5),
                    AceStepDiTLayer(1.0),
                ])

            def forward(self, hidden_states, past_key_values=None):
                for layer in self.layers:
                    hidden_states = layer(
                        hidden_states, None, None, None, None, past_key_values
                    )[0]
                return hidden_states, past_key_values

        decoder = Decoder()
        cache = types.SimpleNamespace(marker=torch.tensor([3.0]))
        state = {
            'layers': decoder.layers,
            'layer_devices': ['cpu', 'cpu', 'cpu'],
            'output_device': 'cpu',
        }
        self.assertTrue(namespace['install_decoder_layer_dispatch'](decoder, state))
        output, returned_cache = decoder(
            hidden_states=torch.tensor([[80000.0]], dtype=torch.float32),
            past_key_values=cache,
        )
        self.assertTrue(torch.isfinite(output).all().item())
        self.assertEqual(output.dtype, torch.float32)
        self.assertAlmostEqual(output.item(), 80000.0, delta=0.1)
        self.assertIs(returned_cache, cache)
        self.assertTrue(all(layer.received_cache is cache for layer in decoder.layers))
        self.assertTrue(all(layer.multiplier.dtype == torch.float32 for layer in decoder.layers))

    def test_cross_attention_cache_reset_is_limited_to_moved_layers(self):
        tree = ast.parse(SOURCE.read_text(encoding='utf-8'))
        node = next(
            node for node in tree.body
            if isinstance(node, ast.FunctionDef) and node.name == '_clear_cross_attention_cache'
        )
        namespace = {}
        exec(compile(ast.Module(body=[node], type_ignores=[]), str(SOURCE), 'exec'), namespace)
        original = [torch.tensor([float(i)]) for i in range(3)]
        layers = [
            types.SimpleNamespace(keys=value, values=value.clone(), is_initialized=True)
            for value in original
        ]
        cache = types.SimpleNamespace(
            cross_attention_cache=types.SimpleNamespace(layers=layers),
            is_updated={0: True, 1: True, 2: True},
        )
        self.assertTrue(namespace['_clear_cross_attention_cache'](cache, [1, 2]))
        self.assertIs(layers[0].keys, original[0])
        self.assertIsNone(layers[1].keys)
        self.assertIsNone(layers[2].keys)
        self.assertFalse(layers[1].is_initialized)
        self.assertFalse(layers[2].is_initialized)
        self.assertTrue(layers[0].is_initialized)
        self.assertEqual(cache.is_updated, {0: True, 1: False, 2: False})


class RenderTakeDurationTests(unittest.TestCase):
    def test_render_take_returns_audio_duration_and_records_same_metadata(self):
        import json
        import tempfile

        class Tensor:
            ndim = 2
            shape = (2, 96000)

            def detach(self):
                return self

            def cpu(self):
                return self

            def float(self):
                return self

            def numpy(self):
                return types.SimpleNamespace(T=object())

        class Truth:
            def all(self):
                return self

            def item(self):
                return True

        class Peak:
            def item(self):
                return 0.5

        class Torch:
            @staticmethod
            def isfinite(_tensor):
                return Truth()

            @staticmethod
            def abs(tensor):
                return tensor

            @staticmethod
            def max(_tensor):
                return Peak()

        audio = {
            'tensor': Tensor(),
            'sample_rate': 48000,
            'params': {'seed': 42},
        }
        generated = types.SimpleNamespace(
            success=True,
            audios=[audio],
            extra_outputs={'time_costs': {'dit_diffusion_time_cost': 1.25}},
            error=None,
            status_message='',
        )
        namespace = {
            'json': json,
            'math': math,
            'TASK_INSTRUCTIONS': {'text2music': 'Create music'},
            'GenerationParams': lambda **kwargs: types.SimpleNamespace(**kwargs),
            'GenerationConfig': lambda **kwargs: types.SimpleNamespace(**kwargs),
            'generate_music': lambda *_args, **_kwargs: generated,
            'torch': Torch,
            'soundfile': types.SimpleNamespace(write=lambda *_args, **_kwargs: None),
            'audio_device': 'cpu',
            'audio_handler': types.SimpleNamespace(
                dtype='torch.float16',
                musithera_applied_profile='cpu',
            ),
            'audio_model_name': 'mock-turbo',
        }
        tree = ast.parse(SOURCE.read_text(encoding='utf-8'))
        render_take = next(
            node for node in tree.body
            if isinstance(node, ast.FunctionDef) and node.name == 'render_take'
        )
        exec(
            compile(ast.Module(body=[render_take], type_ignores=[]), str(SOURCE), 'exec'),
            namespace,
        )
        progress = types.SimpleNamespace(
            set=lambda *_args: None,
            model_stage=lambda *_args, **_kwargs: None,
        )

        with tempfile.TemporaryDirectory() as directory:
            job = Path(directory)
            duration = namespace['render_take'](
                job, {'caption': 'Test composition'}, 'text2music',
                42, 0, 1, progress,
            )
            metadata = json.loads((job / '0.json').read_text(encoding='utf-8'))
            timings = (job / 'timings.txt').read_text(encoding='utf-8')

        self.assertEqual(duration, 2.0)
        self.assertEqual(metadata['duration'], duration)
        self.assertIn('ACE Step dit_diffusion_time_cost (mock-turbo, arrangement guide, take 1)', timings)
        self.assertIn('1.250000', timings)





class RenderRecoveryTests(unittest.TestCase):
    def invoke(self, profiles, first_error, setting='auto'):
        import contextlib
        import io
        import traceback

        render_attempts = []
        loaded_devices = []
        loaded_profiles = []
        progress_messages = []
        stderr = io.StringIO()

        def render_take(*_args, **_kwargs):
            render_attempts.append(True)
            if len(render_attempts) == 1:
                raise RuntimeError(first_error)
            return 30.0

        namespace = {
            'profile_key': lambda *_args, **_kwargs: None,
            'read_profiles': lambda: {},
            'ordered_profiles': lambda available, _cached, **_kwargs: available,
            'recovery_profiles': lambda *_args, **_kwargs: profiles,
            'decoder_profile_family': lambda profile: 'mixed-cpu-fp32' if str(profile).startswith('mixed-cpu-fp32') else profile,
            'load_audio_model': lambda device, _precision, progress, profile, _model: (
                loaded_devices.append(device),
                loaded_profiles.append(profile),
                progress.set(f"Loaded {profile}"),
            ),
            'render_take': render_take,
            'offload_last_mixed_decoder_layer': lambda *_args: True,
            'write_profile': lambda *_args, **_kwargs: None,
            'release_audio': lambda: None,
            'audio_handler': types.SimpleNamespace(musithera_applied_profile='native'),
            'numerical_failure': lambda message: ('nan or inf latent' in message.casefold() or 'non-finite' in message.casefold()),
            'traceback': traceback,
            'sys': sys,
        }
        tree = ast.parse(SOURCE.read_text(encoding='utf-8'))
        function = next(
            node for node in tree.body
            if isinstance(node, ast.FunctionDef) and node.name == 'render_with_recovery'
        )
        exec(
            compile(ast.Module(body=[function], type_ignores=[]), str(SOURCE), 'exec'),
            namespace,
        )
        progress = types.SimpleNamespace(set=progress_messages.append)
        with contextlib.redirect_stderr(stderr):
            result = namespace['render_with_recovery'](
                Path('.'),
                {'task_type': 'lego', 'duration': 30, 'lyrics': ''},
                'lego', 123, 0, 1, progress, setting,
                'cuda', 'float16', (6, 1), 8 * 1024 ** 3,
                'acestep-v15-base', track_name='drums',
            )
        return result, loaded_devices, loaded_profiles, stderr.getvalue(), progress_messages

    def test_cuda_numerical_failure_logs_traceback_before_cpu_retry(self):
        result, devices, _profiles, log, progress = self.invoke(
            [('cuda', 'float16', 'lyric-tail'), ('cpu', 'float32', 'native')],
            'Generation produced NaN or Inf latents',
        )
        self.assertEqual(result, (30.0, 'cpu', 'float32', 'native'))
        self.assertEqual(devices, ['cuda', 'cpu'])
        self.assertIn('[Musithera recovery]', log)
        self.assertIn('RuntimeError: Generation produced NaN or Inf latents', log)
        self.assertTrue(any('NaN or Inf latents' in message for message in progress))

    def test_cuda_fp32_decoder_failure_retries_directly_on_cpu_fp32(self):
        result, devices, profiles, _log, progress = self.invoke(
            [('cuda', 'float32', 'native'), ('cpu', 'float32', 'native')],
            'Non-finite tensor at diffusion decoder.layers.7.mlp (shape=(2, 500, 64))',
        )
        self.assertEqual(result, (30.0, 'cpu', 'float32', 'native'))
        self.assertEqual(devices, ['cuda', 'cpu'])
        self.assertEqual(profiles, ['native', 'native'])
        self.assertTrue(any('Retrying the same audio task on CPU FLOAT32' in message for message in progress))

    def test_cuda_fp32_oom_retries_on_system_ram_even_with_manual_precision(self):
        result, devices, profiles, _log, progress = self.invoke(
            [('cuda', 'float32', 'native'), ('cpu', 'float32', 'native')],
            'CUDA out of memory while allocating model weights',
            setting='float16',
        )
        self.assertEqual(result, (30.0, 'cpu', 'float32', 'native'))
        self.assertEqual(devices, ['cuda', 'cpu'])
        self.assertEqual(profiles, ['native', 'native'])
        self.assertTrue(any('CUDA VRAM exhausted' in message for message in progress))

    def test_mixed_decoder_oom_offloads_more_layers_before_retry(self):
        result, devices, profiles, _log, progress = self.invoke(
            [('cuda', 'float32', 'mixed-cpu-fp32'), ('cpu', 'float32', 'native')],
            'CUDA out of memory in decoder execution',
        )
        self.assertEqual(result, (30.0, 'cuda', 'float32', 'native'))
        self.assertEqual(devices, ['cuda', 'cuda'])
        self.assertEqual(profiles, ['mixed-cpu-fp32', 'mixed-cpu-fp32'])
        self.assertTrue(any('offloaded another FP32 decoder layer' in message for message in progress))

    def test_cuda_oom_skips_wider_gpu_retry(self):
        result, devices, _profiles, _log, _progress = self.invoke(
            [
                ('cuda', 'float16', 'lyric-tail'),
                ('cuda', 'float16', 'lyric-full'),
                ('cpu', 'float32', 'native'),
            ],
            'CUDA out of memory',
        )
        self.assertEqual(result, (30.0, 'cpu', 'float32', 'native'))
        self.assertEqual(devices, ['cuda', 'cpu'])

if __name__ == '__main__':
    unittest.main()
