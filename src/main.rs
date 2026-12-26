mod app;
mod clock;
mod codec;
mod config;
mod console;
mod data;
mod emulator;
mod hex;
#[cfg(windows)]
mod menu;
mod net;
mod proto;
mod rules;

use anyhow::{Context, Result, bail};
use app::App;
use config::Config;
use net::server::{self, Role};
use net::tls;
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::sync::mpsc::unbounded_channel;
use tracing_subscriber::EnvFilter;

fn open_log(path: &Path) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = File::create(path).with_context(|| format!("creating {}", path.display()))?;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,legends=debug".into());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .init();
    Ok(())
}

async fn bind(config: &Config, port: u16) -> Result<TcpListener> {
    match TcpListener::bind((config.server.bind, port)).await {
        Err(e) if e.kind() == ErrorKind::AddrInUse => {
            bail!("port {port} is in use, the server is probably already open in another window")
        }
        listener => listener.with_context(|| format!("opening port {port}")),
    }
}

async fn run() -> Result<()> {
    let file = std::env::args_os()
        .nth(1)
        .map(std::path::absolute)
        .transpose()?;
    std::env::set_current_dir(config::root())?;
    let config = Config::load(&file.unwrap_or_else(|| PathBuf::from(config::FILE)))?;
    let login = bind(&config, config.server.login_port).await?;
    let game = bind(&config, config.server.game_port).await?;
    open_log(&config.paths.log)?;

    let (events, inbox) = unbounded_channel();
    let app = Arc::new(App::new(config, events)?);
    let tls = tls::acceptor(&app.config.client.domain)?;
    tokio::spawn(server::serve(app.clone(), Role::Login, tls.clone(), login));
    tokio::spawn(server::serve(app.clone(), Role::Game, tls, game));
    tokio::spawn(emulator::watch(app.clone()));
    tokio::spawn(emulator::hold_speed(app.clone()));
    #[cfg(windows)]
    menu::start(app.clone())?;
    tracing::info!("server ready");
    let done = console::run(app.clone(), inbox).await;
    if let Some(emulator) = &app.emulator {
        emulator.release().await;
    }
    done
}

#[tokio::main]
async fn main() {
    let code = match run().await {
        Ok(()) => 0,
        Err(e) => {
            console::fatal(&e);
            1
        }
    };
    std::process::exit(code);
}
