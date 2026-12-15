use crate::{audio, project::*};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::Duration,
};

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
pub fn configure(path: &Path) -> Result<()> {
    ensure!(
        installed(path),
        "Choose the ACE Step root with its Python environment and checkpoints"
    );
    fs::create_dir_all(home())?;
    fs::write(home().join("engine.txt"), path.to_string_lossy().as_bytes())?;
    Ok(())
}
pub fn generate(
    root: &Path,
    p: &Project,
    clip: Option<&Clip>,
    cpu: bool,
    cancel: &AtomicBool,
    progress: impl Fn(String),
) -> Result<Vec<Asset>> {
    ensure!(
        installed(root),
        "Select the local ACE Step installation under Engine"
    );
    progress("Validating generation settings".into());
    let job = tempfile::Builder::new().prefix("musithera").tempdir()?;
    let dir = job.path();
    let mut r = p.recipe.clone();
    ensure!(
        matches!(r.mode.as_str(), "text2music" | "cover" | "repaint"),
        "Unsupported task"
    );
    ensure!(!r.prompt.trim().is_empty(), "Describe the sound first");
    ensure!(
        (1..=4).contains(&r.takes)
            && (1..=20).contains(&r.steps)
            && (10..=240).contains(&r.duration)
            && r.seed <= 2147483640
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
        ensure!(
            (10.0..=240.).contains(&c.len),
            "Select a clip between 10 and 240 seconds"
        );
        duration = c.len;
        if r.mode == "repaint" {
            range = p.region.map(|v| (v - c.start).clamp(0., c.len));
            ensure!(
                range[1] - range[0] >= 0.5,
                "Mark at least half a second inside the selected clip"
            );
            r.marked = Some(range);
        }
        progress("Preparing source audio".into());
        audio::write_wav(&dir.join("source.wav"), audio::source(p, c))?;
    } else if let Some(c) = clip {
        progress("Preparing reference audio".into());
        audio::write_wav(
            &dir.join("reference.wav"),
            audio::source(p, c).take(frames(30.)),
        )?;
    }
    let payload = serde_json::json!({
        "task_type":r.mode,"caption":r.prompt,"instrumental":r.instrumental,"bpm":r.bpm,
        "lyrics":if r.instrumental {"[Instrumental]"}else{&r.lyrics},
        "vocal_language":r.language,"keyscale":r.key,"duration":duration,"seed":r.seed,
        "inference_steps":r.steps,"shift":r.shift,"audio_cover_strength":r.strength,
        "repainting_start":range[0],"repainting_end":range[1],"repaint_strength":r.strength,
        "takes":r.takes,"cpu":cpu,"auto_plan":r.auto_plan,"user_query":r.request,"timesignature":r.timesignature
    });
    fs::write(dir.join("request.json"), serde_json::to_vec(&payload)?)?;
    let log = dir.join("engine.log");
    let file = File::create(&log)?;
    let mut cmd = Command::new(root.join(".venv/Scripts/python.exe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    ensure!(!cancel.load(Relaxed), "Generation cancelled");
    progress("Starting local ACE Step runtime".into());
    let mut child = cmd
        .current_dir(root)
        .arg("-c")
        .arg(include_str!("ace.py"))
        .arg(dir)
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .env("HF_HUB_DISABLE_TELEMETRY", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("PYTHONUTF8", "1")
        .stdout(file.try_clone()?)
        .stderr(file)
        .stdin(Stdio::null())
        .spawn()
        .context("Cannot start ACE Step")?;
    let mut take = String::new();
    loop {
        if cancel.load(Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Generation cancelled")
        }
        if let Some(exit) = child.try_wait()? {
            if !exit.success() {
                let info = fs::read_to_string(&log).unwrap_or_default();
                let error = info
                    .lines()
                    .rev()
                    .find(|s| s.contains("Error:"))
                    .or_else(|| info.lines().last())
                    .unwrap_or("Worker exited");
                bail!(
                    "ACE Step failed. {}",
                    error.chars().take(400).collect::<String>()
                );
            }
            break;
        }
        if let Ok(n) = fs::read_to_string(dir.join("progress"))
            && !n.trim().is_empty()
            && n != take
        {
            progress(if n.parse::<u32>().is_ok() { format!("Rendering take {n} of {}", r.takes) } else { n.clone() });
            take = n;
        }
        thread::sleep(Duration::from_millis(200));
    }
    ensure!(!cancel.load(Relaxed), "Generation cancelled");
    progress("Finalizing generated audio".into());
    if r.auto_plan && r.mode == "text2music" {
        let plan: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("plan.json"))?)?;
        r.prompt = plan["caption"].as_str().context("Missing planned caption")?.to_owned();
        r.lyrics = plan["lyrics"].as_str().unwrap_or_default().to_owned();
        r.instrumental = plan["instrumental"].as_bool().unwrap_or(true);
        r.bpm = plan["bpm"].as_u64().unwrap_or(120).clamp(30, 300) as u32;
        r.duration = plan["duration"].as_f64().unwrap_or(30.).clamp(10., 240.).round() as u32;
        r.key = plan["keyscale"].as_str().unwrap_or_default().to_owned();
        r.language = plan["vocal_language"].as_str().unwrap_or("unknown").to_owned();
        r.timesignature = plan["timesignature"].as_str().unwrap_or_default().to_owned();
    }
    let count = r.takes;
    r.takes = 1;
    let mut assets = vec![];
    for i in 0..count {
        ensure!(!cancel.load(Relaxed), "Generation cancelled");
        progress(format!("Importing take {} of {count} into Musithera", i + 1));
        let mut a = Asset::decode(&dir.join(format!("{i}.wav")), Some(r.clone()))?;
        if r.mode == "repaint" {
            let c = clip.context("Missing repaint source")?;
            a = splice(p, c, &a, range)?;
        }
        let title = if r.title.trim().is_empty() { &r.prompt } else { &r.title };
        let title: String = title.lines().next().unwrap_or_default().trim().chars().take(80).collect();
        a.name = if r.title.trim().is_empty() {
            format!("{title}  ·  {}", r.seed)
        } else if count > 1 {
            format!("{title} (v{})", i + 1)
        } else {
            title
        };
        r.seed += 1;
        assets.push(a);
    }
    Ok(assets)
}

// Keep the exact edited source outside the marked passage, even when the engine
// normalizes its output or rounds the duration to a latent frame boundary.
fn splice(p: &Project, c: &Clip, take: &Asset, range: [f64; 2]) -> Result<Asset> {
    let mut data: Vec<_> = audio::source(p, c).collect();
    let start = frames(range[0]);
    let end = frames(range[1]).min(data.len()).min(take.sound.data.len());
    ensure!(
        end > start,
        "The generated audio does not cover the selection"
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
                false,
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
