//! Wayland clipboard thread: watches the selection via data-control and serves our own offers.
//!
//! Supports `ext-data-control-v1` (preferred) and `zwlr-data-control-v1` (fallback). Both
//! protocols have the same shape; `protocol!` generates the glue for each.

pub mod policy;
#[macro_use]
mod protocol;
mod ext;
mod wlr;

use crate::capture::{self, ReadPlan};
use crate::model::Content;
use anyhow::{Context, bail};
use policy::{OWN_MARKER_MIME, Policy, Reown};
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::pipe::{PipeFlags, pipe_with};
use std::collections::HashMap;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};

const READ_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum ClipEvent {
    Copied(Content),
    /// The selection became empty (source app quit); the daemon should re-offer its latest entry.
    Cleared,
}

#[derive(Debug)]
pub enum ClipCommand {
    Offer(Content),
}

/// Sends commands to the clipboard thread and wakes its poll loop.
#[derive(Clone)]
pub struct Commander {
    tx: mpsc::Sender<ClipCommand>,
    wake: std::sync::Arc<OwnedFd>,
}

impl Commander {
    pub fn send(&self, cmd: ClipCommand) -> anyhow::Result<()> {
        self.tx.send(cmd).context("clipboard thread is gone")?;
        rustix::io::write(self.wake.as_fd(), &[1]).context("waking clipboard thread")?;
        Ok(())
    }
}

/// Protocol-independent handles, one variant per protocol.
pub(crate) enum Manager {
    Ext(ext::Manager),
    Wlr(wlr::Manager),
}
pub(crate) enum Device {
    Ext(ext::Device),
    Wlr(wlr::Device),
}
pub(crate) enum Offer {
    Ext(ext::Offer),
    Wlr(wlr::Offer),
}
pub(crate) enum Source {
    Ext(ext::Source),
    Wlr(wlr::Source),
}

impl Offer {
    fn receive(&self, mime: &str, fd: std::os::fd::BorrowedFd<'_>) {
        match self {
            Offer::Ext(o) => o.receive(mime.into(), fd),
            Offer::Wlr(o) => o.receive(mime.into(), fd),
        }
    }
    fn destroy(&self) {
        match self {
            Offer::Ext(o) => o.destroy(),
            Offer::Wlr(o) => o.destroy(),
        }
    }
}

impl Source {
    fn id(&self) -> ObjectId {
        use wayland_client::Proxy;
        match self {
            Source::Ext(s) => s.id(),
            Source::Wlr(s) => s.id(),
        }
    }
    fn offer(&self, mime: &str) {
        match self {
            Source::Ext(s) => s.offer(mime.into()),
            Source::Wlr(s) => s.offer(mime.into()),
        }
    }
    fn destroy(&self) {
        match self {
            Source::Ext(s) => s.destroy(),
            Source::Wlr(s) => s.destroy(),
        }
    }
}

pub(crate) struct State {
    offers: HashMap<ObjectId, (Offer, Vec<String>)>,
    /// `Some(x)` when a selection event arrived since the last loop iteration.
    selection: Option<Option<ObjectId>>,
    own: Option<(Source, Content)>,
    finished: bool,
}

impl State {
    pub(crate) fn offer_created(&mut self, id: ObjectId, offer: Offer) {
        self.offers.insert(id, (offer, Vec::new()));
    }
    pub(crate) fn offer_mime(&mut self, id: &ObjectId, mime: String) {
        if let Some((_, mimes)) = self.offers.get_mut(id) {
            mimes.push(mime);
        }
    }
    pub(crate) fn selection(&mut self, id: Option<ObjectId>) {
        self.selection = Some(id);
    }
    pub(crate) fn send(&mut self, source: &ObjectId, mime: String, fd: OwnedFd) {
        let Some((s, content)) = &self.own else { return };
        if &s.id() != source {
            return;
        }
        let bytes = content.bytes_for(&mime).unwrap_or_default();
        // Write off-thread: a slow reader must not stall the Wayland loop.
        std::thread::spawn(move || {
            let mut f = std::fs::File::from(fd);
            let _ = f.write_all(&bytes);
        });
    }
    pub(crate) fn cancelled(&mut self, source: &ObjectId) {
        if self.own.as_ref().is_some_and(|(s, _)| &s.id() == source)
            && let Some((s, _)) = self.own.take()
        {
            s.destroy();
        }
    }
    pub(crate) fn finished(&mut self) {
        self.finished = true;
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: wayland_client::protocol::wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Start the clipboard thread.
pub fn spawn(max_bytes: usize) -> anyhow::Result<(Commander, mpsc::Receiver<ClipEvent>)> {
    let conn = Connection::connect_to_env().context("cannot connect to the Wayland display")?;
    let (globals, queue) = registry_queue_init::<State>(&conn).context("Wayland registry")?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=1, ()).context("no wl_seat")?;
    let (manager, device) = if let Ok(m) = globals.bind::<ext::Manager, _, _>(&qh, 1..=1, ()) {
        let d = m.get_data_device(&seat, &qh, ());
        (Manager::Ext(m), Device::Ext(d))
    } else if let Ok(m) = globals.bind::<wlr::Manager, _, _>(&qh, 1..=2, ()) {
        let d = m.get_data_device(&seat, &qh, ());
        (Manager::Wlr(m), Device::Wlr(d))
    } else {
        bail!(
            "the compositor does not support data-control (ext-data-control-v1 or \
             zwlr-data-control-v1); GNOME is not supported"
        );
    };

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (ev_tx, ev_rx) = mpsc::channel();
    let (wake_rd, wake_wr) = pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK)?;
    let commander = Commander { tx: cmd_tx, wake: std::sync::Arc::new(wake_wr) };

    std::thread::Builder::new().name("clipboard".into()).spawn(move || {
        let mut l = Loop {
            conn,
            queue,
            manager,
            device,
            state: State { offers: HashMap::new(), selection: None, own: None, finished: false },
            policy: Policy::default(),
            max_bytes,
            cmd_rx,
            ev_tx,
            wake_rd,
        };
        if let Err(e) = l.run() {
            // Without this thread nothing is recorded any more; exit so systemd restarts us
            // (Restart=on-failure) instead of running blind.
            tracing::error!("clipboard thread stopped: {e:#}");
            std::process::exit(1);
        }
    })?;
    Ok((commander, ev_rx))
}

struct Loop {
    conn: Connection,
    queue: EventQueue<State>,
    manager: Manager,
    device: Device,
    state: State,
    policy: Policy,
    max_bytes: usize,
    cmd_rx: mpsc::Receiver<ClipCommand>,
    ev_tx: mpsc::Sender<ClipEvent>,
    wake_rd: OwnedFd,
}

impl Loop {
    fn run(&mut self) -> anyhow::Result<()> {
        loop {
            self.queue.dispatch_pending(&mut self.state)?;
            if self.state.finished {
                bail!("data-control device finished (seat removed)");
            }
            if let Some(sel) = self.state.selection.take()
                && let Err(e) = self.on_selection(sel)
            {
                // One unreadable offer must not stop clipboard tracking.
                tracing::warn!("skipping clipboard item: {e:#}");
            }
            let mut drain = [0u8; 64];
            while matches!(rustix::io::read(&self.wake_rd, &mut drain), Ok(n) if n > 0) {}
            while let Ok(ClipCommand::Offer(c)) = self.cmd_rx.try_recv() {
                self.offer(c);
            }
            self.queue.flush()?;

            let Some(guard) = self.queue.prepare_read() else { continue };
            let wl_fd = guard.connection_fd();
            let (wl_ready, _) = {
                let mut fds = [
                    PollFd::new(&wl_fd, PollFlags::IN),
                    PollFd::new(&self.wake_rd, PollFlags::IN),
                ];
                match rustix::event::poll(&mut fds, None) {
                    Ok(_) => {}
                    Err(rustix::io::Errno::INTR) => continue,
                    Err(e) => return Err(e.into()),
                }
                (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
            };
            if wl_ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }

    fn on_selection(&mut self, sel: Option<ObjectId>) -> anyhow::Result<()> {
        // Offers other than the current selection are never needed again.
        let keep = sel.clone();
        let stale: Vec<ObjectId> =
            self.state.offers.keys().filter(|k| Some(*k) != keep.as_ref()).cloned().collect();
        for k in stale {
            if let Some((o, _)) = self.state.offers.remove(&k) {
                o.destroy();
            }
        }
        let Some(id) = sel else {
            tracing::debug!("selection cleared");
            if self.policy.on_cleared() == Reown::Latest {
                let _ = self.ev_tx.send(ClipEvent::Cleared);
            }
            return Ok(());
        };
        let Some((offer, mimes)) = self.state.offers.get(&id) else { return Ok(()) };
        tracing::debug!(?mimes, "new selection");
        if policy::is_own(mimes) {
            return Ok(());
        }
        self.policy.on_foreign();
        if capture::needs_password_check(mimes) {
            let hint = self.read(offer, capture::PASSWORD_HINT_MIME)?;
            if capture::hint_blocks(hint.as_deref()) {
                tracing::debug!("skipping secret clipboard item");
                return Ok(());
            }
        }
        let plan = capture::plan(mimes);
        tracing::debug!(?plan, "read plan");
        let (primary_mime, html_mime) = match &plan {
            ReadPlan::Skip => return Ok(()),
            ReadPlan::Text { plain, html } => (plain.clone(), html.clone()),
            ReadPlan::Image { mime } | ReadPlan::Files { mime } => (mime.clone(), None),
        };
        let Some(primary) = self.read(offer, &primary_mime)? else { return Ok(()) };
        let html = match html_mime {
            Some(m) => self.read(offer, &m)?,
            None => None,
        };
        if let Some(c) = capture::build(&plan, primary, html, self.max_bytes) {
            self.policy.on_stored();
            let _ = self.ev_tx.send(ClipEvent::Copied(c));
        }
        Ok(())
    }

    /// Read one MIME type of an offer. `None` on timeout or when it exceeds `max_bytes`.
    fn read(&self, offer: &Offer, mime: &str) -> anyhow::Result<Option<Vec<u8>>> {
        let (rd, wr) = pipe_with(PipeFlags::CLOEXEC)?;
        offer.receive(mime, wr.as_fd());
        self.conn.flush()?;
        drop(wr);
        let deadline = Instant::now() + READ_TIMEOUT;
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                tracing::warn!("timed out reading {mime}");
                return Ok(None);
            }
            let ts = Timespec { tv_sec: left.as_secs() as _, tv_nsec: left.subsec_nanos() as _ };
            let mut fds = [PollFd::new(&rd, PollFlags::IN)];
            match rustix::event::poll(&mut fds, Some(&ts)) {
                Ok(0) => continue,
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
            }
            match rustix::io::read(&rd, &mut buf) {
                Ok(0) => return Ok(Some(out)),
                Ok(n) => {
                    out.extend_from_slice(&buf[..n]);
                    if out.len() > self.max_bytes {
                        tracing::debug!("{mime} exceeds size limit, skipped");
                        return Ok(None);
                    }
                }
                Err(rustix::io::Errno::INTR) | Err(rustix::io::Errno::AGAIN) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn offer(&mut self, content: Content) {
        let qh = self.queue.handle();
        let source = match &self.manager {
            Manager::Ext(m) => Source::Ext(m.create_data_source(&qh, ())),
            Manager::Wlr(m) => Source::Wlr(m.create_data_source(&qh, ())),
        };
        for m in content.offer_mimes() {
            source.offer(&m);
        }
        source.offer(OWN_MARKER_MIME);
        match (&self.device, &source) {
            (Device::Ext(d), Source::Ext(s)) => d.set_selection(Some(s)),
            (Device::Wlr(d), Source::Wlr(s)) => d.set_selection(Some(s)),
            _ => unreachable!("device and source always come from the same protocol"),
        }
        if let Some((old, _)) = self.state.own.replace((source, content)) {
            old.destroy();
        }
    }
}
