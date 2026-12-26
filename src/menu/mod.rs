mod key;
mod paint;
mod window;

use crate::app::App;
use anyhow::{Context, Result};
use key::Key;
use std::sync::Arc;
use tokio::runtime::Handle;

pub fn start(app: Arc<App>) -> Result<()> {
    if app.emulator.is_none() {
        return Ok(());
    }
    let key = Key::parse(&app.config.emulator.speed.key).context("[emulator.speed]")?;
    let runtime = Handle::current();
    std::thread::spawn(move || {
        if let Err(e) = window::run(&app, &key, &runtime) {
            tracing::error!("the speed menu stopped: {e:#}");
        }
    });
    Ok(())
}
