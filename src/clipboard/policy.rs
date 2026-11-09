//! Pure decisions for the clipboard thread.

/// Added to every offer cornerclip makes, so its own selections can be recognised without
/// reading them back (which would deadlock our own event loop).
pub const OWN_MARKER_MIME: &str = "application/x-cornerclip-owned";

pub fn is_own(offered: &[String]) -> bool {
    offered.iter().any(|m| m == OWN_MARKER_MIME)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reown {
    Latest,
    Nothing,
}

/// When the source app quits the selection becomes empty; we take ownership of the latest
/// entry once, and not again until somebody else copies something (no ping-pong loops).
/// Only if that last foreign copy was actually stored: after a skipped one (password,
/// oversized, unknown format) the clipboard stays empty instead of getting an older entry.
#[derive(Debug, Default)]
pub struct Policy {
    reowned: bool,
    last_stored: bool,
}

impl Policy {
    /// Somebody else set the selection.
    pub fn on_foreign(&mut self) {
        self.reowned = false;
        self.last_stored = false;
    }

    /// That foreign selection made it into the history.
    pub fn on_stored(&mut self) {
        self.last_stored = true;
    }

    pub fn on_cleared(&mut self) -> Reown {
        if self.reowned || !self.last_stored {
            Reown::Nothing
        } else {
            self.reowned = true;
            Reown::Latest
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn own_selection_is_ignored() {
        assert!(is_own(&v(&["text/plain", OWN_MARKER_MIME])));
        assert!(!is_own(&v(&["text/plain"])));
    }

    #[test]
    fn selection_cleared_reowns_latest() {
        let mut p = Policy::default();
        p.on_foreign();
        p.on_stored();
        assert_eq!(p.on_cleared(), Reown::Latest);
    }

    #[test]
    fn repeated_cleared_does_not_loop() {
        let mut p = Policy::default();
        p.on_foreign();
        p.on_stored();
        assert_eq!(p.on_cleared(), Reown::Latest);
        assert_eq!(p.on_cleared(), Reown::Nothing);
        p.on_foreign();
        p.on_stored();
        assert_eq!(p.on_cleared(), Reown::Latest);
    }

    #[test]
    fn skipped_copy_then_cleared_does_not_reown() {
        // e.g. a password (secret hint) or an oversized item: never stored, so a later
        // clear must leave the clipboard empty instead of pasting an older entry.
        let mut p = Policy::default();
        p.on_foreign();
        p.on_stored();
        p.on_foreign();
        assert_eq!(p.on_cleared(), Reown::Nothing);
    }

    #[test]
    fn cleared_before_any_copy_does_nothing() {
        assert_eq!(Policy::default().on_cleared(), Reown::Nothing);
    }
}
