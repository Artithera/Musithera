use anyhow::{Context, Result, ensure};
use rodio::{Decoder, Source, source::UniformSourceIterator};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufReader, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::NamedTempFile;

pub const RATE: u32 = 48000;
pub const MAX_SECONDS: f64 = 3600.;
pub const MAX_FRAMES: usize = RATE as usize * 60 * 30;
pub type Frame = [f32; 2];
pub fn unix_seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}
pub fn frames(sec: f64) -> usize {
    (sec * RATE as f64).round() as usize
}

/// Parameters actually sent to inference, not measured properties of the recording.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RenderedSettings {
    #[serde(default)]
    pub precision: String,
    #[serde(default)]
    pub stability_profile: String,
    #[serde(default)]
    pub model_name: String,
    pub caption_origin: String,
    pub bpm: Option<u32>,
    pub target_duration: f64,
    pub actual_duration: f64,
    pub device: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Recipe {
    pub mode: String,
    #[serde(default)]
    pub stem_generation: bool,
    #[serde(default = "default_stem_steps")]
    pub stem_steps: u32,
    #[serde(default = "default_stem_mode")]
    pub stem_mode: String,
    #[serde(default)]
    pub stem_track: Option<String>,
    #[serde(default)]
    pub stem_caption: String,
    #[serde(default)]
    pub stem_group: Option<String>,
    #[serde(default)]
    pub stem_take: u32,
    pub prompt: String,
    #[serde(default)]
    pub auto_plan: bool,
    #[serde(default)]
    pub request: String,
    #[serde(default)]
    pub timesignature: String,
    #[serde(default)]
    pub title: String,
    pub lyrics: String,
    pub instrumental: bool,
    pub language: String,
    pub key: String,
    pub duration: u32,
    #[serde(default)]
    pub extend_beginning: bool,
    pub seed: u32,
    pub random: bool,
    pub takes: u32,
    pub steps: u32,
    pub strength: f32,
    pub shift: f32,
    pub bpm: u32,
    #[serde(default)]
    pub auto_bpm: bool,
    #[serde(default)]
    pub rendered: Option<RenderedSettings>,
    #[serde(default)]
    pub input: Option<Box<AudioInput>>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub marked: Option<[f64; 2]>,
}
fn default_stem_steps() -> u32 { 32 }
fn default_stem_mode() -> String { "quality".into() }

impl Default for Recipe {
    fn default() -> Self {
        Self {
            mode: "text2music".into(),
            stem_generation: true,
            stem_steps: 16,
            stem_mode: "fast".into(),
            stem_track: None,
            stem_caption: String::new(),
            stem_group: None,
            stem_take: 0,
            prompt: String::new(),
            auto_plan: false,
            request: String::new(),
            timesignature: String::new(),
            title: String::new(),
            lyrics: String::new(),
            instrumental: true,
            language: "unknown".into(),
            key: String::new(),
            duration: 30,
            extend_beginning: false,
            seed: 42,
            random: true,
            takes: 1,
            steps: 8,
            strength: 0.65,
            shift: 1.,
            bpm: 120,
            auto_bpm: false,
            rendered: None,
            input: None,
            parent: None,
            marked: None,
        }
    }
}
impl Recipe {
    pub fn target_bpm(&self) -> Option<u32> {
        if let Some(rendered) = &self.rendered { return rendered.bpm; }
        // Historical source transformations could contain only a default tempo.
        if self.auto_bpm || (self.mode != "text2music" && !self.request.is_empty()
            && self.request.trim() == self.prompt.trim()) { None } else { Some(self.bpm) }
    }
    pub fn style_caption(&self) -> Option<&str> {
        let caption = self.prompt.trim();
        if self.rendered.as_ref().is_some_and(|r| r.caption_origin == "request_target") {
            return (!caption.is_empty()).then_some(caption);
        }
        if self.rendered.as_ref().is_some_and(|r| r.caption_origin == "unformatted") { return None; }
        if caption.is_empty() || (!self.request.trim().is_empty() && caption == self.request.trim()
            && self.mode != "text2music") { None } else { Some(caption) }
    }
}

// Pool existing 256-frame peaks into a bounded overview once at decode time.
pub(crate) fn peak_overview(peaks: &[f32], limit: usize) -> Vec<f32> {
    let count = peaks.len().min(limit);
    (0..count).map(|i| {
        let start = i * peaks.len() / count;
        let end = (i + 1) * peaks.len() / count;
        peaks[start..end].iter().copied().fold(0_f32, f32::max).clamp(0., 1.)
    }).collect()
}

#[derive(Default)]
pub struct Sound {
    pub data: Vec<Frame>,
    pub peaks: Vec<f32>,
    pub overview: Vec<f32>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub id: String,
    pub recipe: Option<Recipe>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(skip)]
    pub sound: Arc<Sound>,
}
impl Asset {
    pub fn duration(&self) -> f64 {
        self.sound.data.len() as f64 / RATE as f64
    }
    pub fn from_frames(name: String, data: Vec<Frame>, recipe: Option<Recipe>) -> Result<Self> {
        ensure!(
            !data.is_empty() && data.len() <= MAX_FRAMES,
            "Audio must be between one frame and 30 minutes"
        );
        let mut hash = blake3::Hasher::new();
        let mut peaks = Vec::new();
        let mut bytes = Vec::with_capacity(2048);
        for chunk in data.chunks(256) {
            bytes.clear();
            let mut peak = 0_f32;
            for &s in chunk.iter().flatten() {
                ensure!(s.is_finite() && s.abs() <= 128., "Invalid audio sample");
                bytes.extend_from_slice(&s.to_le_bytes());
                peak = peak.max(s.abs());
            }
            hash.update(&bytes);
            peaks.push(peak);
        }
        Ok(Self {
            name,
            id: hash.finalize().to_hex().to_string(),
            recipe,
            favorite: false,
            sound: Arc::new(Sound { overview: peak_overview(&peaks, 192), data, peaks }),
        })
    }
    pub fn decode(path: &Path, recipe: Option<Recipe>) -> Result<Self> {
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Rodio 0.20 decodes through i16. Preserve native precision for studio WAVs.
        if let Ok(mut input) = hound::WavReader::open(path)
            && input.spec().sample_rate == RATE
            && (1..=2).contains(&input.spec().channels)
        {
            let spec = input.spec();
            ensure!(
                input.duration() as usize <= MAX_FRAMES,
                "Clip exceeds 30 minutes"
            );
            let mut samples: Box<dyn Iterator<Item = hound::Result<f32>> + '_> =
                match spec.sample_format {
                    hound::SampleFormat::Float => Box::new(input.samples::<f32>()),
                    hound::SampleFormat::Int => {
                        let scale = 2_f32.powi(1 - spec.bits_per_sample as i32);
                        Box::new(
                            input
                                .samples::<i32>()
                                .map(move |s| s.map(|v| v as f32 * scale)),
                        )
                    }
                };
            let mut data = Vec::new();
            while let Some(l) = samples.next() {
                let l = l?;
                let r = if spec.channels == 2 {
                    samples.next().context("Incomplete stereo file")??
                } else {
                    l
                };
                data.push([l, r]);
            }
            return Self::from_frames(name, data, recipe);
        }
        let decoder = Decoder::new(BufReader::new(File::open(path)?))
            .context("Unsupported or damaged audio")?;
        ensure!(
            (1..=2).contains(&decoder.channels())
                && (8000..=384000).contains(&decoder.sample_rate()),
            "Use a mono or stereo audio file"
        );
        let mut samples = UniformSourceIterator::<_, f32>::new(decoder, 2, RATE);
        let mut data = Vec::new();
        while let (Some(l), Some(r)) = (samples.next(), samples.next()) {
            ensure!(data.len() < MAX_FRAMES, "Clip exceeds 30 minutes");
            data.push([l, r]);
        }
        Self::from_frames(name, data, recipe)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub asset: usize,
    pub start: f64,
    pub offset: f64,
    pub len: f64,
    pub rate: f64,
    pub pitch: f64,
    pub gain: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    pub reverse: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioInput {
    pub id: String,
    pub clip: Clip,
}
impl AudioInput {
    pub fn resolve(&self, assets: &[Asset]) -> Result<Clip> {
        let mut clip = self.clip.clone();
        // Library indices can change when unused sources are removed.
        clip.asset = assets
            .iter()
            .position(|a| a.id == self.id)
            .context("Source unavailable. Attach audio again.")?;
        clip.validate(&assets[clip.asset])?;
        Ok(clip)
    }
}
impl Clip {
    pub fn whole(asset: usize, len: f64) -> Self {
        Self {
            asset,
            start: 0.,
            offset: 0.,
            len,
            rate: 1.,
            pitch: 0.,
            gain: 0.,
            fade_in: 0.,
            fade_out: 0.,
            reverse: false,
        }
    }
    fn validate(&self, asset: &Asset) -> Result<()> {
        ensure!(
            self.start >= 0.
                && self.offset >= 0.
                && self.len > 0.
                && self.end() <= MAX_SECONDS + 1e-6
                && self.offset + self.len * self.rate <= asset.duration() + 1e-6
                && (0.25..=4.).contains(&self.rate)
                && self.pitch.abs() <= 24.
                && self.gain.abs() <= 60.
                && self.fade_in >= 0.
                && self.fade_out >= 0.,
            "Invalid clip position or controls"
        );
        Ok(())
    }
    pub fn end(&self) -> f64 {
        self.start + self.len
    }
    pub fn trim(&mut self, left: f64, right: f64) {
        let cut = if self.reverse {
            self.end() - right
        } else {
            left - self.start
        };
        self.offset += cut * self.rate;
        self.len = right - left;
        self.start = left;
        self.fade_in = self.fade_in.min(self.len);
        self.fade_out = self.fade_out.min(self.len);
    }
    pub fn split(&mut self, at: f64) -> Option<Clip> {
        if at <= self.start + 0.001 || at >= self.end() - 0.001 {
            return None;
        }
        let mut other = self.clone();
        other.trim(at, self.end());
        self.trim(self.start, at);
        self.fade_out = 0.;
        other.fade_in = 0.;
        Some(other)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub name: String,
    pub mute: bool,
    pub solo: bool,
    pub volume: f32,
    pub pan: f32,
    pub bass: f32,
    pub treble: f32,
    pub compression: f32,
    pub echo: f32,
    pub clips: Vec<Clip>,
}
impl Track {
    pub fn new(name: String) -> Self {
        Self {
            name,
            mute: false,
            solo: false,
            volume: 0.,
            pan: 0.,
            bass: 0.,
            treble: 0.,
            compression: 0.,
            echo: 0.,
            clips: Vec::new(),
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ChatTurn {
    pub request: String,
    #[serde(default)]
    pub submitted_at: u64,
    #[serde(default)]
    pub finished_at: u64,
    #[serde(default)]
    pub stages: Vec<String>,
    #[serde(default)]
    pub takes: Vec<usize>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub pending: bool,
}
impl ChatTurn {
    pub fn progress(&mut self, stage: &str) {
        if self.pending && !stage.trim().is_empty()
            && self.stages.last().is_none_or(|previous| previous != stage)
        {
            self.stages.push(stage.to_owned());
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Conversation {
    pub name: String,
    #[serde(default)]
    pub draft: Recipe,
    #[serde(default)]
    pub manual: bool,
    #[serde(default)]
    pub turns: Vec<ChatTurn>,
}
// Share the transcript between frame snapshots and undo history. Copy only
// on edits, rather than cloning and comparing every message on every repaint.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Conversations(Arc<Vec<Conversation>>);

impl std::ops::Deref for Conversations {
    type Target = Vec<Conversation>;
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl std::ops::DerefMut for Conversations {
    fn deref_mut(&mut self) -> &mut Self::Target { Arc::make_mut(&mut self.0) }
}
impl PartialEq for Conversations {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.as_ref() == other.0.as_ref()
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Project {
    version: u32,
    pub name: String,
    pub assets: Vec<Asset>,
    pub tracks: Vec<Track>,
    pub master: f32,
    pub recipe: Recipe,
    #[serde(default)]
    pub draft: Recipe,
    pub region: [f64; 2],
    #[serde(default)]
    pub sketch: crate::notes::Sketch,
    #[serde(default)]
    pub conversations: Conversations,
    #[serde(default)]
    pub active_chat: Option<usize>,
    #[serde(default)]
    pub last_chat: Option<usize>,
    #[serde(default)]
    pub home_draft: Recipe,
    #[serde(default)]
    pub home_manual: bool,
    #[serde(default)]
    pub draft_manual: bool,
    #[serde(default)]
    chats_initialized: bool,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            version: 1,
            name: "Untitled session".into(),
            assets: vec![],
            tracks: vec![],
            master: 0.,
            recipe: Recipe::default(),
            draft: Recipe::default(),
            region: [0., 10.],
            sketch: Default::default(),
            conversations: Conversations::default(),
            active_chat: None,
            last_chat: None,
            home_draft: Recipe::default(),
            home_manual: false,
            draft_manual: false,
            chats_initialized: true,
        }
    }
}
impl Project {
    pub fn remember_draft(&mut self) {
        if let Some(chat) = self.active_chat.and_then(|i| self.conversations.get_mut(i)) {
            chat.draft = self.draft.clone();
            chat.manual = self.draft_manual;
        } else {
            self.home_draft = self.draft.clone();
            self.home_manual = self.draft_manual;
        }
    }
    pub fn leave_chat(&mut self) {
        if let Some(index) = self.active_chat {
            self.remember_draft();
            self.last_chat = Some(index);
            self.active_chat = None;
            self.draft = self.home_draft.clone();
            self.draft_manual = self.home_manual;
        }
    }
    pub fn select_chat(&mut self, index: usize) {
        if index >= self.conversations.len() || self.active_chat == Some(index) { return; }
        self.remember_draft();
        self.active_chat = Some(index);
        self.last_chat = Some(index);
        self.draft = self.conversations[index].draft.clone();
        self.draft_manual = self.conversations[index].manual;
    }
    pub fn new_chat(&mut self) -> usize {
        self.remember_draft();
        let index = self.conversations.len();
        self.conversations.push(Conversation {
            name: "New session".into(), ..Default::default()
        });
        self.active_chat = Some(index);
        self.last_chat = Some(index);
        self.draft = Recipe::default();
        self.draft_manual = false;
        index
    }
    pub fn delete_chat(&mut self, index: usize) {
        if index >= self.conversations.len() { return; }
        self.remember_draft();
        self.conversations.remove(index);
        self.last_chat = match self.last_chat {
            Some(i) if i == index => None,
            Some(i) if i > index => Some(i - 1),
            other => other,
        };
        match self.active_chat {
            Some(i) if i == index => {
                self.active_chat = None;
                self.draft = self.home_draft.clone();
                self.draft_manual = self.home_manual;
            }
            Some(i) if i > index => self.active_chat = Some(i - 1),
            _ => {}
        }
    }
    pub fn start_turn(&mut self, request: String) {
        if self.active_chat.is_none_or(|i| i >= self.conversations.len()) {
            let draft = self.draft.clone();
            let manual = self.draft_manual;
            self.new_chat();
            self.draft = draft;
            self.draft_manual = manual;
            self.home_draft = Recipe::default();
            self.home_manual = false;
        }
        let chat = &mut self.conversations[self.active_chat.unwrap()];
        if chat.turns.is_empty() && chat.name == "New session" {
            chat.name = request.lines().next().unwrap_or("New session").chars().take(64).collect();
        }
        chat.turns.push(ChatTurn {
            request, submitted_at: unix_seconds(), stages: vec!["Preparing your request".into()], pending: true, ..Default::default()
        });
    }
    pub fn pending_turn(&self) -> Option<(usize, usize)> {
        let chat = self.active_chat?;
        let turns = &self.conversations.get(chat)?.turns;
        let turn = turns.len().checked_sub(1)?;
        turns[turn].pending.then_some((chat, turn))
    }
    pub fn pending_turn_mut(&mut self, (chat, turn): (usize, usize)) -> Option<&mut ChatTurn> {
        self.conversations.get_mut(chat)?.turns.get_mut(turn).filter(|turn| turn.pending)
    }
    #[cfg(test)]
    pub fn current_turn_mut(&mut self) -> Option<&mut ChatTurn> {
        let origin = self.pending_turn()?;
        self.pending_turn_mut(origin)
    }
    pub(crate) fn restore_chats(&mut self) {
        if !self.chats_initialized {
            let mut roots = std::collections::HashMap::<String, usize>::new();
            for (i, asset) in self.assets.iter().enumerate() {
                let Some(recipe) = &asset.recipe else { continue };
                let index = recipe.parent.as_ref().and_then(|id| roots.get(id)).copied()
                    .unwrap_or_else(|| {
                        let index = self.conversations.len();
                        self.conversations.push(Conversation { name: asset.name.clone(), ..Default::default() });
                        index
                    });
                roots.insert(asset.id.clone(), index);
                let chat = &mut self.conversations[index];
                let request = if recipe.request.is_empty() { &recipe.prompt } else { &recipe.request };
                chat.turns.push(ChatTurn { request: request.clone(), takes: vec![i], ..Default::default() });
                chat.draft = recipe.clone();
                chat.draft.parent = Some(asset.id.clone());
                chat.draft.prompt.clear();
                chat.draft.title.clear();
                chat.draft.random = true;
            }
            self.active_chat = self.draft.parent.as_ref().and_then(|id| roots.get(id)).copied();
            self.chats_initialized = true;
        }
        if self.active_chat.is_some_and(|i| i >= self.conversations.len()) {
            self.active_chat = None;
        }
        if self.last_chat.is_some_and(|i| i >= self.conversations.len()) {
            self.last_chat = None;
        }
        if self.last_chat.is_none() { self.last_chat = self.active_chat; }
        for chat in self.conversations.iter_mut() {
            for turn in &mut chat.turns {
                if turn.pending {
                    turn.pending = false;
                    turn.error = Some("Generation interrupted before completion. You can retry.".into());
                }
                turn.takes.retain(|&i| i < self.assets.len() && self.assets[i].recipe.is_some());
            }
        }
    }
    pub fn length(&self) -> f64 {
        self.tracks
            .iter()
            .flat_map(|t| {
                t.clips.iter().map(move |c| {
                    c.end()
                        + if t.echo > 0. {
                            6. * 60. / self.recipe.bpm as f64
                        } else {
                            0.
                        }
                })
            })
            .fold(0., f64::max)
    }
    pub fn place(&mut self, asset: usize, start: f64, track: Option<usize>) -> (usize, usize) {
        let t = track.filter(|&i| i < self.tracks.len()).unwrap_or_else(|| {
            self.tracks
                .push(Track::new(self.assets[asset].name.clone()));
            self.tracks.len() - 1
        });
        let lane = &mut self.tracks[t].clips;
        let len = self.assets[asset].duration();
        lane.push(Clip {
            start: start.clamp(0., MAX_SECONDS - len),
            ..Clip::whole(asset, len)
        });
        (t, lane.len() - 1)
    }
    pub fn add(&mut self, a: Asset, at: f64) -> (usize, usize) {
        self.assets.push(a);
        self.place(self.assets.len() - 1, at, None)
    }
    pub fn can_forget(&self, index: usize) -> bool {
        let Some(asset) = self.assets.get(index) else {
            return false;
        };
        let used_by_clip = self.tracks.iter().flat_map(|t| &t.clips).any(|c| c.asset == index);
        let used_by_recipe = self.assets.iter().enumerate()
            .filter(|(i, _)| *i != index)
            .filter_map(|(_, a)| a.recipe.as_ref())
            .chain([&self.recipe, &self.draft, &self.home_draft])
            .chain(self.conversations.iter().map(|chat| &chat.draft))
            .any(|r| {
                r.input.as_ref().is_some_and(|input| input.id == asset.id)
                    || r.parent.as_ref() == Some(&asset.id)
            });
        !used_by_clip && !used_by_recipe
    }
    pub fn forget(&mut self, index: usize) -> bool {
        if !self.can_forget(index) {
            return false;
        }
        self.assets.remove(index);
        for chat in self.conversations.iter_mut() {
            for turn in &mut chat.turns {
                turn.takes.retain(|&i| i != index);
                for i in &mut turn.takes { if *i > index { *i -= 1; } }
            }
        }
        for c in self.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if c.asset > index {
                c.asset -= 1;
            }
        }
        true
    }
    pub fn validate(&self) -> Result<()> {
        self.sketch.validate()?;
        for r in self
            .assets
            .iter()
            .filter_map(|a| a.recipe.as_ref())
            .chain([&self.recipe, &self.draft, &self.home_draft])
            .chain(self.conversations.iter().map(|chat| &chat.draft))
        {
            ensure!(
                (30..=300).contains(&r.bpm)
                    && (1..=4).contains(&r.takes)
                    && (10..=240).contains(&r.duration)
                    && (1..=20).contains(&r.steps)
                    && (8..=100).contains(&r.stem_steps)
                    && (0.0..=1.).contains(&r.strength)
                    && (0.5..=5.).contains(&r.shift)
                    && matches!(r.mode.as_str(), "text2music" | "cover" | "repaint" | "extend" | "lego" | "extract")
                    && r.stem_track.as_ref().is_none_or(|track| matches!(track.as_str(),
                        "vocals" | "backing_vocals" | "drums" | "bass" | "guitar" | "keyboard"
                        | "percussion" | "strings" | "synth" | "fx" | "brass" | "woodwinds"))
                    && r.stem_group.as_ref().is_none_or(|group| !group.is_empty() && group.len() <= 64),
                "Invalid generation settings"
            );
            if let Some(rendered) = &r.rendered {
                ensure!(rendered.bpm.is_none_or(|bpm| (30..=300).contains(&bpm))
                    && (10.0..=600.).contains(&rendered.target_duration)
                    && rendered.actual_duration.is_finite() && rendered.actual_duration > 0.
                    && rendered.actual_duration <= 1800.
                    && matches!(rendered.caption_origin.as_str(), "planned" | "formatted" | "manual" | "unformatted" | "request_target"),
                    "Invalid recorded generation metadata");
            }
        }
        ensure!(
            self.assets
                .iter()
                .map(|a| a.sound.data.len())
                .sum::<usize>()
                <= MAX_FRAMES * 2,
            "Session exceeds one hour of audio"
        );
        ensure!(
            self.version == 1 && self.master.abs() <= 60.,
            "Invalid project settings"
        );
        ensure!(
            0. <= self.region[0]
                && self.region[0] < self.region[1]
                && self.region[1] <= MAX_SECONDS,
            "Invalid range"
        );
        for t in &self.tracks {
            ensure!(
                t.pan.abs() <= 1.
                    && t.volume.abs() <= 100.
                    && t.bass.abs() <= 24.
                    && t.treble.abs() <= 24.
                    && (0.0..=1.).contains(&t.compression)
                    && (0.0..=1.).contains(&t.echo),
                "Invalid mix settings"
            );
            for c in &t.clips {
                let asset = self
                    .assets
                    .get(c.asset)
                    .context("Missing media reference")?;
                c.validate(asset)?;
            }
        }
        Ok(())
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let dir = media_dir(path);
        fs::create_dir_all(&dir)?;
        for a in &self.assets {
            let file = dir.join(format!("{}.wav", a.id));
            if file.exists() {
                continue;
            }
            let mut tmp = NamedTempFile::new_in(&dir)?;
            {
                let mut w = hound::WavWriter::new(
                    std::io::BufWriter::new(&mut tmp),
                    hound::WavSpec {
                        channels: 2,
                        sample_rate: RATE,
                        bits_per_sample: 32,
                        sample_format: hound::SampleFormat::Float,
                    },
                )?;
                for &v in a.sound.data.iter().flatten() {
                    w.write_sample(v)?
                }
                w.finalize()?;
            }
            tmp.persist(file)?;
        }
        let mut tmp = NamedTempFile::new_in(path.parent().context("Missing project folder")?)?;
        tmp.write_all(&serde_json::to_vec_pretty(self)?)?;
        tmp.persist(path)?;
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self> {
        ensure!(
            fs::metadata(path)?.len() <= 16 * 1024 * 1024,
            "Project file too large"
        );
        let mut p: Self = serde_json::from_reader(BufReader::new(File::open(path)?))?;
        let mut total = 0;
        for a in &mut p.assets {
            ensure!(
                a.id.len() == 64 && a.id.bytes().all(|b| b.is_ascii_hexdigit()),
                "Invalid media ID"
            );
            let file = media_dir(path).join(format!("{}.wav", a.id));
            let mut r = hound::WavReader::open(&file)
                .with_context(|| format!("Missing media for {}", a.name))?;
            let spec = r.spec();
            total += r.duration() as usize;
            ensure!(
                spec.channels == 2
                    && spec.sample_rate == RATE
                    && total <= MAX_FRAMES * 2
                    && r.duration() as usize <= MAX_FRAMES,
                "Invalid media or session exceeds one hour of audio"
            );
            let mut data = Vec::with_capacity(r.duration() as usize);
            let mut samples = r.samples::<f32>();
            while let Some(l) = samples.next() {
                data.push([l?, samples.next().context("Incomplete media")??])
            }
            let restored = Asset::from_frames(a.name.clone(), data, None)?;
            ensure!(restored.id == a.id, "Damaged media for {}", a.name);
            a.sound = restored.sound;
        }
        p.validate()?;
        p.restore_chats();
        Ok(p)
    }
}
fn media_dir(path: &Path) -> PathBuf {
    path.with_extension("media")
}
impl PartialEq for Asset {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.sound, &other.sound)
            && self.name == other.name
            && self.recipe == other.recipe
            && self.favorite == other.favorite
    }
}

#[cfg(test)]
mod chat_tests {
    use super::*;
    #[test]
    fn conversations_restore_results_drafts_and_interrupted_requests() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Test.muse");
        let mut p = Project::default();
        p.new_chat();
        p.draft.prompt = "First request".into();
        p.start_turn(p.draft.prompt.clone());
        p.assets.push(Asset::from_frames("Take".into(), vec![[0.1; 2]; 64], Some(Recipe::default()))?);
        let turn = p.current_turn_mut().unwrap();
        turn.takes.push(0);
        turn.pending = false;
        p.new_chat();
        p.draft.prompt = "Second request".into();
        p.start_turn(p.draft.prompt.clone());
        p.save(&path)?;
        let mut restored = Project::load(&path)?;
        assert_eq!(restored.conversations.len(), 2);
        assert_eq!(restored.active_chat, Some(1));
        assert_eq!(restored.conversations[0].turns[0].takes, vec![0]);
        assert!(restored.conversations[1].turns[0].error.is_some());
        restored.select_chat(0);
        assert_eq!(restored.draft.prompt, "First request");
        restored.delete_chat(0);
        assert_eq!(restored.assets.len(), 1);
        Ok(())
    }
    #[test]
    fn legacy_recipe_history_is_migrated_once() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Legacy.muse");
        let mut p = Project::default();
        let mut recipe = Recipe::default();
        recipe.prompt = "Legacy song".into();
        p.assets.push(Asset::from_frames("Legacy".into(), vec![[0.1; 2]; 64], Some(recipe))?);
        p.save(&path)?;
        let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        let object = json.as_object_mut().unwrap();
        for key in ["conversations", "active_chat", "draft_manual", "chats_initialized"] { object.remove(key); }
        fs::write(&path, serde_json::to_vec(&json)?)?;
        let mut loaded = Project::load(&path)?;
        assert_eq!(loaded.conversations[0].turns[0].request, "Legacy song");
        loaded.delete_chat(0);
        loaded.save(&path)?;
        assert!(Project::load(&path)?.conversations.is_empty());
        Ok(())
    }
}

#[cfg(test)]
mod overview_tests {
    use super::*;

    #[test]
    fn overview_preserves_peaks_and_handles_short_or_empty_audio() {
        assert!(peak_overview(&[], 192).is_empty());
        assert!(peak_overview(&[0.5], 0).is_empty());
        assert_eq!(peak_overview(&[0.1, 0.8, 0.3, 1.5], 2), vec![0.8, 1.0]);
        assert_eq!(peak_overview(&[0.0, 0.2], 192), vec![0.0, 0.2]);
    }
}

#[cfg(test)]
mod home_draft_tests {
    use super::*;

    #[test]
    fn home_submission_starts_a_distinct_chat_without_losing_drafts() {
        let mut p = Project::default();
        p.new_chat();
        p.draft.prompt = "Existing chat draft".into();
        p.leave_chat();
        assert!(p.active_chat.is_none());
        assert!(p.draft.prompt.is_empty());
        p.draft.prompt = "New idea".into();
        p.draft_manual = true;
        p.select_chat(0);
        assert_eq!(p.draft.prompt, "Existing chat draft");
        p.leave_chat();
        assert_eq!(p.draft.prompt, "New idea");
        assert!(p.draft_manual);
        p.start_turn("New idea".into());
        assert_eq!(p.conversations.len(), 2);
        assert_eq!(p.active_chat, Some(1));
        assert_eq!(p.conversations[0].draft.prompt, "Existing chat draft");
        assert_eq!(p.conversations[1].turns[0].request, "New idea");
        assert!(p.home_draft.prompt.is_empty());
    }
}
