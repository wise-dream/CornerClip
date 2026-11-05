use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub const TEXT_MIMES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "TEXT",
    "STRING",
];
pub const HTML_MIME: &str = "text/html";
pub const URI_LIST_MIME: &str = "text/uri-list";
pub const GNOME_FILES_MIME: &str = "x-special/gnome-copied-files";
/// VS Code's private file list: one URI per line.
pub const VSCODE_FILES_MIME: &str = "code/file-list";

/// Text types under which file entries are also offered (as paths).
const FILE_TEXT_MIMES: [&str; 3] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

const PREVIEW_LINES: usize = 3;
const PREVIEW_LINE_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text { plain: String, html: Option<String> },
    Image { mime: String, bytes: Vec<u8> },
    Files { uris: Vec<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Image,
    Files,
}

pub type EntryId = i64;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: EntryId,
    pub kind: Kind,
    pub preview: String,
    /// Lowercased text the search filter matches: full text (capped) or all file names.
    pub search: String,
    pub thumb_path: Option<PathBuf>,
    pub pinned: bool,
    /// Unix seconds of the last copy.
    pub created: i64,
}

impl Content {
    pub fn kind(&self) -> Kind {
        match self {
            Content::Text { .. } => Kind::Text,
            Content::Image { .. } => Kind::Image,
            Content::Files { .. } => Kind::Files,
        }
    }

    /// Identity of the clipboard payload. HTML is ignored: the same visible text is the same item.
    pub fn hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        match self {
            Content::Text { plain, .. } => {
                h.update(b"text\0");
                h.update(plain.as_bytes());
            }
            Content::Image { bytes, .. } => {
                h.update(b"image\0");
                h.update(bytes);
            }
            Content::Files { uris } => {
                h.update(b"files\0");
                for u in uris {
                    h.update(u.as_bytes());
                    h.update(b"\n");
                }
            }
        }
        h.finalize().into()
    }

    pub fn offer_mimes(&self) -> Vec<String> {
        match self {
            Content::Text { html, .. } => {
                let mut m: Vec<String> = TEXT_MIMES.iter().map(|s| s.to_string()).collect();
                if html.is_some() {
                    m.push(HTML_MIME.into());
                }
                m
            }
            Content::Image { mime, .. } => vec![mime.clone()],
            Content::Files { .. } => {
                let mut m: Vec<String> =
                    vec![URI_LIST_MIME.into(), GNOME_FILES_MIME.into(), VSCODE_FILES_MIME.into()];
                // As text the files paste as their paths (terminals, editors).
                m.extend(FILE_TEXT_MIMES.iter().map(|s| s.to_string()));
                m
            }
        }
    }

    pub fn bytes_for(&self, mime: &str) -> Option<Vec<u8>> {
        match self {
            Content::Text { plain, html } => {
                if TEXT_MIMES.contains(&mime) {
                    Some(plain.as_bytes().to_vec())
                } else if mime == HTML_MIME {
                    html.as_ref().map(|h| h.as_bytes().to_vec())
                } else {
                    None
                }
            }
            Content::Image { mime: m, bytes } => (m == mime).then(|| bytes.clone()),
            Content::Files { uris } => match mime {
                URI_LIST_MIME => Some(uris.join("\r\n").into_bytes()),
                GNOME_FILES_MIME => Some(format!("copy\n{}", uris.join("\n")).into_bytes()),
                VSCODE_FILES_MIME => Some(uris.join("\n").into_bytes()),
                m if FILE_TEXT_MIMES.contains(&m) => Some(
                    uris.iter().map(|u| uri_to_path(u)).collect::<Vec<_>>().join("\n").into_bytes(),
                ),
                _ => None,
            },
        }
    }

    pub fn preview(&self) -> String {
        match self {
            Content::Text { plain, .. } => text_preview(plain),
            Content::Image { mime, .. } => mime.clone(),
            Content::Files { uris } => {
                let first = uris.first().map(|u| file_name(u)).unwrap_or_default();
                if uris.len() > 1 {
                    format!("{first} +{}", uris.len() - 1)
                } else {
                    first
                }
            }
        }
    }
}

fn text_preview(s: &str) -> String {
    let mut lines = s.lines().filter(|l| !l.trim().is_empty());
    let mut out: Vec<String> = Vec::new();
    let mut truncated = false;
    for line in lines.by_ref().take(PREVIEW_LINES) {
        let line = line.trim_end();
        if line.chars().count() > PREVIEW_LINE_CHARS {
            out.push(line.chars().take(PREVIEW_LINE_CHARS).collect());
            truncated = true;
            break;
        }
        out.push(line.to_string());
    }
    if lines.next().is_some() {
        truncated = true;
    }
    let mut p = out.join("\n");
    if truncated {
        p.push('…');
    }
    p
}

/// `file:///a/b%20c` -> `/a/b c`; other URIs are returned unchanged.
fn uri_to_path(uri: &str) -> String {
    match uri.strip_prefix("file://") {
        Some(path) => percent_decode(path),
        None => uri.to_string(),
    }
}

pub fn file_name(uri: &str) -> String {
    let path = uri.strip_prefix("file://").unwrap_or(uri);
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
    percent_decode(last)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Content {
        Content::Text { plain: s.into(), html: None }
    }

    #[test]
    fn files_preview_and_mimes() {
        let c = Content::Files {
            uris: vec!["file:///a/b%20c.txt".into(), "file:///d".into()],
        };
        assert_eq!(c.preview(), "b c.txt +1");
        assert_eq!(
            c.bytes_for("x-special/gnome-copied-files").unwrap(),
            b"copy\nfile:///a/b%20c.txt\nfile:///d".to_vec()
        );
        assert_eq!(
            c.bytes_for("text/uri-list").unwrap(),
            b"file:///a/b%20c.txt\r\nfile:///d".to_vec()
        );
        assert_eq!(
            c.offer_mimes(),
            vec![
                "text/uri-list",
                "x-special/gnome-copied-files",
                "code/file-list",
                "text/plain;charset=utf-8",
                "text/plain",
                "UTF8_STRING",
            ]
        );
        // Pasting files into a terminal or editor gives their paths.
        assert_eq!(c.bytes_for("text/plain").unwrap(), b"/a/b c.txt\n/d".to_vec());
        assert_eq!(c.bytes_for("UTF8_STRING").unwrap(), b"/a/b c.txt\n/d".to_vec());
        assert_eq!(
            c.bytes_for("code/file-list").unwrap(),
            b"file:///a/b%20c.txt\nfile:///d".to_vec()
        );
    }

    #[test]
    fn text_offer_mimes_include_html_only_when_present() {
        let plain = text("hi");
        assert!(!plain.offer_mimes().iter().any(|m| m == "text/html"));
        assert_eq!(plain.offer_mimes()[0], "text/plain;charset=utf-8");
        for m in ["text/plain", "UTF8_STRING", "TEXT", "STRING"] {
            assert!(plain.offer_mimes().iter().any(|x| x == m), "{m}");
            assert_eq!(plain.bytes_for(m).unwrap(), b"hi".to_vec());
        }
        let rich = Content::Text { plain: "hi".into(), html: Some("<b>hi</b>".into()) };
        assert!(rich.offer_mimes().iter().any(|m| m == "text/html"));
        assert_eq!(rich.bytes_for("text/html").unwrap(), b"<b>hi</b>".to_vec());
        assert!(plain.bytes_for("text/html").is_none());
    }

    #[test]
    fn image_offers_its_own_mime() {
        let c = Content::Image { mime: "image/png".into(), bytes: vec![1, 2, 3] };
        assert_eq!(c.offer_mimes(), vec!["image/png"]);
        assert_eq!(c.bytes_for("image/png").unwrap(), vec![1, 2, 3]);
        assert!(c.bytes_for("image/jpeg").is_none());
    }

    #[test]
    fn preview_truncates_long_text() {
        let long = "x".repeat(10_000);
        let p = text(&long).preview();
        assert!(p.chars().count() <= 201, "{}", p.chars().count());
        assert!(p.ends_with('…'));
    }

    #[test]
    fn preview_keeps_first_three_nonempty_lines() {
        let p = text("\n\none\n  \ntwo\nthree\nfour").preview();
        assert_eq!(p, "one\ntwo\nthree…");
    }

    #[test]
    fn hash_differs_by_kind_and_content() {
        assert_eq!(text("a").hash(), text("a").hash());
        assert_ne!(text("a").hash(), text("b").hash());
        let f = Content::Files { uris: vec!["a".into()] };
        assert_ne!(text("a").hash(), f.hash());
    }
}
