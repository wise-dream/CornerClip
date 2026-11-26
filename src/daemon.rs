//! Wires the clipboard thread, IPC socket and signals into the UI.

use crate::clipboard::{self, ClipEvent};
use crate::config::{Config, data_dir, socket_path};
use crate::ipc::{self, Command};
use crate::store::Store;
use crate::ui::panel::{self, App, External};
use anyhow::Context;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use std::sync::mpsc;

pub fn run(cfg: Config) -> anyhow::Result<()> {
    let sock = socket_path();
    let (ipc_tx, ipc_rx) = mpsc::channel();
    ipc::serve(&sock, ipc_tx)?;
    install_signal_handlers(sock.clone())?;

    let store = Store::open(&data_dir(), cfg.history_limit).context("opening history")?;
    let (clip, clip_rx) = clipboard::spawn(cfg.max_item_bytes)?;
    let (ext_tx, ext_rx) = unbounded();

    forward(ext_tx.clone(), clip_rx, |ev| match ev {
        ClipEvent::Copied(c) => External::Copied(c),
        ClipEvent::Cleared => External::Cleared,
    });
    forward(ext_tx, ipc_rx, |cmd| match cmd {
        Command::Toggle => External::Toggle,
        Command::Clear => External::Clear,
    });

    tracing::info!("cornerclip daemon started, socket {}", sock.display());
    panel::run(App::new(cfg, store, clip), ext_rx)
}

fn forward<T: Send + 'static>(
    tx: UnboundedSender<External>,
    rx: mpsc::Receiver<T>,
    map: fn(T) -> External,
) {
    std::thread::spawn(move || {
        for item in rx {
            if tx.unbounded_send(map(item)).is_err() {
                break;
            }
        }
    });
}

fn install_signal_handlers(sock: std::path::PathBuf) -> anyhow::Result<()> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    let mut signals = signal_hook::iterator::Signals::new([SIGTERM, SIGINT])?;
    std::thread::spawn(move || {
        if signals.forever().next().is_some() {
            let _ = std::fs::remove_file(&sock);
            std::process::exit(0);
        }
    });
    Ok(())
}
