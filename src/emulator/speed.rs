use crate::config::{Clock, Config};
use crate::emulator::adb::Adb;
use crate::hex;
use anyhow::{Result, bail};

pub const NORMAL: f32 = 1.0;
const CLOSED: &str = "open the game first";

pub struct Speed {
    package: String,
    clocks: Vec<Clock>,
}

#[derive(Clone)]
pub struct Running {
    process: String,
    address: u64,
}

fn base(maps: &str, library: &str) -> Option<u64> {
    let mut start = None;
    for line in maps.lines().filter(|l| l.trim_end().ends_with(library)) {
        let mut parts = line.split_whitespace();
        let (range, access, offset) = (parts.next()?, parts.next()?, parts.next()?);
        if offset.trim_start_matches('0').is_empty() {
            start = u64::from_str_radix(range.split_once('-')?.0, 16).ok();
        }
        if access.contains('x') {
            return start;
        }
    }
    None
}

async fn read<const N: usize>(adb: &Adb, process: &str, address: u64) -> Result<Option<[u8; N]>> {
    let script =
        format!("dd if=/proc/{process}/mem bs=1 skip={address} count={N} 2>/dev/null | xxd -p");
    let bytes = hex::decode(&adb.shell(&script).await?);
    Ok(bytes.and_then(|b| b.try_into().ok()))
}

impl Speed {
    pub fn new(config: &Config) -> Self {
        Self {
            package: config.emulator.package.clone(),
            clocks: config.emulator.speed.clocks.clone(),
        }
    }

    pub async fn find(&self, adb: &Adb) -> Result<Running> {
        adb.become_root().await?;
        let script = format!("pidof -s {} || true", self.package);
        let process = adb.shell(&script).await?;
        if process.is_empty() {
            bail!(CLOSED);
        }
        let maps = adb.shell(&format!("cat /proc/{process}/maps")).await?;
        let loaded = self
            .clocks
            .iter()
            .find_map(|c| Some((c, base(&maps, &c.library)?)));
        let Some((clock, base)) = loaded else {
            let file = |c: &Clock| c.library.rsplit('/').next().map(|f| maps.contains(f));
            if self.clocks.iter().any(|c| file(c) == Some(true)) {
                bail!("not possible in this game build");
            }
            bail!(CLOSED);
        };
        let manager = read(adb, &process, base + clock.manager).await?;
        let manager = manager.map_or(0, u64::from_le_bytes);
        if manager == 0 {
            bail!("wait until the game has started");
        }
        Ok(Running {
            process,
            address: manager + clock.scale,
        })
    }
}

impl Running {
    pub async fn get(&self, adb: &Adb) -> Result<Option<f32>> {
        let bytes = read(adb, &self.process, self.address).await?;
        Ok(bytes.map(f32::from_le_bytes))
    }

    pub async fn set(&self, adb: &Adb, speed: f32) -> Result<()> {
        let script = format!(
            "printf '{}' | dd of=/proc/{}/mem bs=1 seek={} conv=notrunc 2>/dev/null",
            hex::escape(&speed.to_le_bytes()),
            self.process,
            self.address
        );
        adb.shell(&script).await?;
        if self.get(adb).await? != Some(speed) {
            bail!("the game did not take the new speed");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loaded_library_is_found_and_not_the_plain_copy() {
        let maps = "\
77c21a591000-77c21bf1e000 r--p 00000000 08:23 17 /data/app/x/lib/x86_64/libunity.so
77c3a3c80000-77c3a42a0000 r--p 00000000 08:23 17 /data/app/x/lib/x86_64/libunity.so
77c3a42a3000-77c3a55a3000 r-xp 0061f000 08:23 17 /data/app/x/lib/x86_64/libunity.so
77c3a5600000-77c3a5619000 rw-p 01974000 08:23 17 /data/app/x/lib/x86_64/libunity.so";
        assert_eq!(base(maps, "lib/x86_64/libunity.so"), Some(0x77c3_a3c8_0000));
        assert_eq!(base(maps, "lib/arm64/libunity.so"), None);
    }
}
