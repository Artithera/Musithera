use anyhow::{Result, ensure};
use std::{fs, io::Write, path::Path};
use tempfile::NamedTempFile;

const DEFAULT_VOLUME: u32 = 100;

pub(super) fn load_volume(home: &Path) -> u32 {
    fs::read_to_string(home.join("volume.txt"))
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|&value| value <= 100)
        .unwrap_or(DEFAULT_VOLUME)
}

pub(super) fn save_volume(home: &Path, volume: u32) -> Result<()> {
    ensure!(volume <= 100, "Invalid playback volume");
    fs::create_dir_all(home)?;
    let mut file = NamedTempFile::new_in(home)?;
    writeln!(file, "{volume}")?;
    file.persist(home.join("volume.txt"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_volume_persists_and_can_be_replaced() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path().join("Musithera");
        assert_eq!(load_volume(&home), 100);
        for volume in [37, 0, 100, 62] {
            save_volume(&home, volume)?;
            assert_eq!(load_volume(&home), volume);
        }
        assert!(save_volume(&home, 101).is_err());
        assert_eq!(load_volume(&home), 62);
        Ok(())
    }

    #[test]
    fn precision_preference_round_trips() -> Result<()> {
        let dir = tempfile::tempdir()?;
        assert_eq!(load_precision(dir.path()), crate::engine::Precision::Auto);
        for mode in crate::engine::Precision::ALL {
            save_precision(dir.path(), mode)?;
            assert_eq!(load_precision(dir.path()), mode);
        }
        fs::write(dir.path().join("precision.txt"), "invalid")?;
        assert_eq!(load_precision(dir.path()), crate::engine::Precision::Auto);
        Ok(())
    }

    #[test]
    fn invalid_volume_falls_back_to_default() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for value in ["", "broken", "-1", "101", "NaN"] {
            fs::write(dir.path().join("volume.txt"), value)?;
            assert_eq!(load_volume(dir.path()), 100);
        }
        Ok(())
    }
}

pub(super) fn load_precision(home: &Path) -> crate::engine::Precision {
    fs::read_to_string(home.join("precision.txt")).ok()
        .and_then(|value| crate::engine::Precision::parse(value.trim())).unwrap_or_default()
}

pub(super) fn save_precision(home: &Path, mode: crate::engine::Precision) -> Result<()> {
    fs::create_dir_all(home)?;
    let mut file = NamedTempFile::new_in(home)?;
    writeln!(file, "{}", mode.key())?;
    file.persist(home.join("precision.txt"))?;
    Ok(())
}
