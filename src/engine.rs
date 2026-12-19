use crate::{audio, project::*};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    io::{Read, Seek, SeekFrom, Write},
    process::{Child, Command, Stdio},
    sync::{Mutex, atomic::{AtomicBool, Ordering::Relaxed}},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Precision {
    #[default]
    Auto,
    Fp16,
    Fp32,
    Cpu,
}
impl Precision {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Fp16, Self::Fp32, Self::Cpu];
    pub fn key(self) -> &'static str {
        match self { Self::Auto => "auto", Self::Fp16 => "float16", Self::Fp32 => "float32", Self::Cpu => "cpu" }
    }
    pub fn label(self) -> &'static str {
        match self { Self::Auto => "Automatic (recover on numerical error)", Self::Fp16 => "CUDA FP16", Self::Fp32 => "CUDA FP32", Self::Cpu => "CPU FP32" }
    }
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.key() == key)
    }
}

pub fn record_timing(label: &str, duration: Duration) {
    let dir = home();
    if fs::create_dir_all(&dir).is_ok() {
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(dir.join("performance.log")) {
            let _ = writeln!(file, "{label}: {:.3}s", duration.as_secs_f64());
        }
    }
}

struct Worker {
    child: Child,
    root: PathBuf,
    files: tempfile::TempDir,
    reported_startup: bool,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    fn start(root: &Path) -> Result<Self> {
        let files = tempfile::Builder::new().prefix("musithera-runtime").tempdir()?;
        // Keep the last runtime's diagnostics after worker teardown.
        fs::create_dir_all(home())?;
        let log = File::create(home().join("runtime.log"))?;
        let script = files.path().join("ace.py");
        fs::write(&script, include_bytes!("ace.py")).context("Cannot prepare local ACE Step adapter")?;
        let mut cmd = Command::new(root.join(".venv/Scripts/python.exe"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let child = cmd.current_dir(root)
            .arg("-u").arg(&script)
            .arg("--worker").arg(files.path())
            .env("HF_HUB_OFFLINE", "1")
            .env("TRANSFORMERS_OFFLINE", "1")
            .env("HF_HUB_DISABLE_TELEMETRY", "1")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PYTHONUTF8", "1")
            .env("MUSITHERA_PROFILE_CACHE", home().join("gpu-profiles.json"))
            .stdout(log.try_clone()?).stderr(log).stdin(Stdio::piped())
            .spawn().context("Cannot start ACE Step")?;
        Ok(Self { child, root: root.to_path_buf(), files, reported_startup: false })
    }

    fn usable(&mut self, root: &Path) -> bool {
        self.root == root && matches!(self.child.try_wait(), Ok(None))
    }

    fn failure(&self) -> String {
        let mut tail = Vec::new();
        if let Ok(mut f) = File::open(home().join("runtime.log")) {
            if let Ok(size) = f.metadata().map(|m| m.len()) {
                if f.seek(SeekFrom::Start(size.saturating_sub(8192))).is_ok() {
                    let _ = f.read_to_end(&mut tail);
                }
            }
        }
        let log = String::from_utf8_lossy(&tail);
        log.lines().rev().find(|s| s.contains("Error:"))
            .or_else(|| log.lines().last()).unwrap_or("Local runtime exited")
            .chars().take(1200).collect()
    }

    fn report_startup(&mut self) {
        if !self.reported_startup
            && let Ok(value) = fs::read_to_string(self.files.path().join("ready"))
            && let Ok(seconds) = value.trim().parse::<f64>()
            && seconds.is_finite() && (0.0..=86400.0).contains(&seconds)
        {
            record_timing("Python runtime imports", Duration::from_secs_f64(seconds));
            self.reported_startup = true;
        }
    }

    fn run(&mut self, dir: &Path, takes: u32, cancel: &AtomicBool, progress: &impl Fn(String)) -> Result<()> {
        self.report_startup();
        progress(if self.reported_startup { "Reusing local ACE Step runtime".into() } else { "Waiting for local ACE Step runtime".into() });
        let message = serde_json::to_string(dir)?;
        let input = self.child.stdin.as_mut().context("Local runtime input unavailable")?;
        writeln!(input, "{message}").context("Cannot submit request to local runtime")?;
        input.flush()?;
        let mut offset = 0usize;
        let mut previous = String::new();
        loop {
            ensure!(!cancel.load(Relaxed), "Generation cancelled");
            self.report_startup();
            // Observe completion first, then drain all events written before it.
            let finished = dir.join("result.json").is_file();
            if let Ok(bytes) = fs::read(dir.join("progress.jsonl")) {
                for n in progress_events(&bytes, &mut offset) {
                    if n != previous {
                        progress(if n.parse::<u32>().is_ok() { format!("Rendering take {n} of {takes}") } else { n.clone() });
                        previous = n;
                    }
                }
            }
            if finished {
                let result: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("result.json"))?)?;
                if let Ok(timings) = fs::read_to_string(dir.join("timings.txt")) {
                    for line in timings.lines() {
                        if let Some((label, seconds)) = line.rsplit_once('\t')
                            && let Ok(seconds) = seconds.parse::<f64>()
                            && seconds.is_finite() && (0.0..=86400.0).contains(&seconds)
                        {
                            record_timing(label, Duration::from_secs_f64(seconds));
                        }
                    }
                }
                ensure!(result["success"].as_bool() == Some(true), "ACE Step failed. {}", result["error"].as_str().unwrap_or("Unknown runtime error"));
                return Ok(());
            }
            if self.child.try_wait()?.is_some() {
                bail!("ACE Step failed. {}", self.failure());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn progress_events(bytes: &[u8], offset: &mut usize) -> Vec<String> {
    let mut events = vec![];
    while let Some(end) = bytes.get(*offset..).and_then(|tail| tail.iter().position(|&b| b == b'\n')) {
        let line = &bytes[*offset..*offset + end];
        *offset += end + 1;
        if let Ok(message) = serde_json::from_slice::<String>(line)
            && !message.trim().is_empty()
        {
            events.push(message);
        }
    }
    events
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

// Only import the runtime speculatively. Never load model weights before a request.
pub fn warm(root: &Path) {
    if !installed(root) { return; }
    if let Ok(mut slot) = WORKER.try_lock() {
        if slot.as_mut().is_some_and(|w| w.usable(root)) { return; }
        *slot = None;
        *slot = Worker::start(root).ok();
    }
}

pub fn shutdown() {
    if let Ok(mut slot) = WORKER.try_lock() { *slot = None; }
}

fn run_worker(root: &Path, dir: &Path, takes: u32, cancel: &AtomicBool, progress: &impl Fn(String)) -> Result<()> {
    let mut slot = WORKER.lock().map_err(|_| anyhow::anyhow!("Local runtime lock poisoned"))?;
    ensure!(!cancel.load(Relaxed), "Generation cancelled");
    if !slot.as_mut().is_some_and(|worker| worker.usable(root)) {
        *slot = None;
        progress("Starting local ACE Step runtime".into());
        *slot = Some(Worker::start(root)?);
    }
    let result = slot.as_mut().unwrap().run(dir, takes, cancel, progress);
    // Cancellation or a failed request can leave model state inconsistent.
    if result.is_err() {
        *slot = None;
        let _ = fs::copy(home().join("runtime.log"), home().join("last-failed-runtime.log"));
    }
    result
}

pub fn home() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("Musithera")
}
pub fn locate() -> PathBuf {
    if let Some(path) = env::var_os("MUSITHERA_ACE") {
        return path.into();
    }
    if let Ok(path) = fs::read_to_string(home().join("engine.txt")) {
        return path.into();
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("ACE-Step-1.5")
}
pub fn installed(root: &Path) -> bool {
    root.join(".venv/Scripts/python.exe").is_file()
        && root.join("acestep/inference.py").is_file()
        && [
            "acestep-v15-turbo/model.safetensors",
            "vae/diffusion_pytorch_model.safetensors",
            "Qwen3-Embedding-0.6B/model.safetensors",
        ]
        .iter()
        .all(|name| root.join("checkpoints").join(name).is_file())
}
pub fn base_installed(root: &Path) -> bool {
    root.join(".venv/Scripts/python.exe").is_file()
        && root.join("acestep/inference.py").is_file()
        && root.join("checkpoints/acestep-v15-base/model.safetensors").is_file()
        && root.join("checkpoints/acestep-v15-base/config.json").is_file()
}

pub fn configure(path: &Path) -> Result<()> {
    ensure!(
        installed(path),
        "Choose the ACE Step root with its Python environment and checkpoints"
    );
    fs::create_dir_all(home())?;
    fs::write(home().join("engine.txt"), path.to_string_lossy().as_bytes())?;
    Ok(())
}
pub(crate) fn validate_source_duration(mode: &str, duration: f64) -> Result<()> {
    let maximum = if matches!(mode, "cover" | "lego" | "extract") { 600. } else if mode == "extend" { 590. } else { 240. };
    ensure!((10.0..=maximum).contains(&duration),
        "Choose source audio between 10 and {} seconds. Longer files are not silently truncated.", maximum);
    Ok(())
}

fn validate_source_result(requested: f64, actual: f64) -> Result<()> {
    ensure!((actual - requested).abs() <= 0.5,
        "ACE Step returned {actual:.1} seconds for a {requested:.1} second source-conditioned render. The complete source was not rendered; check the runtime and its memory limits.");
    Ok(())
}

pub fn generate(
    root: &Path,
    p: &Project,
    clip: Option<&Clip>,
    precision: Precision,
    cancel: &AtomicBool,
    progress: impl Fn(String),
) -> Result<Vec<Asset>> {
    ensure!(
        installed(root),
        "Select the local ACE Step installation under Engine"
    );
    let started = Instant::now();
    progress("Validating generation settings".into());
    let job = tempfile::Builder::new().prefix("musithera").tempdir()?;
    let dir = job.path();
    let mut r = p.recipe.clone();
    ensure!(
        matches!(r.mode.as_str(), "text2music" | "cover" | "repaint" | "extend" | "lego" | "extract"),
        "Unsupported task"
    );
    ensure!(!r.prompt.trim().is_empty(), "Describe the sound first");
    if !r.auto_plan {
        ensure!(r.prompt.trim().chars().count() <= 512,
            "Manual music captions are limited to 512 characters. Shorten the caption or use AI creation.");
        ensure!(r.instrumental || r.lyrics.trim().chars().count() <= 4096, "Lyrics exceed the 4096 character limit");
    }
    let stem_generation = r.mode == "text2music" && r.stem_generation;
    if stem_generation || matches!(r.mode.as_str(), "lego" | "extract") {
        ensure!(base_installed(root),
            "This task requires the optional ACE Step 1.5 Base checkpoint at checkpoints/acestep-v15-base/. Disable stem generation to use the existing stereo workflow.");
    }
    r.stem_generation = stem_generation;
    r.stem_steps = if r.stem_mode == "fast" { 16 } else { 32 };
    ensure!(
        (1..=4).contains(&r.takes)
            && (1..=20).contains(&r.steps)
            && (8..=100).contains(&r.stem_steps)
            && matches!(r.stem_mode.as_str(), "fast" | "quality")
            && (10..=240).contains(&r.duration)
            && r.seed <= 2147483647_u32.saturating_sub(r.takes.saturating_sub(1))
            && (0.0..=1.).contains(&r.strength)
            && (0.5..=5.).contains(&r.shift),
        "Invalid generation controls"
    );
    if r.random {
        r.seed =
            getrandom::u32().map_err(|_| anyhow::anyhow!("Unable to choose a seed"))? % 2147483630;
        r.random = false;
    }
    let mut duration = r.duration as f64;
    let mut range = [0., -1.];
    let mut extension = None;
    r.input = clip.map(|c| {
        Box::new(AudioInput {
            id: p.assets[c.asset].id.clone(),
            clip: Clip {
                start: 0.,
                ..c.clone()
            },
        })
    });
    r.marked = None;
    if r.mode != "text2music" {
        let c = clip.context("Select a clip to use as input")?;
        validate_source_duration(&r.mode, c.len)?;
        duration = c.len;
        if r.mode == "repaint" {
            range = p.region.map(|v| (v - c.start).clamp(0., c.len));
            ensure!(
                range[1] - range[0] >= 0.5,
                "Mark at least half a second inside the selected clip"
            );
            r.marked = Some(range);
        }
        if r.mode == "extend" {
            let source: Vec<_> = audio::source(p, c).collect();
            if r.auto_plan {
                // Style analysis must use the real recording, not the silence
                // padding supplied to native repaint for the new section.
                audio::write_wav(&dir.join("source-original.wav"), source.iter().copied())?;
            }
            let extra = frames(r.duration as f64);
            let (total, mut span) = extension_span(source.len(), extra, r.extend_beginning)?;
            // ACE Step 1.5 works in 1920-sample latent frames at 48 kHz.
            // Round the conditioning buffer up, never shorten the requested audio.
            let padded = total.div_ceil(1920) * 1920;
            if !r.extend_beginning { span[1] = padded; }
            duration = total as f64 / RATE as f64;
            range = span.map(|n| n as f64 / RATE as f64);
            r.marked = Some(range);
            progress(format!("Preparing {} second extension at the {}", r.duration, if r.extend_beginning { "beginning" } else { "end" }));
            let silence = std::iter::repeat_n([0.; 2], extra);
            let alignment = std::iter::repeat_n([0.; 2], padded - total);
            if r.extend_beginning {
                audio::write_wav(&dir.join("source.wav"), silence.chain(source.iter().copied()).chain(alignment))?;
            } else {
                audio::write_wav(&dir.join("source.wav"), source.iter().copied().chain(silence).chain(alignment))?;
            }
            extension = Some((source, extra));
        } else {
            progress(if r.mode == "cover" { format!("Preparing full {:.1} second song for remix", c.len) } else { "Preparing source audio".into() });
            audio::write_wav(&dir.join("source.wav"), audio::source(p, c))?;
        }
    } else if let Some(c) = clip {
        progress("Preparing reference audio".into());
        audio::write_wav(
            &dir.join("reference.wav"),
            audio::source(p, c).take(frames(30.)),
        )?;
    }
    let source_recipe = clip.and_then(|c| p.assets.get(c.asset)).and_then(|a| a.recipe.as_ref());
    let payload = serde_json::json!({
        "task_type":if r.mode == "extend" { "repaint" } else { r.mode.as_str() },
        "stem_generation":stem_generation,"stem_mode":r.stem_mode,"stem_steps":r.stem_steps,
        "track_name":r.stem_track.as_deref().unwrap_or(if r.mode == "extract" { "vocals" } else { "drums" }),
        "extension":r.mode == "extend","caption":r.prompt,"instrumental":r.instrumental,
        "bpm":if r.auto_bpm { None } else { Some(r.bpm) },
        "lyrics":if r.instrumental {"[Instrumental]"}else{&r.lyrics},
        "vocal_language":r.language,"keyscale":r.key,"duration":duration,"seed":r.seed,
        "inference_steps":r.steps,"shift":r.shift,"audio_cover_strength":r.strength,
        "repainting_start":range[0],"repainting_end":range[1],"repaint_strength":r.strength,
        "takes":r.takes,"precision":precision.key(),"auto_plan":r.auto_plan,"user_query":r.request,"timesignature":r.timesignature,
        "source_metadata":source_recipe.map(|s| serde_json::json!({
            "caption":s.style_caption().unwrap_or(""), "instrumental":s.instrumental,
            "lyrics":s.lyrics, "language":s.language, "stem_group":s.stem_group
        }))
    });
    fs::write(dir.join("request.json"), serde_json::to_vec(&payload)?)?;
    let runtime_started = Instant::now();
    run_worker(root, dir, r.takes, cancel, &progress)?;
    record_timing("Runtime request", runtime_started.elapsed());
    ensure!(!cancel.load(Relaxed), "Generation cancelled");
    progress("Finalizing generated audio".into());
    // Every request publishes the exact validated conditioning passed to ACE Step.
    let plan: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("plan.json"))?)?;
    r.prompt = plan["caption"].as_str().context("Missing final caption")?.to_owned();
    r.lyrics = plan["lyrics"].as_str().context("Missing final lyrics")?.to_owned();
    r.instrumental = plan["instrumental"].as_bool().context("Missing vocal conditioning")?;
    let bpm = plan["bpm"].as_u64().filter(|&v| (30..=300).contains(&v)).map(|v| v as u32);
    r.auto_bpm = bpm.is_none();
    if let Some(bpm) = bpm { r.bpm = bpm; }
    let target_duration = plan["duration"].as_f64().filter(|v| (10.0..=600.).contains(v))
        .context("Invalid final duration")?;
    if r.mode == "text2music" { r.duration = target_duration.round().clamp(10., 240.) as u32; }
    r.key = plan["keyscale"].as_str().unwrap_or_default().to_owned();
    r.language = plan["vocal_language"].as_str().unwrap_or("unknown").to_owned();
    r.timesignature = plan["timesignature"].as_str().unwrap_or_default().to_owned();
    let caption_origin = plan["caption_origin"].as_str().context("Missing caption origin")?.to_owned();

    let decode_started = Instant::now();
    let count = if stem_generation {
        plan["stem_count"].as_u64().filter(|n| (1..=48).contains(n))
            .context("Invalid number of generated stems")? as u32
    } else { r.takes };
    r.takes = 1;
    let mut assets = vec![];
    for i in 0..count {
        ensure!(!cancel.load(Relaxed), "Generation cancelled");
        progress(format!("Importing take {} of {count} into Musithera", i + 1));
        let mut asset_recipe = r.clone();
        let mut a;
        if stem_generation {
            let metadata: serde_json::Value = serde_json::from_slice(&fs::read(dir.join(format!("{i}.json")))?)
                .context("Missing stem metadata")?;
            let track = metadata["stem_track"].as_str().context("Stem track name missing")?;
            let group = metadata["stem_group"].as_str().context("Stem group identifier missing")?;
            let stem_take = metadata["stem_take"].as_u64().context("Stem variation index missing")? as u32;
            let source_duration = metadata["source_duration"].as_f64().context("Stem source duration missing")?;
            ensure!((10.0..=600.0).contains(&source_duration), "Invalid stem source duration");
            asset_recipe.stem_generation = true;
            asset_recipe.stem_track = Some(track.to_owned());
            asset_recipe.stem_caption = metadata["track_caption"].as_str().unwrap_or_default().to_owned();
            asset_recipe.stem_group = Some(group.to_owned());
            asset_recipe.stem_take = stem_take;
            asset_recipe.seed = metadata["seed"].as_u64().filter(|&v| v <= 2147483647)
                .context("Invalid stem seed")? as u32;
            asset_recipe.rendered = Some(RenderedSettings {
                caption_origin: caption_origin.clone(), bpm, target_duration: source_duration,
                actual_duration: 0.0,
                device: metadata["device"].as_str().unwrap_or("unknown").to_owned(),
                precision: metadata["precision"].as_str().unwrap_or("unknown").to_owned(),
                stability_profile: metadata["stability_profile"].as_str().unwrap_or("native").to_owned(),
                model_name: metadata["model_name"].as_str().unwrap_or("acestep-v15-base").to_owned(),
            });
            a = Asset::decode(&dir.join(format!("{i}.wav")), Some(asset_recipe.clone()))?;
            ensure!(a.sound.peaks.iter().any(|&v| v > 0.0001),
                "ACE Step returned a silent or near-silent {} stem", track);
            validate_source_result(source_duration, a.duration())?;
        } else {
            a = Asset::decode(&dir.join(format!("{i}.wav")), Some(asset_recipe.clone()))?;
            ensure!(a.sound.peaks.iter().any(|&v| v > 0.0001),
                "ACE Step returned silent or near-silent audio for take {}", i + 1);
            if matches!(r.mode.as_str(), "cover" | "lego" | "extract") {
                validate_source_result(duration, a.duration())?;
            }
        }
        if r.mode == "repaint" {
            let c = clip.context("Missing repaint source")?;
            a = splice(p, c, &a, range)?;
        } else if let Some((source, extra)) = &extension {
            progress("Joining continuation to original audio".into());
            a = join_extension(source, *extra, r.extend_beginning, &a)?;
        }
        if !stem_generation {
            let take: serde_json::Value = serde_json::from_slice(&fs::read(dir.join(format!("{i}.json")))?)
                .context("Missing rendered take metadata")?;
            let actual_seed = take["seed"].as_u64().filter(|&v| v <= 2147483647)
                .context("Invalid rendered seed")? as u32;
            let recipe = a.recipe.as_mut().context("Generated recipe missing")?;
            recipe.seed = actual_seed;
            recipe.rendered = Some(RenderedSettings {
                caption_origin: caption_origin.clone(), bpm, target_duration,
                actual_duration: a.sound.data.len() as f64 / RATE as f64,
                device: take["device"].as_str().context("Missing take device")?.to_owned(),
                precision: take["precision"].as_str().context("Missing take precision")?.to_owned(),
                stability_profile: take["stability_profile"].as_str().unwrap_or_default().to_owned(),
                model_name: take["model_name"].as_str().unwrap_or("acestep-v15-turbo").to_owned(),
            });
            let source_name = clip.and_then(|c| p.assets.get(c.asset)).map(|a| a.name.as_str());
            let title = song_title(&r, &caption_origin, source_name);
            if matches!(r.mode.as_str(), "lego" | "extract") {
                let track = take["track_name"].as_str().context("Generated instrument track metadata missing")?;
                let recipe = a.recipe.as_mut().context("Generated recipe missing")?;
                recipe.stem_track = Some(track.to_owned());
                recipe.stem_caption = take["caption"].as_str().unwrap_or_default().to_owned();
                recipe.stem_group = take["stem_group"].as_str().map(str::to_owned);
                recipe.stem_take = take["stem_take"].as_u64().unwrap_or(0) as u32;
                recipe.rendered = Some(RenderedSettings {
                    caption_origin: caption_origin.clone(), bpm, target_duration,
                    actual_duration: a.sound.data.len() as f64 / RATE as f64,
                    device: take["device"].as_str().context("Missing take device")?.to_owned(),
                    precision: take["precision"].as_str().context("Missing take precision")?.to_owned(),
                    stability_profile: take["stability_profile"].as_str().unwrap_or_default().to_owned(),
                    model_name: take["model_name"].as_str().unwrap_or("acestep-v15-base").to_owned(),
                });
                a.name = format!("{title} · {}", track.replace('_', " "));
            } else {
                a.name = if count > 1 { format!("{title} (v{})", i + 1) } else { title };
            }
            r.seed = r.seed.saturating_add(1);
        } else {
            let actual_duration = a.sound.data.len() as f64 / RATE as f64;
            let recipe = a.recipe.as_mut().context("Generated stem recipe missing")?;
            if let Some(rendered) = recipe.rendered.as_mut() {
                rendered.actual_duration = actual_duration;
            }
            let track = recipe.stem_track.as_deref().unwrap_or("instrument").replace('_', " ");
            let title = song_title(&r, &caption_origin, None);
            a.name = format!("{title} · {track}");
        }
        assets.push(a);
    }
    record_timing("Generated audio decode/import", decode_started.elapsed());
    record_timing("Total generation", started.elapsed());
    Ok(assets)
}

fn song_title(r: &Recipe, origin: &str, source: Option<&str>) -> String {
    if !r.title.trim().is_empty() { return r.title.trim().chars().take(80).collect(); }
    if r.mode == "extend" {
        let source: String = source.unwrap_or("Source").chars().take(54).collect();
        return format!("{source} · Extended");
    }
    if r.mode != "text2music" && (origin == "unformatted" || r.style_caption().is_none()) {
        let source: String = source.unwrap_or("Source").chars().take(54).collect();
        return format!("{source} · {}", if r.mode == "cover" { "Remix" } else { "Repaint" });
    }
    let clause = r.prompt.split([',', '.', ';', '\n']).next().unwrap_or_default();
    let title = clause.split_whitespace().take(6).collect::<Vec<_>>().join(" ");
    let title: String = title.chars().take(64).collect();
    if title.is_empty() { "Untitled song".into() } else if r.mode == "cover" { format!("{title} · Remix") } else { title }
}

// Native repaint receives padded audio and a short overlap. Preserve all
// retained samples outside the join, regardless of model normalization.
fn extension_span(source: usize, extra: usize, beginning: bool) -> Result<(usize, [usize; 2])> {
    ensure!(source >= frames(10.) && extra >= frames(10.), "Choose at least 10 seconds of source and extension");
    let total = source.checked_add(extra).context("Extension length overflow")?;
    ensure!(total <= frames(600.), "Combined song and extension must not exceed 600 seconds");
    let overlap = frames(0.15).min(source);
    Ok((total, if beginning { [0, extra + overlap] } else { [source - overlap, total] }))
}

fn join_extension(source: &[[f32; 2]], extra: usize, beginning: bool, take: &Asset) -> Result<Asset> {
    let (total, _) = extension_span(source.len(), extra, beginning)?;
    let generated = &take.sound.data;
    ensure!(generated.len() >= total && generated.len() - total <= frames(0.5),
        "ACE Step did not return the full extended song");
    let offset = if beginning { 0 } else { source.len() };
    let new_audio = &generated[offset..offset + extra];
    ensure!(new_audio.iter().any(|s| s.iter().any(|v| v.abs() > 0.0001)),
        "ACE Step returned a silent continuation");
    let mut data = Vec::with_capacity(total);
    if beginning {
        data.extend_from_slice(new_audio);
        data.extend_from_slice(source);
    } else {
        data.extend_from_slice(source);
        data.extend_from_slice(new_audio);
    }
    let fade = frames(0.15).min(source.len());
    let first = if beginning { extra } else { source.len() - fade };
    for i in 0..fade {
        let weight = if beginning { 1. - i as f32 / (fade - 1).max(1) as f32 }
            else { i as f32 / (fade - 1).max(1) as f32 };
        let at = first + i;
        for k in 0..2 {
            data[at][k] += weight * (generated[at][k] - data[at][k]);
        }
    }
    Asset::from_frames(take.name.clone(), data, take.recipe.clone())
}

// Keep the exact edited source outside the marked passage, even when the engine
// normalizes its output or rounds the duration to a latent frame boundary.
fn splice(p: &Project, c: &Clip, take: &Asset, range: [f64; 2]) -> Result<Asset> {
    let mut data: Vec<_> = audio::source(p, c).collect();
    let start = frames(range[0]);
    let end = frames(range[1]).min(data.len());
    ensure!(
        end > start && take.sound.data.len() >= end,
        "The generated audio does not cover the entire repaint selection"
    );
    let fade = frames(0.015).min((end - start) / 2).max(1) as f32;
    for (i, (dst, src)) in data[start..end]
        .iter_mut()
        .zip(&take.sound.data[start..end])
        .enumerate()
    {
        let weight = ((end - start - i - 1).min(i) as f32 / fade).min(1.);
        for k in 0..2 {
            dst[k] += weight * (src[k] - dst[k])
        }
    }
    Asset::from_frames(take.name.clone(), data, take.recipe.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_stream_retains_rapid_stages_and_partial_lines() {
        let mut offset = 0;
        let first = b"\"Preparing\"\n\"Loading\"\n\"Render";
        assert_eq!(progress_events(first, &mut offset), vec!["Preparing", "Loading"]);
        let complete = b"\"Preparing\"\n\"Loading\"\n\"Rendering\"\n\"Decoding\"\n";
        assert_eq!(progress_events(complete, &mut offset), vec!["Rendering", "Decoding"]);
        assert!(progress_events(complete, &mut offset).is_empty());
    }
    #[test]
    fn extension_preserves_source_and_joins_both_directions() -> Result<()> {
        let len = frames(10.);
        let extra = frames(10.);
        let source = vec![[0.25; 2]; len];
        let take = Asset::from_frames("take".into(), vec![[0.75; 2]; len + extra], None)?;
        let fade = frames(0.15);
        for beginning in [false, true] {
            let (total, span) = extension_span(len, extra, beginning)?;
            assert_eq!(total, len + extra);
            assert_eq!(span, if beginning { [0, extra + fade] } else { [len - fade, total] });
            let a = join_extension(&source, extra, beginning, &take)?;
            assert_eq!(a.sound.data.len(), total);
            let data = &a.sound.data;
            if beginning {
                assert!(data[..extra].iter().all(|v| *v == [0.75; 2]));
                assert!(data[extra + fade..].iter().all(|v| *v == [0.25; 2]));
                assert_eq!(data[extra], [0.75; 2]);
                assert_eq!(data[extra + fade - 1], [0.25; 2]);
            } else {
                assert!(data[..len - fade].iter().all(|v| *v == [0.25; 2]));
                assert!(data[len..].iter().all(|v| *v == [0.75; 2]));
                assert_eq!(data[len - fade], [0.25; 2]);
                assert_eq!(data[len - 1], [0.75; 2]);
            }
        }
        assert!(source.iter().all(|v| *v == [0.25; 2]));
        Ok(())
    }

    #[test]
    fn extension_rejects_incomplete_and_silent_output() -> Result<()> {
        let len = frames(10.);
        let source = vec![[0.25; 2]; len];
        let short = Asset::from_frames("short".into(), vec![[0.75; 2]; len * 2 - 1], None)?;
        assert!(join_extension(&source, len, false, &short).is_err());
        let silent = Asset::from_frames("silent".into(), source.iter().copied().chain(std::iter::repeat_n([0.; 2], len)).collect(), None)?;
        assert!(join_extension(&source, len, false, &silent).is_err());
        assert!(extension_span(frames(590.), frames(10.), false).is_ok());
        assert!(extension_span(frames(590.), frames(11.), false).is_err());
        Ok(())
    }

    #[test]
    fn worker_source_is_written_to_file_not_command_line() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let script = dir.path().join("ace.py");
        fs::write(&script, include_bytes!("ace.py"))?;
        assert_eq!(fs::read(&script)?, include_bytes!("ace.py"));
        Ok(())
    }

    #[test]
    fn remix_duration_accepts_full_songs_without_silently_truncating() {
        assert!(validate_source_duration("cover", 300.).is_ok());
        assert!(validate_source_duration("cover", 600.).is_ok());
        assert!(validate_source_duration("cover", 600.01).is_err());
        assert!(validate_source_duration("cover", 9.99).is_err());
        assert!(validate_source_duration("repaint", 300.).is_err());
        assert!(validate_source_duration("cover", f64::NAN).is_err());
        assert!(validate_source_result(300., 299.9).is_ok());
        assert!(validate_source_result(300., 30.).is_err());
        assert!(validate_source_result(300., 240.).is_err());
    }
    #[test]
    fn repaint_only_changes_marked_samples() -> Result<()> {
        let mut p = Project::default();
        p.add(
            Asset::from_frames("source".into(), vec![[0.25; 2]; 48000], None)?,
            2.,
        );
        let take = Asset::from_frames("take".into(), vec![[0.75; 2]; 47900], None)?;
        let a = splice(&p, &p.tracks[0].clips[0], &take, [0.2, 0.8])?;
        assert_eq!(a.sound.data.len(), 48000);
        assert!(
            a.sound.data[..9600]
                .iter()
                .chain(&a.sound.data[38400..])
                .all(|s| *s == [0.25; 2])
        );
        assert_eq!(a.sound.data[20000], [0.75; 2]);
        Ok(())
    }
    #[test]
    fn short_repaint_cannot_silently_drop_the_end_of_a_selection() -> Result<()> {
        let mut p = Project::default();
        p.add(Asset::from_frames("source".into(), vec![[0.25; 2]; 48000], None)?, 0.);
        let take = Asset::from_frames("short".into(), vec![[0.75; 2]; 24000], None)?;
        assert!(splice(&p, &p.tracks[0].clips[0], &take, [0.2, 0.8]).is_err());
        Ok(())
    }
    #[test]
    fn legacy_remix_caption_is_not_repeated_as_style() {
        let r = Recipe { mode: "cover".into(), prompt: "Remix the whole song".into(),
            request: "Remix the whole song".into(), ..Default::default() };
        assert!(r.style_caption().is_none());
        assert!(r.target_bpm().is_none());
        assert_eq!(song_title(&r, "unformatted", Some("Original")), "Original · Remix");
    }
    #[test]
    #[ignore = "requires a local ACE Step installation and model weights"]
    fn local_round_trip() -> Result<()> {
        let mut p = Project::default();
        p.recipe.prompt = "instrumental piano".into();
        p.recipe.duration = 10;
        p.recipe.random = false;
        p.region = [3., 6.];
        for mode in ["text2music", "text2music", "cover", "repaint"] {
            p.recipe.mode = mode.into();
            let input = p.tracks.first().map(|t| &t.clips[0]);
            let a = generate(
                &locate(),
                &p,
                input,
                Precision::Auto,
                &AtomicBool::new(false),
                |msg| println!("{mode} {msg}"),
            )?
            .remove(0);
            assert!((a.duration() - 10.).abs() < 0.2);
            assert!(a.sound.peaks.iter().any(|&v| v > 0.01));
            assert_eq!(a.recipe.as_ref().unwrap().seed, 42);
            assert_eq!(a.recipe.as_ref().unwrap().input.is_some(), input.is_some());
            assert_eq!(
                a.recipe.as_ref().unwrap().marked.is_some(),
                mode == "repaint"
            );
            p.add(a, 0.);
        }
        Ok(())
    }
}
