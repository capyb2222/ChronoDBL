use crate::data::master::{TABLES, VERSION};
use crate::data::text::Texts;
use crate::data::unity;
use aes::Aes256;
use anyhow::{Context, Result, anyhow, bail};
use cbc::Decryptor;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::Path;

#[derive(Deserialize)]
struct Stamp {
    #[serde(rename = "version_")]
    version: i32,
    #[serde(rename = "size_")]
    size: usize,
}

#[derive(Deserialize)]
pub struct Index {
    #[serde(rename = "data_")]
    groups: HashMap<String, Stamp>,
}

impl Index {
    pub fn parse(file: &[u8]) -> Option<Self> {
        let plain: Vec<u8> = file.iter().map(|b| !b).collect();
        serde_json::from_slice(&plain).ok()
    }

    pub fn version(&self) -> Option<i32> {
        Some(self.groups.get("masterversion_")?.version)
    }

    pub fn size(&self, group: &str) -> Option<usize> {
        Some(self.groups.get(&format!("{group}group_"))?.size)
    }
}

pub struct Source {
    pub groups: Vec<Vec<u8>>,
    pub names: Option<Vec<u8>>,
    pub key: Vec<u8>,
    pub iv: Vec<u8>,
}

#[derive(Deserialize)]
struct Group<'a> {
    #[serde(rename = "data_", borrow)]
    tables: HashMap<String, &'a RawValue>,
}

#[derive(Deserialize)]
struct Table<'a> {
    #[serde(rename = "data_", borrow)]
    rows: &'a RawValue,
}

fn write(dir: &Path, name: &str, content: &[u8]) -> Result<()> {
    let path = dir.join(name);
    let partial = path.with_extension("tmp");
    std::fs::write(&partial, content).with_context(|| format!("writing {}", path.display()))?;
    std::fs::rename(partial, path)?;
    Ok(())
}

impl Source {
    fn open(&self, group: &[u8]) -> Result<String> {
        let cipher = Decryptor::<Aes256>::new_from_slices(&self.key, &self.iv)?;
        let packed = cipher
            .decrypt_padded_vec::<Pkcs7>(group)
            .map_err(|_| anyhow!("the key does not fit"))?;
        let mut text = String::new();
        GzDecoder::new(packed.as_slice()).read_to_string(&mut text)?;
        Ok(text)
    }

    pub fn save(&self, dir: &Path, version: i32) -> Result<()> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let mut missing = BTreeSet::from(TABLES);
        for group in &self.groups {
            let text = self.open(group)?;
            let group: Group = serde_json::from_str(&text)?;
            for (name, table) in group.tables {
                let name = name.trim_end_matches('_');
                if missing.remove(name) {
                    let table: Table = serde_json::from_str(table.get())?;
                    write(dir, &format!("{name}.json"), table.rows.get().as_bytes())?;
                }
            }
        }
        if let Some(name) = missing.first() {
            bail!("the game has no table called {name}");
        }
        match &self.names {
            Some(bundle) => {
                let texts = Texts::read(&unity::unpack(bundle)?)?;
                write(dir, "texts.json", &serde_json::to_vec(&texts)?)?;
            }
            None => tracing::warn!("the game has no English names, showing internal ones"),
        }
        write(dir, VERSION, version.to_string().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::master::Master;
    use crate::data::unity::tests::{asset, bundle};
    use crate::proto::gzip;
    use cbc::Encryptor;
    use cbc::cipher::BlockModeEncrypt;

    const KEY: [u8; 32] = [7; 32];
    const IV: [u8; 16] = [9; 16];

    fn seal(tables: &[&str]) -> Vec<u8> {
        let tables: Vec<String> = tables
            .iter()
            .map(|t| format!(r#""{t}_":{{"data_":[]}}"#))
            .collect();
        let json = format!(r#"{{"data_":{{{},"odd_":3}}}}"#, tables.join(","));
        Encryptor::<Aes256>::new(&KEY.into(), &IV.into())
            .encrypt_padded_vec::<Pkcs7>(&gzip(json.as_bytes()))
    }

    fn source(tables: &[&str]) -> Source {
        let (first, second) = tables.split_at(5);
        let names: Vec<u8> = [
            "CHARACTER-NAME",
            "CHARACTER-STATNAME",
            "ITEM-EQUIPMENT-NAME",
            "GASHA-SERIES-NAME",
            "ITEM-GASTICKET-NAME",
            "SUPPORT-NAME",
            "SUPPORT-STATNAME",
        ]
        .iter()
        .flat_map(|name| asset(name, &[(1, name)]))
        .collect();
        Source {
            groups: vec![seal(first), seal(second)],
            names: Some(bundle(&names)),
            key: KEY.into(),
            iv: IV.into(),
        }
    }

    #[test]
    fn saved_data_opens_only_for_its_own_version() {
        let dir = std::env::temp_dir().join(format!("legends-{:016x}", rand::random::<u64>()));
        assert!(Master::open(&dir, 5).unwrap().is_none());
        assert!(source(&TABLES[1..]).save(&dir, 5).is_err());
        assert!(Master::open(&dir, 5).unwrap().is_none());
        source(&TABLES).save(&dir, 5).unwrap();
        assert!(Master::open(&dir, 5).unwrap().is_some());
        assert!(Master::open(&dir, 6).unwrap().is_none());
        let texts = Texts::load(&dir.join("texts.json"));
        assert_eq!(texts.equips[&1], "ITEM-EQUIPMENT-NAME");
        let wrong = Source {
            key: vec![0; 32],
            ..source(&TABLES)
        };
        assert!(wrong.save(&dir, 5).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_index_tells_versions_and_sizes() {
        let json = br#"{"data_":{"masterversion_":{"version_":5,"size_":0,"hashBytes":[]},
            "gashagroup_":{"version_":4,"size_":812912,"hashBytes":[1]}}}"#;
        let file: Vec<u8> = json.iter().map(|b| !b).collect();
        let index = Index::parse(&file).unwrap();
        assert_eq!(index.version(), Some(5));
        assert_eq!(index.size("gasha"), Some(812912));
        assert_eq!(index.size("item"), None);
        assert!(Index::parse(b"").is_none());
    }
}
