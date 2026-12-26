use crate::config::Config;
use crate::emulator::adb::Adb;
use anyhow::{Result, bail};

const FILE: &str = "/system/etc/hosts";
const SCRATCH: &str = "/data/local/tmp/legends_hosts";

pub struct Hosts {
    domain: String,
    lines: Vec<String>,
}

impl Hosts {
    pub fn new(config: &Config) -> Self {
        let own = config.server.public_address;
        let address = config.friends.join.unwrap_or(own);
        let hosts = config.hosts();
        let mut lines: Vec<String> = hosts.iter().map(|h| format!("{address} {h}")).collect();
        lines.sort();
        Self {
            domain: config.client.domain.clone(),
            lines,
        }
    }

    pub async fn redirect(&self, adb: &Adb) -> Result<bool> {
        self.write(adb, &self.lines).await
    }

    pub async fn restore(&self, adb: &Adb) -> Result<bool> {
        self.write(adb, &[]).await
    }

    async fn read(&self, adb: &Adb) -> Result<Vec<String>> {
        let text = adb.shell(&format!("cat {FILE}")).await?;
        let ours = text.lines().filter(|l| l.contains(&self.domain));
        let mut lines: Vec<String> = ours.map(|l| l.trim().into()).collect();
        lines.sort();
        Ok(lines)
    }

    async fn write(&self, adb: &Adb, lines: &[String]) -> Result<bool> {
        if self.read(adb).await? == lines {
            return Ok(false);
        }
        adb.become_root().await?;
        let add: String = lines
            .iter()
            .map(|line| format!("echo '{line}' >> {SCRATCH}; "))
            .collect();
        adb.shell(&format!(
            "mount -o remount,rw / 2>/dev/null || mount -o remount,rw /system; \
             grep -vF '{}' {FILE} > {SCRATCH}; {add}\
             [ -s {SCRATCH} ] && cat {SCRATCH} > {FILE}; rm -f {SCRATCH}",
            self.domain
        ))
        .await?;
        if self.read(adb).await? != lines {
            bail!("{FILE} is read-only, allow a writable system disk in the emulator settings");
        }
        Ok(true)
    }
}
