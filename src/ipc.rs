//! Line-based Unix socket protocol between `cornerclip toggle|clear` and the daemon.

use anyhow::{Context, anyhow, bail};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Clear,
}

impl Command {
    fn wire(self) -> &'static str {
        match self {
            Command::Toggle => "toggle",
            Command::Clear => "clear",
        }
    }

    fn parse(s: &str) -> Option<Command> {
        match s.trim() {
            "toggle" => Some(Command::Toggle),
            "clear" => Some(Command::Clear),
            _ => None,
        }
    }
}

pub fn serve(path: &Path, tx: Sender<Command>) -> anyhow::Result<JoinHandle<()>> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            bail!("{} ({})", crate::i18n::current().already_running, path.display());
        }
        std::fs::remove_file(path)
            .with_context(|| format!("removing stale socket {}", path.display()))?;
    }
    let listener =
        UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
    Ok(std::thread::Builder::new().name("ipc".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            handle(stream, &tx);
        }
    })?)
}

fn handle(stream: UnixStream, tx: &Sender<Command>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut line = String::new();
    if BufReader::new(&stream).read_line(&mut line).is_err() {
        return;
    }
    let reply = match Command::parse(&line) {
        Some(cmd) if tx.send(cmd).is_ok() => "ok\n",
        _ => "error\n",
    };
    let _ = (&stream).write_all(reply.as_bytes());
}

pub fn send(path: &Path, cmd: Command) -> anyhow::Result<()> {
    let stream = UnixStream::connect(path).map_err(|_| {
        anyhow!(crate::i18n::current().not_running)
    })?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    (&stream).write_all(format!("{}\n", cmd.wire()).as_bytes())?;
    let mut reply = String::new();
    BufReader::new(&stream).read_line(&mut reply)?;
    if reply.trim() != "ok" {
        bail!("daemon rejected command {:?}", cmd.wire());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn toggle_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.sock");
        let (tx, rx) = mpsc::channel();
        serve(&p, tx).unwrap();
        send(&p, Command::Toggle).unwrap();
        send(&p, Command::Clear).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Command::Toggle);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Command::Clear);
    }

    #[test]
    fn stale_socket_is_replaced() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.sock");
        drop(std::os::unix::net::UnixListener::bind(&p).unwrap());
        assert!(p.exists());
        let (tx, rx) = mpsc::channel();
        serve(&p, tx).unwrap();
        send(&p, Command::Toggle).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Command::Toggle);
    }

    #[test]
    fn second_daemon_refused() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.sock");
        let (tx, _rx) = mpsc::channel();
        serve(&p, tx.clone()).unwrap();
        let err = serve(&p, tx).unwrap_err();
        assert!(err.to_string().contains(crate::i18n::current().already_running), "{err}");
    }

    #[test]
    fn toggle_without_daemon_errors_cleanly() {
        let d = tempfile::tempdir().unwrap();
        let err = send(&d.path().join("none.sock"), Command::Toggle).unwrap_err();
        assert!(err.to_string().contains(crate::i18n::current().not_running), "{err}");
    }

    #[test]
    fn unknown_command_is_rejected_without_crash() {
        use std::io::{BufRead, BufReader, Write};
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.sock");
        let (tx, rx) = mpsc::channel();
        serve(&p, tx).unwrap();
        let mut s = std::os::unix::net::UnixStream::connect(&p).unwrap();
        s.write_all(b"bogus\n").unwrap();
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line).unwrap();
        assert_eq!(line, "error\n");
        send(&p, Command::Toggle).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Command::Toggle);
    }
}
