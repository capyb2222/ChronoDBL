use crate::data::unity;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

type Table = HashMap<i32, String>;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Texts {
    #[serde(rename = "CHARACTER-NAME")]
    pub characters: Table,
    #[serde(rename = "CHARACTER-STATNAME")]
    pub forms: Table,
    #[serde(rename = "ITEM-EQUIPMENT-NAME")]
    pub equips: Table,
    #[serde(rename = "GASHA-SERIES-NAME")]
    pub banners: Table,
    #[serde(rename = "ITEM-GASTICKET-NAME")]
    pub tickets: Table,
    #[serde(rename = "SUPPORT-NAME")]
    pub supporters: Table,
    #[serde(rename = "SUPPORT-STATNAME")]
    pub support_forms: Table,
}

impl Texts {
    pub fn read(asset: &[u8]) -> Result<Self> {
        let table = |name: &str| {
            unity::table(asset, name).with_context(|| format!("the game has no texts for {name}"))
        };
        Ok(Self {
            characters: table("CHARACTER-NAME")?,
            forms: table("CHARACTER-STATNAME")?,
            equips: table("ITEM-EQUIPMENT-NAME")?,
            banners: table("GASHA-SERIES-NAME")?,
            tickets: table("ITEM-GASTICKET-NAME")?,
            supporters: table("SUPPORT-NAME")?,
            support_forms: table("SUPPORT-STATNAME")?,
        })
    }

    pub fn load(path: &Path) -> Self {
        let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
        read.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
            .unwrap_or_else(|e| {
                tracing::warn!("no names from {}: {e}", path.display());
                Self::default()
            })
    }
}

pub fn clean(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if tag => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn fold(s: &str) -> String {
    s.trim()
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            'é' => 'e',
            c => c,
        })
        .collect()
}

pub fn matches(name: &str, query: &str) -> bool {
    let name = fold(name);
    fold(query)
        .split_whitespace()
        .all(|w| match w.strip_prefix("ssj") {
            Some(n) => name.contains(format!("super saiyan {n}").trim_end()),
            None => name.contains(w),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_case_accents_and_knows_ssj() {
        assert!(matches("Super Saiyan 4 Goku", "ssj4 goku"));
        assert!(matches("Super Saiyan Rosé Goku Black", "ROSE black"));
        assert!(!matches("Super Saiyan 3 Goku", "ssj4 goku"));
        assert_eq!(clean("\u{1}<size=28>Big\r\nNews</size> "), "Big News");
        assert_eq!(fold(" I\u{2019}m an Elite "), "i'm an elite");
    }
}
