use crate::config::{Config, Patch};
use crate::emulator::adb::Adb;
use crate::hex;
use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Original,
    Patched,
}

pub struct Install<'a> {
    folder: String,
    patches: Vec<&'a Patch>,
}

pub struct Game {
    package: String,
    version: String,
    patches: Vec<Patch>,
}

fn side(patch: &Patch, found: &str) -> Option<Side> {
    if found == hex::encode(&patch.patched) {
        Some(Side::Patched)
    } else if found == hex::encode(&patch.original) {
        Some(Side::Original)
    } else {
        None
    }
}

impl Game {
    pub fn new(config: &Config) -> Self {
        Self {
            package: config.emulator.package.clone(),
            version: config.client.version.clone(),
            patches: config.emulator.patches.clone(),
        }
    }

    pub async fn stop(&self, adb: &Adb) -> Result<()> {
        let script = format!("am force-stop {}", self.package);
        adb.shell(&script).await.map(drop)
    }

    pub async fn start(&self, adb: &Adb) -> Result<()> {
        let script = format!(
            "monkey -p {} -c android.intent.category.LAUNCHER 1",
            self.package
        );
        adb.shell(&script).await.map(drop)
    }

    pub async fn find(&self, adb: &Adb) -> Result<Option<Install<'_>>> {
        let script = format!("pm path {} | head -n 1", self.package);
        let apk = adb.shell(&script).await?;
        let folder = apk
            .strip_prefix("package:")
            .and_then(|path| path.rsplit_once('/'));
        let Some((folder, _)) = folder else {
            return Ok(None);
        };
        let script = format!("ls {folder}/lib/*/* 2>/dev/null || true");
        let files = adb.shell(&script).await?;
        let has = |p: &&Patch| {
            let path = format!("{folder}/{}", p.library);
            files.lines().any(|file| file.trim() == path)
        };
        Ok(Some(Install {
            folder: folder.into(),
            patches: self.patches.iter().filter(has).collect(),
        }))
    }

    async fn version(&self, adb: &Adb) -> Result<String> {
        let script = format!("dumpsys package {} | grep -m 1 versionName", self.package);
        let text = adb.shell(&script).await?;
        let version = text.split_once('=').map_or("unknown", |(_, v)| v.trim());
        Ok(version.into())
    }

    pub async fn patch(&self, adb: &Adb, install: &Install<'_>) -> Result<bool> {
        let now = install.sides(adb).await?;
        let known = !now.is_empty() && !now.contains(&None);
        if known && !now.contains(&Some(Side::Original)) {
            return Ok(false);
        }
        let version = self.version(adb).await?;
        if version != self.version {
            bail!(
                "the game is v{version}, but this server is made for v{}",
                self.version
            );
        }
        if !known {
            bail!("this copy of the game is not a known one, install it from the Play Store");
        }
        self.write(adb, install, Side::Patched).await?;
        Ok(true)
    }

    pub async fn restore(&self, adb: &Adb, install: &Install<'_>) -> Result<()> {
        if install.sides(adb).await?.contains(&Some(Side::Patched)) {
            self.write(adb, install, Side::Original).await?;
        }
        Ok(())
    }

    async fn write(&self, adb: &Adb, install: &Install<'_>, want: Side) -> Result<()> {
        adb.become_root().await?;
        self.stop(adb).await?;
        for patch in &install.patches {
            let now = install.read(adb, patch).await?;
            if now.is_none() || now == Some(want) {
                continue;
            }
            let bytes = match want {
                Side::Original => &patch.original,
                Side::Patched => &patch.patched,
            };
            let script = format!(
                "printf '{}' | dd of='{}/{}' bs=1 seek={} conv=notrunc 2>/dev/null",
                hex::escape(bytes),
                install.folder,
                patch.library,
                patch.offset
            );
            adb.shell(&script).await?;
            if install.read(adb, patch).await? != Some(want) {
                bail!("the game files could not be changed");
            }
            tracing::info!("{} at {:#x} is now {want:?}", patch.library, patch.offset);
        }
        Ok(())
    }
}

impl Install<'_> {
    async fn sides(&self, adb: &Adb) -> Result<Vec<Option<Side>>> {
        let mut sides = Vec::new();
        for patch in &self.patches {
            sides.push(self.read(adb, patch).await?);
        }
        Ok(sides)
    }

    async fn read(&self, adb: &Adb, patch: &Patch) -> Result<Option<Side>> {
        let script = format!(
            "dd if='{}/{}' bs=1 skip={} count={} 2>/dev/null | xxd -p",
            self.folder,
            patch.library,
            patch.offset,
            patch.original.len()
        );
        Ok(side(patch, &adb.shell(&script).await?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn only_known_bytes_are_accepted() {
        let config = Config::sample();
        assert!(!config.emulator.patches.is_empty());
        for patch in &config.emulator.patches {
            assert_eq!(patch.original.len(), patch.patched.len());
            assert_eq!(
                side(patch, &hex::encode(&patch.original)),
                Some(Side::Original)
            );
            assert_eq!(
                side(patch, &hex::encode(&patch.patched)),
                Some(Side::Patched)
            );
            assert_eq!(side(patch, "00"), None);
            assert_eq!(side(patch, ""), None);
        }
    }

    #[test]
    fn every_build_of_the_game_gets_the_same_number_of_patches() {
        let config = Config::sample();
        let mut spots: BTreeMap<&str, BTreeSet<u64>> = BTreeMap::new();
        for patch in &config.emulator.patches {
            assert!(
                spots
                    .entry(&patch.library)
                    .or_default()
                    .insert(patch.offset)
            );
        }
        assert_eq!(spots.len(), 2);
        assert!(spots.values().all(|s| s.len() == 2));
    }
}
