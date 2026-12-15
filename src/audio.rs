use crate::project::*;
use anyhow::{Context, Result, ensure};
use rodio::{OutputStream, Source};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};

fn db(v: f32) -> f32 {
    10f32.powf(v / 20.)
}
struct Voice {
    data: Arc<Sound>,
    start: usize,
    len: usize,
    offset: f64,
    rate: f64,
    shift: f64,
    gain: f32,
    fade_in: usize,
    fade_out: usize,
    reverse: bool,
}
impl Voice {
    fn new(p: &Project, c: &Clip) -> Self {
        Self {
            data: p.assets[c.asset].sound.clone(),
            start: frames(c.start),
            len: frames(c.len),
            offset: c.offset * RATE as f64,
            rate: c.rate,
            shift: 2f64.powf(c.pitch / 12.) - 1.,
            gain: db(c.gain),
            fade_in: frames(c.fade_in),
            fade_out: frames(c.fade_out),
            reverse: c.reverse,
        }
    }
    fn read(&self, t: f64) -> Frame {
        let x = self.offset
            + if self.reverse {
                ((self.len as f64 - t) * self.rate - 1.).max(0.)
            } else {
                t * self.rate
            };
        let base = x as usize;
        let f = x.fract() as f32;
        let Some(a) = self.data.data.get(base) else {
            return [0.; 2];
        };
        let b = self.data.data.get(base + 1).unwrap_or(a);
        [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
    }
    fn sample(&self, pos: usize) -> Frame {
        let i = pos - self.start;
        let mut gain = self.gain;
        if i < self.fade_in {
            gain *= i as f32 / self.fade_in as f32
        }
        if self.len - i <= self.fade_out {
            gain *= (self.len - i - 1) as f32 / self.fade_out as f32
        }
        if self.shift == 0. {
            return self.read(i as f64).map(|s| s * gain);
        }
        // Two overlapping grains with complementary Hann windows.
        const HOP: usize = 1440;
        let phase = i % HOP;
        let w = (phase as f32 * std::f32::consts::PI / HOP as f32).cos() * 0.5 + 0.5;
        let grain =
            |delta: f64| self.read((i as f64 + delta * self.shift).rem_euclid(self.len as f64));
        let a = grain(phase as f64);
        let b = grain(phase as f64 - HOP as f64);
        [
            (a[0] * w + b[0] * (1. - w)) * gain,
            (a[1] * w + b[1] * (1. - w)) * gain,
        ]
    }
}
struct Strip {
    voices: Vec<Voice>,
    level: Frame,
    bass: f32,
    treble: f32,
    low: Frame,
    mid: Frame,
    env: f32,
    compression: f32,
    echo: f32,
    delay: Vec<Frame>,
    head: usize,
}
impl Strip {
    fn new(p: &Project, t: &Track) -> Self {
        let f = db(t.volume);
        Self {
            voices: t.clips.iter().map(|c| Voice::new(p, c)).collect(),
            level: [f * (1. - t.pan.max(0.)), f * (1. + t.pan.min(0.))],
            bass: db(t.bass) - 1.,
            treble: db(t.treble) - 1.,
            low: [0.; 2],
            mid: [0.; 2],
            env: 0.,
            compression: t.compression,
            echo: t.echo,
            head: 0,
            delay: if t.echo > 0. {
                vec![[0.; 2]; frames(30. / p.recipe.bpm as f64)]
            } else {
                vec![]
            },
        }
    }
    fn sample(&mut self, pos: usize) -> Frame {
        let mut x = [0.; 2];
        for v in &self.voices {
            if pos >= v.start && pos < v.start + v.len {
                let s = v.sample(pos);
                x[0] += s[0];
                x[1] += s[1];
            }
        }
        for (k, s) in x.iter_mut().enumerate() {
            self.low[k] += 0.022 * (*s - self.low[k]);
            self.mid[k] += 0.45 * (*s - self.mid[k]);
            *s += self.bass * self.low[k] + self.treble * (*s - self.mid[k]);
        }
        let peak = x[0].abs().max(x[1].abs());
        self.env += (peak - self.env) * if peak > self.env { 0.01 } else { 0.0002 };
        let reduction = 1. / (1. + self.compression * 3. * (self.env - 0.25).max(0.));
        for (k, s) in x.iter_mut().enumerate() {
            *s *= reduction;
            if self.echo > 0. {
                let d = &mut self.delay[self.head][k];
                let old = *d;
                *d = *s + old * 0.35;
                *s += old * self.echo;
            }
            *s *= self.level[k];
        }
        self.head += 1;
        if self.head >= self.delay.len() {
            self.head = 0
        }
        x
    }
}
struct Mixer {
    strips: Vec<Strip>,
    master: f32,
}
impl Mixer {
    fn new(p: &Project) -> Self {
        let solo = p.tracks.iter().any(|t| t.solo);
        Self {
            strips: p
                .tracks
                .iter()
                .filter(|t| !t.mute && (!solo || t.solo))
                .map(|t| Strip::new(p, t))
                .collect(),
            master: db(p.master),
        }
    }
    fn sample(&mut self, pos: usize) -> Frame {
        let mut x = [0.; 2];
        for t in &mut self.strips {
            let y = t.sample(pos);
            x[0] += y[0];
            x[1] += y[1];
        }
        x.map(|s| (s * self.master).clamp(-1., 1.))
    }
}
pub fn source(p: &Project, c: &Clip) -> impl Iterator<Item = Frame> + use<> {
    let v = Voice::new(p, c);
    (v.start..v.start + v.len).map(move |i| v.sample(i))
}
pub fn write_wav(path: &Path, data: impl Iterator<Item = Frame>) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("Invalid destination")?)?;
    {
        let mut out = hound::WavWriter::new(
            std::io::BufWriter::new(&mut file),
            hound::WavSpec {
                channels: 2,
                sample_rate: RATE,
                bits_per_sample: 24,
                sample_format: hound::SampleFormat::Int,
            },
        )?;
        for sample in data.flatten() {
            out.write_sample((sample.clamp(-1., 1.) * 8388607.).round() as i32)?;
        }
        out.finalize()?;
    }
    file.persist(path)?;
    Ok(())
}
pub fn export(p: &Project, path: &Path, range: Option<[f64; 2]>) -> Result<()> {
    let [a, b] = range.unwrap_or([0., p.length()]);
    ensure!(
        frames(b) > frames(a) && a < p.length(),
        "The selected range contains no timeline audio"
    );
    let mut mix = Mixer::new(p);
    // Prime delay lines, filters and the compressor so a selection matches the full mix.
    if a > 0.
        && p.tracks
            .iter()
            .any(|t| t.echo > 0. || t.compression > 0. || t.bass != 0. || t.treble != 0.)
    {
        for pos in 0..frames(a) {
            mix.sample(pos);
        }
    }
    write_wav(path, (frames(a)..frames(b)).map(|pos| mix.sample(pos)))
}

struct State {
    mixer: Mixer,
    seek: Option<usize>,
    end: usize,
    loop_at: Option<usize>,
}
struct Clock {
    pos: AtomicUsize,
    peak: AtomicUsize,
    volume: AtomicUsize,
}
impl Default for Clock {
    fn default() -> Self {
        Self { pos: AtomicUsize::new(0), peak: AtomicUsize::new(0), volume: AtomicUsize::new(100) }
    }
}
struct Stream {
    state: State,
    updates: mpsc::Receiver<State>,
    clock: Arc<Clock>,
    pos: usize,
    right: Option<f32>,
    peak: f32,
    block: u8,
}
impl Iterator for Stream {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(s) = self.right.take() {
            return Some(s);
        }
        if self.block == 0 {
            while let Ok(state) = self.updates.try_recv() {
                if let Some(pos) = state.seek {
                    self.pos = pos
                }
                self.state = state;
            }
            self.clock.pos.store(self.pos, Relaxed);
            self.clock
                .peak
                .fetch_max((self.peak * 1000.) as usize, Relaxed);
            self.peak = 0.;
        }
        self.block = self.block.wrapping_add(1);
        if self.pos >= self.state.end || self.state.loop_at.is_some_and(|start| self.pos < start) {
            if let Some(at) = self.state.loop_at {
                self.pos = at
            } else {
                self.clock.pos.store(self.state.end, Relaxed);
                return None;
            }
        }
        let [l, r] = self.state.mixer.sample(self.pos);
        self.pos += 1;
        self.peak = self.peak.max(l.abs()).max(r.abs());
        let gain = self.clock.volume.load(Relaxed) as f32 / 100.;
        self.right = Some(r * gain);
        Some(l * gain)
    }
}
impl Source for Stream {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[test]
fn short_loop_accepts_updates_between_frames() {
    let mut p = Project::default();
    p.region = [0.001, 0.002];
    let (tx, updates) = mpsc::channel();
    let mut stream = Stream {
        state: Playback::state(&p, None, true),
        updates,
        clock: Arc::default(),
        pos: 48,
        right: None,
        peak: 0.,
        block: 0,
    };
    assert_eq!(stream.by_ref().take(1024).count(), 1024);
    tx.send(Playback::state(&p, None, false)).unwrap();
    assert!(stream.next().is_none());
}
#[test]
fn monitor_volume_applies_to_both_channels_without_changing_mix() {
    let mut p = Project::default();
    p.add(Asset::from_frames("test".into(), vec![[0.5, -0.5]; 256], None).unwrap(), 0.);
    let (_, updates) = mpsc::channel();
    let clock = Arc::new(Clock::default());
    let mut stream = Stream {
        state: Playback::state(&p, None, false),
        updates,
        clock: clock.clone(),
        pos: 0,
        right: None,
        peak: 0.,
        block: 0,
    };
    assert_eq!(stream.next(), Some(0.5));
    assert_eq!(stream.next(), Some(-0.5));
    clock.volume.store(40, Relaxed);
    assert_eq!(stream.next(), Some(0.2));
    assert_eq!(stream.next(), Some(-0.2));
    clock.volume.store(0, Relaxed);
    assert_eq!(stream.next(), Some(0.));
    assert_eq!(stream.next(), Some(0.));
    assert_eq!(Mixer::new(&p).sample(0), [0.5, -0.5]);
}

pub struct Playback {
    _output: OutputStream,
    updates: mpsc::Sender<State>,
    clock: Arc<Clock>,
}
impl Playback {
    fn state(p: &Project, seek: Option<f64>, repeat: bool) -> State {
        State {
            mixer: Mixer::new(p),
            seek: seek.map(frames),
            end: frames(if repeat { p.region[1] } else { p.length() }),
            loop_at: repeat.then(|| frames(p.region[0])),
        }
    }
    pub fn play(p: &Project, start: f64, repeat: bool) -> Result<Self> {
        ensure!(p.length() > 0., "Nothing to play");
        let (output, handle) = OutputStream::try_default().context("No usable audio output")?;
        let (updates, rx) = mpsc::channel();
        let clock = Arc::new(Clock::default());
        let pos = frames(start);
        clock.pos.store(pos, Relaxed);
        handle.play_raw(Stream {
            state: Self::state(p, None, repeat),
            updates: rx,
            clock: clock.clone(),
            pos,
            right: None,
            peak: 0.,
            block: 0,
        })?;
        Ok(Self {
            _output: output,
            updates,
            clock,
        })
    }
    pub fn refresh(&self, p: &Project, seek: Option<f64>, repeat: bool) {
        let _ = self.updates.send(Self::state(p, seek, repeat));
    }
    pub fn set_volume(&self, percent: u32) {
        self.clock.volume.store(percent.min(100) as usize, Relaxed);
    }
    pub fn position(&self) -> f64 {
        self.clock.pos.load(Relaxed) as f64 / RATE as f64
    }
    pub fn peak(&self) -> f32 {
        self.clock.peak.swap(0, Relaxed) as f32 / 1000.
    }
}

// Mid plus side reproduces the input exactly at unity.
pub fn separate(p: &Project, c: &Clip) -> Result<Vec<Asset>> {
    let mut mid = Vec::with_capacity(frames(c.len));
    let mut side = Vec::with_capacity(frames(c.len));
    for [l, r] in source(p, c) {
        let m = (l + r) * 0.5;
        mid.push([m, m]);
        side.push([l - m, r - m]);
    }
    Ok(vec![
        Asset::from_frames("Center".into(), mid, None)?,
        Asset::from_frames("Sides".into(), side, None)?,
    ])
}

pub fn restore(p: &Project, c: &Clip) -> Result<Asset> {
    let mut data: Vec<_> = source(p, c).collect();
    let mut prev = [0.; 2];
    let mut dc = [0.; 2];
    let mut peak = 0_f32;
    for i in 0..data.len() {
        for k in 0..2 {
            let mut x = data[i][k];
            if i > 0 && i + 1 < data.len() {
                let next = data[i + 1][k];
                if (x - prev[k]).abs() > 0.45
                    && (x - next).abs() > 0.45
                    && (prev[k] - next).abs() < 0.08
                {
                    x = (prev[k] + next) * 0.5;
                }
            }
            dc[k] = x - prev[k] + 0.9987 * dc[k];
            prev[k] = x;
            data[i][k] = dc[k];
            peak = peak.max(dc[k].abs());
        }
    }
    let scale = (db(-1.) / peak.max(1e-5)).min(8.);
    for v in data.iter_mut().flatten() {
        *v *= scale
    }
    Asset::from_frames("Restored".into(), data, None)
}
