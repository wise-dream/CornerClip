//! Decides what to read from a clipboard offer and turns the bytes into `Content`.

use crate::model::{Content, GNOME_FILES_MIME, HTML_MIME, URI_LIST_MIME, VSCODE_FILES_MIME};

pub const PASSWORD_HINT_MIME: &str = "x-kde-passwordManagerHint";

const IMAGE_PREFERENCE: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
const TEXT_PREFERENCE: [&str; 5] =
    ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadPlan {
    Skip,
    Text { plain: String, html: Option<String> },
    Image { mime: String },
    Files { mime: String },
}

/// Keep the representation that pastes best everywhere:
/// - files when a file manager (or VS Code) copied them, or a bare URI list was offered;
/// - otherwise plain text whenever there is any (links from browsers, spreadsheet cells
///   that also offer a picture);
/// - images only when no text is offered (screenshots, "copy image").
pub fn plan(offered: &[String]) -> ReadPlan {
    let has = |m: &str| offered.iter().any(|o| o == m);
    let text = TEXT_PREFERENCE.iter().find(|m| has(m));
    let from_file_manager = has(GNOME_FILES_MIME) || has(VSCODE_FILES_MIME);
    if has(URI_LIST_MIME) && (from_file_manager || text.is_none()) {
        return ReadPlan::Files { mime: URI_LIST_MIME.into() };
    }
    if has(VSCODE_FILES_MIME) {
        return ReadPlan::Files { mime: VSCODE_FILES_MIME.into() };
    }
    if let Some(m) = text {
        return ReadPlan::Text {
            plain: m.to_string(),
            html: has(HTML_MIME).then(|| HTML_MIME.to_string()),
        };
    }
    if let Some(m) = IMAGE_PREFERENCE.iter().find(|m| has(m)) {
        return ReadPlan::Image { mime: m.to_string() };
    }
    if let Some(m) = offered.iter().find(|o| o.starts_with("image/")) {
        return ReadPlan::Image { mime: m.clone() };
    }
    ReadPlan::Skip
}

pub fn needs_password_check(offered: &[String]) -> bool {
    offered.iter().any(|o| o == PASSWORD_HINT_MIME)
}

/// The password-manager hint was offered: skip the item if it says "secret", and also if it
/// could not be read (fail closed — better to miss a copy than to store a password).
pub fn hint_blocks(hint: Option<&[u8]>) -> bool {
    hint.is_none_or(is_secret_hint)
}

pub fn is_secret_hint(bytes: &[u8]) -> bool {
    bytes.trim_ascii() == b"secret"
}

pub fn build(
    plan: &ReadPlan,
    primary: Vec<u8>,
    html: Option<Vec<u8>>,
    max_bytes: usize,
) -> Option<Content> {
    if primary.len() > max_bytes {
        return None;
    }
    match plan {
        ReadPlan::Skip => None,
        ReadPlan::Text { .. } => {
            let plain = String::from_utf8(primary).ok()?;
            if plain.trim().is_empty() {
                return None;
            }
            let html = html
                .filter(|h| h.len() <= max_bytes)
                .and_then(|h| String::from_utf8(h).ok());
            Some(Content::Text { plain, html })
        }
        ReadPlan::Image { mime } => {
            (!primary.is_empty()).then(|| Content::Image { mime: mime.clone(), bytes: primary })
        }
        ReadPlan::Files { .. } => {
            let text = String::from_utf8(primary).ok()?;
            let uris: Vec<String> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(String::from)
                .collect();
            (!uris.is_empty()).then_some(Content::Files { uris })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Content;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    const MAX: usize = 20 * 1024 * 1024;

    #[test]
    fn file_manager_copy_is_files() {
        assert_eq!(
            plan(&v(&["text/plain", "text/uri-list", "x-special/gnome-copied-files"])),
            ReadPlan::Files { mime: "text/uri-list".into() }
        );
    }

    #[test]
    fn bare_uri_list_is_files() {
        assert_eq!(plan(&v(&["text/uri-list"])), ReadPlan::Files { mime: "text/uri-list".into() });
    }

    #[test]
    fn uri_list_with_plain_text_is_text() {
        // Browsers offer links as text/uri-list + text/plain: keep them pasteable as text.
        assert_eq!(
            plan(&v(&["text/uri-list", "text/plain"])),
            ReadPlan::Text { plain: "text/plain".into(), html: None }
        );
    }

    #[test]
    fn text_wins_over_image_when_both_offered() {
        // e.g. spreadsheet cells: image/png alongside plain text.
        assert_eq!(
            plan(&v(&["image/png", "text/plain;charset=utf-8", "text/html"])),
            ReadPlan::Text {
                plain: "text/plain;charset=utf-8".into(),
                html: Some("text/html".into())
            }
        );
    }

    #[test]
    fn vscode_file_list_is_read_as_files() {
        assert_eq!(
            plan(&v(&["code/file-list"])),
            ReadPlan::Files { mime: "code/file-list".into() }
        );
        let p = ReadPlan::Files { mime: "code/file-list".into() };
        assert_eq!(
            build(&p, b"file:///home/u/a.cpp\nfile:///home/u/b%20c.h".to_vec(), None, MAX),
            Some(Content::Files {
                uris: vec!["file:///home/u/a.cpp".into(), "file:///home/u/b%20c.h".into()]
            })
        );
    }

    #[test]
    fn standard_uri_list_wins_over_vscode_list() {
        assert_eq!(
            plan(&v(&["code/file-list", "text/uri-list"])),
            ReadPlan::Files { mime: "text/uri-list".into() }
        );
    }

    #[test]
    fn prefers_png_over_other_images() {
        assert_eq!(
            plan(&v(&["image/jpeg", "image/png", "text/html"])),
            ReadPlan::Image { mime: "image/png".into() }
        );
        assert_eq!(
            plan(&v(&["image/x-weird"])),
            ReadPlan::Image { mime: "image/x-weird".into() }
        );
    }

    #[test]
    fn picks_utf8_text_and_html() {
        assert_eq!(
            plan(&v(&["text/html", "UTF8_STRING", "text/plain;charset=utf-8"])),
            ReadPlan::Text {
                plain: "text/plain;charset=utf-8".into(),
                html: Some("text/html".into())
            }
        );
        assert_eq!(
            plan(&v(&["STRING", "UTF8_STRING"])),
            ReadPlan::Text { plain: "UTF8_STRING".into(), html: None }
        );
    }

    #[test]
    fn html_only_is_skipped() {
        assert_eq!(plan(&v(&["text/html"])), ReadPlan::Skip);
    }

    #[test]
    fn unknown_mimes_yield_none() {
        assert_eq!(plan(&v(&["application/x-qt-image"])), ReadPlan::Skip);
        assert_eq!(plan(&[]), ReadPlan::Skip);
    }

    #[test]
    fn unreadable_password_hint_blocks_storing() {
        assert!(hint_blocks(None));
        assert!(hint_blocks(Some(b"secret")));
        assert!(!hint_blocks(Some(b"public")));
    }

    #[test]
    fn password_hint_detected() {
        assert!(needs_password_check(&v(&["text/plain", "x-kde-passwordManagerHint"])));
        assert!(!needs_password_check(&v(&["text/plain"])));
        assert!(is_secret_hint(b"secret\n"));
        assert!(!is_secret_hint(b"public"));
    }

    #[test]
    fn whitespace_only_is_ignored() {
        let p = ReadPlan::Text { plain: "text/plain".into(), html: None };
        assert_eq!(build(&p, b"  \n\t".to_vec(), None, MAX), None);
    }

    #[test]
    fn text_built_with_html() {
        let p = ReadPlan::Text { plain: "text/plain".into(), html: Some("text/html".into()) };
        assert_eq!(
            build(&p, b"hi".to_vec(), Some(b"<b>hi</b>".to_vec()), MAX),
            Some(Content::Text { plain: "hi".into(), html: Some("<b>hi</b>".into()) })
        );
    }

    #[test]
    fn invalid_utf8_text_is_rejected() {
        let p = ReadPlan::Text { plain: "text/plain".into(), html: None };
        assert_eq!(build(&p, vec![0xff, 0xfe], None, MAX), None);
    }

    #[test]
    fn oversized_text_is_rejected() {
        let p = ReadPlan::Text { plain: "text/plain".into(), html: None };
        assert_eq!(build(&p, vec![b'a'; MAX + 1], None, MAX), None);
        assert!(build(&p, vec![b'a'; MAX], None, MAX).is_some());
    }

    #[test]
    fn oversized_image_is_rejected() {
        let p = ReadPlan::Image { mime: "image/png".into() };
        assert_eq!(build(&p, vec![0; MAX + 1], None, MAX), None);
        assert_eq!(
            build(&p, vec![1, 2], None, MAX),
            Some(Content::Image { mime: "image/png".into(), bytes: vec![1, 2] })
        );
    }

    #[test]
    fn uri_list_parsing() {
        let p = ReadPlan::Files { mime: "text/uri-list".into() };
        assert_eq!(
            build(&p, b"# c\r\nfile:///a\r\n\r\nfile:///b".to_vec(), None, MAX),
            Some(Content::Files { uris: vec!["file:///a".into(), "file:///b".into()] })
        );
        assert_eq!(build(&p, b"# only comment\r\n".to_vec(), None, MAX), None);
    }
}
