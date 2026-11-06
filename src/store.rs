use crate::model::{Content, Entry, EntryId, Kind};
use anyhow::{Context, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};

const DEFAULT_THUMB_SIZE: u32 = 96;

pub struct Store {
    db: Connection,
    images: PathBuf,
    history_limit: usize,
    thumb_size: u32,
}

fn kind_code(k: Kind) -> i64 {
    match k {
        Kind::Text => 0,
        Kind::Image => 1,
        Kind::Files => 2,
    }
}

fn kind_from(code: i64) -> anyhow::Result<Kind> {
    Ok(match code {
        0 => Kind::Text,
        1 => Kind::Image,
        2 => Kind::Files,
        other => bail!("unknown entry kind {other}"),
    })
}

fn ext_for(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => "bin",
    }
}

/// Search covers this many bytes of a text entry.
const SEARCH_CAP: usize = 8 * 1024;

fn search_text(kind: Kind, text: Option<&str>, uris: Option<&str>) -> String {
    match kind {
        Kind::Text => {
            let t = text.unwrap_or_default();
            let mut end = t.len().min(SEARCH_CAP);
            while !t.is_char_boundary(end) {
                end -= 1;
            }
            t[..end].to_lowercase()
        }
        Kind::Files => uris
            .unwrap_or_default()
            .lines()
            .map(crate::model::file_name)
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase(),
        Kind::Image => String::new(),
    }
}

fn hex(h: &[u8; 32]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Store {
    pub fn open(dir: &Path, history_limit: usize) -> anyhow::Result<Store> {
        let images = dir.join("images");
        std::fs::create_dir_all(&images)
            .with_context(|| format!("creating {}", images.display()))?;
        let db_path = dir.join("history.sqlite3");
        let db = Connection::open(&db_path)
            .with_context(|| format!("opening {}", db_path.display()))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS entries (
                 id         INTEGER PRIMARY KEY,
                 hash       BLOB NOT NULL UNIQUE,
                 kind       INTEGER NOT NULL,
                 preview    TEXT NOT NULL,
                 text       TEXT,
                 html       TEXT,
                 mime       TEXT,
                 image_file TEXT,
                 thumb_file TEXT,
                 uris       TEXT,
                 pinned     INTEGER NOT NULL DEFAULT 0,
                 created    INTEGER NOT NULL,
                 seq        INTEGER NOT NULL
             );",
        )?;
        Ok(Store { db, images, history_limit, thumb_size: DEFAULT_THUMB_SIZE })
    }

    /// Applies to thumbnails created from now on.
    pub fn set_thumbnail_size(&mut self, px: u32) {
        self.thumb_size = px.max(1);
    }

    pub fn set_history_limit(&mut self, limit: usize) -> anyhow::Result<()> {
        self.history_limit = limit;
        self.trim()
    }

    fn next_seq(&self) -> anyhow::Result<i64> {
        Ok(self
            .db
            .query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM entries", [], |r| r.get(0))?)
    }

    /// Insert or, when the same content already exists, move it to the top.
    pub fn insert(&mut self, c: &Content) -> anyhow::Result<EntryId> {
        let hash = c.hash();
        let seq = self.next_seq()?;
        let existing: Option<EntryId> = self
            .db
            .query_row("SELECT id FROM entries WHERE hash = ?1", [&hash[..]], |r| r.get(0))
            .optional()?;
        if let Some(id) = existing {
            self.db.execute(
                "UPDATE entries SET seq = ?1, created = ?2 WHERE id = ?3",
                params![seq, now(), id],
            )?;
            return Ok(id);
        }

        let (mut text, mut html, mut mime, mut image_file, mut thumb_file, mut uris) =
            (None, None, None, None, None, None);
        match c {
            Content::Text { plain, html: h } => {
                text = Some(plain.clone());
                html = h.clone();
            }
            Content::Image { mime: m, bytes } => {
                let stem = hex(&hash);
                let file = format!("{stem}.{}", ext_for(m));
                std::fs::write(self.images.join(&file), bytes)?;
                if let Ok(img) = image::load_from_memory(bytes) {
                    let thumb = format!("{stem}.thumb.png");
                    if img.thumbnail(self.thumb_size, self.thumb_size).save(self.images.join(&thumb)).is_ok() {
                        thumb_file = Some(thumb);
                    }
                }
                mime = Some(m.clone());
                image_file = Some(file);
            }
            Content::Files { uris: u } => uris = Some(u.join("\n")),
        }
        self.db.execute(
            "INSERT INTO entries (hash, kind, preview, text, html, mime, image_file, thumb_file, uris, pinned, created, seq)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11)",
            params![
                &hash[..],
                kind_code(c.kind()),
                c.preview(),
                text,
                html,
                mime,
                image_file,
                thumb_file,
                uris,
                now(),
                seq
            ],
        )?;
        let id = self.db.last_insert_rowid();
        self.trim()?;
        Ok(id)
    }

    fn trim(&mut self) -> anyhow::Result<()> {
        let victims: Vec<EntryId> = {
            let mut st = self.db.prepare(
                "SELECT id FROM entries WHERE pinned = 0 ORDER BY seq DESC LIMIT -1 OFFSET ?1",
            )?;
            st.query_map([self.history_limit as i64], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        for id in victims {
            self.delete(id)?;
        }
        Ok(())
    }

    pub fn list(&self) -> anyhow::Result<Vec<Entry>> {
        let mut st = self.db.prepare(
            "SELECT id, kind, preview, thumb_file, pinned, created, text, uris FROM entries
             ORDER BY pinned DESC, seq DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, EntryId>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })?;
        rows.map(|row| {
            let (id, kind, preview, thumb, pinned, created, text, uris) = row?;
            let kind = kind_from(kind)?;
            Ok(Entry {
                id,
                kind,
                search: search_text(kind, text.as_deref(), uris.as_deref()),
                preview,
                thumb_path: thumb.map(|t| self.images.join(t)),
                pinned,
                created,
            })
        })
        .collect()
    }

    pub fn content(&self, id: EntryId) -> anyhow::Result<Content> {
        let (kind, text, html, mime, image_file, uris) = self
            .db
            .query_row(
                "SELECT kind, text, html, mime, image_file, uris FROM entries WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()?
            .with_context(|| format!("no entry {id}"))?;
        Ok(match kind_from(kind)? {
            Kind::Text => Content::Text { plain: text.unwrap_or_default(), html },
            Kind::Image => {
                let file = image_file.context("image entry without file")?;
                let path = self.images.join(&file);
                let bytes =
                    std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
                Content::Image { mime: mime.unwrap_or_else(|| "image/png".into()), bytes }
            }
            Kind::Files => Content::Files {
                uris: uris.unwrap_or_default().lines().map(String::from).collect(),
            },
        })
    }

    pub fn set_pinned(&mut self, id: EntryId, pinned: bool) -> anyhow::Result<()> {
        if pinned {
            self.db.execute("UPDATE entries SET pinned = 1 WHERE id = ?1", [id])?;
        } else {
            // Back to the top of the history: an old pin would otherwise be the oldest
            // unpinned entry and get evicted by trim() the moment it is unpinned.
            let seq = self.next_seq()?;
            self.db
                .execute("UPDATE entries SET pinned = 0, seq = ?1 WHERE id = ?2", params![seq, id])?;
        }
        self.trim()
    }

    pub fn delete(&mut self, id: EntryId) -> anyhow::Result<()> {
        let files: Option<(Option<String>, Option<String>)> = self
            .db
            .query_row(
                "SELECT image_file, thumb_file FROM entries WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        self.db.execute("DELETE FROM entries WHERE id = ?1", [id])?;
        if let Some((img, thumb)) = files {
            for f in [img, thumb].into_iter().flatten() {
                let _ = std::fs::remove_file(self.images.join(f));
            }
        }
        Ok(())
    }

    pub fn clear_unpinned(&mut self) -> anyhow::Result<()> {
        let ids: Vec<EntryId> = {
            let mut st = self.db.prepare("SELECT id FROM entries WHERE pinned = 0")?;
            st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        for id in ids {
            self.delete(id)?;
        }
        Ok(())
    }

    pub fn latest(&self) -> anyhow::Result<Option<EntryId>> {
        Ok(self
            .db
            .query_row("SELECT id FROM entries ORDER BY seq DESC LIMIT 1", [], |r| r.get(0))
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Content, Kind};

    fn text(s: &str) -> Content {
        Content::Text { plain: s.into(), html: None }
    }

    fn png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(200, 100, image::Rgba([255, 0, 0, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn previews(s: &Store) -> Vec<String> {
        s.list().unwrap().into_iter().map(|e| e.preview).collect()
    }

    #[test]
    fn insert_and_list_newest_first() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        s.insert(&text("a")).unwrap();
        s.insert(&text("b")).unwrap();
        assert_eq!(previews(&s), ["b", "a"]);
    }

    #[test]
    fn insert_same_hash_bumps_not_duplicates() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        let a = s.insert(&text("a")).unwrap();
        s.insert(&text("b")).unwrap();
        let a2 = s.insert(&text("a")).unwrap();
        assert_eq!(a, a2);
        assert_eq!(previews(&s), ["a", "b"]);
    }

    #[test]
    fn history_limit_evicts_oldest_unpinned() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        for i in 0..101 {
            s.insert(&text(&format!("t{i}"))).unwrap();
        }
        let p = previews(&s);
        assert_eq!(p.len(), 100);
        assert_eq!(p[0], "t100");
        assert!(!p.contains(&"t0".to_string()));
    }

    #[test]
    fn pinned_survive_limit_and_clear() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        let keep = s.insert(&text("keep")).unwrap();
        s.set_pinned(keep, true).unwrap();
        for i in 0..150 {
            s.insert(&text(&format!("t{i}"))).unwrap();
        }
        assert_eq!(s.list().unwrap().len(), 101);
        s.clear_unpinned().unwrap();
        let l = s.list().unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, keep);
        assert!(l[0].pinned);
    }

    #[test]
    fn unpinning_with_full_history_keeps_the_entry() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        let old = s.insert(&text("old pin")).unwrap();
        s.set_pinned(old, true).unwrap();
        for i in 0..150 {
            s.insert(&text(&format!("t{i}"))).unwrap();
        }
        s.set_pinned(old, false).unwrap();
        let l = s.list().unwrap();
        assert_eq!(l.len(), 100);
        assert_eq!(l[0].id, old, "unpinned entry returns to the top of the history");
    }

    #[test]
    fn pinned_listed_first() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        let old = s.insert(&text("old")).unwrap();
        s.insert(&text("new")).unwrap();
        s.set_pinned(old, true).unwrap();
        assert_eq!(previews(&s), ["old", "new"]);
        s.set_pinned(old, false).unwrap();
        // Unpinning returns the entry to the top of the history.
        assert_eq!(previews(&s), ["old", "new"]);
    }

    #[test]
    fn persists_across_reopen() {
        let d = tempfile::tempdir().unwrap();
        let id = {
            let mut s = Store::open(d.path(), 100).unwrap();
            s.insert(&text("x")).unwrap();
            let id = s.insert(&Content::Files { uris: vec!["file:///f".into()] }).unwrap();
            s.set_pinned(id, true).unwrap();
            id
        };
        let s = Store::open(d.path(), 100).unwrap();
        let l = s.list().unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].id, id);
        assert!(l[0].pinned);
        assert_eq!(l[0].kind, Kind::Files);
        match s.content(id).unwrap() {
            Content::Files { uris } => assert_eq!(uris, ["file:///f"]),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn image_roundtrip_with_thumbnail() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        let bytes = png();
        let id = s.insert(&Content::Image { mime: "image/png".into(), bytes: bytes.clone() }).unwrap();
        let e = &s.list().unwrap()[0];
        assert_eq!(e.kind, Kind::Image);
        let thumb = e.thumb_path.clone().expect("thumbnail");
        let t = image::open(&thumb).unwrap();
        assert!(t.width() <= 96 && t.height() <= 96);
        match s.content(id).unwrap() {
            Content::Image { mime, bytes: b } => {
                assert_eq!(mime, "image/png");
                assert_eq!(b, bytes);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn undecodable_image_saved_without_thumbnail() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        s.insert(&Content::Image { mime: "image/png".into(), bytes: vec![0, 1, 2] }).unwrap();
        let e = &s.list().unwrap()[0];
        assert!(e.thumb_path.is_none());
    }

    #[test]
    fn delete_removes_image_files() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        let id = s.insert(&Content::Image { mime: "image/png".into(), bytes: png() }).unwrap();
        let images = d.path().join("images");
        assert_eq!(std::fs::read_dir(&images).unwrap().count(), 2);
        s.delete(id).unwrap();
        assert_eq!(std::fs::read_dir(&images).unwrap().count(), 0);
        assert!(s.list().unwrap().is_empty());
    }

    #[test]
    fn eviction_removes_image_files() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 1).unwrap();
        s.insert(&Content::Image { mime: "image/png".into(), bytes: png() }).unwrap();
        s.insert(&text("t")).unwrap();
        assert_eq!(std::fs::read_dir(d.path().join("images")).unwrap().count(), 0);
    }

    #[test]
    fn thumbnail_respects_configured_size() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        s.set_thumbnail_size(40);
        s.insert(&Content::Image { mime: "image/png".into(), bytes: png() }).unwrap();
        let t = image::open(s.list().unwrap()[0].thumb_path.clone().unwrap()).unwrap();
        assert_eq!((t.width(), t.height()), (40, 20));
    }

    #[test]
    fn lowering_history_limit_applies_immediately() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        for i in 0..10 {
            s.insert(&text(&format!("t{i}"))).unwrap();
        }
        s.set_history_limit(3).unwrap();
        assert_eq!(previews(&s), ["t9", "t8", "t7"]);
    }

    #[test]
    fn search_text_covers_full_text_and_all_file_names() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        s.insert(&text("one\ntwo\nthree\nFOURTH line")).unwrap();
        s.insert(&Content::Files { uris: vec!["file:///x/a.txt".into(), "file:///x/Second%20File.md".into()] })
            .unwrap();
        let l = s.list().unwrap();
        assert!(l[0].search.contains("second file.md"), "{}", l[0].search);
        assert!(l[1].search.contains("fourth line"), "{}", l[1].search);
    }

    #[test]
    fn search_text_is_capped() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        s.insert(&text(&"ж".repeat(20_000))).unwrap();
        assert!(s.list().unwrap()[0].search.len() <= 8 * 1024);
    }

    #[test]
    fn latest_returns_newest_any() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path(), 100).unwrap();
        assert_eq!(s.latest().unwrap(), None);
        let a = s.insert(&text("a")).unwrap();
        s.set_pinned(a, true).unwrap();
        let b = s.insert(&text("b")).unwrap();
        assert_eq!(s.latest().unwrap(), Some(b));
        s.insert(&text("a")).unwrap();
        assert_eq!(s.latest().unwrap(), Some(a));
    }
}
