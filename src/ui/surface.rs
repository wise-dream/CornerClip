//! Lifecycle of the panel's layer surface: created on open, destroyed on close.
//!
//! Hiding a mapped surface instead (1x1, keyboard_interactivity = None) does not work on
//! COSMIC: the compositor keeps keyboard focus on it, so typing elsewhere would be swallowed.
//! layershellev cannot unmap a surface, so the surface is destroyed on every close.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Surface<I> {
    #[default]
    None,
    Shown(I),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step<I> {
    Nothing,
    Create,
    Destroy(I),
}

impl<I: Copy + Eq> Surface<I> {
    pub fn toggle(&mut self) -> Step<I> {
        match *self {
            Surface::None => Step::Create,
            Surface::Shown(_) => self.close(),
        }
    }

    pub fn created(&mut self, id: I) {
        *self = Surface::Shown(id);
    }

    pub fn close(&mut self) -> Step<I> {
        match std::mem::take(self) {
            Surface::Shown(id) => Step::Destroy(id),
            Surface::None => Step::Nothing,
        }
    }

    pub fn unfocused(&mut self, id: I) -> Step<I> {
        match *self {
            Surface::Shown(cur) if cur == id => self.close(),
            _ => Step::Nothing,
        }
    }

    pub fn destroyed(&mut self, id: I) {
        if *self == Surface::Shown(id) {
            *self = Surface::None;
        }
    }

    pub fn is_visible(&self) -> bool {
        matches!(self, Surface::Shown(_))
    }
}

#[cfg(test)]
mod tests {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Id(u64);
    type Surface = super::Surface<Id>;
    type Step = super::Step<Id>;

    fn id(n: u64) -> Id {
        Id(n)
    }

    #[test]
    fn toggle_creates_then_destroys() {
        let mut s = Surface::default();
        assert_eq!(s.toggle(), Step::Create);
        s.created(id(1));
        assert_eq!(s.toggle(), Step::Destroy(id(1)));
        assert_eq!(s, Surface::None);
        assert_eq!(s.toggle(), Step::Create);
    }

    #[test]
    fn close_destroys_only_when_shown() {
        let mut s = Surface::Shown(id(1));
        assert_eq!(s.close(), Step::Destroy(id(1)));
        assert_eq!(s.close(), Step::Nothing);
    }

    #[test]
    fn focus_loss_of_other_window_is_ignored() {
        let mut s = Surface::Shown(id(1));
        assert_eq!(s.unfocused(id(2)), Step::Nothing);
        assert_eq!(s.unfocused(id(1)), Step::Destroy(id(1)));
    }

    #[test]
    fn compositor_closing_the_surface_forgets_it() {
        let mut s = Surface::Shown(id(1));
        s.destroyed(id(1));
        assert_eq!(s, Surface::None);
        assert_eq!(s.toggle(), Step::Create);
    }

    #[test]
    fn visible_only_when_shown() {
        assert!(Surface::Shown(id(1)).is_visible());
        assert!(!Surface::None.is_visible());
    }
}
