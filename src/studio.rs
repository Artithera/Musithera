use crate::{
    audio::{self, Playback},
    engine,
    project::*,
    record::Recorder,
};
use anyhow::{Result, ensure};
use eframe::egui::{self, Key};
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};

mod artwork;
mod create;
mod home;
mod icons;
mod music;
mod theme;
mod panels;
mod preferences;
mod storage;
mod roll;
mod timeline;
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Create,
    Clip,
    Library,
    Engine,
}
enum Output {
    Added(Vec<Asset>, f64, bool),
    Library(Vec<Asset>, bool),
    Attached(Asset, &'static str),
    Saved(PathBuf, u64),
    Opened(Box<Project>, Option<PathBuf>, String, Option<Destination>),
    Archived,
    Done(String),
}
#[derive(Clone, Copy)]
enum Destination { Home, Chat(Option<usize>), Song(usize), SongAction(usize, music::Action), Editor }

enum Event {
    Progress(String),
    Finished(Result<Output>),
}
struct Job {
    rx: mpsc::Receiver<Event>,
    stop: Arc<AtomicBool>,
    started: Instant,
    generating: bool,
    locking: bool,
    origin: Option<(usize, usize)>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed)
    }
}
#[derive(Clone, Copy)]
enum Drag {
    Move,
    Left,
    Right,
}
struct Grip {
    clip: Clip,
    kind: Drag,
    x: f32,
}
pub struct Studio {
    editor: bool,
    home: bool,
    editor_inspector: bool,
    master_view: bool,
    create: create::CreateView,
    p: Project,
    path: Option<PathBuf>,
    managed_id: String,
    projects: Vec<storage::Entry>,
    undo: Vec<Project>,
    redo: Vec<Project>,
    dirty: bool,
    revision: u64,
    changed: Instant,
    save_due: bool,
    skip_history: bool,
    recovery: Option<(u64, std::thread::JoinHandle<Result<()>>)>,
    tab: Tab,
    selected: Option<(usize, usize)>,
    track: Option<usize>,
    cursor: f64,
    repeat: bool,
    snap: bool,
    zoom: f32,
    view: f64,
    grip: Option<Grip>,
    playback: Option<Playback>,
    preview: Option<(Playback, f64, String, String)>,
    rec: Option<Recorder>,
    meter: f32,
    monitor_volume: u32,
    job: Option<Job>,
    status: String,
    error: bool,
    root: PathBuf,
    ready: bool,
    precision: engine::Precision,
    mixer: bool,
    roll: bool,
    octave: u8,
    velocity: u8,
    note_start: Option<(u16, u8)>,
    closing: bool,
}
fn stem_mix_gain(asset: &Asset, count: usize) -> f32 {
    let samples = asset.sound.data.iter().flat_map(|frame| frame.iter());
    let mut energy = 0.0_f64;
    let mut length = 0usize;
    for sample in samples {
        energy += (*sample as f64) * (*sample as f64);
        length += 1;
    }
    let rms = (energy / length.max(1) as f64).sqrt().max(0.0001);
    let target = 0.16 / (count.max(1) as f64).sqrt();
    (20.0 * (target / rms).log10()).clamp(-24.0, 9.0) as f32
}

fn requested_stem_track(query: &str) -> Option<&'static str> {
    let query = query.to_lowercase();
    let candidates: &[(&str, &[&str])] = &[
        ("backing_vocals", &["backing vocals", "background vocals", "harmony vocals", "choir"]),
        ("vocals", &["vocals", "vocal", "singing", "singer", "lead voice"]),
        ("drums", &["drums", "drum", "kick", "snare", "hi-hat", "hihat"]),
        ("bass", &["bass", "sub bass", "808", "low end"]),
        ("guitar", &["guitar", "guitars"]),
        ("keyboard", &["keyboard", "piano", "organ", "rhodes"]),
        ("percussion", &["percussion", "shaker", "tambourine", "conga"]),
        ("strings", &["strings", "violin", "viola", "cello"]),
        ("synth", &["synth", "synthesizer", "synthesizers"]),
        ("brass", &["brass", "trumpet", "trombone", "horns"]),
        ("woodwinds", &["woodwinds", "flute", "clarinet", "saxophone"]),
        ("fx", &["sound effects", "sound design", "risers", "impacts", "transitions"]),
    ];
    candidates.iter().find(|(_, aliases)| aliases.iter().any(|alias| query.contains(alias)))
        .map(|(track, _)| *track)
}

fn compose_recipe(draft: &Recipe, manual: bool) -> Recipe {
    let mut recipe = draft.clone();
    recipe.auto_plan = !manual;
    if !manual { recipe.auto_bpm = true; }
    recipe.rendered = None;
    recipe.request = recipe.prompt.clone();
    recipe
}

fn resolve_compose_input(p: &Project, recipe: &Recipe) -> Result<Option<Clip>> {
    let Some(input) = recipe.input.as_ref() else { return Ok(None); };
    let clip = input.resolve(&p.assets)?;
    Ok(Some(if recipe.mode == "cover" {
        Clip::whole(clip.asset, p.assets[clip.asset].duration())
    } else { clip }))
}

fn recovery_file() -> PathBuf {
    engine::home().join("Recovery.muse")
}
fn confirm(title: &str, description: &str) -> bool {
    MessageDialog::new()
        .set_title(title)
        .set_description(description)
        .set_buttons(MessageButtons::YesNo)
        .show()
        == MessageDialogResult::Yes
}
impl Studio {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let started = Instant::now();
        panels::style(&cc.egui_ctx);
        let root = engine::locate();
        let mut s = Self {
            editor: false,
            home: true,
            editor_inspector: false,
            master_view: false,
            create: Default::default(),
            p: Project::default(),
            path: None,
            managed_id: storage::new_id(),
            projects: storage::entries(),
            undo: vec![],
            redo: vec![],
            dirty: false,
            revision: 0,
            changed: Instant::now(),
            save_due: false,
            skip_history: false,
            recovery: None,
            tab: Tab::Create,
            selected: None,
            track: None,
            cursor: 0.,
            repeat: false,
            snap: true,
            zoom: 24.,
            view: 0.,
            grip: None,
            playback: None,
            preview: None,
            rec: None,
            meter: 0.,
            monitor_volume: preferences::load_volume(&engine::home()),
            job: None,
            status: "Ready".into(),
            error: false,
            ready: engine::installed(&root),
            root,
            precision: preferences::load_precision(&engine::home()),
            mixer: false,
            roll: false,
            octave: 4,
            velocity: 96,
            note_start: None,
            closing: false,
        };
        if let Some(file) = std::env::args_os()
            .nth(1)
            .map(PathBuf::from)
            .filter(|path| path.is_file())
        {
            if file.extension().is_some_and(|e| e == "muse") {
                s.load(file, false)
            } else {
                s.editor = true;
                s.home = false;
                s.import(vec![file])
            }
        } else if let Some(id) = storage::last() {
            s.spawn("Restoring project", false, true, move |_, _| {
                Ok(Output::Opened(Box::new(storage::load(&id)?), None, id, None))
            });
        } else if recovery_file().is_file() {
            s.load(recovery_file(), true);
        }
        let elapsed = started.elapsed();
        std::thread::spawn(move || engine::record_timing("Studio initialization", elapsed));
        s
    }
    fn info(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.error = false
    }
    fn fail(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.error = true
    }
    fn clip(&self) -> Option<&Clip> {
        let (t, i) = self.selected?;
        self.p.tracks.get(t)?.clips.get(i)
    }
    fn select(&mut self, pair: (usize, usize)) {
        self.selected = Some(pair);
        self.track = Some(pair.0)
    }
    fn seek(&mut self, x: f64) {
        self.cursor = x.clamp(0., MAX_SECONDS);
        if let Some(b) = &self.playback {
            b.refresh(&self.p, Some(self.cursor), self.repeat)
        }
    }
    fn toggle(&mut self) {
        if self.preview.is_some() {
            self.pause_song_preview();
            return;
        }
        self.toggle_mix();
    }

    // Explicit Editor transport controls target the arrangement, not the
    // independent song preview. Starting the mix replaces an active preview.
    fn toggle_mix(&mut self) {
        if self.playback.take().is_some() { return; }
        self.pause_song_preview();
        if self.repeat {
            if self.cursor < self.p.region[0] || self.cursor >= self.p.region[1] {
                self.cursor = self.p.region[0]
            }
        } else if self.cursor >= self.p.length() {
            self.cursor = 0.
        }
        match Playback::play(&self.p, self.cursor, self.repeat) {
            Ok(b) => {
                b.set_volume(self.monitor_volume);
                self.playback = Some(b);
            }
            Err(e) => self.fail(format!("{e:#}")),
        }
    }
    fn audition(&mut self, a: Asset) {
        self.listen(a, 0.);
    }
    fn listen(&mut self, a: Asset, start: f64) {
        self.playback = None;
        self.preview = None;
        let mut session = Project::default();
        session.master = self.p.master;
        let name = a.name.clone();
        let id = a.id.clone();
        session.add(a, 0.);
        match Playback::play(&session, start, false) {
            Ok(b) => {
                b.set_volume(self.monitor_volume);
                self.preview = Some((b, session.length(), name, id));
            }
            Err(e) => self.fail(format!("{e:#}")),
        }
    }
    fn volume_ui(&mut self, ui: &mut egui::Ui) {
        let response = ui
            .add(egui::Slider::new(&mut self.monitor_volume, 0..=100).suffix("%").show_value(true))
            .on_hover_text("Playback volume only; does not affect exports");
        if response.changed() {
            if let Some(b) = &self.playback {
                b.set_volume(self.monitor_volume);
            }
            if let Some((b, ..)) = &self.preview {
                b.set_volume(self.monitor_volume);
            }
        }
        if (response.changed() && !response.dragged()) || response.drag_stopped() {
            if let Err(e) = preferences::save_volume(&engine::home(), self.monitor_volume) {
                self.fail(format!("Could not save playback volume: {e:#}"));
            }
        }
    }
    fn record(&mut self) {
        if let Some(rec) = self.rec.take() {
            let at = rec.at;
            match rec.finish() {
                Ok(a) => self.apply(Output::Added(vec![a], at, false)),
                Err(e) => self.fail(e.to_string()),
            }
        } else {
            match Recorder::start(self.cursor) {
                Ok(rec) => {
                    self.rec = Some(rec);
                    self.info("Recording from the default input")
                }
                Err(e) => self.fail(format!("{e:#}")),
            }
        }
    }
    fn busy(&self) -> bool {
        self.job.is_some()
    }
    fn waiting_for_song(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.origin.is_some())
    }
    fn spawn(
        &mut self,
        label: &str,
        generating: bool,
        locking: bool,
        run: impl FnOnce(Arc<AtomicBool>, mpsc::Sender<Event>) -> Result<Output> + Send + 'static,
    ) {
        if self.busy() {
            self.fail("Finish the active task first");
            return;
        }
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.job = Some(Job {
            rx,
            stop: stop.clone(),
            started: Instant::now(),
            generating,
            locking,
            origin: if generating && !self.editor { self.p.pending_turn() } else { None },
        });
        self.info(label);
        std::thread::spawn(move || {
            let r = run(stop, tx.clone());
            let _ = tx.send(Event::Finished(r));
        });
    }
    fn generate(&mut self) {
        if self.busy() {
            self.fail("Finish the active task first");
            return;
        }
        let mut p = self.p.clone();
        let root = self.root.clone();
        let editor = self.editor;
        if editor {
            p.recipe.auto_plan = false;
            p.recipe.rendered = None;
            p.recipe.request = p.recipe.prompt.clone();
        }
        let mut stem_followup: Option<(String, Recipe, &'static str)> = None;
        let mut clip = if editor {
            if p.recipe.mode == "text2music" { None } else { self.clip().cloned() }
        } else {
            p.recipe = compose_recipe(&p.draft, self.create.manual);
            if p.recipe.auto_plan && p.recipe.mode == "text2music" && !p.recipe.prompt.trim().is_empty() {
                if let Some(parent) = p.recipe.parent.as_ref().and_then(|id| p.assets.iter().find(|a| &a.id == id))
                    && let Some(previous) = parent.recipe.as_ref()
                {
                    if let (Some(group), Some(track)) = (previous.stem_group.clone(), requested_stem_track(&p.recipe.request)) {
                        stem_followup = Some((group, previous.clone(), track));
                    } else {
                        let prior: String = previous.prompt.chars().take(1600).collect();
                        let lyrics: String = previous.lyrics.chars().take(800).collect();
                        p.recipe.prompt = format!("Previous song: {prior}. Previous lyrics: {lyrics}. New request: {}. Preserve the previous musical direction except where the new request changes it.", p.recipe.request);
                    }
                }
            }
            p.region = p.recipe.marked.unwrap_or([0., 10.]);
            match resolve_compose_input(&p, &p.recipe) {
                Ok(c) => c,
                Err(e) => {
                    self.fail(e.to_string());
                    return;
                }
            }
        };
        if p.recipe.prompt.trim().is_empty() {
            self.fail("Describe the sound first");
            return;
        }
        if p.recipe.mode != "text2music" && clip.is_none() {
            self.fail("Choose source audio first");
            return;
        }
        let at = if stem_followup.is_some() {
            0.
        } else if p.recipe.mode == "text2music" {
            self.cursor
        } else {
            clip.as_ref().map_or(0., |c| c.start)
        };
        let precision = self.precision;
        if !editor {
            self.p.draft_manual = self.create.manual;
            self.p.start_turn(p.recipe.request.clone());
            self.create.scroll_to_latest();
            self.save_due = true;
        }
        let stem_followup_active = stem_followup.is_some();
        self.spawn("Preparing your request", true, false, move |stop, tx| {
            if let Some((group, source_recipe, track)) = stem_followup {
                let mut arrangement = p.clone();
                let source_meta: Vec<_> = arrangement.assets.iter().map(|asset| {
                    asset.recipe.as_ref().map(|recipe| (recipe.stem_group.clone(), recipe.stem_track.clone()))
                }).collect();
                arrangement.tracks.retain(|lane| lane.clips.iter().any(|clip| {
                    source_meta.get(clip.asset).and_then(|meta| meta.as_ref()).is_some_and(|(g, existing)| {
                        g.as_deref() == Some(group.as_str()) && existing.as_deref() != Some(track)
                    })
                }));
                for lane in &mut arrangement.tracks { lane.solo = false; }
                ensure!(!arrangement.tracks.is_empty(), "The original multitrack arrangement is unavailable");
                arrangement.master = 0.0;
                let context_dir = tempfile::tempdir()?;
                let context_path = context_dir.path().join("stem-arrangement.wav");
                audio::export(&arrangement, &context_path, None)?;
                let mut context_asset = Asset::decode(&context_path, Some(source_recipe.clone()))?;
                context_asset.name = "Stem arrangement context".into();
                let source_index = p.assets.len();
                p.assets.push(context_asset);
                clip = Some(Clip::whole(source_index, p.assets[source_index].duration()));
                p.recipe.mode = "lego".into();
                p.recipe.stem_generation = false;
                p.recipe.stem_track = Some(track.into());
                p.recipe.prompt = p.recipe.request.clone();
                p.recipe.instrumental = !matches!(track, "vocals" | "backing_vocals");
                p.recipe.lyrics = if p.recipe.instrumental { "[Instrumental]".into() } else { source_recipe.lyrics.clone() };
                p.recipe.input = None;
            }
            let mut assets = engine::generate(&root, &p, clip.as_ref(), precision, &stop, |msg| {
                let _ = tx.send(Event::Progress(msg));
            })?;
            if stem_followup_active {
                for asset in &mut assets {
                    if let Some(recipe) = asset.recipe.as_mut() { recipe.input = None; }
                }
            }
            Ok(if editor || p.recipe.stem_generation && p.recipe.mode == "text2music"
                || matches!(p.recipe.mode.as_str(), "lego" | "extract") {
                Output::Added(assets, at, true)
            } else {
                Output::Library(assets, true)
            })
        });
    }
    fn import(&mut self, paths: Vec<PathBuf>) {
        let at = self.cursor;
        let editor = self.editor;
        self.spawn("Decoding audio", false, false, move |_, _| {
            let mut assets = vec![];
            let mut total = 0;
            for path in paths {
                let a = Asset::decode(&path, None)?;
                total += a.sound.data.len();
                ensure!(total <= MAX_FRAMES * 2, "Import exceeds one hour");
                assets.push(a)
            }
            Ok(if editor {
                Output::Added(assets, at, false)
            } else {
                Output::Library(assets, false)
            })
        });
    }
    fn import_attachment(&mut self, path: PathBuf, mode: &'static str) {
        self.spawn("Importing source audio", false, false, move |_, _| {
            let asset = Asset::decode(&path, None)?;
            if mode != "text2music" { engine::validate_source_duration(mode, asset.duration())?; }
            Ok(Output::Attached(asset, mode))
        });
    }
    fn pick_audio(&mut self) {
        if let Some(files) = FileDialog::new()
            .add_filter(
                "Audio",
                &["wav", "mp3", "ogg", "flac", "m4a", "aac", "aiff"],
            )
            .pick_files()
        {
            self.import(files)
        }
    }
    fn save(&mut self, as_new: bool) {
        let path = if as_new { None } else { self.path.clone() }.or_else(|| {
            FileDialog::new()
                .add_filter("Musithera", &["muse"])
                .set_file_name("Session.muse")
                .save_file()
        });
        if let Some(file) = path {
            let path = file.with_extension("muse");
            let p = self.p.clone();
            let rev = self.revision;
            self.spawn("Saving project", false, false, move |_, _| {
                p.save(&path)?;
                Ok(Output::Saved(path, rev))
            });
        }
    }
    fn switch_project(&mut self, label: &str, run: impl FnOnce() -> Result<Output> + Send + 'static) {
        if !self.switch_ok() { return; }
        let previous = self.p.clone();
        let previous_id = self.managed_id.clone();
        let pending = self.recovery.take();
        let preserve = self.dirty || self.save_due || pending.is_some() || !self.p.assets.is_empty() || !self.p.conversations.is_empty();
        self.spawn(label, false, true, move |_, _| {
            if let Some((_, handle)) = pending { let _ = handle.join(); }
            if preserve { storage::save(&previous_id, &previous)?; }
            run()
        });
    }
    fn load(&mut self, file: PathBuf, recover: bool) {
        self.switch_project("Opening project", move || {
            let p = Project::load(&file)?;
            let id = storage::new_id();
            storage::save(&id, &p)?;
            Ok(Output::Opened(Box::new(p), (!recover).then_some(file), id, Some(Destination::Chat(None))))
        });
    }
    fn open_saved_at(&mut self, id: String, target: Destination) {
        if id == self.managed_id {
            self.navigate(target);
            return;
        }
        self.switch_project("Opening saved project", move || {
            Ok(Output::Opened(Box::new(storage::load(&id)?), None, id, Some(target)))
        });
    }
    fn new_project(&mut self) {
        self.switch_project("Creating project", move || {
            let p = Project::default();
            let id = storage::new_id();
            storage::save(&id, &p)?;
            Ok(Output::Opened(Box::new(p), None, id, Some(Destination::Home)))
        });
    }
    fn delete_saved(&mut self, id: String) {
        if !self.switch_ok() || id == self.managed_id { return; }
        self.spawn("Moving project to Trash", false, false, move |_, _| {
            storage::archive(&id)?;
            Ok(Output::Archived)
        });
    }
    fn switch_ok(&self) -> bool {
        !self.busy() && self.rec.is_none() && !self.closing
    }
    fn export(&mut self, region: bool, stems: bool) {
        let p = self.p.clone();
        if stems {
            if let Some(dir) = FileDialog::new().pick_folder() {
                self.spawn("Rendering tracks", false, false, move |_, _| {
                    let end = p.length();
                    ensure!(end > 0., "Nothing to export");
                    let mut one = p.clone();
                    one.master = 0.;
                    ensure!(
                        (1..=p.tracks.len())
                            .all(|i| !dir.join(format!("Track {i:02}.wav")).exists()),
                        "Choose an empty directory for stems"
                    );
                    for (i, t) in p
                        .tracks
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| !t.clips.is_empty())
                    {
                        let out = dir.join(format!("Track {:02}.wav", i + 1));
                        ensure!(!out.exists(), "Choose an empty directory for stems");
                        one.tracks = vec![t.clone()];
                        one.tracks[0].mute = false;
                        audio::export(&one, &out, Some([0., end]))?;
                    }
                    Ok(Output::Done("Track files exported".into()))
                });
            }
        } else if let Some(file) = FileDialog::new()
            .add_filter("Wave", &["wav"])
            .set_file_name("Mix.wav")
            .save_file()
        {
            self.spawn("Rendering mix", false, false, move |_, _| {
                audio::export(&p, &file.with_extension("wav"), region.then_some(p.region))?;
                Ok(Output::Done("Exported stereo WAV".into()))
            });
        }
    }
    fn apply(&mut self, result: Output) {
        if let Output::Added(assets, ..) | Output::Library(assets, _) = &result
            && self
                .p
                .assets
                .iter()
                .chain(assets)
                .map(|a| a.sound.data.len())
                .sum::<usize>()
                > MAX_FRAMES * 2
        {
            self.fail("Session media limit reached. Remove unused media first.");
            return;
        }
        match result {
            Output::Library(assets, generated) => {
                let first = self.p.assets.len();
                let count = assets.len();
                self.p.assets.extend(assets);
                if count == 0 {
                    if generated { self.fail("Generation returned no audio"); }
                    return;
                }
                if generated {
                    self.create.query.clear();
                    self.create.favorites = false;
                    self.create.reveal = true;
                    self.create.select_new_take(first);
                    if self.p.assets[first].recipe.as_ref().is_some_and(|r| {
                        r.request == self.p.draft.prompt && r.parent == self.p.draft.parent
                    }) {
                        self.p.draft.parent = Some(self.p.assets[first].id.clone());
                        if !self.create.manual {
                            self.p.draft.prompt.clear();
                            self.p.draft.title.clear();
                            self.p.draft.random = true;
                        }
                    }
                    self.info(if count == 1 {
                        "Take ready in Create"
                    } else {
                        "Takes ready in Create"
                    });
                } else {
                    self.attach(first);
                    self.info(if count == 1 {
                        "Audio attached to the draft"
                    } else {
                        "First file attached. Choose other imports from Audio."
                    });
                }
            }
            Output::Attached(asset, mode) => {
                let total = self.p.assets.iter().map(|a| a.sound.data.len()).sum::<usize>();
                if total.saturating_add(asset.sound.data.len()) > MAX_FRAMES * 2 {
                    self.fail("Session media limit reached. Remove unused media first.");
                    return;
                }
                let index = self.p.assets.len();
                self.p.assets.push(asset);
                self.attach_for_mode(index, mode);
                self.info(if mode == "cover" { "Full song attached for remix" } else { "Audio attached to the draft" });
            }
            Output::Added(assets, at, takes) => {
                let first = self.p.tracks.len();
                let first_asset = self.p.assets.len();
                let n = assets.len();
                let mut stem_layers = HashMap::<String, HashSet<String>>::new();
                for asset in self.p.assets.iter().chain(&assets) {
                    if let Some(recipe) = asset.recipe.as_ref()
                        && let (Some(group), Some(track)) = (&recipe.stem_group, &recipe.stem_track)
                    {
                        stem_layers.entry(group.clone()).or_default().insert(track.clone());
                    }
                }
                let stem_counts: HashMap<String, usize> = stem_layers.into_iter()
                    .map(|(group, tracks)| (group, tracks.len())).collect();
                let has_stems = assets.iter().any(|a| a.recipe.as_ref().is_some_and(|r| r.stem_track.is_some()));
                for (i, a) in assets.into_iter().enumerate() {
                    let stem_info = a.recipe.as_ref().and_then(|recipe| {
                        Some((recipe.stem_group.clone()?, recipe.stem_track.clone()?))
                    });
                    let stem = stem_info.is_some();
                    let stem_take = a.recipe.as_ref().map_or(0, |r| r.stem_take);
                    let group_count = a.recipe.as_ref().and_then(|r| r.stem_group.as_ref())
                        .and_then(|group| stem_counts.get(group)).copied().unwrap_or(1);
                    let gain = stem.then(|| stem_mix_gain(&a, group_count));
                    if let Some((group, instrument)) = &stem_info {
                        let replacing: Vec<_> = self.p.tracks.iter().enumerate().filter_map(|(index, lane)| {
                            lane.clips.iter().any(|clip| self.p.assets.get(clip.asset)
                                .and_then(|asset| asset.recipe.as_ref())
                                .is_some_and(|recipe| recipe.stem_group.as_ref() == Some(group)
                                    && recipe.stem_track.as_ref() == Some(instrument)))
                                .then_some(index)
                        }).collect();
                        for index in replacing { self.p.tracks[index].mute = true; }
                    }
                    let alternative = a.recipe.as_ref().is_some_and(|r| r.mode != "text2music");
                    let (t, _) = self.p.add(a, at);
                    self.p.tracks[t].mute = if stem { stem_take > 0 } else { alternative || takes && i > 0 };
                    if let Some(gain) = gain { self.p.tracks[t].volume = gain; }
                }
                if n > 0 {
                    if has_stems { self.p.draft.parent = Some(self.p.assets[first_asset].id.clone()); }
                    self.select((first, 0));
                    if self.playback.is_none() {
                        self.cursor = at;
                        self.view = at
                    }
                    self.info(if has_stems {
                        "Independent instrument stems added to the multitrack arrangement"
                    } else if self.p.tracks[first].mute {
                        "Alternative added muted. Preview in Library or unmute to mix."
                    } else if takes && n > 1 {
                        "Takes added. Unmute to compare."
                    } else {
                        "Audio added to the timeline"
                    });
                }
            }
            Output::Saved(file, rev) => {
                self.info(format!("Saved {}", file.display()));
                self.path = Some(file);
                let _ = rev; // Portable export does not replace the managed autosave.
            }
            Output::Opened(p, path, id, target) => {
                self.create.reset();
                self.playback = None;
                self.preview = None;
                self.cursor = 0.;
                self.view = 0.;
                self.selected = None;
                self.track = None;
                self.undo.clear();
                self.redo.clear();
                self.dirty = false;
                self.p = *p;
                self.create.manual = self.p.draft_manual;
                self.path = path;
                self.managed_id = id;
                self.projects = storage::entries();
                self.skip_history = true;
                self.save_due = false;
                self.info("Session ready");
                if let Some(target) = target { self.navigate(target); }
            }
            Output::Archived => { self.projects = storage::entries(); self.info("Project moved to Trash"); }
            Output::Done(text) => self.info(text),
        }
    }
    fn history(&mut self, redo: bool) {
        if self.busy() || self.rec.is_some() {
            self.fail("Finish the active task before undo or redo");
            return;
        }
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(p) = from.pop() {
            to.push(std::mem::replace(&mut self.p, p));
            self.p.restore_chats();
            self.skip_history = true;
            self.selected = None;
            self.track = None;
            self.preview = None;
            self.create.clear_details();
            self.create.manual = self.p.draft_manual;
            self.mark_changed()
        }
    }
    fn mark_changed(&mut self) {
        self.dirty = true;
        self.revision += 1;
        self.changed = Instant::now();
        self.save_due = true;
    }
    fn edit(&mut self, key: Key) {
        let Some((t, i)) = self.selected else { return };
        let lane = &mut self.p.tracks[t].clips;
        match key {
            Key::S => {
                if let Some(c) = lane[i].split(self.cursor) {
                    lane.push(c);
                    self.selected = Some((t, lane.len() - 1))
                } else {
                    self.fail("Place the playhead inside the clip")
                }
            }
            Key::D => {
                let mut c = lane[i].clone();
                c.start = c.end();
                if c.end() <= MAX_SECONDS {
                    lane.push(c);
                    self.selected = Some((t, lane.len() - 1))
                }
            }
            Key::Delete => {
                lane.remove(i);
                self.selected = None
            }
            _ => {}
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        // Drain the queue in order. The originating turn, not the current page
        // or an ephemeral feedback widget, owns all generation events.
        for _ in 0..128 {
            let Some(job) = &self.job else { break; };
            ctx.request_repaint_after(Duration::from_millis(100));
            let origin = job.origin;
            match job.rx.try_recv() {
                Ok(Event::Progress(msg)) => {
                    if let Some(turn) = origin.and_then(|id| self.p.pending_turn_mut(id)) {
                        turn.progress(&msg);
                        self.skip_history = true;
                        self.mark_changed();
                    }
                    self.info(msg);
                }
                Ok(Event::Finished(result)) => {
                    self.job = None;
                    let first = self.p.assets.len();
                    match result {
                        Ok(x) => self.apply(x),
                        Err(e) => self.fail(format!("{e:#}")),
                    }
                    let error = self.error.then(|| self.status.clone());
                    let end = self.p.assets.len();
                    if let Some(turn) = origin.and_then(|id| self.p.pending_turn_mut(id)) {
                        if error.is_none() { turn.takes = (first..end).collect(); }
                        turn.pending = false;
                        turn.finished_at = unix_seconds();
                        turn.error = error;
                        self.mark_changed();
                    }
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    self.fail("Background task stopped");
                    let error = self.status.clone();
                    if let Some(turn) = origin.and_then(|id| self.p.pending_turn_mut(id)) {
                        turn.pending = false;
                        turn.finished_at = unix_seconds();
                        turn.error = Some(error);
                        self.mark_changed();
                    }
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if let Some((b, end, ..)) = &self.preview {
            self.meter = b.peak().max(self.meter * 0.87);
            if b.position() >= *end - 0.00001 {
                self.preview = None;
                self.create.preview_finished();
            }
            ctx.request_repaint_after(Duration::from_millis(25));
        } else if let Some(b) = &self.playback {
            self.cursor = b.position();
            self.meter = b.peak().max(self.meter * 0.87);
            if !self.repeat && self.cursor >= self.p.length() - 0.00001 {
                self.playback = None
            }
            ctx.request_repaint_after(Duration::from_millis(20));
        } else {
            self.meter = 0.
        }
        if let Some(rec) = &self.rec {
            if rec.started.elapsed().as_secs() >= 600 {
                self.record()
            }
            ctx.request_repaint_after(Duration::from_millis(100))
        }
        if self.recovery.as_ref().is_some_and(|(_, h)| h.is_finished()) {
            let (revision, handle) = self.recovery.take().unwrap();
            match handle.join() {
                Ok(Ok(())) => {
                    if self.revision == revision { self.dirty = false; }
                    self.projects = storage::entries();
                }
                _ => {
                    self.dirty = true;
                    self.closing = false;
                    self.fail("Could not autosave project. Use Save as to export a backup or retry.");
                }
            }
        }
        if self.save_due && (self.closing || self.changed.elapsed().as_secs() >= 1) && self.recovery.is_none()
            && !self.job.as_ref().is_some_and(|job| job.locking)
        {
            self.save_due = false;
            let p = self.p.clone();
            let id = self.managed_id.clone();
            self.recovery = Some((self.revision, std::thread::spawn(move || storage::save(&id, &p))));
        }
        if self.save_due || self.recovery.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        let files = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        if !files.is_empty() {
            self.import(files)
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        let (cmd, shift, keys) = ctx.input(|i| {
            (
                i.modifiers.command,
                i.modifiers.shift,
                i.keys_down
                    .iter()
                    .copied()
                    .filter(|k| i.key_pressed(*k))
                    .collect::<Vec<_>>(),
            )
        });
        for k in keys {
            match (cmd, k) {
                (true, Key::S) => self.save(shift),
                (true, Key::I) => self.pick_audio(),
                (true, Key::Z) => self.history(shift),
                (true, Key::Y) => self.history(true),
                (false, Key::Space) if self.editor => self.toggle(),
                (false, Key::Space) if self.playback.is_some() => self.toggle(),
                (false, Key::Space) => self.toggle_creation_player(),
                (false, Key::Home) if self.editor => {
                    self.seek(0.);
                    self.view = 0.
                }
                (false, Key::S | Key::Delete) | (true, Key::D) if self.editor => self.edit(k),
                _ => {}
            }
        }
    }
}
impl Drop for Studio {
    fn drop(&mut self) { engine::shutdown(); }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.rec.is_some() || self.busy() {
                self.fail("Stop recording or finish the active task before closing");
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else if self.dirty || self.save_due || self.recovery.is_some() {
                if !self.closing && self.dirty { self.save_due = true; }
                self.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        self.skip_history = false;
        let old = self.p.clone();
        let repeat = self.repeat;
        self.poll(ctx);
        if !self.closing && !self.job.as_ref().is_some_and(|j| j.locking) {
            self.shortcuts(ctx);
            self.layout(ctx);
            self.p.draft_manual = self.create.manual;
        } else {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.spinner();
                ui.label(if self.closing { "Saving project…" } else { "Opening session…" });
            });
        }
        if old != self.p {
            let mix_changed = old.tracks != self.p.tracks
                || old.master != self.p.master
                || old.recipe.bpm != self.p.recipe.bpm
                || repeat != self.repeat
                || (self.repeat && old.region != self.p.region);
            if !self.skip_history {
                if self.changed.elapsed().as_millis() > 450
                    || self.undo.is_empty()
                    || !self.redo.is_empty()
                    || ctx.input(|i| {
                        i.pointer.any_pressed()
                            || i.pointer.any_click()
                            || i.key_pressed(Key::Delete)
                    })
                    || self
                        .p
                        .tracks
                        .iter()
                        .zip(&old.tracks)
                        .any(|(a, b)| a.clips.len() != b.clips.len())
                    || self.p.tracks.len() != old.tracks.len()
                    || self.p.assets.len() != old.assets.len()
                    || self.selected.is_some_and(|(t, i)| {
                        old.tracks.get(t).is_none_or(|tr| i >= tr.clips.len())
                    })
                {
                    if self.undo.len() >= 64 {
                        self.undo.remove(0);
                    }
                    self.undo.push(old);
                }
                self.redo.clear();
                self.mark_changed();
            }
            if mix_changed && let Some(b) = &self.playback {
                b.refresh(&self.p, None, self.repeat)
            }
            ctx.request_repaint();
        } else if repeat != self.repeat
            && let Some(b) = &self.playback
        {
            b.refresh(&self.p, None, self.repeat)
        }
        if self.closing && !self.dirty && !self.save_due && self.recovery.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.busy() || self.rec.is_some() || self.playback.is_some() || self.preview.is_some() || self.closing {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod composer_remix_tests {
    use super::*;

    #[test]
    fn automatic_composition_preserves_explicit_source_modes() {
        for mode in ["cover", "repaint", "extend", "text2music"] {
            let draft = Recipe { mode: mode.into(), prompt: "Change the instrumentation".into(), ..Default::default() };
            let automatic = compose_recipe(&draft, false);
            assert_eq!(automatic.mode, mode);
            assert_eq!(automatic.request, draft.prompt);
            assert!(automatic.auto_plan);
            assert!(automatic.auto_bpm);
            assert!(!compose_recipe(&draft, true).auto_plan);
        }
    }

    #[test]
    fn instrument_followups_route_to_the_requested_stem() {
        assert_eq!(requested_stem_track("Make the drums punchier"), Some("drums"));
        assert_eq!(requested_stem_track("Give the bass more weight"), Some("bass"));
        assert_eq!(requested_stem_track("Add a guitar counter melody"), Some("guitar"));
        assert_eq!(requested_stem_track("Bring in backing vocals and harmonies"), Some("backing_vocals"));
        assert_eq!(requested_stem_track("Make the whole arrangement more cinematic"), None);
    }

    #[test]
    fn stem_mix_gain_scales_with_the_number_of_layers() -> Result<()> {
        let asset = Asset::from_frames("Stem".into(), vec![[0.1; 2]; 4800], None)?;
        let one = stem_mix_gain(&asset, 1);
        let four = stem_mix_gain(&asset, 4);
        assert!((-24.0..=9.0).contains(&one));
        assert!((-24.0..=9.0).contains(&four));
        assert!(four < one);
        Ok(())
    }

    #[test]
    fn remix_expands_legacy_trimmed_attachment_to_entire_asset() -> Result<()> {
        let mut p = Project::default();
        let asset = Asset::from_frames("Source".into(), vec![[0.1; 2]; frames(12.)], None)?;
        let id = asset.id.clone();
        p.assets.push(asset);
        let mut clip = Clip::whole(0, 12.);
        clip.trim(2., 6.);
        let mut recipe = Recipe { mode: "cover".into(), input: Some(Box::new(AudioInput { id, clip })), ..Default::default() };
        let full = resolve_compose_input(&p, &recipe)?.unwrap();
        assert_eq!(full.offset, 0.);
        assert_eq!(full.len, 12.);
        assert_eq!(full.rate, 1.);
        recipe.mode = "repaint".into();
        assert!(resolve_compose_input(&p, &recipe)?.unwrap().len < 12.);
        recipe.mode = "extend".into();
        assert!(resolve_compose_input(&p, &recipe)?.unwrap().len < 12.);
        Ok(())
    }
}
