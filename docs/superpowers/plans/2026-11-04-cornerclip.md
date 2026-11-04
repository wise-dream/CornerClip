# cornerclip Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Менеджер буфера обмена для Wayland в стиле Win+V: фоновый демон с историей (текст/картинки/файлы, закреплённые записи) и неподвижная панель в правом нижнем углу.

**Architecture:** Один бинарник `cornerclip`. Подкоманда `daemon` запускает: поток Wayland data-control (слежение за буфером и отдача выбранных записей), хранилище SQLite, Unix-сокет для команд и UI на iced_layershell, где панель — layer-surface, создаваемая при показе и уничтожаемая при скрытии. Подкоманды `toggle`/`clear` — клиенты сокета. Вся логика, не требующая Wayland (хранилище, выбор MIME, фильтрация, навигация, тема, конфиг), — чистые модули с юнит-тестами.

**Tech Stack:** Rust stable (rustup), iced 0.14 + iced_layershell 0.19, wayland-client 0.31 + wayland-protocols 0.32 (`client`, `staging`) + wayland-protocols-wlr 0.3 (`client`), rusqlite 0.41 (`bundled`), serde 1, toml 1, ron 0.12, sha2 0.11, image 0.25 (png, jpeg), notify 8, signal-hook 0.3, dirs 7, anyhow 1, tracing 0.1 + tracing-subscriber 0.3, tempfile 3 (dev).

**Spec:** `docs/superpowers/specs/2026-11-04-cornerclip-design.md`

**Без git:** пользователь просил не делать коммитов — шагов commit в плане нет. Проект просто лежит в `~/Git/cornerclip`.

## Global Constraints

- Только Wayland; протоколы: `ext-data-control-v1` (основной), `zwlr-data-control-v1` (запасной), `zwlr-layer-shell-v1`. GNOME и X11 — не поддерживаются.
- Установка без sudo: бинарник `~/.local/bin/cornerclip`, systemd user unit.
- Данные: `$XDG_DATA_HOME/cornerclip/` (по умолчанию `~/.local/share/cornerclip/`); конфиг: `~/.config/cornerclip/config.toml` (необязателен); сокет: `$XDG_RUNTIME_DIR/cornerclip.sock`.
- Значения по умолчанию: `history_limit = 100`, `width = 380`, `height = 520`, `margin = 12`, `corner_radius = 0`, `anchor = "bottom-right"`, лимит картинки 20 МБ (20 * 1024 * 1024 байт).
- Закреплённые записи не вытесняются лимитом и не удаляются `clear`.
- Не сохранять предложение буфера с MIME `x-kde-passwordManagerHint`, содержимое которого `secret`.
- Отдаваемые MIME: текст — `text/plain;charset=utf-8`, `text/plain`, `UTF8_STRING`, `TEXT`, `STRING` (+ `text/html`, если был сохранён); файлы — `text/uri-list`, `x-special/gnome-copied-files`; картинка — её исходный MIME.
- В простое демон ≈0% CPU; панель показывается < 100 мс; когда панель скрыта, ничего не рисуется.
- Лицензия MIT.

## Review Focus

1. **Приложение-источник закрылось** — буфер в Wayland становится пустым (selection = null); ожидается, что демон сам отдаёт последнюю запись и Ctrl+V продолжает работать. Тест: Task 4, `selection_cleared_reowns_latest` (логика решения в `clipboard::policy`).
2. **Собственная отдача записи** — когда cornerclip ставит selection, композитор присылает это же событие обратно; ожидается: запись поднимается наверх, дубль не создаётся. Тест: Task 2 `insert_same_hash_bumps_not_duplicates` + Task 4 `own_selection_is_ignored`.
3. **Огромный текст или бинарный мусор** (копирование целого лог-файла, 50 МБ) — ожидается: текст сохраняется, но превью обрезается, UI не тормозит; текст больше 20 МБ не сохраняется. Тест: Task 3 `oversized_text_is_rejected`, Task 6 `preview_truncates_long_text`.
4. **Пустое/пробельное копирование и приложения, предлагающие только экзотические MIME** (например, только `application/x-qt-image`) — ожидается: ничего не сохраняется, демон не падает. Тест: Task 3 `whitespace_only_is_ignored`, `unknown_mimes_yield_none`.
5. **Демон не запущен, а нажат Super+V** — ожидается понятная ошибка в stderr и ненулевой код возврата, без паники. Тест: Task 5 `toggle_without_daemon_errors_cleanly`.

---

## File Structure

```
~/Git/cornerclip/
  Cargo.toml
  LICENSE                      MIT
  README.md                    установка, хоткеи для COSMIC/KDE/Hyprland/Sway
  dist/cornerclip.service      systemd user unit
  src/main.rs                  разбор аргументов: daemon | toggle | clear
  src/config.rs                Config + загрузка TOML
  src/model.rs                 Content, Entry, MIME-константы
  src/store.rs                 SQLite + файлы картинок
  src/capture.rs               offer MIME -> что читать; байты -> Content
  src/theme.rs                 Palette: тема COSMIC или встроенная
  src/ipc.rs                   Unix-сокет: Command, сервер, клиент
  src/clipboard/mod.rs         поток Wayland, ClipEvent/ClipCommand
  src/clipboard/policy.rs      чистая логика: игнор своих, повторное владение
  src/clipboard/ext.rs         реализация ext-data-control-v1
  src/clipboard/wlr.rs         реализация zwlr-data-control-v1
  src/ui/state.rs              фильтрация, навигация, клавиши (чистое)
  src/ui/panel.rs              iced_layershell: view/update/subscription
  src/daemon.rs                связывает всё вместе
  tests/fixtures/cosmic/...    образцы RON-файлов темы
```

---

### Task 1: Toolchain, каркас проекта, конфиг

**Files:**
- Create: `Cargo.toml`, `LICENSE`, `src/main.rs`, `src/config.rs`

**Interfaces:**
- Produces:
  - `pub enum Anchor { TopLeft, TopRight, BottomLeft, BottomRight }` (serde, `kebab-case`, default `BottomRight`)
  - `pub struct Config { pub history_limit: usize, pub width: u32, pub height: u32, pub margin: i32, pub corner_radius: f32, pub anchor: Anchor, pub max_item_bytes: usize, pub colors: ColorOverrides }` — `#[serde(default)]`, `impl Default` со значениями из Global Constraints.
  - `pub struct ColorOverrides { pub background: Option<String>, pub surface: Option<String>, pub hover: Option<String>, pub text: Option<String>, pub dim_text: Option<String>, pub accent: Option<String> }` — строки `#RRGGBB` или `#RRGGBBAA`.
  - `pub fn Config::load_from(path: &Path) -> anyhow::Result<Config>` — нет файла → `Config::default()`; битый TOML → ошибка с путём в тексте.
  - `pub fn Config::load() -> anyhow::Result<Config>` — `dirs::config_dir()/cornerclip/config.toml`.
  - `pub fn data_dir() -> PathBuf`, `pub fn socket_path() -> PathBuf` в `config.rs` (`$XDG_RUNTIME_DIR` обязателен; если не задан — `/tmp/cornerclip-$UID.sock`).

- [ ] **Step 1: Установить Rust**

Run: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --component clippy,rustfmt && . ~/.cargo/env && cargo --version`
Expected: `cargo 1.x.y`. Убедиться, что установлены системные заголовки для сборки: `pkg-config --exists wayland-client xkbcommon && echo ok` — если нет, попросить пользователя `sudo apt install -y libwayland-dev libxkbcommon-dev pkg-config` (без sudo самим не ставить).

- [ ] **Step 2: `cargo init --name cornerclip` в `~/Git/cornerclip`, прописать зависимости из Tech Stack, LICENSE (MIT, 2026, автор — оставить плейсхолдер `<author>`, пользователь заполнит перед публикацией)**

- [ ] **Step 3: Написать падающие тесты в `src/config.rs`**

```rust
#[test] fn missing_file_gives_defaults() {
    let c = Config::load_from(Path::new("/nonexistent/x.toml")).unwrap();
    assert_eq!(c.history_limit, 100); assert_eq!((c.width, c.height), (380, 520));
    assert_eq!(c.margin, 12); assert_eq!(c.corner_radius, 0.0);
    assert_eq!(c.anchor, Anchor::BottomRight); assert_eq!(c.max_item_bytes, 20 * 1024 * 1024);
}
#[test] fn partial_file_overrides_only_given_keys() {
    // файл: history_limit = 50 \n anchor = "top-left"
    // ожидается: 50, TopLeft, остальное по умолчанию
}
#[test] fn broken_toml_reports_path() {
    // файл: "history_limit = [" -> Err, err.to_string() содержит путь к файлу
}
```

- [ ] **Step 4: `cargo test config` → FAIL (нет типов)**
- [ ] **Step 5: Реализовать `config.rs`; `main.rs` — пока только разбор `daemon|toggle|clear` вручную по `std::env::args()` (без clap), неизвестная команда → usage в stderr, код 2**
- [ ] **Step 6: `cargo test config` → PASS; `cargo clippy -- -D warnings` → без предупреждений**

---

### Task 2: Модель и хранилище

**Files:**
- Create: `src/model.rs`, `src/store.rs`

**Interfaces:**
- Consumes: `Config::history_limit`, `Config::max_item_bytes`, `data_dir()` (Task 1).
- Produces:
  - `pub enum Content { Text { plain: String, html: Option<String> }, Image { mime: String, bytes: Vec<u8> }, Files { uris: Vec<String> } }`
  - `impl Content { pub fn hash(&self) -> [u8; 32] /* sha256 по виду + данным */; pub fn offer_mimes(&self) -> Vec<String> /* по Global Constraints */; pub fn bytes_for(&self, mime: &str) -> Option<Vec<u8>> }`
    - для `Files` + `x-special/gnome-copied-files`: `"copy\n" + uris.join("\n")`; для `text/uri-list`: `uris.join("\r\n")`.
  - `pub type EntryId = i64;`
  - `pub struct Entry { pub id: EntryId, pub kind: Kind, pub preview: String, pub thumb_path: Option<PathBuf>, pub pinned: bool, pub created: i64 /* unix сек */ }`, `pub enum Kind { Text, Image, Files }`
  - `pub struct Store` с методами:
    - `open(dir: &Path, history_limit: usize) -> anyhow::Result<Store>` (создаёт `dir/history.sqlite3`, `dir/images/`)
    - `insert(&mut self, c: &Content) -> anyhow::Result<EntryId>` — тот же hash → обновить `created` и вернуть старый id; затем `trim()`
    - `list(&self) -> anyhow::Result<Vec<Entry>>` — сначала закреплённые (новые первыми), затем остальные (новые первыми)
    - `content(&self, id: EntryId) -> anyhow::Result<Content>`
    - `set_pinned(&mut self, id: EntryId, pinned: bool) -> anyhow::Result<()>`
    - `delete(&mut self, id: EntryId) -> anyhow::Result<()>` — удаляет и файлы картинки/миниатюры
    - `clear_unpinned(&mut self) -> anyhow::Result<()>`
    - `latest(&self) -> anyhow::Result<Option<EntryId>>` — самая новая запись (любая)
- Картинка: оригинал `images/<hex-hash>.<ext>`, миниатюра `images/<hex-hash>.thumb.png` (через `image`, вписать в 96×96). Если декодер не справился — миниатюры нет, запись сохраняется.
- Превью текста: первые 3 непустые строки, каждая ≤ 200 символов, остальное обрезается `…`. Превью файлов: имя первого файла (последний сегмент пути, URL-decoded) + ` +N`, если их больше одного.

- [ ] **Step 1: Падающие тесты (в `store.rs`, `tempfile::tempdir()`)**

```rust
#[test] fn insert_and_list_newest_first()
#[test] fn insert_same_hash_bumps_not_duplicates()      // 3 вставки a,b,a -> list = [a,b], len 2
#[test] fn history_limit_evicts_oldest_unpinned()       // limit 100, 101 вставка -> 100 записей, первой нет
#[test] fn pinned_survive_limit_and_clear()             // pin 1, вставить 150, clear_unpinned -> остался только закреплённый
#[test] fn pinned_listed_first()
#[test] fn persists_across_reopen()                      // drop Store, open снова -> те же записи и pinned
#[test] fn delete_removes_image_files()                 // файлы в images/ исчезают
#[test] fn files_preview_and_mimes()                    // uris ["file:///a/b%20c.txt","file:///d"] -> preview "b c.txt +1";
                                                       // bytes_for("x-special/gnome-copied-files") == b"copy\nfile:///a/b%20c.txt\nfile:///d"
#[test] fn text_offer_mimes_include_html_only_when_present()
#[test] fn preview_truncates_long_text()               // строка 10_000 символов -> preview ≤ 201 символ, оканчивается '…'
```

- [ ] **Step 2: `cargo test store` → FAIL**
- [ ] **Step 3: Реализовать `model.rs` и `store.rs`** (одна таблица `entries(id, hash UNIQUE, kind, preview, text, html, mime, image_path, thumb_path, uris, pinned, created)`; `trim` удаляет незакреплённые сверх лимита, начиная со старых, вместе с файлами)
- [ ] **Step 4: `cargo test store` → PASS**

---

### Task 3: Захват — что читать из предложения буфера

**Files:**
- Create: `src/capture.rs`

**Interfaces:**
- Consumes: `Content` (Task 2).
- Produces:
  - `pub enum ReadPlan { Skip, Text { plain: String /* mime */, html: Option<String> }, Image { mime: String }, Files { mime: String } }`
  - `pub fn plan(offered: &[String]) -> ReadPlan` — пароли здесь не учитываются (это `needs_password_check`, см. ниже). Приоритет: `text/uri-list` → Files; затем `image/png` > `image/jpeg` > `image/webp` > `image/gif` > любой `image/*` → Image; затем текст: `text/plain;charset=utf-8` > `UTF8_STRING` > `text/plain` > `STRING` > `TEXT`, плюс `text/html` если предложен; иначе `Skip`.
  - `pub fn needs_password_check(offered: &[String]) -> bool` — true, если есть `x-kde-passwordManagerHint`.
  - `pub fn is_secret_hint(bytes: &[u8]) -> bool` — `bytes.trim_ascii() == b"secret"`.
  - `pub fn build(plan: &ReadPlan, primary: Vec<u8>, html: Option<Vec<u8>>, max_bytes: usize) -> Option<Content>` — None: пусто/только пробелы, больше `max_bytes`, невалидный UTF-8 в тексте (допустим lossy? — нет: отбрасываем), пустой список uri; uri-list: строки без `#`-комментариев, пустые отброшены.

- [ ] **Step 1: Падающие тесты**

```rust
#[test] fn prefers_files_over_text()            // ["text/plain","text/uri-list"] -> Files
#[test] fn prefers_png_over_other_images()
#[test] fn picks_utf8_text_and_html()           // ["text/html","UTF8_STRING","text/plain;charset=utf-8"] -> Text{plain:"text/plain;charset=utf-8", html:Some("text/html")}
#[test] fn unknown_mimes_yield_none()            // ["application/x-qt-image"] -> Skip
#[test] fn password_hint_detected()              // needs_password_check + is_secret_hint(b"secret\n")
#[test] fn whitespace_only_is_ignored()          // build(Text, b"  \n\t") -> None
#[test] fn oversized_text_is_rejected()          // 20 МБ + 1 байт -> None
#[test] fn uri_list_parsing()                    // b"# c\r\nfile:///a\r\n\r\nfile:///b" -> Files{["file:///a","file:///b"]}
```

- [ ] **Step 2: `cargo test capture` → FAIL**
- [ ] **Step 3: Реализовать `capture.rs`** (проверку пароля поток Wayland вызывает до чтения основного MIME: если `needs_password_check`, сначала прочитать `x-kde-passwordManagerHint` и при `is_secret_hint` пропустить предложение)
- [ ] **Step 4: `cargo test capture` → PASS**

---

### Task 4: Поток Wayland data-control

**Files:**
- Create: `src/clipboard/mod.rs`, `src/clipboard/policy.rs`, `src/clipboard/ext.rs`, `src/clipboard/wlr.rs`

**Interfaces:**
- Consumes: `capture::{plan, needs_password_check, is_secret_hint, build}` (Task 3), `Content::{offer_mimes, bytes_for, hash}` (Task 2).
- Produces:
  - `pub enum ClipEvent { Copied(Content), Cleared }`
  - `pub enum ClipCommand { Offer(Content) }`
  - `pub fn spawn(max_bytes: usize) -> anyhow::Result<(std::sync::mpsc::Sender<ClipCommand>, std::sync::mpsc::Receiver<ClipEvent>)>` — запускает поток; ошибка, если композитор не даёт ни `ext_data_control_manager_v1`, ни `zwlr_data_control_manager_v1` (текст: «композитор не поддерживает data-control; GNOME не поддерживается»).
  - `policy.rs`: `pub struct Policy { own_hash: Option<[u8;32]> }` с `fn on_offer_set(&mut self, h: [u8;32])`, `fn is_own(&self, h: &[u8;32]) -> bool`, `fn on_cleared(&mut self) -> Reown` где `pub enum Reown { Latest, Nothing }`, и `fn on_foreign(&mut self)` (вызывается на любое чужое непустое выделение). Защита от цикла: первый `on_cleared` после чужого выделения ⇒ `Latest`, повторный без промежуточного `on_foreign` ⇒ `Nothing`. Поток при выделении = null вызывает `on_cleared()` и только при `Latest` шлёт `ClipEvent::Cleared`.
- Реализация: `wayland-client` event queue в отдельном потоке; `ext.rs`/`wlr.rs` реализуют общий внутренний трейт (`bind`, `set_selection(mimes, data_cb)`, события offer). Чтение: `offer.receive(mime, fd)` → pipe → читать до EOF в отдельном коротком потоке с таймаутом 2 с и лимитом `max_bytes + 1`. Отдача: source `send(mime, fd)` → записать `bytes_for(mime)` и закрыть fd. Для primary selection ничего не делаем.
- Собственная отдача: при `Offer(c)` запомнить `c.hash()`; пришедшее затем событие с тем же hash не превращать в `Copied`.

- [ ] **Step 1: Падающие тесты `policy.rs`**

```rust
#[test] fn own_selection_is_ignored()              // on_offer_set(h); is_own(&h) == true; is_own(&other) == false
#[test] fn selection_cleared_reowns_latest()       // p.on_foreign(); p.on_cleared() == Reown::Latest
#[test] fn repeated_cleared_does_not_loop()        // Latest, затем сразу снова on_cleared() == Nothing; после on_foreign() снова Latest
```

- [ ] **Step 2: `cargo test policy` → FAIL; реализовать `policy.rs`; → PASS**
- [ ] **Step 3: Реализовать `mod.rs`, `ext.rs`, `wlr.rs`**
- [ ] **Step 4: Ручная проверка на COSMIC**

Временно в `main.rs` (удалить в Task 8) подкоманда `debug-watch`: `spawn()` и печать каждого `ClipEvent` (вид + превью).
Run: `RUST_LOG=debug cargo run -- debug-watch`, затем скопировать текст в Firefox, скриншот через Shift+Super+S, файл в COSMIC Files.
Expected: три строки `Copied(Text…)`, `Copied(Image image/png …)`, `Copied(Files …)`; `top -p <pid>` в простое — 0.0% CPU.

---

### Task 5: IPC через Unix-сокет

**Files:**
- Create: `src/ipc.rs`

**Interfaces:**
- Consumes: `socket_path()` (Task 1).
- Produces:
  - `pub enum Command { Toggle, Clear }` — по проводу одна строка `toggle\n` / `clear\n`, ответ `ok\n`.
  - `pub fn serve(path: &Path, tx: std::sync::mpsc::Sender<Command>) -> anyhow::Result<std::thread::JoinHandle<()>>` — удаляет устаревший сокет, если к нему никто не подключается; если подключается живой демон → ошибка «cornerclip уже запущен».
  - `pub fn send(path: &Path, cmd: Command) -> anyhow::Result<()>` — ошибка подключения → `anyhow!("демон cornerclip не запущен (systemctl --user start cornerclip)")`.

- [ ] **Step 1: Падающие тесты (сокет в `tempdir`)**

```rust
#[test] fn toggle_roundtrip()                       // serve + send(Toggle) -> rx получает Toggle
#[test] fn stale_socket_is_replaced()               // файл-сокет без слушателя -> serve успешен
#[test] fn second_daemon_refused()                  // второй serve на тот же путь -> Err содержит "уже запущен"
#[test] fn toggle_without_daemon_errors_cleanly()   // send на несуществующий путь -> Err содержит "не запущен"
```

- [ ] **Step 2: `cargo test ipc` → FAIL; реализовать; → PASS**

---

### Task 6: Тема

**Files:**
- Create: `src/theme.rs`, `tests/fixtures/cosmic/com.system76.CosmicTheme.Mode/v1/is_dark`, `tests/fixtures/cosmic/com.system76.CosmicTheme.Dark/v2/{background,accent}`

**Interfaces:**
- Consumes: `ColorOverrides` (Task 1).
- Produces:
  - `pub struct Rgba { pub r: f32, pub g: f32, pub b: f32, pub a: f32 }`, `pub fn parse_hex(s: &str) -> Option<Rgba>` (`#RRGGBB`, `#RRGGBBAA`).
  - `pub struct Palette { pub background: Rgba, pub surface: Rgba, pub hover: Rgba, pub text: Rgba, pub dim_text: Rgba, pub accent: Rgba, pub on_accent: Rgba, pub divider: Rgba }`
  - `pub fn Palette::builtin_dark() -> Palette` — background `#1B1B1B`, surface `#2E2E2E`, hover `#434343`, text `#E7E7E7`, dim_text `#A0A0A0`, accent `#63D0DF`, on_accent `#000000`, divider `#444444`.
  - `pub fn Palette::from_cosmic(root: &Path) -> Option<Palette>` — `root` = `~/.config/cosmic`; читает `com.system76.CosmicTheme.Mode/v1/is_dark` (`true`/`false`), затем `com.system76.CosmicTheme.{Dark|Light}/v2/` (если нет — `v1`, затем `/usr/share/cosmic/...`). Соответствие: `background.base`→background, `background.component.base`→surface, `background.component.hover`→hover, `background.on`→text, `background.component.on_disabled`→dim_text, `accent.base`→accent, `accent.on`→on_accent, `background.divider`→divider. Парсить через `ron` в `serde_json::Value`-подобную структуру не нужно: свои `#[derive(Deserialize)]` struct с нужными полями и `#[serde(default)]`-игнорированием остальных.
  - `pub fn Palette::resolve(cfg: &ColorOverrides) -> Palette` — COSMIC → иначе builtin, затем применить переопределения.
  - `pub fn cosmic_theme_dirs() -> Vec<PathBuf>` — каталоги, за которыми следить для перечитывания темы.

- [ ] **Step 1: Скопировать фикстуры из `~/.config/cosmic/...` пользователя (файлы `background`, `accent` формата RON с цветами `"#RRGGBBAA"`)**
- [ ] **Step 2: Падающие тесты**

```rust
#[test] fn parses_hex_with_and_without_alpha()      // "#63D0DFFF", "#1b1b1b"; "nope" -> None
#[test] fn reads_cosmic_fixture()                   // from_cosmic(fixtures) -> background == #1B1B1B, accent == #63D0DF
#[test] fn missing_cosmic_falls_back_to_builtin()   // from_cosmic(empty tempdir) == None; resolve -> builtin
#[test] fn overrides_win()                          // accent = "#FF0000" -> palette.accent == красный
```

- [ ] **Step 3: `cargo test theme` → FAIL; реализовать; → PASS**

---

### Task 7: Состояние панели (чистая логика)

**Files:**
- Create: `src/ui/state.rs`

**Interfaces:**
- Consumes: `Entry`, `EntryId`, `Kind` (Task 2).
- Produces:
  - `pub struct PanelState { pub entries: Vec<Entry>, pub query: String, pub selected: usize }`
  - `pub fn visible(&self) -> Vec<&Entry>` — фильтр по `query` (без учёта регистра) по `preview` для Text и Files; Image показываются только при пустом запросе; порядок как в `entries`.
  - `pub enum Key { Up, Down, Enter, Delete, Escape, CtrlP, Char(char), Backspace }`
  - `pub enum Action { None, Choose(EntryId), Delete(EntryId), TogglePin(EntryId), Close }`
  - `pub fn on_key(&mut self, k: Key) -> Action` — Up/Down двигают `selected` в пределах `visible()` (без зацикливания); Char/Backspace меняют `query` и сбрасывают `selected = 0`; Enter → Choose выделенной; Delete → Delete; CtrlP → TogglePin; Escape → Close; при пустом `visible()` всё кроме Escape/Char/Backspace → None.
  - `pub fn set_entries(&mut self, e: Vec<Entry>)` — сохраняет выделение по id, если запись ещё есть, иначе `selected` ограничивается длиной.

- [ ] **Step 1: Падающие тесты**

```rust
#[test] fn typing_filters_case_insensitive_and_resets_selection()
#[test] fn images_hidden_while_searching()
#[test] fn up_down_clamp()
#[test] fn enter_chooses_selected_visible_entry()   // с фильтром: Choose возвращает id из отфильтрованного списка
#[test] fn delete_and_pin_target_selected()
#[test] fn empty_list_enter_is_noop()
#[test] fn set_entries_keeps_selection_by_id()
```

- [ ] **Step 2: `cargo test ui::state` → FAIL; реализовать; → PASS**

---

### Task 8: Панель на iced_layershell и демон

**Files:**
- Create: `src/ui/panel.rs`, `src/ui/mod.rs`, `src/daemon.rs`
- Modify: `src/main.rs` (подключить `daemon`, `toggle`, `clear`; удалить `debug-watch`)

**Interfaces:**
- Consumes: всё выше.
- Produces: `pub fn daemon::run(cfg: Config) -> anyhow::Result<()>`.

Поведение (из спецификации):
- iced_layershell в режиме daemon (без окна при старте). На `Command::Toggle`: если панели нет — создать layer-surface: слой `Overlay`, якорь по `cfg.anchor` (по умолчанию Bottom|Right), размер `cfg.width × cfg.height`, отступы `cfg.margin` с двух якорных сторон, `exclusive_zone = 0` (тогда композитор учитывает панели DE), `keyboard_interactivity = OnDemand`, output не задавать; если есть — закрыть.
- Закрыть панель также: после `Action::Choose`, `Action::Close`, при потере фокуса клавиатуры surface.
- Внешний вид: фон `palette.background`, без рамок, радиус `cfg.corner_radius` (0) у всех элементов; сверху строка поиска (фон `surface`, без бордера, плейсхолдер «Поиск» цветом `dim_text`) и справа маленькая кнопка-иконка очистки (`clear_unpinned`); ниже прокручиваемый список. Строка записи: превью текста (до 3 строк) / миниатюра 96 px / имя файла; у закреплённых — маленькая метка-булавка цвета `accent`; выделенная/наведённая строка — фон `hover`; у выделенной/наведённой строки справа две иконки: закрепить/открепить и удалить. Разделители между строками цветом `divider`, 1 px.
- Клик по строке → `Choose`. Клавиши → `PanelState::on_key`.
- `Choose(id)` → `ClipCommand::Offer(store.content(id))`, `store.insert` той же записи (поднимает наверх), закрыть.
- `ClipEvent::Copied(c)` → `store.insert(&c)`; если панель открыта — `set_entries(store.list())`.
- `ClipEvent::Cleared` → `store.latest()`; если запись есть — `ClipCommand::Offer(store.content(id))`, иначе ничего.
- `Command::Clear` → `clear_unpinned`.
- Тема: `Palette::resolve` при старте; перечитывать при изменении файлов в `cosmic_theme_dirs()` (крейт `notify` 8 — добавить в Cargo.toml).
- Никакой анимации/тикеров: подписки только на каналы ClipEvent/Command и notify.
- Сигналы SIGTERM/SIGINT → удалить файл сокета и выйти с кодом 0.

- [ ] **Step 1: Реализовать `daemon.rs`, `ui/panel.rs`, подключить в `main.rs`**
- [ ] **Step 2: `cargo test` → все тесты PASS; `cargo clippy -- -D warnings` → чисто; `cargo build --release`**
- [ ] **Step 3: Ручная проверка (остановить CopyQ на время: `copyq exit`)**

Run в одном терминале: `RUST_LOG=info ./target/release/cornerclip daemon`; в другом: `./target/release/cornerclip toggle`.
Expected:
  - панель в правом нижнем углу, не перекрывает панель COSMIC, острые углы, мышью не двигается;
  - скопированные текст / скриншот / файл видны; поиск фильтрует; ↑↓ Enter работает; Esc и клик мимо закрывают;
  - выбрать запись → Ctrl+V в Firefox, терминале, Telegram вставляет её; для файла — вставка в COSMIC Files копирует файл;
  - скопировать в Firefox, закрыть Firefox → Ctrl+V в терминале всё ещё вставляет;
  - закрепить запись, перезапустить демон → закреплённая наверху;
  - `top -p $(pgrep -f 'cornerclip daemon')` в простое с закрытой панелью — 0.0%; RSS < 100 МБ (`ps -o rss=`);
  - `cornerclip toggle` при остановленном демоне → сообщение «не запущен», код 1.

---

### Task 9: Установка на этой системе, README

**Files:**
- Create: `dist/cornerclip.service`, `README.md`
- Modify (системные файлы пользователя): `~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom`, `~/.config/autostart/com.github.hluk.copyq.desktop`

**Interfaces:**
- Consumes: собранный бинарник (Task 8).

- [ ] **Step 1: `dist/cornerclip.service`**

```ini
[Unit]
Description=cornerclip clipboard manager
PartOf=graphical-session.target
After=graphical-session.target

[Service]
ExecStart=%h/.local/bin/cornerclip daemon
Restart=on-failure
RestartSec=2

[Install]
WantedBy=graphical-session.target
```

- [ ] **Step 2: README.md** — что это; требования (Wayland + layer-shell + data-control; GNOME/X11 не поддерживаются); сборка `cargo build --release`; установка (`install -Dm755 target/release/cornerclip ~/.local/bin/cornerclip`, копирование unit-файла в `~/.config/systemd/user/`, `systemctl --user enable --now cornerclip`); привязка хоткея на команду `cornerclip toggle` для COSMIC (Настройки → Клавиатура → Сочетания клавиш → Свои), KDE (System Settings → Shortcuts → Custom), Hyprland (`bind = SUPER, V, exec, cornerclip toggle`), Sway (`bindsym $mod+v exec cornerclip toggle`); конфиг с примером всех ключей и значениями по умолчанию; клавиши панели.
- [ ] **Step 3: Установить и включить**

Run: `install -Dm755 target/release/cornerclip ~/.local/bin/cornerclip && install -Dm644 dist/cornerclip.service ~/.config/systemd/user/cornerclip.service && systemctl --user daemon-reload && systemctl --user enable --now cornerclip && systemctl --user is-active cornerclip`
Expected: `active`

- [ ] **Step 4: Переключить Super+V и отключить CopyQ**

Сделать резервные копии обоих файлов (`*.bak-cornerclip`). В `custom` заменить `Spawn("copyq toggle")` на `Spawn("cornerclip toggle")`. В `com.github.hluk.copyq.desktop` добавить `Hidden=true` (CopyQ не удалять). Остановить CopyQ: `copyq exit`.
Verify: `grep cornerclip ~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom` → строка найдена; `pgrep copyq` → пусто; Super+V открывает панель cornerclip.

- [ ] **Step 5: Финальная проверка по разделу «Проверка готовности» спецификации** (пункты из Task 8 Step 3 + пароль из KeePassXC/Bitwarden не попадает в историю, если менеджер установлен; иначе отметить как непроверенное) и отчёт пользователю.
