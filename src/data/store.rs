use crate::clock::now_ms;
use crate::data::player::Player;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Self { dir: dir.into() })
    }

    pub fn load_all(&self) -> Result<Vec<Player>> {
        let mut saves = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|x| x == "json") {
                let mut player: Player = serde_json::from_slice(&std::fs::read(&path)?)
                    .with_context(|| format!("{} is damaged", path.display()))?;
                player.repair();
                saves.push((entry.metadata()?.modified()?, player));
            }
        }
        saves.sort_by_key(|(played, _)| *played);
        Ok(saves.into_iter().map(|(_, player)| player).collect())
    }

    pub fn save(&self, player: &Player) -> Result<()> {
        let path = self.dir.join(format!("{}.json", player.guid));
        let partial = path.with_extension("tmp");
        std::fs::write(&partial, serde_json::to_vec_pretty(player)?)?;
        std::fs::rename(partial, path)?;
        Ok(())
    }

    pub fn retire(&self, guid: &str) -> Result<()> {
        let path = self.dir.join(format!("{guid}.json"));
        let backup = path.with_extension(format!("json.{}.bak", now_ms() / 1000));
        std::fs::rename(path, backup)?;
        Ok(())
    }

    pub fn remove(&self, guid: &str) -> Result<()> {
        std::fs::remove_file(self.dir.join(format!("{guid}.json")))?;
        Ok(())
    }
}
