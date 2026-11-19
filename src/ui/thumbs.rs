//! Thumbnails decoded ahead of time into RGBA handles.
//!
//! iced decodes path-based images on a background worker and only shows them on the next
//! redraw, which nothing triggers — thumbnails appeared about a second late. RGBA handles are
//! uploaded synchronously, so we decode the (small) thumbnails when the list refreshes.

use iced::widget::image::Handle;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Thumbs {
    map: HashMap<PathBuf, Handle>,
}

impl Thumbs {
    /// Keep exactly the given thumbnails, decoding only the ones not cached yet.
    pub fn prepare<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        let mut next = HashMap::new();
        for p in paths {
            let handle = match self.map.remove(p) {
                Some(h) => h,
                None => match image::open(p) {
                    Ok(img) => {
                        let rgba = img.into_rgba8();
                        Handle::from_rgba(rgba.width(), rgba.height(), rgba.into_raw())
                    }
                    Err(e) => {
                        tracing::debug!("thumbnail {}: {e}", p.display());
                        continue;
                    }
                },
            };
            next.insert(p.to_path_buf(), handle);
        }
        self.map = next;
    }

    pub fn get(&self, path: &Path) -> Option<&Handle> {
        self.map.get(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(dir: &std::path::Path, name: &str, w: u32, h: u32) -> PathBuf {
        let p = dir.join(name);
        image::RgbaImage::from_pixel(w, h, image::Rgba([1, 2, 3, 255])).save(&p).unwrap();
        p
    }

    #[test]
    fn thumbnails_are_decoded_to_rgba_handles() {
        let d = tempfile::tempdir().unwrap();
        let p = write_png(d.path(), "a.png", 40, 20);
        let mut t = Thumbs::default();
        t.prepare([p.as_path()]);
        match t.get(&p).expect("cached") {
            Handle::Rgba { width, height, .. } => assert_eq!((*width, *height), (40, 20)),
            other => panic!("expected an RGBA handle, got {other:?}"),
        }
    }

    #[test]
    fn same_path_keeps_same_handle_id() {
        let d = tempfile::tempdir().unwrap();
        let p = write_png(d.path(), "a.png", 4, 4);
        let mut t = Thumbs::default();
        t.prepare([p.as_path()]);
        let first = t.get(&p).unwrap().id();
        t.prepare([p.as_path()]);
        assert_eq!(t.get(&p).unwrap().id(), first);
    }

    #[test]
    fn unreadable_thumbnail_is_skipped() {
        let d = tempfile::tempdir().unwrap();
        let bad = d.path().join("bad.png");
        std::fs::write(&bad, b"not a png").unwrap();
        let mut t = Thumbs::default();
        t.prepare([bad.as_path(), d.path().join("missing.png").as_path()]);
        assert!(t.get(&bad).is_none());
    }

    #[test]
    fn entries_no_longer_listed_are_dropped() {
        let d = tempfile::tempdir().unwrap();
        let a = write_png(d.path(), "a.png", 4, 4);
        let b = write_png(d.path(), "b.png", 4, 4);
        let mut t = Thumbs::default();
        t.prepare([a.as_path(), b.as_path()]);
        t.prepare([b.as_path()]);
        assert!(t.get(&a).is_none());
        assert!(t.get(&b).is_some());
    }
}
