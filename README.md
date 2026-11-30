# cornerclip

A Win+V style clipboard manager for Wayland. A background daemon remembers
everything you copy (text, images, files); a hotkey opens a small panel that is
always in the same corner of the screen, on top of everything, with sharp
corners and no clutter. Pick an entry and it is pasted into the window you were
working in, like Win+V on Windows.

- Text, images (screenshots) and files
- Auto-paste into the previous window (Ctrl+V by default, configurable, can be
  turned off)
- Pinned entries stay on top and never expire
- History survives reboots (last 100 entries by default)
- Vim-style keys or arrows + Enter to pick, `/` or Ctrl+F to search
- Passwords from password managers (KeePassXC, Bitwarden, …) are never stored
- Clipboard keeps working after the app you copied from is closed
- Colors come from the config file, with a built-in dark palette as the default
- Interface language follows the system locale (English and Russian)

## Requirements

A Wayland compositor with **layer-shell** and **data-control**
(`ext-data-control-v1` or `zwlr-data-control-v1`): COSMIC, KDE Plasma,
Hyprland, Sway, niri and other wlroots-based compositors.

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

```sh
install -Dm755 target/release/cornerclip ~/.local/bin/cornerclip
install -Dm644 dist/cornerclip.service ~/.config/systemd/user/cornerclip.service
systemctl --user daemon-reload
systemctl --user enable --now cornerclip
```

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
and cornerclip presses Ctrl+V there through a virtual keyboard
(`/dev/uinput`). This works the same on every compositor.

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

## License

MIT
