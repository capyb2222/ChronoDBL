use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::{sleep, timeout};

const PATIENCE: Duration = Duration::from_secs(15);
const ROOT_TRIES: usize = 5;

pub struct Adb {
    program: PathBuf,
    serial: String,
}

fn runs(program: &Path) -> bool {
    std::process::Command::new(program)
        .arg("version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

impl Adb {
    pub fn find(programs: &[PathBuf], serial: &str) -> Option<Self> {
        Some(Self {
            program: programs.iter().find(|p| runs(p))?.clone(),
            serial: serial.into(),
        })
    }

    async fn output(&self, args: &[&str]) -> Result<Vec<u8>> {
        let run = Command::new(&self.program)
            .args(args)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output();
        let out = timeout(PATIENCE, run)
            .await
            .context("adb did not answer")??;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr);
            bail!("adb {}: {}", args.join(" "), why.trim());
        }
        Ok(out.stdout)
    }

    async fn run(&self, args: &[&str]) -> Result<String> {
        let out = self.output(args).await?;
        Ok(String::from_utf8_lossy(&out).trim().into())
    }

    pub async fn bytes(&self, script: &str) -> Result<Vec<u8>> {
        self.output(&["-s", &self.serial, "exec-out", script]).await
    }

    pub async fn shell(&self, script: &str) -> Result<String> {
        self.run(&["-s", &self.serial, "shell", script]).await
    }

    pub async fn is_open(&self) -> bool {
        let _ = self.run(&["connect", &self.serial]).await;
        let state = self.run(&["-s", &self.serial, "get-state"]).await;
        state.is_ok_and(|s| s == "device")
    }

    pub async fn require_open(&self) -> Result<()> {
        if !self.is_open().await {
            bail!("no emulator at {}, open it first", self.serial);
        }
        Ok(())
    }

    async fn has_root(&self) -> bool {
        self.shell("id -u").await.is_ok_and(|id| id == "0")
    }

    pub async fn become_root(&self) -> Result<()> {
        if self.has_root().await {
            return Ok(());
        }
        let _ = self.run(&["-s", &self.serial, "root"]).await;
        for _ in 0..ROOT_TRIES {
            sleep(Duration::from_secs(1)).await;
            if self.is_open().await && self.has_root().await {
                return Ok(());
            }
        }
        bail!("no root access, turn on root in the emulator settings")
    }
}
