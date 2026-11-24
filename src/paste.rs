//! Auto-paste: once a picked entry is in the clipboard and the panel is gone, press a key combo
//! (Ctrl+V by default) in whatever window gets focus back.
//!
//! Keys go through a virtual keyboard on `/dev/uinput`. That works the same under every
//! Wayland compositor and under X11, unlike the virtual-keyboard protocol (wlroots only) or
//! XTest (X11 only). It needs write access to `/dev/uinput`; see the README.

use anyhow::{Context, bail};
use rustix::fs::{Mode, OFlags};
use rustix::ioctl::{self, IntegerSetter, NoArg, Opcode, Setter, opcode};
use serde::{Deserialize, Deserializer};
use std::ffi::{c_int, c_long};
use std::os::fd::OwnedFd;
use std::time::Duration;

/// Keys a combo may use: (config name, Linux key code).
const KEYS: &[(&str, u16)] = &[
    ("ctrl", 29),
    ("control", 29),
    ("shift", 42),
    ("alt", 56),
    ("super", 125),
    ("meta", 125),
    ("win", 125),
    ("insert", 110),
    ("enter", 28),
    ("tab", 15),
    ("space", 57),
    ("1", 2), ("2", 3), ("3", 4), ("4", 5), ("5", 6),
    ("6", 7), ("7", 8), ("8", 9), ("9", 10), ("0", 11),
    ("q", 16), ("w", 17), ("e", 18), ("r", 19), ("t", 20),
    ("y", 21), ("u", 22), ("i", 23), ("o", 24), ("p", 25),
    ("a", 30), ("s", 31), ("d", 32), ("f", 33), ("g", 34),
    ("h", 35), ("j", 36), ("k", 37), ("l", 38),
    ("z", 44), ("x", 45), ("c", 46), ("v", 47), ("b", 48),
    ("n", 49), ("m", 50),
];

/// A key combo such as `ctrl+shift+v`: pressed left to right, released right to left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combo(Vec<u16>);

impl Combo {
    pub fn ctrl_v() -> Combo {
        Combo(vec![29, 47])
    }

    /// `"off"` or an empty string turn auto-paste off (`None`).
    pub fn parse(s: &str) -> anyhow::Result<Option<Combo>> {
        let s = s.trim().to_lowercase();
        if s.is_empty() || s == "off" {
            return Ok(None);
        }
        let codes = s
            .split('+')
            .map(|name| {
                let name = name.trim();
                KEYS.iter()
                    .find(|(n, _)| *n == name)
                    .map(|&(_, code)| code)
                    .with_context(|| format!("unknown key {name:?} in paste_keys {s:?}"))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Some(Combo(codes)))
    }
}

/// serde helper for `paste_keys`.
pub fn deserialize_combo<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Combo>, D::Error> {
    let s = String::deserialize(d)?;
    Combo::parse(&s).map_err(|e| serde::de::Error::custom(format!("{e:#}")))
}

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    sec: c_long,
    usec: c_long,
    kind: u16,
    code: u16,
    value: i32,
}

const UI_DEV_CREATE: Opcode = opcode::none(b'U', 1);
const UI_DEV_SETUP: Opcode = opcode::write::<UinputSetup>(b'U', 3);
const UI_SET_EVBIT: Opcode = opcode::write::<c_int>(b'U', 100);
const UI_SET_KEYBIT: Opcode = opcode::write::<c_int>(b'U', 101);
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const BUS_VIRTUAL: u16 = 0x06;

/// The virtual keyboard. Dropping it removes the device.
pub struct Keyboard {
    fd: OwnedFd,
}

impl Keyboard {
    /// Creates the device. Do it well before the first paste: the compositor needs a moment
    /// to pick up a new input device, and keys sent before that are lost.
    pub fn create() -> anyhow::Result<Keyboard> {
        let fd = rustix::fs::open(
            "/dev/uinput",
            OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .context("opening /dev/uinput")?;
        let mut name = [0u8; 80];
        let label = b"cornerclip virtual keyboard";
        name[..label.len()].copy_from_slice(label);
        let setup = UinputSetup {
            id: InputId { bustype: BUS_VIRTUAL, vendor: 0, product: 0, version: 1 },
            name,
            ff_effects_max: 0,
        };
        // SAFETY: opcodes and argument types follow linux/uinput.h; UI_SET_*BIT take the
        // bit number by value.
        unsafe {
            ioctl::ioctl(&fd, IntegerSetter::<UI_SET_EVBIT>::new_usize(EV_KEY as usize))?;
            let mut codes: Vec<u16> = KEYS.iter().map(|&(_, c)| c).collect();
            codes.sort_unstable();
            codes.dedup();
            for c in codes {
                ioctl::ioctl(&fd, IntegerSetter::<UI_SET_KEYBIT>::new_usize(c as usize))?;
            }
            ioctl::ioctl(&fd, Setter::<UI_DEV_SETUP, UinputSetup>::new(setup))?;
            ioctl::ioctl(&fd, NoArg::<UI_DEV_CREATE>::new())?;
        }
        Ok(Keyboard { fd })
    }

    fn emit(&self, kind: u16, code: u16, value: i32) -> anyhow::Result<()> {
        let ev = InputEvent { sec: 0, usec: 0, kind, code, value };
        // SAFETY: InputEvent is repr(C) plain data, read as bytes for its full size.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&ev as *const InputEvent).cast::<u8>(),
                size_of::<InputEvent>(),
            )
        };
        let n = rustix::io::write(&self.fd, bytes).context("writing to /dev/uinput")?;
        if n != bytes.len() {
            bail!("short write to /dev/uinput");
        }
        Ok(())
    }

    fn key(&self, code: u16, down: bool) -> anyhow::Result<()> {
        self.emit(EV_KEY, code, down as i32)?;
        self.emit(EV_SYN, 0, 0)
    }

    pub fn press(&self, combo: &Combo) -> anyhow::Result<()> {
        // Small gaps: some toolkits drop a shortcut whose modifier and key arrive in one frame.
        let gap = Duration::from_millis(8);
        for &c in &combo.0 {
            self.key(c, true)?;
            std::thread::sleep(gap);
        }
        for &c in combo.0.iter().rev() {
            self.key(c, false)?;
            std::thread::sleep(gap);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combos() {
        assert_eq!(Combo::parse("ctrl+v").unwrap(), Some(Combo::ctrl_v()));
        assert_eq!(Combo::parse(" Ctrl + Shift + V ").unwrap(), Some(Combo(vec![29, 42, 47])));
        assert_eq!(Combo::parse("shift+insert").unwrap(), Some(Combo(vec![42, 110])));
    }

    #[test]
    fn off_and_empty_disable() {
        assert_eq!(Combo::parse("off").unwrap(), None);
        assert_eq!(Combo::parse("").unwrap(), None);
    }

    #[test]
    fn unknown_key_is_an_error() {
        let e = Combo::parse("ctrl+foo").unwrap_err();
        assert!(format!("{e:#}").contains("foo"));
    }

    #[test]
    fn event_layout_matches_kernel() {
        assert_eq!(size_of::<UinputSetup>(), 92);
        assert_eq!(size_of::<InputEvent>(), 2 * size_of::<c_long>() + 8);
    }
}

#[cfg(test)]
mod device_tests {
    /// Needs /dev/uinput access: `cargo test -- --ignored uinput_device_appears`.
    #[test]
    #[ignore]
    fn uinput_device_appears() {
        let kb = super::Keyboard::create().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let devices = std::fs::read_to_string("/proc/bus/input/devices").unwrap();
        assert!(devices.contains("cornerclip virtual keyboard"));
        drop(kb);
    }
}
