use crate::{
    audio,
    notes::{Note, Sketch},
    project::*,
};
use anyhow::Result;
use std::{fs, sync::Arc};

fn fixture() -> Project {
    let mut p = Project::default();
    let data = (0..4800).map(|i| [i as f32 / 10000., -0.25]).collect();
    p.add(
        Asset::from_frames("Fixture".into(), data, None).unwrap(),
        0.,
    );
    p
}
#[test]
fn undo_snapshots_share_audio() {
    let p = fixture();
    let mut q = p.clone();
    q.tracks[0].clips[0].reverse = true;
    assert_ne!(p.tracks, q.tracks);
    assert!(Arc::ptr_eq(&p.assets[0].sound, &q.assets[0].sound));
}
#[test]
fn split_preserves_forward_and_reversed_audio() {
    for reverse in [true, false] {
        let p = fixture();
        let mut c = p.tracks[0].clips[0].clone();
        c.reverse = reverse;
        let whole: Vec<_> = audio::source(&p, &c).collect();
        let tail = c.split(0.0625).unwrap();
        assert_eq!(
            audio::source(&p, &c)
                .chain(audio::source(&p, &tail))
                .collect::<Vec<_>>(),
            whole
        );
        assert!(c.split(c.start).is_none());
    }
}
#[test]
fn rate_gain_pitch_and_fades() {
    let p = fixture();
    let mut c = p.tracks[0].clips[0].clone();
    c.rate = 2.;
    c.len /= 2.;
    c.fade_in = 0.01;
    c.fade_out = 0.01;
    let raw: Vec<_> = audio::source(&p, &c).collect();
    assert_eq!(raw.len(), 2400);
    assert_eq!(raw[0], [0.; 2]);
    assert_eq!(raw[2399], [0.; 2]);
    assert_eq!(raw[1000], p.assets[0].sound.data[2000]);
    c.pitch = 4.;
    c.gain = -6.;
    let pitched: Vec<_> = audio::source(&p, &c).collect();
    assert_eq!(pitched.len(), raw.len());
    assert!(
        pitched
            .iter()
            .flatten()
            .all(|s| s.is_finite() && s.abs() < 0.25)
    );
}
#[test]
fn center_and_sides_recombine() -> Result<()> {
    let p = fixture();
    let tracks = audio::separate(&p, &p.tracks[0].clips[0])?;
    for (i, s) in p.assets[0].sound.data.iter().enumerate() {
        for (k, v) in s.iter().enumerate() {
            assert!((tracks[0].sound.data[i][k] + tracks[1].sound.data[i][k] - v).abs() < 1e-6);
        }
    }
    Ok(())
}
#[test]
fn restoration_repairs_an_isolated_impulse() -> Result<()> {
    let mut p = Project::default();
    let mut data = vec![[0.; 2]; 4096];
    data[50] = [1.; 2];
    p.add(Asset::from_frames("Click".into(), data, None)?, 0.);
    let repaired = audio::restore(&p, &p.tracks[0].clips[0])?;
    assert_eq!(repaired.sound.data[50], [0.; 2]);
    assert_eq!(p.assets[0].sound.data[50], [1.; 2]);
    Ok(())
}
#[test]
fn portable_session_and_recovery() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Recover.muse");
    let mut p = fixture();
    p.place(0, 1., None);
    p.save(&file)?;
    p.tracks[0].mute = true;
    p.save(&file)?;
    let q = Project::load(&file)?;
    assert_eq!(p.tracks, q.tracks);
    assert_eq!(p.assets[0].sound.data, q.assets[0].sound.data);
    assert_eq!(fs::read_dir(file.with_extension("media"))?.count(), 1);
    let media = file
        .with_extension("media")
        .join(format!("{}.wav", p.assets[0].id));
    let mut contents = fs::read(&media)?;
    let last = contents.len() - 4;
    contents[last] ^= 1;
    fs::write(media, contents)?;
    assert!(Project::load(&file).is_err());
    Ok(())
}
#[test]
fn reject_invalid_media_paths_and_indices() -> Result<()> {
    let mut p = fixture();
    p.tracks[0].clips[0].asset = 7;
    assert!(p.validate().is_err());
    p.assets[0].id = "../external".into();
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Bad.muse");
    fs::write(&file, serde_json::to_vec(&p)?)?;
    assert!(Project::load(&file).is_err());
    assert!(Asset::from_frames(String::new(), vec![[f32::NAN, 0.]], None).is_err());
    Ok(())
}
#[test]
fn wave_precision_and_range_exports() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.wav");
    let mut p = fixture();
    audio::export(&p, &path, None)?;
    let input = hound::WavReader::open(&path)?;
    assert_eq!(input.spec().bits_per_sample, 24);
    assert_eq!(input.duration(), 4800);
    drop(input);
    let a = Asset::decode(&path, None)?;
    assert!((a.sound.data[1][0] - 0.0001).abs() < 0.0000002);
    p.tracks[0].compression = 0.8;
    p.tracks[0].bass = 3.;
    p.tracks[0].echo = 0.4;
    audio::export(&p, &path, None)?;
    let full = Asset::decode(&path, None)?;
    audio::export(&p, &path, Some([0.24, 0.29]))?;
    let selection = Asset::decode(&path, None)?;
    assert_eq!(
        selection.sound.data,
        full.sound.data[frames(0.24)..frames(0.29)]
    );
    Ok(())
}
#[test]
fn solo_mute_pan_and_master() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mix.wav");
    let mut p = fixture();
    p.place(0, 0., None);
    p.tracks[0].solo = true;
    p.tracks[0].pan = 1.;
    p.master = -6.;
    audio::export(&p, &path, None)?;
    let a = Asset::decode(&path, None)?;
    assert!(
        a.sound
            .data
            .iter()
            .all(|[l, r]| *l == 0. && (*r + 0.1253).abs() < 0.0001)
    );
    p.tracks[0].mute = true;
    audio::export(&p, &path, None)?;
    assert!(
        Asset::decode(&path, None)?
            .sound
            .data
            .iter()
            .flatten()
            .all(|v| *v == 0.)
    );
    Ok(())
}
#[test]
fn sketch_handles_overlaps_and_long_midi_deltas() -> Result<()> {
    let mut s = Sketch::default();
    assert!(s.midi(120).is_err());
    s.put(Note {
        start: 240,
        end: 244,
        key: 60,
        velocity: 100,
    });
    s.put(Note {
        start: 242,
        end: 246,
        key: 60,
        velocity: 90,
    });
    assert_eq!(s.notes.len(), 1);
    let bytes = s.midi(120)?;
    assert_eq!(&bytes[..4], b"MThd");
    assert_eq!(
        u32::from_be_bytes(bytes[18..22].try_into()?) as usize,
        bytes.len() - 22
    );
    assert_eq!(&bytes[29..32], &[0x81, 0xe2, 0x70]);
    assert!(bytes.ends_with(&[0, 255, 47, 0]));
    s.notes[0].start = 0;
    s.notes[0].end = 1;
    let a = s.render(120)?;
    assert_eq!(a.duration(), 2.);
    assert!(a.sound.peaks[0] > 0.);
    Ok(())
}

#[test]
fn create_draft_and_history_survive_session_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Creation.muse");
    let mut p = fixture();
    let source = p.assets[0].id.clone();
    p.draft.prompt = "Ambient piano".into();
    p.draft.title = "Midnight".into();
    p.draft.auto_plan = true;
    p.draft.request = "Make a late-night piano song".into();
    p.draft.timesignature = "3".into();
    p.draft.bpm = 92;
    p.draft.input = Some(Box::new(AudioInput {
        id: source.clone(),
        clip: Clip::whole(0, p.assets[0].duration()),
    }));
    let mut recipe = p.draft.clone();
    recipe.random = false;
    recipe.seed = 123;
    let mut take = Asset::from_frames("Take".into(), vec![[0.1, -0.1]; 4800], Some(recipe))?;
    take.favorite = true;
    p.assets.push(take);
    assert_eq!(p.recipe.bpm, 120);
    assert_eq!(p.tracks.len(), 1);
    p.save(&file)?;
    let q = Project::load(&file)?;
    assert_eq!(q.draft, p.draft);
    assert_eq!(q.recipe.bpm, 120);
    assert_eq!(q.tracks, p.tracks);
    assert_eq!(q.assets[1].recipe, p.assets[1].recipe);
    assert!(q.assets[1].favorite);
    assert_eq!(q.draft.input.as_ref().unwrap().resolve(&q.assets)?.asset, 0);
    Ok(())
}

#[test]
fn legacy_recipes_deserialize_without_stem_metadata() -> Result<()> {
    let mut value = serde_json::to_value(Recipe::default())?;
    let object = value.as_object_mut().unwrap();
    for key in ["stem_generation", "stem_steps", "stem_track", "stem_caption", "stem_group", "stem_take"] {
        object.remove(key);
    }
    let legacy: Recipe = serde_json::from_value(value)?;
    assert!(!legacy.stem_generation);
    assert_eq!(legacy.stem_steps, 32);
    assert_eq!(legacy.stem_track, None);
    assert!(legacy.stem_group.is_none());
    Ok(())
}

#[test]
fn stem_metadata_survives_project_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Stems.muse");
    let mut p = Project::default();
    let recipe = Recipe {
        stem_generation: true,
        stem_track: Some("drums".into()),
        stem_caption: "Independent drum performance".into(),
        stem_group: Some("group-0001".into()),
        stem_take: 0,
        ..Default::default()
    };
    let asset = Asset::from_frames("Drums".into(), vec![[0.1; 2]; 4800], Some(recipe))?;
    p.add(asset, 0.);
    p.save(&file)?;
    let loaded = Project::load(&file)?;
    let stem = loaded.assets[0].recipe.as_ref().unwrap();
    assert_eq!(stem.stem_track.as_deref(), Some("drums"));
    assert_eq!(stem.stem_group.as_deref(), Some("group-0001"));
    assert_eq!(stem.stem_caption, "Independent drum performance");
    assert!(stem.stem_generation);
    Ok(())
}

#[test]
fn forgetting_audio_preserves_source_dependencies_and_remaps_clips() -> Result<()> {
    let mut p = fixture();
    p.assets.insert(0, Asset::from_frames("Unused".into(), vec![[0.; 2]; 256], None)?);
    p.tracks[0].clips[0].asset = 1;
    let source_id = p.assets[1].id.clone();
    p.draft.input = Some(Box::new(AudioInput {
        id: source_id.clone(),
        clip: Clip::whole(1, p.assets[1].duration()),
    }));
    assert!(p.forget(0));
    assert_eq!(p.tracks[0].clips[0].asset, 0);
    assert_eq!(p.draft.input.as_ref().unwrap().resolve(&p.assets)?.asset, 0);
    p.tracks.clear();
    assert!(!p.forget(0));
    let mut recipe = p.draft.clone();
    recipe.parent = Some(source_id);
    p.assets.push(Asset::from_frames("Variation".into(), vec![[0.2; 2]; 256], Some(recipe))?);
    p.draft = Recipe::default();
    assert!(!p.forget(0));
    assert!(p.forget(1));
    assert!(p.forget(0));
    Ok(())
}
