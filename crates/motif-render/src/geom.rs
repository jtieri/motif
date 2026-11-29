//! Rectangles in scene coordinates.

/// An axis-aligned rectangle, in scene pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Rect {
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) fn right(self) -> f32 {
        self.x + self.w
    }

    pub(crate) fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// Shrinks the rectangle by `d` on every side.
    pub(crate) fn inset(self, d: f32) -> Self {
        self.inset_xy(d, d)
    }

    /// Shrinks the rectangle by `dx` on the left and right and `dy` on the
    /// top and bottom.
    pub(crate) fn inset_xy(self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.x + dx,
            self.y + dy,
            (self.w - 2.0 * dx).max(0.0),
            (self.h - 2.0 * dy).max(0.0),
        )
    }

    /// Splits off the top `h` pixels, returning the top part and the rest.
    pub(crate) fn split_top(self, h: f32) -> (Self, Self) {
        let h = h.clamp(0.0, self.h);
        (
            Self::new(self.x, self.y, self.w, h),
            Self::new(self.x, self.y + h, self.w, self.h - h),
        )
    }

    /// Splits off the bottom `h` pixels, returning the rest and the bottom part.
    pub(crate) fn split_bottom(self, h: f32) -> (Self, Self) {
        let (top, bottom) = self.split_top(self.h - h.clamp(0.0, self.h));
        (top, bottom)
    }

    /// Splits off the left `w` pixels, returning the left part and the rest.
    pub(crate) fn split_left(self, w: f32) -> (Self, Self) {
        let w = w.clamp(0.0, self.w);
        (
            Self::new(self.x, self.y, w, self.h),
            Self::new(self.x + w, self.y, self.w - w, self.h),
        )
    }

    /// Splits the rectangle into a left and a right part with `gap` pixels
    /// between them; the left part gets `fraction` of the remaining width.
    pub(crate) fn columns(self, fraction: f32, gap: f32) -> (Self, Self) {
        let left = ((self.w - gap) * fraction).round();
        let (l, rest) = self.split_left(left);
        (l, rest.split_left(gap).1)
    }

    /// Splits the rectangle into a top and a bottom part with `gap` pixels
    /// between them; the top part gets `fraction` of the remaining height.
    pub(crate) fn rows(self, fraction: f32, gap: f32) -> (Self, Self) {
        let top = ((self.h - gap) * fraction).round();
        let (t, rest) = self.split_top(top);
        (t, rest.split_top(gap).1)
    }

    /// Returns a rectangle of the given size centered on this one.
    pub(crate) fn centered(self, w: f32, h: f32) -> Self {
        Self::new(
            (self.x + (self.w - w) / 2.0).round(),
            (self.y + (self.h - h) / 2.0).round(),
            w,
            h,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_with_gaps() {
        let r = Rect::new(0.0, 0.0, 110.0, 50.0);
        let (l, rt) = r.columns(0.5, 10.0);
        assert_eq!(l, Rect::new(0.0, 0.0, 50.0, 50.0));
        assert_eq!(rt, Rect::new(60.0, 0.0, 50.0, 50.0));
        let (t, b) = r.split_bottom(20.0);
        assert_eq!(t.h, 30.0);
        assert_eq!(b, Rect::new(0.0, 30.0, 110.0, 20.0));
    }

    #[test]
    fn insets_never_go_negative() {
        assert_eq!(Rect::new(0.0, 0.0, 4.0, 4.0).inset(5.0).w, 0.0);
    }
}
