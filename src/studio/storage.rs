use crate::{engine, project::Project};
use anyhow::{Context, Result, ensure};
use std::{fs, io::Write, path::{Path, PathBuf}, time::{Instant, SystemTime, UNIX_EPOCH}};
use tempfile::NamedTempFile;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Entry {
    pub id: String,
    pub name: String,
    pub modified: u64,
    #[serde(default)]
    schema: u32,
    pub chats: Vec<(usize, String, u64)>,
    pub songs: Vec<(usize, String, u64)>,
    #[serde(default)]
    pub previews: std::collections::HashMap<usize, super::music::Summary>,
}

impl Entry {
    pub(super) fn from_project(id: String, project: &Project, modified: u64) -> Self {
        let mut completion = std::collections::HashMap::new();
        for chat in project.conversations.iter() {
            for turn in &chat.turns {
                for &take in &turn.takes {
                    completion.entry(take).and_modify(|stamp: &mut u64| *stamp = (*stamp).max(turn.finished_at)).or_insert(turn.finished_at);
                }
            }
        }
        Self {
            id, name: project.name.clone(), modified, schema: 2,
            chats: project.conversations.iter().enumerate().map(|(i, chat)|
                (i, chat.name.clone(), chat.turns.last().map_or(0, |turn| turn.submitted_at))).collect(),
            songs: project.assets.iter().enumerate().filter(|(_, asset)| asset.recipe.is_some())
                .map(|(i, asset)| (i, asset.name.clone(), completion.get(&i).copied().unwrap_or(0))).collect(),
            previews: project.assets.iter().enumerate().filter(|(_, asset)| asset.recipe.is_some())
                .map(|(i, asset)| (i, super::music::Summary::from_asset(asset))).collect(),
        }
    }
}

#[derive(serde::Deserialize)]
struct CatalogChat {
    name: String,
    #[serde(default)]
    turns: Vec<CatalogTurn>,
}
#[derive(serde::Deserialize)]
struct CatalogTurn {
    #[serde(default)]
    submitted_at: u64,
    #[serde(default)]
    finished_at: u64,
    #[serde(default)]
    takes: Vec<usize>,
}
#[derive(serde::Deserialize)]
struct CatalogAsset {
    name: String,
    recipe: Option<serde::de::IgnoredAny>,
}
#[derive(serde::Deserialize)]
struct Catalog {
    name: String,
    #[serde(default)]
    conversations: Vec<CatalogChat>,
    #[serde(default)]
    assets: Vec<CatalogAsset>,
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
        let path = item.path().join("Project.muse");
        let meta = fs::metadata(&path).ok()?;
        if meta.len() > 16 * 1024 * 1024 { return None; }
        let modified = meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let cache = item.path().join("catalog.json");
        if let Ok(cache_meta) = fs::metadata(&cache)
            && cache_meta.len() <= 16 * 1024 * 1024
            && cache_meta.modified().ok().zip(meta.modified().ok()).is_some_and(|(c, p)| c >= p)
            && let Ok(file) = fs::File::open(&cache)
            && let Ok(mut entry) = serde_json::from_reader::<_, Entry>(std::io::BufReader::new(file))
            && entry.id == id && entry.modified == modified
        {
            if entry.schema < 2 {
                for summary in entry.previews.values_mut() { summary.bpm = None; summary.key.clear(); }
            }
            return Some(entry);
        }
        // Older projects are indexed from JSON metadata only, without decoding audio.
        let catalog = fs::File::open(&path).ok().and_then(|file|
            serde_json::from_reader::<_, Catalog>(std::io::BufReader::new(file)).ok());
        let Some(catalog) = catalog else {
            let name = fs::read_to_string(item.path().join("name.txt")).unwrap_or_else(|_| "Unreadable project".into());
            return Some(Entry { id, name, modified, schema: 2, chats: vec![], songs: vec![], previews: Default::default() });
        };
        let mut completion = std::collections::HashMap::new();
        for chat in &catalog.conversations {
            for turn in &chat.turns {
                for &take in &turn.takes {
                    completion.entry(take).and_modify(|stamp: &mut u64| *stamp = (*stamp).max(turn.finished_at)).or_insert(turn.finished_at);
                }
            }
        }
        let entry = Entry {
            id, name: catalog.name, modified, schema: 2,
            chats: catalog.conversations.into_iter().enumerate().map(|(i, chat)|
                (i, chat.name, chat.turns.last().map_or(0, |t| t.submitted_at))).collect(),
            songs: catalog.assets.into_iter().enumerate().filter(|(_, a)| a.recipe.is_some())
                .map(|(i, a)| (i, a.name, completion.get(&i).copied().unwrap_or(0))).collect(),
            previews: Default::default(),
        };
        if let Ok(json) = serde_json::to_string(&entry) { let _ = write_text(&cache, &json); }
        Some(entry)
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
    // A derived catalog may be regenerated; failure must not invalidate a saved project.
    if let Ok(meta) = fs::metadata(dir.join("Project.muse")) {
        let modified = meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        if let Ok(json) = serde_json::to_string(&Entry::from_project(id.to_owned(), project, modified)) {
            let _ = write_text(&dir.join("catalog.json"), &json);
        }
    }
    activate(id)?;
    engine::record_timing("Project autosave", started.elapsed());
    Ok(())
}
pub(super) fn load(id: &str) -> Result<Project> {
    let started = Instant::now();
    let folder = dir(id)?;
    let manifest = folder.join("Project.muse");
    let p = Project::load(&manifest)?;
    if let Ok(meta) = fs::metadata(&manifest) {
        let modified = meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        if let Ok(json) = serde_json::to_string(&Entry::from_project(id.to_owned(), &p, modified)) {
            let _ = write_text(&folder.join("catalog.json"), &json);
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Asset, ChatTurn, Conversation, Recipe};

    #[test]
    fn catalog_preserves_real_take_indices_and_timestamps() -> Result<()> {
        let mut project = Project::default();
        project.assets.push(Asset::from_frames("Imported".into(), vec![[0.1; 2]; 64], None)?);
        project.assets.push(Asset::from_frames("Song".into(), vec![[0.2; 2]; 64], Some(Recipe::default()))?);
        project.conversations.push(Conversation {
            name: "My chat".into(),
            turns: vec![ChatTurn {
                request: "Create music".into(), submitted_at: 100, finished_at: 200,
                takes: vec![1], ..Default::default()
            }],
            ..Default::default()
        });
        let entry = Entry::from_project("test".into(), &project, 300);
        assert_eq!(entry.chats, vec![(0, "My chat".into(), 100)]);
        assert_eq!(entry.songs, vec![(1, "Song".into(), 200)]);
        assert_eq!(entry.previews[&1].peaks, vec![0.2]);
        assert_eq!(entry.previews[&1].bpm, Some(120));
        let restored: Entry = serde_json::from_str(&serde_json::to_string(&entry)?)?;
        assert_eq!(restored.chats, entry.chats);
        assert_eq!(restored.songs, entry.songs);
        assert_eq!(restored.previews[&1].peaks, entry.previews[&1].peaks);
        Ok(())
    }
}
