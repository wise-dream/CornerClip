//! The panel: an iced_layershell daemon whose only surface is created on toggle and destroyed
//! on close, so nothing is drawn while hidden.

use crate::clipboard::{ClipCommand, Commander};
use crate::config::{Anchor, Config};
use crate::i18n::{self, Strings};
use crate::model::{Content, Entry, EntryId, Kind};
use crate::paste::Keyboard;
use crate::store::Store;
use crate::theme::{Palette, Rgba};
use crate::ui::state::{Action, Key, Mode, PanelState};
use crate::ui::surface::{Step, Surface};
use crate::ui::thumbs::Thumbs;
use iced::widget::{
    Column, button, column, container, image, mouse_area, row, rule, scrollable, svg, text,
};
use iced::{Border, Color, Element, Length, Padding, Subscription, Task, keyboard, window};
use iced_layershell::reexport::{
    Anchor as LsAnchor, KeyboardInteractivity, Layer, NewLayerShellSettings, OutputOption,
};
use iced_layershell::to_layer_message;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Events from other threads (clipboard, IPC, theme watcher) into the UI.
#[derive(Debug, Clone)]
pub enum External {
    Copied(Content),
    Cleared,
    Toggle,
    Clear,
}

#[to_layer_message(multi)]
#[derive(Debug, Clone)]
pub enum Message {
    External(External),
    Key(Key),
    Unfocused(window::Id),
    WindowClosed(window::Id),
    Hover(EntryId),
    StartSearch,
    Choose(EntryId),
    Delete(EntryId),
    TogglePin(EntryId),
    ClearAll,
}

type ExternalRx = iced::futures::channel::mpsc::UnboundedReceiver<External>;
static EXTERNAL: OnceLock<Mutex<Option<ExternalRx>>> = OnceLock::new();
static BOOT: OnceLock<Mutex<Option<App>>> = OnceLock::new();

const ICON_PIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M10 1l5 5-1.5 1.5-1-1L9.6 9.4l.4 3.1-1.5 1.5-3.2-3.2L1.5 14.6.4 13.5l3.8-3.8L1 6.5 2.5 5l3.1.4 2.9-2.9-1-1z"/></svg>"#;
const ICON_DELETE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M3.4 2.3L8 6.9l4.6-4.6 1.1 1.1L9.1 8l4.6 4.6-1.1 1.1L8 9.1l-4.6 4.6-1.1-1.1L6.9 8 2.3 3.4z"/></svg>"#;
const ICON_CLEAR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M6 1h4v1h4v2H2V2h4zM3 5h10l-1 10H4zm3 2v6h1.5V7zm2.5 0v6H10V7z"/></svg>"#;
const ICON_FILE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M3 1h6l4 4v10H3zm6 1v4h3z"/></svg>"#;

const SCROLL_ID: &str = "cornerclip-list";
const ICON_PADDING: f32 = 4.0;
/// Break at words, or inside a word when it does not fit (tokens, URLs, base64).
const WRAP: iced::widget::text::Wrapping = iced::widget::text::Wrapping::WordOrGlyph;
/// Gap between the list and its scrollbar.
const SCROLLBAR_GAP: f32 = 8.0;

pub struct App {
    cfg: Config,
    store: Store,
    clip: Commander,
    palette: Palette,
    strings: &'static Strings,
    panel: PanelState,
    surface: Surface<window::Id>,
    thumbs: Thumbs,
    /// Virtual keyboard for auto-paste; `None` until it could be created.
    keyboard: Option<Arc<Keyboard>>,
    keyboard_warned: bool,
    /// An entry was picked: paste once the surface is really gone.
    paste_pending: bool,
}

fn color(c: Rgba) -> Color {
    Color { r: c.r, g: c.g, b: c.b, a: c.a }
}

impl App {
    pub fn new(cfg: Config, mut store: Store, clip: Commander) -> App {
        store.set_thumbnail_size(cfg.thumbnail_size);
        let palette = Palette::resolve(&cfg.colors);
        let mut app = App {
            cfg,
            store,
            clip,
            palette,
            strings: i18n::current(),
            panel: PanelState::default(),
            surface: Surface::None,
            thumbs: Thumbs::default(),
            keyboard: None,
            keyboard_warned: false,
            paste_pending: false,
        };
        app.ensure_keyboard();
        app
    }

    /// Create the virtual keyboard if auto-paste is on and it does not exist yet. Retried on
    /// every open, so fixing /dev/uinput permissions needs no daemon restart.
    fn ensure_keyboard(&mut self) {
        if self.keyboard.is_some() || self.cfg.paste_keys.is_none() {
            return;
        }
        match Keyboard::create() {
            Ok(k) => self.keyboard = Some(Arc::new(k)),
            Err(e) if !self.keyboard_warned => {
                self.keyboard_warned = true;
                tracing::warn!("auto-paste unavailable: {e:#}");
            }
            Err(e) => tracing::debug!("auto-paste unavailable: {e:#}"),
        }
    }

    /// Press the paste combo after `paste_delay_ms`, off the UI thread.
    fn paste(&self) {
        let (Some(kb), Some(combo)) = (self.keyboard.clone(), self.cfg.paste_keys.clone()) else {
            return;
        };
        let delay = Duration::from_millis(self.cfg.paste_delay_ms);
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            if let Err(e) = kb.press(&combo) {
                tracing::warn!("auto-paste: {e:#}");
            }
        });
    }

    /// Re-read the config so edits apply on the next open. A broken file keeps the old settings.
    fn reload_config(&mut self) {
        match Config::load() {
            Ok(cfg) => {
                self.store.set_thumbnail_size(cfg.thumbnail_size);
                if let Err(e) = self.store.set_history_limit(cfg.history_limit) {
                    tracing::warn!("applying history_limit: {e:#}");
                }
                self.palette = Palette::resolve(&cfg.colors);
                self.cfg = cfg;
            }
            Err(e) => tracing::warn!("config not reloaded, keeping previous settings: {e:#}"),
        }
    }

    fn refresh(&mut self) {
        match self.store.list() {
            Ok(entries) => {
                self.thumbs.prepare(entries.iter().filter_map(|e| e.thumb_path.as_deref()));
                self.panel.set_entries(entries);
            }
            Err(e) => tracing::warn!("listing history: {e:#}"),
        }
    }

    fn ls_anchor(&self) -> LsAnchor {
        match self.cfg.anchor {
            Anchor::TopLeft => LsAnchor::Top | LsAnchor::Left,
            Anchor::TopRight => LsAnchor::Top | LsAnchor::Right,
            Anchor::BottomLeft => LsAnchor::Bottom | LsAnchor::Left,
            Anchor::BottomRight => LsAnchor::Bottom | LsAnchor::Right,
        }
    }

    /// Full surface size: the panel plus the background-filled margin.
    fn shown_size(&self) -> (u32, u32) {
        let m = self.cfg.margin.max(0) as u32;
        (self.cfg.width + m, self.cfg.height + m)
    }

    fn layer_settings(&self) -> NewLayerShellSettings {
        // Flush with the screen edges; the margin is filled with the panel background instead.
        let margin = (0, 0, 0, 0);
        NewLayerShellSettings {
            size: Some(self.shown_size()),
            layer: Layer::Overlay,
            anchor: self.ls_anchor(),
            // 0: keep clear of panels' exclusive zones, reserve nothing ourselves.
            exclusive_zone: Some(0),
            margin: Some(margin),
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            output_option: OutputOption::Active,
            events_transparent: false,
            namespace: Some("cornerclip".into()),
        }
    }

    fn toggle(&mut self) -> Task<Message> {
        if !self.surface.is_visible() {
            self.reload_config();
            self.ensure_keyboard();
            self.paste_pending = false;
            self.panel.reset();
            self.refresh();
        }
        let step = self.surface.toggle();
        self.run(step)
    }

    fn close(&mut self) -> Task<Message> {
        let step = self.surface.close();
        self.run(step)
    }

    fn run(&mut self, step: Step<window::Id>) -> Task<Message> {
        match step {
            Step::Nothing => Task::none(),
            Step::Create => {
                let (id, task) = Message::layershell_open(self.layer_settings());
                self.surface.created(id);
                task
            }
            Step::Destroy(id) => Task::done(Message::RemoveWindow(id)),
        }
    }

    fn choose(&mut self, id: EntryId, paste: bool) -> Task<Message> {
        match self.store.content(id) {
            Ok(c) => {
                if let Err(e) = self.store.insert(&c) {
                    tracing::warn!("bumping entry: {e:#}");
                }
                if let Err(e) = self.clip.send(ClipCommand::Offer(c)) {
                    tracing::warn!("offering entry: {e:#}");
                }
            }
            Err(e) => {
                tracing::warn!("loading entry {id}: {e:#}");
                return self.close();
            }
        }
        self.paste_pending = paste;
        self.close()
    }

    fn toggle_pin(&mut self, id: EntryId) {
        let pinned = self.panel.entries.iter().find(|e| e.id == id).is_some_and(|e| e.pinned);
        if let Err(e) = self.store.set_pinned(id, !pinned) {
            tracing::warn!("pinning: {e:#}");
        }
        self.refresh();
    }

    fn act(&mut self, a: Action) -> Task<Message> {
        match a {
            Action::None => self.scroll_to_selected(),
            Action::Choose(id) => self.choose(id, true),
            Action::Copy(id) => self.choose(id, false),
            Action::Delete(id) => self.update(Message::Delete(id)),
            Action::TogglePin(id) => self.update(Message::TogglePin(id)),
            Action::Close => self.close(),
        }
    }

    fn scroll_to_selected(&self) -> Task<Message> {
        let n = self.panel.visible().len();
        let y = if n > 1 { self.panel.selected as f32 / (n - 1) as f32 } else { 0.0 };
        iced::widget::operation::snap_to(
            SCROLL_ID,
            scrollable::RelativeOffset { x: 0.0, y },
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if !matches!(message, Message::External(External::Copied(_))) {
            tracing::debug!(?message, surface = ?self.surface, "update");
        }
        match message {
            Message::External(ext) => match ext {
                External::Toggle => self.toggle(),
                External::Copied(c) => {
                    if let Err(e) = self.store.insert(&c) {
                        tracing::warn!("saving clipboard item: {e:#}");
                    }
                    if self.surface.is_visible() {
                        self.refresh();
                    }
                    Task::none()
                }
                External::Cleared => {
                    let latest = self.store.latest().ok().flatten();
                    if let Some(c) = latest.and_then(|id| self.store.content(id).ok()) {
                        let _ = self.clip.send(ClipCommand::Offer(c));
                    }
                    Task::none()
                }
                External::Clear => self.update(Message::ClearAll),
            },
            Message::Key(k) => {
                if !self.surface.is_visible() {
                    return Task::none();
                }
                let a = self.panel.on_key(k);
                self.act(a)
            }
            Message::Unfocused(id) => {
                let step = self.surface.unfocused(id);
                self.run(step)
            }
            Message::WindowClosed(id) => {
                self.surface.destroyed(id);
                if std::mem::take(&mut self.paste_pending) && !self.surface.is_visible() {
                    self.paste();
                }
                release_freed_memory();
                Task::none()
            }
            Message::Hover(id) => {
                self.panel.hover(id);
                Task::none()
            }
            Message::StartSearch => {
                self.panel.start_search();
                Task::none()
            }
            Message::Choose(id) => self.choose(id, true),
            Message::Delete(id) => {
                if let Err(e) = self.store.delete(id) {
                    tracing::warn!("deleting: {e:#}");
                }
                self.refresh();
                Task::none()
            }
            Message::TogglePin(id) => {
                self.toggle_pin(id);
                Task::none()
            }
            Message::ClearAll => {
                if let Err(e) = self.store.clear_unpinned() {
                    tracing::warn!("clearing: {e:#}");
                }
                self.refresh();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn icon<'a>(&self, bytes: &'static [u8], c: Rgba) -> svg::Svg<'a> {
        let c = color(c);
        svg(svg::Handle::from_memory(bytes))
            .width(self.cfg.icon_size)
            .height(self.cfg.icon_size)
            .style(move |_, _| svg::Style { color: Some(c) })
    }

    fn icon_button(
        &self,
        bytes: &'static [u8],
        tint: Rgba,
        msg: Option<Message>,
    ) -> Element<'static, Message> {
        let p = self.palette;
        let r = self.cfg.corner_radius;
        let Some(msg) = msg else {
            // Empty slot of the same size: keeps rows from jumping when the selection moves.
            let side = self.cfg.icon_size + 2.0 * ICON_PADDING;
            return iced::widget::Space::new().width(side).height(side).into();
        };
        button(self.icon(bytes, tint))
            .padding(ICON_PADDING)
            .on_press(msg)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                    .then(|| color(p.surface).into()),
                border: Border { radius: r.into(), ..Border::default() },
                ..button::Style::default()
            })
            .into()
    }

    fn entry_row<'a>(&'a self, e: &'a Entry, selected: bool) -> Element<'a, Message> {
        let p = self.palette;
        let fs = self.cfg.font_size;
        let active = selected;
        let body: Element<'a, Message> = match e.kind {
            Kind::Text => text(&e.preview).size(fs).color(color(p.text)).wrapping(WRAP).into(),
            Kind::Files => row![self.icon(ICON_FILE, p.dim_text), text(&e.preview).size(fs).color(color(p.text)).wrapping(WRAP)]
                .spacing(8)
                .align_y(iced::Alignment::Center)
                .into(),
            Kind::Image => match e.thumb_path.as_deref().and_then(|t| self.thumbs.get(t)) {
                Some(h) => image(h.clone()).into(),
                None => text(&e.preview).size(fs).color(color(p.dim_text)).into(),
            },
        };
        let mut line = row![].spacing(8).align_y(iced::Alignment::Center);
        if e.pinned {
            // Clicking the pinned marker unpins the entry.
            line = line.push(self.icon_button(ICON_PIN, p.accent, Some(Message::TogglePin(e.id))));
        }
        // Clip as a last resort: nothing may ever spill under the action icons.
        line = line.push(container(body).width(Length::Fill).clip(true));
        // Always reserve the action slots so rows do not jump when the selection moves.
        line = line
            .push(self.icon_button(
                ICON_PIN,
                if e.pinned { p.accent } else { p.dim_text },
                active.then_some(Message::TogglePin(e.id)),
            ))
            .push(self.icon_button(ICON_DELETE, p.dim_text, active.then_some(Message::Delete(e.id))));
        let bg = if active { Some(color(p.hover).into()) } else { None };
        let r = self.cfg.corner_radius;
        mouse_area(
            container(line)
                .padding(Padding::from([self.cfg.row_padding_y, self.cfg.row_padding_x]))
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: bg,
                    border: Border { radius: r.into(), ..Border::default() },
                    ..container::Style::default()
                }),
        )
        .on_press(Message::Choose(e.id))
        .on_enter(Message::Hover(e.id))
        .on_move(move |_| Message::Hover(e.id))
        .into()
    }

    pub fn view(&self, _id: window::Id) -> Element<'_, Message> {
        let p = self.palette;
        let r = self.cfg.corner_radius;
        let fs = self.cfg.font_size;
        let searching = self.panel.mode == Mode::Search;
        let query: Element<'_, Message> = match (searching, self.panel.query.is_empty()) {
            (false, true) => text(self.strings.search_hint).size(fs).color(color(p.dim_text)).into(),
            (false, false) => text(&self.panel.query).size(fs).color(color(p.text)).into(),
            (true, _) => row![
                text(&self.panel.query).size(fs).color(color(p.text)),
                text("▏").size(fs).color(color(p.accent)),
            ]
            .into(),
        };
        let edge = if searching { Some(color(p.accent)) } else { None };
        let search = container(query)
            .clip(true)
            .padding(Padding::from([
                (self.cfg.row_padding_y - 1.0).max(0.0),
                self.cfg.row_padding_x,
            ]))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(color(p.surface).into()),
                border: Border {
                    radius: r.into(),
                    width: if edge.is_some() { 1.0 } else { 0.0 },
                    color: edge.unwrap_or(Color::TRANSPARENT),
                },
                ..container::Style::default()
            });
        let search = mouse_area(search).on_press(Message::StartSearch);
        let header = row![search, self.icon_button(ICON_CLEAR, p.dim_text, Some(Message::ClearAll))]
            .spacing(6)
            // Same gap on the right as the scrollbar below takes.
            .padding(Padding { right: self.cfg.scrollbar_width, ..Padding::ZERO })
            .align_y(iced::Alignment::Center);

        let visible = self.panel.visible();
        let list: Element<'_, Message> = if visible.is_empty() {
            let msg = if self.panel.query.is_empty() { self.strings.empty } else { self.strings.not_found };
            container(text(msg).size(fs).color(color(p.dim_text)))
                .center(Length::Fill)
                .into()
        } else {
            let divider = color(p.divider);
            let mut col = Column::new();
            for (i, e) in visible.iter().enumerate() {
                if i > 0 && self.cfg.dividers {
                    col = col.push(rule::horizontal(1).style(move |_| rule::Style {
                        color: divider,
                        radius: 0.0.into(),
                        fill_mode: rule::FillMode::Full,
                        snap: true,
                    }));
                }
                col = col.push(self.entry_row(e, i == self.panel.selected));
            }
            // Embedded scrollbar with a gap, so row icons never touch it.
            let bar = scrollable::Scrollbar::new()
                .width(self.cfg.scrollbar_width)
                .scroller_width(self.cfg.scrollbar_width)
                .spacing(SCROLLBAR_GAP);
            scrollable(col)
                .id(SCROLL_ID)
                .direction(scrollable::Direction::Vertical(bar))
                .height(Length::Fill)
                .into()
        };

        // No right padding: the scrollbar and the clear button sit on the window's right edge.
        let (base, m) = (self.cfg.padding, self.cfg.margin.max(0) as f32);
        let pad = match self.cfg.anchor {
            Anchor::TopLeft => Padding { top: base + m, right: 0.0, bottom: base, left: base + m },
            Anchor::TopRight => Padding { top: base + m, right: m, bottom: base, left: base },
            Anchor::BottomLeft => Padding { top: base, right: 0.0, bottom: base + m, left: base + m },
            Anchor::BottomRight => Padding { top: base, right: m, bottom: base + m, left: base },
        };
        container(column![header, list].spacing(self.cfg.spacing))
            .padding(pad)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(color(p.background).into()),
                border: Border { radius: r.into(), ..Border::default() },
                ..container::Style::default()
            })
            .into()
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run(external_stream).map(Message::External),
            iced::event::listen_with(on_event),
            window::close_events().map(Message::WindowClosed),
        ])
    }
}

/// Hand memory freed by the closed surface back to the OS. glibc keeps freed heap pages
/// around, so without this the daemon's footprint creeps up with every open.
fn release_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: malloc_trim only releases free memory held by the allocator.
        unsafe { malloc_trim(0) };
    }
}

fn external_stream() -> ExternalRx {
    EXTERNAL
        .get()
        .and_then(|m| m.lock().ok()?.take())
        .expect("external channel installed before the UI starts")
}

fn on_event(event: iced::Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    use keyboard::key::Named;
    match event {
        iced::Event::Window(window::Event::Unfocused) => Some(Message::Unfocused(id)),
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, text, .. }) => {
            let k = match key.as_ref() {
                keyboard::Key::Named(Named::ArrowUp) => Key::Up,
                keyboard::Key::Named(Named::ArrowDown) => Key::Down,
                keyboard::Key::Named(Named::Enter) if modifiers.shift() => Key::ShiftEnter,
                keyboard::Key::Named(Named::Enter) => Key::Enter,
                keyboard::Key::Named(Named::Delete) => Key::Delete,
                keyboard::Key::Named(Named::Escape) => Key::Escape,
                keyboard::Key::Named(Named::Backspace) => Key::Backspace,
                keyboard::Key::Character("p") if modifiers.control() => Key::CtrlP,
                keyboard::Key::Character("f") if modifiers.control() => Key::CtrlF,
                keyboard::Key::Character("j") if modifiers.control() => Key::CtrlJ,
                keyboard::Key::Character("k") if modifiers.control() => Key::CtrlK,
                _ if modifiers.control() || modifiers.alt() || modifiers.logo() => return None,
                _ => {
                    let c = text?.chars().next()?;
                    if c.is_control() {
                        return None;
                    }
                    Key::Char(c)
                }
            };
            Some(Message::Key(k))
        }
        _ => None,
    }
}

/// Run the UI on the current thread until the process exits.
pub fn run(app: App, external: ExternalRx) -> anyhow::Result<()> {
    use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
    EXTERNAL.get_or_init(|| Mutex::new(Some(external)));
    BOOT.get_or_init(|| Mutex::new(Some(app)));
    iced_layershell::build_pattern::daemon(
        || {
            let app = BOOT.get().and_then(|m| m.lock().ok()?.take()).expect("boot once");
            (app, Task::none())
        },
        || "cornerclip".to_string(),
        App::update,
        App::view,
    )
    .subscription(App::subscription)
    .style(|app: &App, _theme| iced::theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: color(app.palette.text),
    })
    .settings(Settings {
        layer_settings: LayerShellSettings {
            start_mode: StartMode::Background,
            ..Default::default()
        },
        ..Default::default()
    })
    .run()
    .map_err(|e| anyhow::anyhow!("UI: {e}"))
}
