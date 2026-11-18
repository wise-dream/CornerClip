//! Panel logic independent of the toolkit: filtering, selection, vim-style key handling.

use crate::model::{Entry, EntryId, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Letters are commands (j/k/g/G/l/p/d/q, `/` to search).
    #[default]
    Normal,
    /// Letters go into the search query.
    Search,
}

#[derive(Debug, Default)]
pub struct PanelState {
    pub entries: Vec<Entry>,
    pub query: String,
    pub selected: usize,
    pub mode: Mode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Enter,
    ShiftEnter,
    Delete,
    Escape,
    Backspace,
    CtrlP,
    CtrlF,
    CtrlJ,
    CtrlK,
    Char(char),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    /// Put into the clipboard and paste into the previous window.
    Choose(EntryId),
    /// Put into the clipboard only.
    Copy(EntryId),
    Delete(EntryId),
    TogglePin(EntryId),
    Close,
}

enum Cmd {
    Move(isize),
    First,
    Last,
    Choose,
    Copy,
    Delete,
    Pin,
}

impl PanelState {
    pub fn visible(&self) -> Vec<&Entry> {
        if self.query.is_empty() {
            return self.entries.iter().collect();
        }
        let q = self.query.to_lowercase();
        self.entries
            .iter()
            .filter(|e| e.kind != Kind::Image && e.search.contains(&q))
            .collect()
    }

    pub fn selected_id(&self) -> Option<EntryId> {
        self.visible().get(self.selected).map(|e| e.id)
    }

    pub fn start_search(&mut self) {
        self.mode = Mode::Search;
    }

    /// Mouse over an entry: it becomes the single selection.
    pub fn hover(&mut self, id: EntryId) {
        if let Some(i) = self.visible().iter().position(|e| e.id == id) {
            self.selected = i;
        }
    }

    pub fn on_key(&mut self, k: Key) -> Action {
        let cmd = match (self.mode, k) {
            (Mode::Search, Key::Escape) => {
                self.mode = Mode::Normal;
                return Action::None;
            }
            (Mode::Normal, Key::Escape | Key::Char('q')) => return Action::Close,
            (_, Key::CtrlF) | (Mode::Normal, Key::Char('/')) => {
                self.start_search();
                return Action::None;
            }
            (Mode::Search, Key::Char(c)) => {
                self.query.push(c);
                self.selected = 0;
                return Action::None;
            }
            (Mode::Search, Key::Backspace) => {
                self.query.pop();
                self.selected = 0;
                return Action::None;
            }
            (_, Key::Up | Key::CtrlK) | (Mode::Normal, Key::Char('k')) => Cmd::Move(-1),
            (_, Key::Down | Key::CtrlJ) | (Mode::Normal, Key::Char('j')) => Cmd::Move(1),
            (Mode::Normal, Key::Char('g')) => Cmd::First,
            (Mode::Normal, Key::Char('G')) => Cmd::Last,
            (_, Key::Enter) | (Mode::Normal, Key::Char('l')) => Cmd::Choose,
            (_, Key::ShiftEnter) | (Mode::Normal, Key::Char('L')) => Cmd::Copy,
            (_, Key::Delete) | (Mode::Normal, Key::Char('d')) => Cmd::Delete,
            (_, Key::CtrlP) | (Mode::Normal, Key::Char('p')) => Cmd::Pin,
            _ => return Action::None,
        };
        let n = self.visible().len();
        let Some(id) = self.selected_id() else { return Action::None };
        match cmd {
            Cmd::Move(d) => {
                self.selected = self.selected.saturating_add_signed(d).min(n - 1);
                Action::None
            }
            Cmd::First => {
                self.selected = 0;
                Action::None
            }
            Cmd::Last => {
                self.selected = n - 1;
                Action::None
            }
            Cmd::Choose => Action::Choose(id),
            Cmd::Copy => Action::Copy(id),
            Cmd::Delete => Action::Delete(id),
            Cmd::Pin => Action::TogglePin(id),
        }
    }

    pub fn set_entries(&mut self, entries: Vec<Entry>) {
        let keep = self.selected_id();
        self.entries = entries;
        let vis = self.visible();
        self.selected = keep
            .and_then(|id| vis.iter().position(|e| e.id == id))
            .unwrap_or_else(|| self.selected.min(vis.len().saturating_sub(1)));
    }

    /// Called whenever the panel opens: normal mode, no filter, first entry selected.
    pub fn reset(&mut self) {
        self.query.clear();
        self.selected = 0;
        self.mode = Mode::Normal;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Entry, Kind};

    fn e(id: i64, kind: Kind, preview: &str) -> Entry {
        Entry {
            id,
            kind,
            preview: preview.into(),
            search: preview.to_lowercase(),
            thumb_path: None,
            pinned: false,
            created: 0,
        }
    }

    fn state() -> PanelState {
        let mut s = PanelState::default();
        s.set_entries(vec![
            e(1, Kind::Text, "Hello World"),
            e(2, Kind::Image, "image/png"),
            e(3, Kind::Files, "report.pdf"),
            e(4, Kind::Text, "another hello"),
        ]);
        s
    }

    fn ids(s: &PanelState) -> Vec<i64> {
        s.visible().iter().map(|e| e.id).collect()
    }

    fn keys(s: &mut PanelState, text: &str) {
        for c in text.chars() {
            s.on_key(Key::Char(c));
        }
    }

    fn search(s: &mut PanelState, text: &str) {
        s.on_key(Key::CtrlF);
        keys(s, text);
    }

    #[test]
    fn opens_in_normal_mode() {
        assert_eq!(state().mode, Mode::Normal);
    }

    #[test]
    fn normal_mode_letters_do_not_type() {
        let mut s = state();
        keys(&mut s, "xyz");
        assert_eq!(s.query, "");
        assert_eq!(s.mode, Mode::Normal);
    }

    #[test]
    fn normal_jk_move_and_clamp() {
        let mut s = state();
        s.on_key(Key::Char('k'));
        assert_eq!(s.selected, 0);
        keys(&mut s, "jjjjjj");
        assert_eq!(s.selected, 3);
        s.on_key(Key::Char('k'));
        assert_eq!(s.selected, 2);
    }

    #[test]
    fn normal_g_and_shift_g_jump() {
        let mut s = state();
        s.on_key(Key::Char('G'));
        assert_eq!(s.selected, 3);
        s.on_key(Key::Char('g'));
        assert_eq!(s.selected, 0);
    }

    #[test]
    fn normal_l_and_enter_choose() {
        let mut s = state();
        s.on_key(Key::Char('j'));
        assert_eq!(s.on_key(Key::Char('l')), Action::Choose(2));
        assert_eq!(s.on_key(Key::Enter), Action::Choose(2));
    }

    #[test]
    fn shift_enter_and_shift_l_copy_without_paste() {
        let mut s = state();
        s.on_key(Key::Char('j'));
        assert_eq!(s.on_key(Key::ShiftEnter), Action::Copy(2));
        assert_eq!(s.on_key(Key::Char('L')), Action::Copy(2));
        s.start_search();
        assert_eq!(s.on_key(Key::ShiftEnter), Action::Copy(2));
    }

    #[test]
    fn normal_p_and_d_target_selected() {
        let mut s = state();
        s.on_key(Key::Char('j'));
        assert_eq!(s.on_key(Key::Char('p')), Action::TogglePin(2));
        assert_eq!(s.on_key(Key::Char('d')), Action::Delete(2));
        assert_eq!(s.on_key(Key::CtrlP), Action::TogglePin(2));
        assert_eq!(s.on_key(Key::Delete), Action::Delete(2));
    }

    #[test]
    fn normal_q_and_esc_close() {
        let mut s = state();
        assert_eq!(s.on_key(Key::Char('q')), Action::Close);
        assert_eq!(s.on_key(Key::Escape), Action::Close);
    }

    #[test]
    fn slash_and_ctrl_f_start_search() {
        let mut s = state();
        s.on_key(Key::Char('/'));
        assert_eq!(s.mode, Mode::Search);
        assert_eq!(s.query, "");
        let mut s = state();
        s.on_key(Key::CtrlF);
        assert_eq!(s.mode, Mode::Search);
        let mut s = state();
        s.start_search();
        assert_eq!(s.mode, Mode::Search);
    }

    #[test]
    fn typing_filters_case_insensitive_and_resets_selection() {
        let mut s = state();
        s.on_key(Key::Down);
        search(&mut s, "HELLO");
        assert_eq!(ids(&s), [1, 4]);
        assert_eq!(s.selected, 0);
        s.on_key(Key::Backspace);
        assert_eq!(s.query, "HELL");
    }

    #[test]
    fn search_letters_do_not_navigate() {
        let mut s = state();
        search(&mut s, "jpdq");
        assert_eq!(s.query, "jpdq");
        assert_eq!(s.mode, Mode::Search);
    }

    #[test]
    fn search_matches_beyond_the_preview() {
        let mut s = PanelState::default();
        let mut long = e(7, Kind::Text, "first lines only");
        long.search = "first lines only\n…\nhidden needle".into();
        s.set_entries(vec![long, e(8, Kind::Text, "other")]);
        search(&mut s, "Needle");
        assert_eq!(ids(&s), [7]);
    }

    #[test]
    fn files_match_by_name() {
        let mut s = state();
        search(&mut s, "report");
        assert_eq!(ids(&s), [3]);
    }

    #[test]
    fn images_hidden_while_searching() {
        let mut s = state();
        assert_eq!(ids(&s), [1, 2, 3, 4]);
        search(&mut s, "png");
        assert_eq!(ids(&s), Vec::<i64>::new());
    }

    #[test]
    fn up_down_clamp() {
        let mut s = state();
        s.on_key(Key::Up);
        assert_eq!(s.selected, 0);
        for _ in 0..10 {
            s.on_key(Key::Down);
        }
        assert_eq!(s.selected, 3);
    }

    #[test]
    fn search_moves_with_arrows_and_ctrl_jk() {
        let mut s = state();
        search(&mut s, "hello");
        s.on_key(Key::Down);
        assert_eq!(s.selected, 1);
        s.on_key(Key::CtrlK);
        assert_eq!(s.selected, 0);
        s.on_key(Key::CtrlJ);
        assert_eq!(s.on_key(Key::Enter), Action::Choose(4));
    }

    #[test]
    fn esc_in_search_keeps_filter_then_closes() {
        let mut s = state();
        search(&mut s, "hello");
        assert_eq!(s.on_key(Key::Escape), Action::None);
        assert_eq!(s.mode, Mode::Normal);
        assert_eq!(ids(&s), [1, 4]);
        assert_eq!(s.on_key(Key::Escape), Action::Close);
    }

    #[test]
    fn empty_list_enter_is_noop() {
        let mut s = PanelState::default();
        assert_eq!(s.on_key(Key::Enter), Action::None);
        assert_eq!(s.on_key(Key::Delete), Action::None);
        assert_eq!(s.on_key(Key::Down), Action::None);
        assert_eq!(s.on_key(Key::Char('l')), Action::None);
        assert_eq!(s.on_key(Key::Escape), Action::Close);
    }

    #[test]
    fn hover_moves_selection_to_entry() {
        let mut s = state();
        s.hover(3);
        assert_eq!(s.selected, 2);
        s.on_key(Key::Char('j'));
        assert_eq!(s.selected_id(), Some(4));
        s.hover(999);
        assert_eq!(s.selected_id(), Some(4));
    }

    #[test]
    fn hover_respects_filter() {
        let mut s = state();
        search(&mut s, "hello");
        s.hover(4);
        assert_eq!(s.selected, 1);
    }

    #[test]
    fn set_entries_keeps_selection_by_id() {
        let mut s = state();
        s.on_key(Key::Down);
        s.on_key(Key::Down); // id 3
        s.set_entries(vec![
            e(9, Kind::Text, "new"),
            e(1, Kind::Text, "Hello World"),
            e(3, Kind::Files, "report.pdf"),
        ]);
        assert_eq!(s.selected_id(), Some(3));
        s.set_entries(vec![e(9, Kind::Text, "new")]);
        assert_eq!(s.selected, 0);
    }

    #[test]
    fn reset_clears_query_selection_and_mode() {
        let mut s = state();
        search(&mut s, "x");
        s.on_key(Key::Down);
        s.reset();
        assert_eq!(s.query, "");
        assert_eq!(s.selected, 0);
        assert_eq!(s.mode, Mode::Normal);
    }
}
