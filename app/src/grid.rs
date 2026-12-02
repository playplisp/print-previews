//! The autosizing "rich grid" from playplisp.com's apps list (`web/public/css/app-grid.css`,
//! `.grid-rich`), itself modelled on YouTube's home-page grid:
//!
//! ```css
//! grid-template-columns: repeat(auto-fill, minmax(max(min(250px, 100%), (100% - 5 * 20px) / 6), 1fr));
//! max-width: 2560px; margin: 0 auto;
//! ```
//!
//! Columns are at least 250 px (or the whole width, if narrower), there are never more than
//! six, and they stretch to fill the row. The content is never wider than `MAX_CONTENT` and
//! sits centred, so a full-screen ultrawide window does not make six huge tiles. There is no
//! size slider: the window size is the size control.

pub const GAP: f32 = 20.0;
pub const MIN_TILE: f32 = 250.0;
pub const MAX_COLUMNS: usize = 6;
/// The widest the grid content (and the toolbar rows) get, in px.
pub const MAX_CONTENT: f32 = 2560.0;

/// (columns, tile width) for a content area `width` px wide.
pub fn layout(width: f32) -> (usize, f32) {
    let width = width.clamp(1.0, MAX_CONTENT);
    let min_tile = MIN_TILE.min(width).max((width - (MAX_COLUMNS as f32 - 1.0) * GAP) / MAX_COLUMNS as f32);
    // A small epsilon: (w + gap) / (min_tile + gap) can be a whole number on paper but land
    // just under it in floats.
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
    fn a_column_every_270_px() {
        assert_eq!(layout(519.0).0, 1);
        assert_eq!(layout(520.0), (2, 250.0));
        assert_eq!(layout(789.0).0, 2);
        assert_eq!(layout(790.0), (3, 250.0));
        assert_eq!(layout(1060.0), (4, 250.0));
        assert_eq!(layout(1330.0), (5, 250.0));
        assert_eq!(layout(1600.0), (6, 250.0));
    }

    #[test]
    fn six_columns_at_most_and_capped_width() {
        assert_eq!(layout(2560.0), (6, 410.0));
        // Wider windows keep the 2560 px layout; the content sits centred.
        assert_eq!(layout(3440.0), (6, 410.0));
        assert_eq!(layout(5120.0), (6, 410.0));
    }

    #[test]
    fn sweep_matches_the_css() {
        for w in 100..6000 {
            let (cols, tile) = layout(w as f32);
            let want = if w < 520 { 1 } else { ((w as usize + 20) / 270).min(6) };
            assert_eq!(cols, want, "width {w}");
            let used = w.min(2560) as f32;
            assert!(tile * cols as f32 + GAP * (cols as f32 - 1.0) <= used, "width {w} overflows");
        }
    }
}
