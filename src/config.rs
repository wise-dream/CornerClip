use anyhow::Context;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

/// Optional color overrides, `#RRGGBB` or `#RRGGBBAA`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ColorOverrides {
    pub background: Option<String>,
    pub surface: Option<String>,
    pub hover: Option<String>,
    pub text: Option<String>,
    pub dim_text: Option<String>,
    pub accent: Option<String>,
    pub divider: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub history_limit: usize,
    pub width: u32,
    pub height: u32,
    pub margin: i32,
    pub corner_radius: f32,
    pub anchor: Anchor,
    pub max_item_bytes: usize,
    /// Inner padding of the panel.
    pub padding: f32,
    /// Gap between the search bar and the list.
    pub spacing: f32,
    pub row_padding_x: f32,
    pub row_padding_y: f32,
    pub font_size: f32,
    pub icon_size: f32,
    /// Longest side of stored thumbnails, in pixels.
    pub thumbnail_size: u32,
    pub scrollbar_width: f32,
    /// Lines between entries.
    pub dividers: bool,
    /// Combo pressed after picking an entry (`"ctrl+v"`); `None` (`"off"`) disables auto-paste.
    #[serde(deserialize_with = "crate::paste::deserialize_combo")]
    pub paste_keys: Option<crate::paste::Combo>,
    /// Wait after the panel is gone, so focus is back in the target window.
    pub paste_delay_ms: u64,
    pub colors: ColorOverrides,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            history_limit: 100,
            width: 380,
            height: 520,
            margin: 0,
            corner_radius: 0.0,
            anchor: Anchor::BottomRight,
            max_item_bytes: 20 * 1024 * 1024,
            padding: 8.0,
            spacing: 8.0,
            row_padding_x: 10.0,
            row_padding_y: 8.0,
            font_size: 13.0,
            icon_size: 14.0,
            thumbnail_size: 96,
            scrollbar_width: 6.0,
            dividers: true,
            paste_keys: Some(crate::paste::Combo::ctrl_v()),
            paste_delay_ms: 120,
            colors: ColorOverrides::default(),
        }
    }
}

impl Config {
    pub fn load_from(path: &Path) -> anyhow::Result<Config> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        toml::from_str(&text).with_context(|| format!("invalid config {}", path.display()))
    }

    pub fn path() -> anyhow::Result<PathBuf> {
        let dir = dirs::config_dir().context("no config directory")?;
        Ok(dir.join("cornerclip").join("config.toml"))
    }

    pub fn load() -> anyhow::Result<Config> {
        Self::load_from(&Self::path()?)
    }

    /// For daemon startup: a broken file must not keep the clipboard manager from running.
    pub fn load_or_default_from(path: &Path) -> Config {
        Self::load_from(path).unwrap_or_else(|e| {
            tracing::warn!("{e:#}; starting with default settings");
            Config::default()
        })
    }

    pub fn load_or_default() -> Config {
        match Self::path() {
            Ok(p) => Self::load_or_default_from(&p),
            Err(_) => Config::default(),
        }
    }
}

/// `$XDG_DATA_HOME/cornerclip` (default `~/.local/share/cornerclip`).
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("cornerclip")
}

/// `$XDG_RUNTIME_DIR/cornerclip.sock`, falling back to `/tmp/cornerclip-$UID.sock`.
pub fn socket_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d).join("cornerclip.sock"),
        _ => {
            // SAFETY: getuid has no preconditions and cannot fail.
            let uid = unsafe { libc_getuid() };
            PathBuf::from(format!("/tmp/cornerclip-{uid}.sock"))
        }
    }
}

unsafe extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn write(dir: &tempfile::TempDir, body: &str) -> std::path::PathBuf {
        let p = dir.path().join("config.toml");
        std::fs::write(&p, body).unwrap();
        p
    }

    #[test]
    fn ui_defaults_match_current_look() {
        let c = Config::default();
        assert_eq!(c.padding, 8.0);
        assert_eq!(c.spacing, 8.0);
        assert_eq!((c.row_padding_x, c.row_padding_y), (10.0, 8.0));
        assert_eq!(c.font_size, 13.0);
        assert_eq!(c.icon_size, 14.0);
        assert_eq!(c.thumbnail_size, 96);
        assert_eq!(c.scrollbar_width, 6.0);
        assert!(c.dividers);
        assert!(c.colors.divider.is_none());
    }

    #[test]
    fn ui_keys_override() {
        let d = tempfile::tempdir().unwrap();
        let p = write(
            &d,
            "padding = 12\nfont_size = 15.5\nthumbnail_size = 160\ndividers = false\n\
             [colors]\ndivider = \"#222222\"\n",
        );
        let c = Config::load_from(&p).unwrap();
        assert_eq!(c.padding, 12.0);
        assert_eq!(c.font_size, 15.5);
        assert_eq!(c.thumbnail_size, 160);
        assert!(!c.dividers);
        assert_eq!(c.colors.divider.as_deref(), Some("#222222"));
        assert_eq!(c.spacing, 8.0);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load_from(Path::new("/nonexistent/x.toml")).unwrap();
        assert_eq!(c.history_limit, 100);
        assert_eq!((c.width, c.height), (380, 520));
        assert_eq!(c.margin, 0);
        assert_eq!(c.corner_radius, 0.0);
        assert_eq!(c.anchor, Anchor::BottomRight);
        assert_eq!(c.max_item_bytes, 20 * 1024 * 1024);
        assert!(c.colors.accent.is_none());
    }

    #[test]
    fn partial_file_overrides_only_given_keys() {
        let d = tempfile::tempdir().unwrap();
        let p = write(&d, "history_limit = 50\nanchor = \"top-left\"\n");
        let c = Config::load_from(&p).unwrap();
        assert_eq!(c.history_limit, 50);
        assert_eq!(c.anchor, Anchor::TopLeft);
        assert_eq!(c.width, 380);
        assert_eq!(c.margin, 0);
    }

    #[test]
    fn paste_defaults_and_overrides() {
        let c = Config::default();
        assert_eq!(c.paste_keys, Some(crate::paste::Combo::ctrl_v()));
        assert_eq!(c.paste_delay_ms, 120);
        let d = tempfile::tempdir().unwrap();
        let p = write(&d, "paste_keys = \"off\"\npaste_delay_ms = 300\n");
        let c = Config::load_from(&p).unwrap();
        assert_eq!(c.paste_keys, None);
        assert_eq!(c.paste_delay_ms, 300);
        let p = write(&d, "paste_keys = \"ctrl+shift+v\"\n");
        assert!(Config::load_from(&p).unwrap().paste_keys.is_some());
    }

    #[test]
    fn bad_paste_keys_is_a_config_error() {
        let d = tempfile::tempdir().unwrap();
        let p = write(&d, "paste_keys = \"ctrl+nope\"\n");
        assert!(Config::load_from(&p).is_err());
    }

    #[test]
    fn color_overrides_parse() {
        let d = tempfile::tempdir().unwrap();
        let p = write(&d, "[colors]\naccent = \"#FF0000\"\n");
        let c = Config::load_from(&p).unwrap();
        assert_eq!(c.colors.accent.as_deref(), Some("#FF0000"));
    }

    #[test]
    fn broken_toml_at_startup_falls_back_to_defaults() {
        let d = tempfile::tempdir().unwrap();
        let p = write(&d, "history_limit = [");
        let c = Config::load_or_default_from(&p);
        assert_eq!(c.history_limit, 100);
        assert_eq!(c.width, 380);
    }

    #[test]
    fn broken_toml_reports_path() {
        let d = tempfile::tempdir().unwrap();
        let p = write(&d, "history_limit = [");
        let err = Config::load_from(&p).unwrap_err();
        assert!(format!("{err:#}").contains(&p.display().to_string()));
    }
}
