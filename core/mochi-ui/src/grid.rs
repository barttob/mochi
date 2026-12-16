//! Lays out window previews in an even grid and fits each preview inside its cell without stretching it.

use mochi_core::geometry::Rect;

/// Cells for `count` previews in `area`, row by row. The column count is the one that gives the largest
/// preview of the given aspect ratio (width / height). Empty when nothing fits.
pub fn grid(count: usize, area: Rect, gap: i32, aspect: f32) -> Vec<Rect> {
    let mut best: Option<(f32, i32, i32, i32, i32)> = None;
    for cols in 1..=count as i32 {
        let rows = (count as i32 + cols - 1) / cols;
        let cell_w = (area.width - gap * (cols + 1)) / cols;
        let cell_h = (area.height - gap * (rows + 1)) / rows;
        if cell_w <= 0 || cell_h <= 0 {
            continue;
        }
        let tile_w = (cell_w as f32).min(cell_h as f32 * aspect);
        let score = tile_w * tile_w / aspect;
        if best.is_none_or(|(s, ..)| score > s) {
            best = Some((score, cols, rows, cell_w, cell_h));
        }
    }
    let Some((_, cols, _, cell_w, cell_h)) = best else {
        return Vec::new();
    };
    (0..count as i32)
        .map(|i| {
            let (row, col) = (i / cols, i % cols);
            Rect::new(area.x + gap + col * (cell_w + gap), area.y + gap + row * (cell_h + gap), cell_w, cell_h)
        })
        .collect()
}

/// The largest rectangle with the source's aspect ratio that fits in `cell`, centred in it.
pub fn fit(source_width: i32, source_height: i32, cell: Rect) -> Rect {
    if source_width <= 0 || source_height <= 0 {
        return cell;
    }
    let scale = (cell.width as f32 / source_width as f32).min(cell.height as f32 / source_height as f32);
    let width = (source_width as f32 * scale).round() as i32;
    let height = (source_height as f32 * scale).round() as i32;
    Rect::new(cell.x + (cell.width - width) / 2, cell.y + (cell.height - height) / 2, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(inner: &Rect, outer: &Rect) -> bool {
        inner.x >= outer.x && inner.y >= outer.y && inner.right() <= outer.right() && inner.bottom() <= outer.bottom()
    }

    fn overlap(a: &Rect, b: &Rect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn ten_previews_fill_a_wide_area_in_four_columns() {
        let area = Rect::new(100, 50, 1600, 900);
        let cells = grid(10, area, 16, 16.0 / 9.0);
        assert_eq!(cells.len(), 10);
        let mut columns: Vec<i32> = cells.iter().map(|c| c.x).collect();
        columns.sort_unstable();
        columns.dedup();
        assert_eq!(columns.len(), 4);
        for (i, a) in cells.iter().enumerate() {
            assert!(inside(a, &area), "{a:?}");
            assert!(cells[i + 1..].iter().all(|b| !overlap(a, b)));
        }
    }

    #[test]
    fn tall_area_stacks_previews() {
        let cells = grid(3, Rect::new(0, 0, 400, 1600), 10, 16.0 / 9.0);
        assert!(cells.iter().all(|c| c.x == 10));
    }

    #[test]
    fn nothing_fits_in_a_tiny_area() {
        assert!(grid(10, Rect::new(0, 0, 20, 20), 16, 1.0).is_empty());
        assert!(grid(0, Rect::new(0, 0, 800, 600), 16, 1.0).is_empty());
    }

    #[test]
    fn fit_keeps_aspect_and_centres() {
        let cell = Rect::new(10, 10, 400, 400);
        assert_eq!(fit(1920, 1080, cell), Rect::new(10, 97, 400, 225));
        assert_eq!(fit(0, 1080, cell), cell);
    }
}
