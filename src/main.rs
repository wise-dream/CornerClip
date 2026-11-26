mod capture;
mod clipboard;
mod config;
mod daemon;
mod i18n;
mod ipc;
mod model;
mod paste;
mod store;
mod theme;
mod ui;

use std::process::ExitCode;

const USAGE: &str = "usage: cornerclip <daemon|toggle|clear>";

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("daemon") => daemon::run(config::Config::load_or_default()),
        Some("toggle") => ipc::send(&config::socket_path(), ipc::Command::Toggle),
        Some("clear") => ipc::send(&config::socket_path(), ipc::Command::Clear),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cornerclip: {e:#}");
            ExitCode::from(1)
        }
    }
}
