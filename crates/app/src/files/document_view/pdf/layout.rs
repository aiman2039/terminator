//! Pure sizing rules of the PDF viewer: zoom limits, render scale, page
//! places and the page texture cache.
use std::collections::VecDeque;

/// Smallest and largest zoom; 1.0 shows one PDF point as one UI point.
pub const MIN_ZOOM: f32 = 0.25;
pub const MAX_ZOOM: f32 = 5.0;
/// Longest side of one rendered page, in pixels.
pub const MAX_SIDE: f32 = 4096.0;
/// Page side kept for layout, in points (the PDF limit is 14 400).
pub const MAX_PAGE_POINTS: f32 = 14_400.0;
/// Space around and between pages, in UI points.
pub const GAP: f32 = 12.0;
/// Factor of one zoom step.
const STEP: f32 = 1.25;

/// `zoom` inside the limits; not a number gives 1.0.
pub fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

/// The next zoom one step in (`true`) or out.
pub fn zoom_step(zoom: f32, zoom_in: bool) -> f32 {
    clamp_zoom(if zoom_in { zoom * STEP } else { zoom / STEP })
}

/// Zoom that makes the widest page fill `available` UI points.
pub fn fit_zoom(widest: f32, available: f32) -> f32 {
    clamp_zoom((available - 2.0 * GAP) / widest.max(1.0))
}

/// A page side for layout: finite and inside `1..=MAX_PAGE_POINTS`.
pub fn page_side(points: f32) -> f32 {
    if points.is_finite() {
        points.clamp(1.0, MAX_PAGE_POINTS)
    } else {
        1.0
    }
}

/// Pixels per PDF point for a page of `width` × `height` points (its real
/// size, not the layout size) at `zoom` on a `pixels_per_point` screen.
/// The longest side stays at most `MAX_SIDE`; `None` when the page cannot
/// give at least one pixel per side.
pub fn render_scale(width: f32, height: f32, zoom: f32, pixels_per_point: f32) -> Option<f32> {
    let longest = width.max(height);
    if !(width.is_finite() && height.is_finite()) || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let scale = (clamp_zoom(zoom) * pixels_per_point.max(0.5)).min(MAX_SIDE / longest);
    (scale.is_finite() && width.min(height) * scale >= 1.0).then_some(scale)
}

/// Whether a texture rendered at `have` is sharp enough for `want`.
pub fn close_enough(have: f32, want: f32) -> bool {
    have >= want * 0.9 && have <= want * 1.1
}

/// Top of each page, then the total height, in UI points at `zoom`.
pub fn page_tops(heights: impl IntoIterator<Item = f32>, zoom: f32) -> (Vec<f32>, f32) {
    let mut top = GAP;
    let mut tops = Vec::new();
    for height in heights {
        tops.push(top);
        top += height * zoom + GAP;
    }
    (tops, top)
}

/// Index of the page shown at content offset `y`.
pub fn page_at(tops: &[f32], y: f32) -> usize {
    tops.partition_point(|top| *top <= y).saturating_sub(1)
}

/// A least-recently-used cache of at most `capacity` entries.
pub struct Lru<K, V> {
    entries: VecDeque<(K, V)>,
    capacity: usize,
}

impl<K: PartialEq, V> Lru<K, V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    /// The value of `key`, now the most recently used.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(index)?;
        self.entries.push_back(entry);
        self.entries.back().map(|(_, value)| value)
    }

    /// Stores `value` as the most recently used; drops the oldest entry
    /// past the capacity.
    pub fn insert(&mut self, key: K, value: V) {
        self.entries.retain(|(k, _)| *k != key);
        self.entries.push_back((key, value));
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
