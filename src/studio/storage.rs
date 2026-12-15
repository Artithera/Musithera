use crate::{engine, project::Project};
use anyhow::{Context, Result, ensure};
use std::{fs, io::Write, path::{Path, PathBuf}, time::{Instant, SystemTime, UNIX_EPOCH}};
use tempfile::NamedTempFile;

#[derive(Clone)]
pub(super) struct Entry {
    pub id: String,
    pub name: String,
}

fn root() -> PathBuf { engine::home().join("Projects") }
fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') }
pub(super) fn new_id() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{nanos:x}-{:x}-{:x}", std::process::id(), getrandom::u32().unwrap_or(0))
}
fn dir(id: &str) -> Result<PathBuf> {
    ensure!(valid_id(id), "Invalid project ID");
    Ok(root().join(id))
}
fn write_text(path: &Path, text: &str) -> Result<()> {
    if fs::read_to_string(path).is_ok_and(|previous| previous == text) { return Ok(()); }
    let parent = path.parent().context("Missing storage directory")?;
    fs::create_dir_all(parent)?;
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(text.as_bytes())?;
    file.persist(path)?;
    Ok(())
}
pub(super) fn entries() -> Vec<Entry> {
    let mut entries: Vec<_> = fs::read_dir(root()).into_iter().flatten().flatten().filter_map(|item| {
        let id = item.file_name().into_string().ok()?;
        if !valid_id(&id) || !item.path().join("Project.muse").is_file() { return None; }
        let name = fs::read_to_string(item.path().join("name.txt")).unwrap_or_else(|_| "Untitled session".into());
        Some(Entry { id, name })
    }).collect();
    entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    entries
}
pub(super) fn last() -> Option<String> {
    let id = fs::read_to_string(root().join("active.txt")).ok()?;
    let id = id.trim().to_owned();
    valid_id(&id).then_some(id).filter(|id| dir(id).is_ok_and(|p| p.join("Project.muse").is_file()))
}
pub(super) fn activate(id: &str) -> Result<()> {
    ensure!(dir(id)?.join("Project.muse").is_file(), "Project does not exist");
    write_text(&root().join("active.txt"), id)
}
pub(super) fn save(id: &str, project: &Project) -> Result<()> {
    let started = Instant::now();
    let dir = dir(id)?;
    fs::create_dir_all(&dir)?;
    project.save(&dir.join("Project.muse"))?;
    write_text(&dir.join("name.txt"), &project.name)?;
    activate(id)?;
    engine::record_timing("Project autosave", started.elapsed());
    Ok(())
}
pub(super) fn load(id: &str) -> Result<Project> {
    let started = Instant::now();
    let p = Project::load(&dir(id)?.join("Project.muse"))?;
    activate(id)?;
    engine::record_timing("Project restore", started.elapsed());
    Ok(p)
}
pub(super) fn archive(id: &str) -> Result<()> {
    ensure!(last().as_deref() != Some(id), "Open another project before deleting this one");
    let target = engine::home().join("Trash");
    fs::create_dir_all(&target)?;
    fs::rename(dir(id)?, target.join(format!("{id}-{}", new_id())))?;
    Ok(())
}
