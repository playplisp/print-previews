//! The autosizing "rich grid" from playplisp.com's apps list (`web/public/css/app-grid.css`,
//! `.grid-rich`), itself modelled on YouTube's home-page grid:
//!
//! ```css
//! grid-template-columns: repeat(auto-fill, minmax(max(min(250px, 100%), (100% - 2 * 20px) / 3), 1fr));
//! ```
//!
//! Columns are at least 250 px (or the whole width, if narrower), there are never more than
//! three, and they stretch to fill the row. There is no size slider: the window size is the
//! size control.

pub const GAP: f32 = 20.0;
pub const MIN_TILE: f32 = 250.0;
pub const MAX_COLUMNS: usize = 3;

/// (columns, tile width) for a content area `width` px wide.
pub fn layout(width: f32) -> (usize, f32) {
    let width = width.max(1.0);
    let min_tile = MIN_TILE.min(width).max((width - (MAX_COLUMNS as f32 - 1.0) * GAP) / MAX_COLUMNS as f32);
    // A small epsilon: (w + gap) / (min_tile + gap) is exactly 3.0 on paper above 790 px,
    // but float rounding can land just under it.
    let cols = (((width + GAP) / (min_tile + GAP) + 1e-3).floor() as usize).clamp(1, MAX_COLUMNS);
    let tile = (width - (cols as f32 - 1.0) * GAP) / cols as f32;
    (cols, tile.floor())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_is_one_full_width_column() {
        assert_eq!(layout(200.0), (1, 200.0));
        assert_eq!(layout(400.0), (1, 400.0));
    }

    #[test]
    fn two_columns_from_520() {
        assert_eq!(layout(519.0).0, 1);
        assert_eq!(layout(520.0), (2, 250.0));
    }

    #[test]
    fn three_columns_from_790_and_never_more() {
        assert_eq!(layout(789.0).0, 2);
        assert_eq!(layout(790.0), (3, 250.0));
        assert_eq!(layout(2560.0), (3, 840.0));
    }

    #[test]
    fn sweep_matches_the_css() {
        for w in 100..4000 {
            let (cols, tile) = layout(w as f32);
            let want = if w >= 790 { 3 } else if w >= 520 { 2 } else { 1 };
            assert_eq!(cols, want, "width {w}");
            assert!(tile * cols as f32 + GAP * (cols as f32 - 1.0) <= w as f32, "width {w} overflows");
        }
    }
}
