use crate::config::{Config, Patch};
use crate::emulator::adb::Adb;
use crate::hex;
use anyhow::{Context, Result, bail};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Original,
    Patched,
}

pub struct Install<'a> {
    folder: String,
    patch: Option<&'a Patch>,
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
            patch: self.patches.iter().find(has),
        }))
    }

    async fn version(&self, adb: &Adb) -> Result<String> {
        let script = format!("dumpsys package {} | grep -m 1 versionName", self.package);
        let text = adb.shell(&script).await?;
        let version = text.split_once('=').map_or("unknown", |(_, v)| v.trim());
        Ok(version.into())
    }

    pub async fn patch(&self, adb: &Adb, install: &Install<'_>) -> Result<bool> {
        let now = install.read(adb).await?;
        if now == Some(Side::Patched) {
            return Ok(false);
        }
        let version = self.version(adb).await?;
        if version != self.version {
            bail!(
                "the game is v{version}, but this server is made for v{}",
                self.version
            );
        }
        if now.is_none() {
            bail!("this copy of the game is not a known one, install it from the Play Store");
        }
        self.write(adb, install, Side::Patched).await?;
        Ok(true)
    }

    pub async fn restore(&self, adb: &Adb, install: &Install<'_>) -> Result<()> {
        if install.read(adb).await? == Some(Side::Patched) {
            self.write(adb, install, Side::Original).await?;
        }
        Ok(())
    }

    async fn write(&self, adb: &Adb, install: &Install<'_>, want: Side) -> Result<()> {
        let patch = install.patch.context("no patch for this install")?;
        adb.become_root().await?;
        self.stop(adb).await?;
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
        if install.read(adb).await? != Some(want) {
            bail!("the game files could not be changed");
        }
        tracing::info!("{} is now {want:?}", patch.library);
        Ok(())
    }
}

impl Install<'_> {
    async fn read(&self, adb: &Adb) -> Result<Option<Side>> {
        let Some(patch) = self.patch else {
            return Ok(None);
        };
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
}
