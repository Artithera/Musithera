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
pub fn frames(sec: f64) -> usize {
    (sec * RATE as f64).round() as usize
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Recipe {
    pub mode: String,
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
    pub seed: u32,
    pub random: bool,
    pub takes: u32,
    pub steps: u32,
    pub strength: f32,
    pub shift: f32,
    pub bpm: u32,
    #[serde(default)]
    pub input: Option<Box<AudioInput>>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub marked: Option<[f64; 2]>,
}
impl Default for Recipe {
    fn default() -> Self {
        Self {
            mode: "text2music".into(),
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
            seed: 42,
            random: true,
            takes: 1,
            steps: 8,
            strength: 0.65,
            shift: 1.,
            bpm: 120,
            input: None,
            parent: None,
            marked: None,
        }
    }
}
#[derive(Default)]
pub struct Sound {
    pub data: Vec<Frame>,
    pub peaks: Vec<f32>,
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
            sound: Arc::new(Sound { data, peaks }),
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
        }
    }
}
impl Project {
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
            .chain([&self.recipe, &self.draft])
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
            .chain([&self.recipe, &self.draft])
        {
            ensure!(
                (30..=300).contains(&r.bpm)
                    && (1..=4).contains(&r.takes)
                    && (10..=240).contains(&r.duration)
                    && (1..=20).contains(&r.steps)
                    && (0.0..=1.).contains(&r.strength)
                    && (0.5..=5.).contains(&r.shift)
                    && matches!(r.mode.as_str(), "text2music" | "cover" | "repaint"),
                "Invalid generation settings"
            );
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
