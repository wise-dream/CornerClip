# Changelog

## 0.1.1 (2026-12-13)

- The licence names the copyright holder (Kamil Vinokurov); 0.1.0 shipped with
  a placeholder in its place. No code changes.

## 0.1.0 (2026-12-13)

First release.

- Background daemon that records the clipboard: text, images (screenshots) and
  files.
- A panel in a fixed screen corner, opened with `cornerclip toggle` on a hotkey
  of your choice.
- Auto-paste into the previous window (Ctrl+V by default, configurable, can be
  turned off).
- Pinned entries stay on top and never expire.
- History survives reboots (last 100 entries by default).
- Vim-style keys or arrows + Enter to pick an entry; `/` or Ctrl+F to search.
- Entries that a password manager marks as secret (`x-kde-passwordManagerHint`)
  are not stored.
- The clipboard keeps working after the app you copied from is closed.
- Colours come from the config file, with a built-in dark palette.
- Interface in English and Russian, following the system locale.
- A systemd user unit (`dist/cornerclip.service`) and an example config
  (`dist/config.example.toml`).

Developed and tested on COSMIC. See the README for requirements and
limitations.

The release has a prebuilt x86_64 Linux binary; the README lists what it needs.
