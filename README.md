# CornerClip

A Win+V style clipboard manager for Wayland. A background daemon remembers
everything you copy (text, images, files); a hotkey opens a small panel that is
always in the same corner of the screen, on top of everything, with sharp
corners and no clutter. Pick an entry and it is pasted into the window you were
working in, like Win+V on Windows.

**Status:** version 0.1.0: a prebuilt x86_64 Linux binary on the
[releases page](https://github.com/wise-dream/CornerClip/releases), or build
from source. Developed and tested on COSMIC.
Other compositors that implement the same protocols should work but have not
been tested yet (see [Requirements](#requirements)).

- Text, images (screenshots) and files
- Auto-paste into the previous window (Ctrl+V by default, configurable, can be
  turned off)
- Pinned entries stay on top and never expire
- History survives reboots (last 100 entries by default)
- Vim-style keys or arrows + Enter to pick, `/` or Ctrl+F to search
- Entries that a password manager marks as secret (`x-kde-passwordManagerHint`,
  set by KeePassXC, for example) are not stored
- Clipboard keeps working after the app you copied from is closed
- Colors come from the config file, with a built-in dark palette as the default
- Interface language follows the system locale (English and Russian)

## Requirements

A Wayland compositor with **layer-shell** and **data-control**
(`ext-data-control-v1` or `zwlr-data-control-v1`). Tested on COSMIC. KDE
Plasma, Hyprland, Sway and niri implement both protocols and are expected to
work, but they have not been tested yet; reports are welcome.

Not supported: GNOME (no layer-shell/data-control), X11.

## Build

Debian/Ubuntu/Pop!_OS build dependencies:

```sh
sudo apt install -y build-essential pkg-config libwayland-dev libxkbcommon-dev
```

Rust via [rustup](https://rustup.rs), then:

```sh
cargo build --release --locked
```

`--locked` matters: the lockfile pins a `winit-core` pre-release that the UI
toolkit currently builds against.

## Install (no root needed)

From a release: download `cornerclip-<version>-x86_64-linux.tar.gz` and its
`.sha256` file from the [releases page](https://github.com/wise-dream/CornerClip/releases).
The binary is for x86_64. It links only glibc (the release notes give the
minimum version; 0.1.0 needs 2.35: Ubuntu and Pop!_OS 22.04, Debian 12, Fedora
36 or newer) and loads `libwayland-client` and `libxkbcommon` at run time.
Check yours with `ldd --version`; on older systems, build from source.

```sh
sha256sum -c cornerclip-<version>-x86_64-linux.tar.gz.sha256
tar -xzf cornerclip-<version>-x86_64-linux.tar.gz
cd cornerclip-<version>-x86_64-linux
install -Dm755 cornerclip ~/.local/bin/cornerclip
install -Dm644 dist/cornerclip.service ~/.config/systemd/user/cornerclip.service
systemctl --user daemon-reload
systemctl --user enable --now cornerclip
```

From source, after [building](#build), run the same `install` and `systemctl`
lines from the repository with `target/release/cornerclip` in place of
`cornerclip`.

Then bind a hotkey to the command `cornerclip toggle`:

| Desktop | How |
|---|---|
| COSMIC | Settings → Keyboard → Keyboard shortcuts → Custom shortcuts → add `/home/<you>/.local/bin/cornerclip toggle` on Super+V (full path: the shortcut daemon may not have `~/.local/bin` in its PATH) |
| KDE Plasma | System Settings → Shortcuts → Add New → Command or Script → `cornerclip toggle` |
| Hyprland | `bind = SUPER, V, exec, cornerclip toggle` |
| Sway | `bindsym $mod+v exec cornerclip toggle` |

Stop any other clipboard manager (CopyQ, cliphist, …) to avoid two of them
fighting over the clipboard.

## Usage

The panel opens in **normal mode**: letters are commands, vim style.

| Key | Action |
|---|---|
| `j` / `k`, ↓ / ↑ | move selection |
| `g` / `G` | first / last entry |
| `l`, Enter, click | put the entry into the clipboard, close and paste it |
| `L`, Shift+Enter | put the entry into the clipboard and close, without pasting |
| `p`, Ctrl+P | pin / unpin |
| `d`, Delete | delete entry |
| `/`, Ctrl+F, click on the search field | start searching |
| `q`, Esc, click outside, hotkey again | close |

In **search mode** typing filters the list; ↓ / ↑ and Ctrl+J / Ctrl+K move,
Enter picks (Shift+Enter: without pasting), Esc goes back to normal mode (the filter stays), Esc again closes.

The trash button in the panel clears the history (pinned entries stay).
From a terminal: `cornerclip clear`.

## Auto-paste

After you pick an entry the panel closes, focus returns to the previous window
and cornerclip presses Ctrl+V there through a kernel virtual keyboard
(`/dev/uinput`). This does not depend on any compositor-specific protocol, but it
does rely on the compositor giving focus back to the previous window. Keys are
sent as physical key codes (US layout positions).

It needs write access to `/dev/uinput`. Check with:

```sh
test -w /dev/uinput && echo ok
```

If that prints nothing, give the logged-in user access (once, needs root):

```sh
echo 'KERNEL=="uinput", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/60-cornerclip-uinput.rules
sudo modprobe uinput
sudo udevadm control --reload && sudo udevadm trigger /dev/uinput
```

No daemon restart is needed: the virtual keyboard is retried every time the
panel opens. Without access everything else keeps working, you just paste by
hand (the reason is logged once in `journalctl --user -u cornerclip`).

Terminals paste with Ctrl+Shift+V, so Ctrl+V does not work there. Pick with
Shift+Enter and paste by hand, or set `paste_keys = "ctrl+shift+v"` if you
mostly paste into terminals (browsers then paste as plain text, but e.g.
LibreOffice opens Paste Special instead). `paste_keys = "off"` turns auto-paste off completely.

If the paste sometimes lands nowhere, the compositor needs more time to return
focus: raise `paste_delay_ms` (default 120).

## Configuration

Optional: `~/.config/cornerclip/config.toml`. Every key is optional; copy
[`dist/config.example.toml`](dist/config.example.toml) for the full list with
defaults:

```sh
install -Dm644 dist/config.example.toml ~/.config/cornerclip/config.toml
```

You can change placement (`anchor`, `width`, `height`, `margin`,
`corner_radius`), spacing (`padding`, `spacing`, `row_padding_x/y`), elements
(`font_size`, `icon_size`, `thumbnail_size`, `scrollbar_width`, `dividers`),
history (`history_limit`, `max_item_bytes`), auto-paste (`paste_keys`,
`paste_delay_ms`) and colors (`[colors]` table).

The file is re-read every time the panel opens, so edits apply immediately.
If the file has an error the previous settings stay and the error is logged
(`journalctl --user -u cornerclip`). `max_item_bytes` needs a daemon restart;
`thumbnail_size` affects thumbnails created after the change.

## Data

History lives in `~/.local/share/cornerclip/` (SQLite + image files). Delete
that directory to wipe everything, pins included.

## How it works

One binary, three commands: `cornerclip daemon` runs in the background,
`cornerclip toggle` and `cornerclip clear` talk to it over a Unix socket.

```mermaid
flowchart LR
    apps["Apps that copy"] --> comp["Compositor"]
    comp -- "data-control<br/>(own Wayland connection)" --> clip["Clipboard thread<br/>read offers, serve own source"]
    clip --> store[("SQLite + image files")]
    toggle["cornerclip toggle"] -- "Unix socket" --> ipc["IPC thread"]
    ipc --> ui["Panel (iced + layer-shell)<br/>created on open, destroyed on close"]
    store --> ui
    ui -- "picked entry" --> clip
    ui -- "Ctrl+V via /dev/uinput" --> comp
```

Decisions worth knowing about:

- **The clipboard survives the app that copied.** When the source app exits, the
  daemon takes ownership of the newest stored entry and serves it. Its own offers
  carry a private MIME marker, so it recognises them without reading them back.
  Reading its own offer from the thread that must serve it would deadlock. It
  re-offers at most once per foreign copy, and only if that copy was actually
  stored, so a skipped password is never replaced by an older entry
  ([`policy.rs`](src/clipboard/policy.rs)). This is written up as an
  [engineering note](https://github.com/wise-dream/wise-dream/blob/main/notes/cornerclip-clipboard-ownership.md).
- **One protocol implementation, two protocols.** `ext-data-control-v1` is
  preferred and `zwlr-data-control-v1` is the fallback; one macro generates the
  Wayland glue for both ([`protocol.rs`](src/clipboard/protocol.rs)).
- **Bounded reads.** Every clipboard read has a size cap (enforced while
  reading) and a 2 s timeout, so a misbehaving app cannot stall or bloat the
  daemon. Paste requests are written on short-lived threads, so a slow reader
  never blocks the event loop.
- **Nothing runs while idle.** The clipboard thread sleeps in `poll()` on the
  Wayland socket and a wake pipe. The panel surface exists only while it is
  open.
- **Testable core.** Everything that does not touch Wayland (selection policy,
  MIME choice, storage, key handling, panel state) is plain Rust with unit tests.
  The Wayland and UI glue is kept thin.

## Development

```sh
cargo test --locked                      # 103 tests, 1 ignored (needs /dev/uinput)
cargo clippy --all-targets --locked
```

CI runs both on every push ([workflow](.github/workflows/ci.yml)). A
manually triggered job builds the release binary and reports its size.

Releases: bump the version in `Cargo.toml`, add its section to
[CHANGELOG.md](CHANGELOG.md), merge to `main`, then run the
[Release workflow](.github/workflows/release.yml). It tests, builds and
smoke-tests the binary, packs it with the README, licence, changelog, systemd
unit and example config, and attaches the archive and its SHA-256 to a draft
release. Publishing the draft creates the `v<version>` tag. The
release profile uses fat LTO and is stripped; the binary measured 14.7 MiB
(15,413,632 bytes) on 2026-12-10 at commit `9644a4a` with rustc 1.100.1.

## Limitations

- Only COSMIC has been tested on real hardware. There are no automated tests
  that drive a compositor.
- Auto-paste is timing-based. It waits `paste_delay_ms` for focus to return and
  cannot check which window received the keys.
- If the copying app exits in the middle of a read, a truncated entry can be
  stored.
- Only the first seat is used, and the primary selection (middle-click paste) is
  ignored.
- The panel's list query loads full text rows. With many multi-megabyte text
  entries, opening the panel slows down (about 0.3 s for 100 × 1 MiB in a
  micro-benchmark; about 0.1 ms for 100 typical entries).
- History files use the default umask; the history is not encrypted.

## License

MIT
