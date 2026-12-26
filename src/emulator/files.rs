use crate::config::{Config, Files as Settings};
use crate::data::import::{Index, Source};
use crate::emulator::adb::Adb;
use anyhow::Result;

const KEY: usize = 32;
const IV: usize = 16;

pub struct Files {
    folder: String,
    version: i32,
    settings: Settings,
}

impl Files {
    pub fn new(config: &Config) -> Self {
        Self {
            folder: format!("/sdcard/Android/data/{}/files", config.emulator.package),
            version: config.client.master_version,
            settings: config.emulator.files.clone(),
        }
    }

    async fn read(&self, adb: &Adb, file: &str) -> Result<Vec<u8>> {
        let script = format!("cat '{}/{file}' 2>/dev/null", self.folder);
        adb.bytes(&script).await
    }

    async fn part(&self, adb: &Adb, at: u64, size: usize) -> Result<Vec<u8>> {
        let script = format!(
            "dd if='{}/{}' bs=1 skip={at} count={size} 2>/dev/null",
            self.folder, self.settings.metadata
        );
        adb.bytes(&script).await
    }

    pub async fn source(&self, adb: &Adb) -> Result<Option<Source>> {
        let index = Index::parse(&self.read(adb, &self.settings.index).await?);
        let Some(index) = index.filter(|i| i.version() == Some(self.version)) else {
            return Ok(None);
        };
        let mut groups = Vec::new();
        for (name, file) in &self.settings.groups {
            let group = self.read(adb, file).await?;
            if index.size(name) != Some(group.len()) {
                return Ok(None);
            }
            groups.push(group);
        }
        let names = self.read(adb, &self.settings.names).await?;
        Ok(Some(Source {
            groups,
            names: Some(names).filter(|n| !n.is_empty()),
            key: self.part(adb, self.settings.key, KEY).await?,
            iv: self.part(adb, self.settings.iv, IV).await?,
        }))
    }
}
