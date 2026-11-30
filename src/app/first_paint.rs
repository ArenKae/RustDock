#[derive(Debug)]
pub struct FirstPaint {
    awaiting: bool,
    hide_pending: bool,
}

impl FirstPaint {
    pub fn new(awaiting: bool) -> Self {
        Self {
            awaiting,
            hide_pending: false,
        }
    }

    pub fn hide_now(&mut self) -> bool {
        if self.awaiting {
            self.hide_pending = true;
            false
        } else {
            true
        }
    }

    pub fn shown(&mut self) {
        self.awaiting = false;
        self.hide_pending = false;
    }

    pub fn painted(&mut self) -> bool {
        self.awaiting = false;
        std::mem::take(&mut self.hide_pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hide_before_the_first_paint_waits_for_it() {
        let mut paint = FirstPaint::new(true);
        assert!(!paint.hide_now());
        assert!(paint.painted());
    }

    #[test]
    fn the_hide_is_released_only_once() {
        let mut paint = FirstPaint::new(true);
        assert!(!paint.hide_now());
        assert!(paint.painted());
        assert!(!paint.painted());
    }

    #[test]
    fn a_paint_with_no_hide_waiting_hides_nothing() {
        let mut paint = FirstPaint::new(true);
        assert!(!paint.painted());
    }

    #[test]
    fn hides_after_the_first_paint_are_immediate() {
        let mut paint = FirstPaint::new(true);
        paint.painted();
        assert!(paint.hide_now());
        assert!(paint.hide_now());
    }

    #[test]
    fn showing_the_dock_cancels_a_waiting_hide() {
        let mut paint = FirstPaint::new(true);
        assert!(!paint.hide_now());
        paint.shown();
        assert!(!paint.painted());
        assert!(paint.hide_now());
    }

    #[test]
    fn a_dock_that_is_not_waiting_always_hides_at_once() {
        let mut paint = FirstPaint::new(false);
        assert!(paint.hide_now());
        assert!(!paint.painted());
    }
}
