use std::collections::HashMap;

use crate::frames::CustomFrame;

pub const BG_W: f32 = 1181.0;
pub const BG_H: f32 = 1748.0;
/// Document canvas in native units. Long side is `BG_H`; orientation and aspect follow the
/// active frame artwork so landscape frames produce a landscape canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DocCanvas {
    pub w: f32,
    pub h: f32,
}

impl DocCanvas {
    pub const PORTRAIT: DocCanvas = DocCanvas { w: BG_W, h: BG_H };
    pub const MIN_SHORT_SIDE: f32 = 320.0;

    pub fn for_frame(fw: u32, fh: u32) -> DocCanvas {
        if fw == 0 || fh == 0 {
            return Self::PORTRAIT;
        }
        let (fw, fh) = (fw as f32, fh as f32);
        let short = (BG_H * fw.min(fh) / fw.max(fh))
            .round()
            .clamp(Self::MIN_SHORT_SIDE, BG_H);
        if fw >= fh {
            DocCanvas { w: BG_H, h: short }
        } else {
            DocCanvas { w: short, h: BG_H }
        }
    }

    pub fn is_landscape(self) -> bool {
        self.w > self.h
    }

    pub fn full(self) -> InsertRect {
        InsertRect {
            x: 0.0,
            y: 0.0,
            w: self.w,
            h: self.h,
        }
    }

    pub fn pixel_size(self, scale: f32) -> (u32, u32) {
        (
            ((self.w * scale).round().max(1.0)) as u32,
            ((self.h * scale).round().max(1.0)) as u32,
        )
    }
}
pub const SAFE_X: f32 = 97.0;
pub const SAFE_Y: f32 = 109.0;
pub const SAFE_W: f32 = 993.0;
pub const SAFE_H: f32 = 1336.0;
pub const SHELL_MARGIN: f32 = 40.0;
pub const ROT_OFFSET: f32 = 28.0;
pub const MAX_PHOTOS: usize = 36;
pub const MAX_BATCH: usize = 200;
pub const PHOTO_CARD_W: f32 = 125.0;
pub const PHOTO_CARD_H: f32 = 78.0;
pub const THUMB_MAX_SIDE: u32 = 640;
pub const MIN_VISIBLE_SIDE: f32 = 24.0;
pub const MIN_SCALE: f32 = 0.1;
pub const MAX_SCALE: f32 = 5.0;
pub const MAX_CROP_ZOOM: f32 = 4.0;
pub const PROXY_MAX: u32 = 1400;
pub const DEFAULT_GAP: f32 = 14.0;
pub const DEFAULT_MARGIN: f32 = 20.0;
pub const MAX_HISTORY: usize = 60;
pub const DEFAULT_TITLE: &str = "我们的拼贴";
pub const CORNERS: [[f32; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
pub const FRAME_HANDLES: [[f32; 2]; 8] = [
    [-1.0, -1.0],
    [1.0, -1.0],
    [1.0, 1.0],
    [-1.0, 1.0],
    [0.0, -1.0],
    [1.0, 0.0],
    [0.0, 1.0],
    [-1.0, 0.0],
];
pub const MIN_INSERT_SIDE: f32 = 48.0;
pub const ROTATIONS: [f32; 10] = [-2.8, 2.2, 1.6, -2.0, 2.8, -2.2, -1.4, 2.6, 1.8, -2.6];
pub const JITTERS: [f32; 10] = [0.0, 4.0, -4.0, -5.0, 3.0, 5.0, -2.0, 4.0, -4.0, 2.0];
pub const IMAGE_EXTS: [&str; 7] = ["jpg", "jpeg", "png", "webp", "gif", "bmp", "avif"];

pub type ItemId = u64;

pub fn clamp(v: f32, min: f32, max: f32) -> f32 {
    v.min(max).max(min)
}

pub fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

pub fn normalize_angle(angle: f32) -> f32 {
    ((((angle + 180.0) % 360.0) + 360.0) % 360.0) - 180.0
}

pub fn display_angle(angle: f32) -> i32 {
    let v = angle.round() as i32;
    if v == 0 { 0 } else { v }
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = clamp(t, 0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutKind {
    Grid,
    Hero,
    Scatter,
}

impl LayoutKind {
    pub const ALL: [LayoutKind; 3] = [LayoutKind::Grid, LayoutKind::Hero, LayoutKind::Scatter];

    pub fn label(self) -> &'static str {
        match self {
            LayoutKind::Grid => "整齐网格",
            LayoutKind::Hero => "主次排版",
            LayoutKind::Scatter => "错落拼贴",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Collage,
    Batch,
}

/// Region of the canvas where photos are placed and (optionally) shown through the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InsertRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl InsertRect {
    #[cfg(test)]
    pub const FULL: InsertRect = InsertRect {
        x: 0.0,
        y: 0.0,
        w: BG_W,
        h: BG_H,
    };
    pub const DEFAULT: InsertRect = InsertRect {
        x: SAFE_X,
        y: SAFE_Y,
        w: SAFE_W,
        h: SAFE_H,
    };

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    /// Clamps the rect into the canvas while keeping a usable minimum size.
    pub fn normalized(self, canvas: DocCanvas) -> Self {
        let w = clamp(
            if self.w.is_finite() { self.w } else { SAFE_W },
            MIN_INSERT_SIDE,
            canvas.w.max(MIN_INSERT_SIDE),
        );
        let h = clamp(
            if self.h.is_finite() { self.h } else { SAFE_H },
            MIN_INSERT_SIDE,
            canvas.h.max(MIN_INSERT_SIDE),
        );
        let x = clamp(
            if self.x.is_finite() { self.x } else { 0.0 },
            0.0,
            (canvas.w - w).max(0.0),
        );
        let y = clamp(
            if self.y.is_finite() { self.y } else { 0.0 },
            0.0,
            (canvas.h - h).max(0.0),
        );
        Self { x, y, w, h }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameChoice {
    None,
    Builtin,
    Custom(String),
}

/// Moves the insert rect with the pointer grabbing at offset (off_x, off_y) from its origin.
pub fn move_insert_rect(
    start: InsertRect,
    off_x: f32,
    off_y: f32,
    nx: f32,
    ny: f32,
    canvas: DocCanvas,
) -> InsertRect {
    InsertRect {
        x: round2(clamp(nx - off_x, 0.0, (canvas.w - start.w).max(0.0))),
        y: round2(clamp(ny - off_y, 0.0, (canvas.h - start.h).max(0.0))),
        w: start.w,
        h: start.h,
    }
}

/// Writes layout targets into items (positions, sizes, rotation and cell styling).
pub fn apply_targets(items: &mut [Item], targets: &[LayoutTarget]) {
    for (it, t) in items.iter_mut().zip(targets.iter()) {
        it.x = t.x;
        it.y = t.y;
        it.w = t.w;
        it.h = t.h;
        it.rot = t.rot;
        it.base_w = t.w;
        it.base_h = t.h;
        it.border = t.border;
        it.radius = t.radius;
        it.shadow = t.shadow;
    }
}

/// Builds an insert rect from a drag between two canvas-native points, enforcing the minimum size.
pub fn draw_insert_rect(
    origin_x: f32,
    origin_y: f32,
    nx: f32,
    ny: f32,
    canvas: DocCanvas,
) -> InsertRect {
    let left = origin_x.min(nx).clamp(0.0, canvas.w);
    let right = origin_x.max(nx).clamp(0.0, canvas.w);
    let top = origin_y.min(ny).clamp(0.0, canvas.h);
    let bottom = origin_y.max(ny).clamp(0.0, canvas.h);
    InsertRect {
        x: left,
        y: top,
        w: (right - left).max(MIN_INSERT_SIDE),
        h: (bottom - top).max(MIN_INSERT_SIDE),
    }
    .normalized(canvas)
}

/// Resizes the insert rect by dragging `handle` (index into `FRAME_HANDLES`) to (nx, ny).
pub fn resize_insert_rect(
    start: InsertRect,
    handle: usize,
    nx: f32,
    ny: f32,
    canvas: DocCanvas,
) -> InsertRect {
    let signs = FRAME_HANDLES[handle.min(FRAME_HANDLES.len() - 1)];
    let (mut left, mut top, mut right, mut bottom) =
        (start.x, start.y, start.right(), start.bottom());
    if signs[0] < 0.0 {
        left = clamp(nx, 0.0, right - MIN_INSERT_SIDE);
    } else if signs[0] > 0.0 {
        right = clamp(nx, left + MIN_INSERT_SIDE, canvas.w);
    }
    if signs[1] < 0.0 {
        top = clamp(ny, 0.0, bottom - MIN_INSERT_SIDE);
    } else if signs[1] > 0.0 {
        bottom = clamp(ny, top + MIN_INSERT_SIDE, canvas.h);
    }
    InsertRect {
        x: round2(left),
        y: round2(top),
        w: round2(right - left),
        h: round2(bottom - top),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub radius: f32,
    pub border: f32,
    pub shadow: bool,
    pub flip_x: bool,
    pub flip_y: bool,
    /// Zoom of the photo inside its clipped tile (1.0 = cover fit).
    pub crop_zoom: f32,
    /// Normalized pan of the photo inside the slack left by cover fit / crop zoom, in [-1, 1].
    pub crop_x: f32,
    pub crop_y: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            radius: 0.0,
            border: 0.0,
            shadow: false,
            flip_x: false,
            flip_y: false,
            crop_zoom: 1.0,
            crop_x: 0.0,
            crop_y: 0.0,
        }
    }
}

impl Style {
    /// Clamped, finite zoom applied to the photo inside its tile.
    pub fn crop_zoom_eff(&self) -> f32 {
        if self.crop_zoom.is_finite() {
            clamp(self.crop_zoom, 1.0, MAX_CROP_ZOOM)
        } else {
            1.0
        }
    }

    /// Clamped horizontal pan in the normalized range `[-1, 1]`.
    pub fn crop_x_eff(&self) -> f32 {
        if self.crop_x.is_finite() {
            clamp(self.crop_x, -1.0, 1.0)
        } else {
            0.0
        }
    }

    /// Clamped vertical pan in the normalized range `[-1, 1]`.
    pub fn crop_y_eff(&self) -> f32 {
        if self.crop_y.is_finite() {
            clamp(self.crop_y, -1.0, 1.0)
        } else {
            0.0
        }
    }
}

/// Drawn photo rect inside a `w × h` tile: `(dw, dh, dx, dy)` where `dx/dy` is the top-left
/// offset of the scaled photo relative to the tile origin.
pub fn crop_tile_rect(
    photo_w: f32,
    photo_h: f32,
    w: f32,
    h: f32,
    style: &Style,
) -> (f32, f32, f32, f32) {
    if photo_w <= 0.0 || photo_h <= 0.0 || w <= 0.0 || h <= 0.0 {
        return (w, h, 0.0, 0.0);
    }
    let cover = (w / photo_w).max(h / photo_h) * style.crop_zoom_eff();
    let dw = photo_w * cover;
    let dh = photo_h * cover;
    let slack_x = ((dw - w) / 2.0).max(0.0);
    let slack_y = ((dh - h) / 2.0).max(0.0);
    (
        dw,
        dh,
        (w - dw) / 2.0 + style.crop_x_eff() * slack_x,
        (h - dh) / 2.0 + style.crop_y_eff() * slack_y,
    )
}

/// Half-range, in canvas-native units, that the photo can be panned on each axis at `zoom`
/// while still covering the whole tile.
pub fn crop_slack(photo_w: f32, photo_h: f32, w: f32, h: f32, zoom: f32) -> (f32, f32) {
    if photo_w <= 0.0 || photo_h <= 0.0 || w <= 0.0 || h <= 0.0 {
        return (0.0, 0.0);
    }
    let z = if zoom.is_finite() {
        clamp(zoom, 1.0, MAX_CROP_ZOOM)
    } else {
        1.0
    };
    let cover = (w / photo_w).max(h / photo_h) * z;
    (
        ((photo_w * cover - w) / 2.0).max(0.0),
        ((photo_h * cover - h) / 2.0).max(0.0),
    )
}

/// Recomputes the normalized pan so the photo point at the tile center stays in place
/// while the photo is zoomed from `start_zoom` to `new_zoom` around that center.
pub fn crop_zoom_around_center(
    start_x: f32,
    start_y: f32,
    start_zoom: f32,
    new_zoom: f32,
    photo_w: f32,
    photo_h: f32,
    w: f32,
    h: f32,
) -> (f32, f32) {
    if photo_w <= 0.0 || photo_h <= 0.0 || w <= 0.0 || h <= 0.0 {
        return (start_x, start_y);
    }
    let old_zoom = if start_zoom.is_finite() {
        clamp(start_zoom, 1.0, MAX_CROP_ZOOM)
    } else {
        1.0
    };
    let new_zoom = if new_zoom.is_finite() {
        clamp(new_zoom, 1.0, MAX_CROP_ZOOM)
    } else {
        old_zoom
    };
    let cover = (w / photo_w).max(h / photo_h);
    let old_cover = cover * old_zoom;
    let new_cover = cover * new_zoom;
    let anchored = |pan: f32, photo_side: f32, tile_side: f32| -> f32 {
        let old_slack = ((photo_side * old_cover - tile_side) / 2.0).max(0.0);
        let new_slack = ((photo_side * new_cover - tile_side) / 2.0).max(0.0);
        if new_slack <= 0.01 {
            return 0.0;
        }
        clamp(
            pan * (old_slack / old_cover) / (new_slack / new_cover),
            -1.0,
            1.0,
        )
    };
    (anchored(start_x, photo_w, w), anchored(start_y, photo_h, h))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: ItemId,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rot: f32,
    pub base_w: f32,
    pub base_h: f32,
    pub border: f32,
    pub radius: f32,
    pub shadow: bool,
    pub flip_x: bool,
    pub flip_y: bool,
    pub crop_zoom: f32,
    pub crop_x: f32,
    pub crop_y: f32,
}

impl Item {
    pub fn style(&self) -> Style {
        Style {
            radius: self.radius,
            border: self.border,
            shadow: self.shadow,
            flip_x: self.flip_x,
            flip_y: self.flip_y,
            crop_zoom: self.crop_zoom,
            crop_x: self.crop_x,
            crop_y: self.crop_y,
        }
    }

    /// Canvas-native point for a point given in the item's local coordinates.
    pub fn local_to_native(&self, lx: f32, ly: f32) -> (f32, f32) {
        let rad = self.rot.to_radians();
        let (sin, cos) = rad.sin_cos();
        (self.x + cos * lx - sin * ly, self.y + sin * lx + cos * ly)
    }

    /// Convert a canvas-native point into the item's local coordinates.
    pub fn native_to_local(&self, nx: f32, ny: f32) -> (f32, f32) {
        let rad = self.rot.to_radians();
        let (sin, cos) = rad.sin_cos();
        let dx = nx - self.x;
        let dy = ny - self.y;
        (cos * dx + sin * dy, -sin * dx + cos * dy)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemSnapshot {
    pub id: ItemId,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rot: f32,
    pub base_w: f32,
    pub base_h: f32,
    pub border: f32,
    pub radius: f32,
    pub shadow: bool,
    pub flip_x: bool,
    pub flip_y: bool,
    pub crop_zoom: f32,
    pub crop_x: f32,
    pub crop_y: f32,
}

impl ItemSnapshot {
    pub fn from_item(it: &Item) -> Self {
        Self {
            id: it.id,
            x: round2(it.x),
            y: round2(it.y),
            w: round2(it.w),
            h: round2(it.h),
            rot: round2(it.rot),
            base_w: round2(it.base_w),
            base_h: round2(it.base_h),
            border: round2(it.border),
            radius: round2(it.radius),
            shadow: it.shadow,
            flip_x: it.flip_x,
            flip_y: it.flip_y,
            crop_zoom: round2(it.crop_zoom),
            crop_x: round2(it.crop_x),
            crop_y: round2(it.crop_y),
        }
    }

    pub fn to_item(&self) -> Item {
        Item {
            id: self.id,
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
            rot: self.rot,
            base_w: self.base_w,
            base_h: self.base_h,
            border: self.border,
            radius: self.radius,
            shadow: self.shadow,
            flip_x: self.flip_x,
            flip_y: self.flip_y,
            crop_zoom: self.crop_zoom,
            crop_x: self.crop_x,
            crop_y: self.crop_y,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub items: Vec<ItemSnapshot>,
    pub selected_id: Option<ItemId>,
    pub layout: LayoutKind,
    pub gap: f32,
    pub margin: f32,
    pub batch_margin: f32,
    pub clip_to_frame: bool,
    pub frame_choice: FrameChoice,
    pub custom_frames: Vec<CustomFrame>,
}

#[derive(Default)]
pub struct History {
    entries: Vec<Snapshot>,
    index: isize,
}

impl History {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            index: -1,
        }
    }

    pub fn record(&mut self, snap: Snapshot) -> bool {
        if self.index >= 0 {
            if let Some(last) = self.entries.get(self.index as usize) {
                if *last == snap {
                    return false;
                }
            }
        }
        let keep = (self.index + 1).max(0) as usize;
        self.entries.truncate(keep);
        self.entries.push(snap);
        if self.entries.len() > MAX_HISTORY {
            self.entries.remove(0);
        }
        self.index = self.entries.len() as isize - 1;
        true
    }

    #[cfg(test)]
    pub fn push_initial(&mut self, snap: Snapshot) {
        self.entries.clear();
        self.entries.push(snap);
        self.index = 0;
    }

    pub fn can_undo(&self) -> bool {
        self.index > 0
    }

    pub fn can_redo(&self) -> bool {
        self.index < self.entries.len() as isize - 1
    }

    pub fn undo(&mut self) -> Option<&Snapshot> {
        if !self.can_undo() {
            return None;
        }
        self.index -= 1;
        self.entries.get(self.index as usize)
    }

    pub fn redo(&mut self) -> Option<&Snapshot> {
        if !self.can_redo() {
            return None;
        }
        self.index += 1;
        self.entries.get(self.index as usize)
    }
}

#[derive(Clone, Debug)]
pub struct LayoutTarget {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rot: f32,
    pub border: f32,
    pub radius: f32,
    pub shadow: bool,
}

pub fn max_margin(area: InsertRect) -> f32 {
    ((area.w.min(area.h) / 2.0).floor() - 60.0).max(0.0)
}

pub fn clamp_margin(area: InsertRect, margin: f32) -> f32 {
    clamp(
        if margin.is_finite() { margin } else { 0.0 },
        0.0,
        max_margin(area),
    )
}

fn cell_style(kind: LayoutKind) -> (f32, f32, bool) {
    match kind {
        LayoutKind::Scatter => (4.0, 10.0, true),
        _ => (0.0, 0.0, false),
    }
}

pub fn compute_layout(
    kind: LayoutKind,
    n: usize,
    gap: f32,
    margin: f32,
    area: InsertRect,
) -> Vec<LayoutTarget> {
    if n == 0 {
        return Vec::new();
    }
    let m = clamp_margin(area, margin);
    if n == 1 {
        let (cx, cy) = area.center();
        return vec![LayoutTarget {
            x: cx,
            y: cy,
            w: area.w - m * 2.0,
            h: area.h - m * 2.0,
            rot: 0.0,
            border: 0.0,
            radius: 0.0,
            shadow: false,
        }];
    }
    match kind {
        LayoutKind::Hero => layout_hero(n, gap, m, area),
        LayoutKind::Scatter => layout_scatter(n, gap, m, area),
        LayoutKind::Grid => layout_grid(n, gap, m, area),
    }
}

fn build_grid_rows(
    n: usize,
    cols: usize,
    area: (f32, f32, f32, f32),
    gap: f32,
    (radius, border, shadow): (f32, f32, bool),
    lone_fills_row: bool,
) -> Vec<LayoutTarget> {
    let (ax, ay, aw, ah) = area;
    let mut counts = Vec::new();
    let mut remaining = n;
    while remaining > 0 {
        let c = cols.min(remaining);
        counts.push(c);
        remaining -= c;
    }
    let rows = counts.len() as f32;
    let row_h = (ah - gap * (rows - 1.0)) / rows;
    let base_w = (aw - gap * (cols as f32 - 1.0)) / cols as f32;
    let mut out = Vec::with_capacity(n);
    let mut y = ay;
    for count in counts {
        let mut cell_w = base_w;
        let mut start_x = ax;
        if count == 1 && cols > 1 {
            if lone_fills_row {
                cell_w = aw;
                start_x = ax;
            } else {
                start_x = ax + (aw - base_w) / 2.0;
            }
        } else if count < cols {
            let total = count as f32 * base_w + gap * (count as f32 - 1.0);
            start_x = ax + (aw - total) / 2.0;
        }
        for c in 0..count {
            out.push(LayoutTarget {
                x: start_x + c as f32 * (cell_w + gap) + cell_w / 2.0,
                y: y + row_h / 2.0,
                w: cell_w,
                h: row_h,
                rot: 0.0,
                border,
                radius,
                shadow,
            });
        }
        y += row_h + gap;
    }
    out
}

/// Column count for a landscape cell field that keeps tiles close to a 4:3 aspect,
/// preferring arrangements without empty slots.
fn balanced_cols(n: usize, w: f32, h: f32, gap: f32) -> usize {
    let mut best = 1;
    let mut best_score = f32::INFINITY;
    for cols in 1..=n.min(6) {
        let rows = n.div_ceil(cols);
        let cell_w = (w - gap * (cols - 1) as f32) / cols as f32;
        let cell_h = (h - gap * (rows - 1) as f32) / rows as f32;
        if cell_w <= 0.0 || cell_h <= 0.0 {
            continue;
        }
        let aspect = cell_w / cell_h;
        let empty = cols * rows - n;
        let score = (aspect / 1.3).ln().abs() + 0.15 * empty as f32;
        if score < best_score {
            best_score = score;
            best = cols;
        }
    }
    best
}

fn layout_grid(n: usize, gap: f32, margin: f32, area: InsertRect) -> Vec<LayoutTarget> {
    let landscape = area.w > area.h;
    let cols = if landscape {
        if n <= 4 {
            2
        } else if n <= 9 {
            3
        } else if n <= 16 {
            4
        } else if n <= 25 {
            5
        } else {
            6
        }
    } else if n <= 2 {
        1
    } else if n <= 6 {
        2
    } else if n <= 12 {
        3
    } else {
        4
    };
    let inner = (
        area.x + margin,
        area.y + margin,
        area.w - margin * 2.0,
        area.h - margin * 2.0,
    );
    build_grid_rows(
        n,
        cols,
        inner,
        gap,
        cell_style(LayoutKind::Grid),
        !landscape,
    )
}

fn layout_hero(n: usize, gap: f32, margin: f32, area: InsertRect) -> Vec<LayoutTarget> {
    let pad = margin;
    let avail_w = area.w - pad * 2.0;
    let avail_h = area.h - pad * 2.0;
    let rem = n - 1;
    let hero_frac = if n == 2 {
        0.68
    } else if n == 3 {
        0.62
    } else if rem <= 4 {
        0.58
    } else if rem <= 6 {
        0.56
    } else {
        0.52
    };
    let (radius, border, shadow) = cell_style(LayoutKind::Hero);
    if area.w > area.h {
        // Landscape area: hero takes the left side, the rest stack in a column grid on the right.
        let hero_w = (avail_w - gap) * hero_frac;
        let side_w = avail_w - gap - hero_w;
        let mut out = vec![LayoutTarget {
            x: area.x + pad + hero_w / 2.0,
            y: area.y + pad + avail_h / 2.0,
            w: hero_w,
            h: avail_h,
            rot: 0.0,
            border,
            radius,
            shadow,
        }];
        if rem > 0 {
            let cols = balanced_cols(rem, side_w, avail_h, gap);
            let side_area = (area.x + pad + hero_w + gap, area.y + pad, side_w, avail_h);
            out.extend(build_grid_rows(
                rem,
                cols,
                side_area,
                gap,
                (radius, border, shadow),
                false,
            ));
        }
        return out;
    }
    let cols = if rem <= 2 {
        rem
    } else if rem <= 4 {
        2
    } else if rem <= 9 {
        3
    } else {
        4
    };
    let hero_h = (avail_h - gap) * hero_frac;
    let bottom_h = avail_h - gap - hero_h;
    let mut out = vec![LayoutTarget {
        x: area.x + pad + avail_w / 2.0,
        y: area.y + pad + hero_h / 2.0,
        w: avail_w,
        h: hero_h,
        rot: 0.0,
        border,
        radius,
        shadow,
    }];
    let bottom_area = (area.x + pad, area.y + pad + hero_h + gap, avail_w, bottom_h);
    if rem > 0 {
        out.extend(build_grid_rows(
            rem,
            cols,
            bottom_area,
            gap,
            (radius, border, shadow),
            true,
        ));
    }
    out
}

fn layout_scatter(n: usize, gap: f32, margin: f32, area: InsertRect) -> Vec<LayoutTarget> {
    let pad = margin;
    let gap_inner = 10.0 + gap;
    let avail_w = area.w - pad * 2.0;
    let avail_h = area.h - pad * 2.0;
    let cols = if area.w > area.h {
        if n <= 2 {
            2
        } else if n <= 6 {
            3
        } else if n <= 12 {
            4
        } else if n <= 20 {
            5
        } else {
            6
        }
    } else if n == 2 {
        1
    } else if n <= 6 {
        2
    } else if n <= 12 {
        3
    } else {
        4
    };
    let patterns: &[&[usize]] = match cols {
        1 => &[&[3, 2]],
        2 => &[&[3, 2], &[2, 3]],
        3 => &[&[3, 2, 2], &[2, 3, 2], &[2, 2, 3]],
        4 => &[&[3, 2, 2, 2], &[2, 3, 2, 2], &[2, 2, 3, 2], &[2, 2, 2, 3]],
        5 => &[
            &[3, 2, 2, 2, 2],
            &[2, 3, 2, 2, 2],
            &[2, 2, 3, 2, 2],
            &[2, 2, 2, 3, 2],
            &[2, 2, 2, 2, 3],
        ],
        _ => &[
            &[3, 2, 2, 2, 2, 2],
            &[2, 3, 2, 2, 2, 2],
            &[2, 2, 3, 2, 2, 2],
            &[2, 2, 2, 3, 2, 2],
            &[2, 2, 2, 2, 3, 2],
            &[2, 2, 2, 2, 2, 3],
        ],
    };
    let col_w = (avail_w - gap_inner * (cols as f32 - 1.0)) / cols as f32;
    let mut columns: Vec<Vec<usize>> = vec![Vec::new(); cols];
    for i in 0..n {
        columns[i % cols].push(i);
    }
    let mut out: Vec<Option<LayoutTarget>> = vec![None; n];
    for (c, list) in columns.iter().enumerate() {
        let pat = patterns[c % patterns.len()];
        let weights: Vec<f32> = (0..list.len()).map(|j| pat[j % pat.len()] as f32).collect();
        let total: f32 = weights.iter().sum();
        let usable_h = avail_h - gap_inner * (list.len() as f32 - 1.0);
        let col_x = area.x + pad + c as f32 * (col_w + gap_inner);
        let mut y = area.y + pad;
        for (j, &item_index) in list.iter().enumerate() {
            let h = usable_h * weights[j] / total;
            let jitter = JITTERS[item_index % JITTERS.len()] * (col_w / 230.0).min(1.0);
            let rot = ROTATIONS[item_index % ROTATIONS.len()];
            let border = (clamp(col_w.min(h) * 0.06, 4.0, 10.0)).round();
            let radius = (clamp(border * 0.45, 2.0, 5.0)).round();
            out[item_index] = Some(LayoutTarget {
                x: col_x + col_w / 2.0 + jitter,
                y: y + h / 2.0,
                w: col_w,
                h,
                rot,
                border,
                radius,
                shadow: true,
            });
            y += h + gap_inner;
        }
    }
    out.into_iter().flatten().collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapResult {
    pub x: f32,
    pub y: f32,
    pub guide_v: Option<f32>,
    pub guide_h: Option<f32>,
}

pub fn compute_snap(
    items: &[Item],
    moving_id: ItemId,
    moving_rot: f32,
    w: f32,
    h: f32,
    x: f32,
    y: f32,
    scale: f32,
    alt: bool,
    area: InsertRect,
) -> SnapResult {
    if alt {
        return SnapResult {
            x,
            y,
            guide_v: None,
            guide_h: None,
        };
    }
    let thr = 6.0 / scale;
    let rad = moving_rot.to_radians();
    let ac = rad.cos().abs();
    let as_ = rad.sin().abs();
    let hx = (ac * w + as_ * h) / 2.0;
    let hy = (as_ * w + ac * h) / 2.0;

    let (acx, acy) = area.center();
    let mut v_lines = vec![area.x, acx, area.right()];
    let mut h_lines = vec![area.y, acy, area.bottom()];

    for other in items {
        if other.id == moving_id {
            continue;
        }
        let r = other.rot.to_radians();
        let c = r.cos().abs();
        let s = r.sin().abs();
        let ox = (c * other.w + s * other.h) / 2.0;
        let oy = (s * other.w + c * other.h) / 2.0;
        v_lines.extend([other.x - ox, other.x, other.x + ox]);
        h_lines.extend([other.y - oy, other.y, other.y + oy]);
    }

    let mut best_x: Option<f32> = None;
    let mut guide_v = None;
    for &line in &v_lines {
        for pos in [x - hx, x, x + hx] {
            let corr = line - pos;
            if corr.abs() <= thr && best_x.map_or(true, |b| corr.abs() < b.abs()) {
                best_x = Some(corr);
                guide_v = Some(line);
            }
        }
    }
    let mut px = x;
    if let Some(b) = best_x {
        px += b;
    }

    let mut best_y: Option<f32> = None;
    let mut guide_h = None;
    for &line in &h_lines {
        for pos in [y - hy, y, y + hy] {
            let corr = line - pos;
            if corr.abs() <= thr && best_y.map_or(true, |b| corr.abs() < b.abs()) {
                best_y = Some(corr);
                guide_h = Some(line);
            }
        }
    }
    let mut py = y;
    if let Some(b) = best_y {
        py += b;
    }

    SnapResult {
        x: px,
        y: py,
        guide_v,
        guide_h,
    }
}

#[derive(Clone, Debug)]
pub struct BatchSettings {
    pub margin: f32,
    pub radius: f32,
    pub border: f32,
    pub rot: f32,
    pub shadow: bool,
    pub clip_to_frame: bool,
}

impl Default for BatchSettings {
    fn default() -> Self {
        Self {
            margin: DEFAULT_MARGIN,
            radius: 0.0,
            border: 0.0,
            rot: 0.0,
            shadow: false,
            clip_to_frame: true,
        }
    }
}

/// Center geometry for a single photo in batch mode: the insert area inset by the margin.
pub fn batch_geometry(batch: &BatchSettings, area: InsertRect) -> (f32, f32, f32, f32) {
    let m = clamp_margin(area, batch.margin);
    let (cx, cy) = area.center();
    (cx, cy, area.w - m * 2.0, area.h - m * 2.0)
}

pub fn batch_style(batch: &BatchSettings) -> Style {
    Style {
        radius: clamp(batch.radius, 0.0, 120.0),
        border: clamp(batch.border, 0.0, 40.0),
        shadow: batch.shadow,
        flip_x: false,
        flip_y: false,
        crop_zoom: 1.0,
        crop_x: 0.0,
        crop_y: 0.0,
    }
}

/* ---------------------------------- naming ---------------------------------- */

pub fn clean_name(name: &str) -> String {
    let name = if name.is_empty() { "未命名" } else { name };
    let stripped = match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    };
    let collapsed = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    let out: String = trimmed
        .chars()
        .take(60)
        .collect::<String>()
        .trim()
        .to_string();
    if out.is_empty() {
        "未命名".into()
    } else {
        out
    }
}

fn ends_with_ext_lower(s: &str, ext: &str) -> bool {
    let Some(cut) = s.len().checked_sub(ext.len()) else {
        return false;
    };
    s.is_char_boundary(cut) && s[cut..].eq_ignore_ascii_case(ext)
}

pub fn sanitize_base_name(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let mut cleaned = String::with_capacity(name.len());
    for ch in name.chars() {
        let bad = matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            || (ch as u32) < 0x20;
        cleaned.push(if bad { ' ' } else { ch });
    }
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s = collapsed.trim().to_string();
    for ext in [".png", ".jpg", ".jpeg"] {
        if ends_with_ext_lower(&s, ext) {
            s.truncate(s.len() - ext.len());
            break;
        }
    }
    let trimmed = s
        .trim_end_matches(|c| c == '.' || c == ' ')
        .trim()
        .to_string();
    trimmed
        .chars()
        .take(48)
        .collect::<String>()
        .trim_end_matches(|c| c == '.' || c == ' ')
        .to_string()
}

pub fn is_image_path(path: &std::path::Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => {
            let lower = ext.to_ascii_lowercase();
            IMAGE_EXTS.contains(&lower.as_str())
        }
        None => false,
    }
}

fn char_cmp(a: char, b: char) -> std::cmp::Ordering {
    a.to_lowercase().cmp(b.to_lowercase())
}

/// Case-insensitive natural ordering: digit runs compare numerically.
pub fn natural_compare(a: &str, b: &str) -> std::cmp::Ordering {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let (mut i, mut j) = (0usize, 0usize);
    while i < av.len() && j < bv.len() {
        let ca = av[i];
        let cb = bv[j];
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let si = i;
            let sj = j;
            while i < av.len() && av[i].is_ascii_digit() {
                i += 1;
            }
            while j < bv.len() && bv[j].is_ascii_digit() {
                j += 1;
            }
            let na: String = av[si..i].iter().collect();
            let nb: String = bv[sj..j].iter().collect();
            let ta = na.trim_start_matches('0');
            let tb = nb.trim_start_matches('0');
            let ord = ta
                .len()
                .cmp(&tb.len())
                .then_with(|| ta.cmp(tb))
                .then_with(|| na.len().cmp(&nb.len()));
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
        } else {
            let ord = char_cmp(ca, cb);
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
            i += 1;
            j += 1;
        }
    }
    (av.len() - i).cmp(&(bv.len() - j))
}

pub fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from == to || from >= items.len() || to >= items.len() {
        return;
    }
    let item = items.remove(from);
    items.insert(to, item);
}

pub fn batch_output_base_name(item_name: &str, index: usize, prefix: &str) -> String {
    let raw = sanitize_base_name(item_name);
    let raw = if raw.is_empty() {
        format!("照片-{:02}", index + 1)
    } else {
        raw
    };
    let pre = sanitize_base_name(prefix);
    if pre.is_empty() {
        raw
    } else {
        format!("{}-{}", pre, raw)
    }
}

pub fn batch_output_name(
    item_name: &str,
    index: usize,
    prefix: &str,
    used: &mut HashMap<String, usize>,
) -> String {
    let mut base = batch_output_base_name(item_name, index, prefix);
    let count = used.entry(base.clone()).or_insert(0);
    *count += 1;
    if *count > 1 {
        base = format!("{}-{}", base, count);
    }
    base
}

/// File name of a path, as a lossy UTF-8 string.
pub fn file_name_of(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "未命名".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target_within_area(t: &LayoutTarget, area: InsertRect, tolerance: f32) -> bool {
        let rad = t.rot.to_radians();
        let (s, c) = rad.sin_cos();
        let hx = (c.abs() * t.w + s.abs() * t.h) / 2.0;
        let hy = (s.abs() * t.w + c.abs() * t.h) / 2.0;
        t.x - hx >= area.x - tolerance
            && t.x + hx <= area.x + area.w + tolerance
            && t.y - hy >= area.y - tolerance
            && t.y + hy <= area.y + area.h + tolerance
    }

    #[test]
    fn single_photo_fills_safe_area_with_margin() {
        let t = compute_layout(LayoutKind::Grid, 1, 14.0, 20.0, InsertRect::DEFAULT);
        assert_eq!(t.len(), 1);
        assert!((t[0].x - (SAFE_X + SAFE_W / 2.0)).abs() < 0.01);
        assert!((t[0].w - (SAFE_W - 40.0)).abs() < 0.01);
        assert!((t[0].h - (SAFE_H - 40.0)).abs() < 0.01);
        let edge = compute_layout(LayoutKind::Grid, 1, 14.0, 0.0, InsertRect::DEFAULT);
        assert!((edge[0].w - SAFE_W).abs() < 0.01);
        let t = compute_layout(LayoutKind::Grid, 1, 14.0, 120.0, InsertRect::DEFAULT);
        assert!((t[0].w - (SAFE_W - 240.0)).abs() < 0.01);
    }

    #[test]
    fn layout_fits_custom_and_full_canvas_areas() {
        let custom = InsertRect {
            x: 220.0,
            y: 310.0,
            w: 520.0,
            h: 640.0,
        };
        for area in [custom, InsertRect::FULL] {
            let scatter_tol = area.w.max(area.h) * 0.03;
            for kind in LayoutKind::ALL {
                for n in 1..=12 {
                    let targets = compute_layout(kind, n, 12.0, 10.0, area);
                    assert_eq!(targets.len(), n);
                    let tol = if kind == LayoutKind::Scatter {
                        scatter_tol
                    } else {
                        1.0
                    };
                    for t in &targets {
                        assert!(
                            target_within_area(t, area, tol),
                            "{kind:?} n={n} outside {area:?}: {t:?}"
                        );
                    }
                }
            }
        }
        let single = compute_layout(LayoutKind::Grid, 1, 14.0, 0.0, InsertRect::FULL);
        assert!((single[0].x - BG_W / 2.0).abs() < 0.01);
        assert!((single[0].y - BG_H / 2.0).abs() < 0.01);
        assert!((single[0].w - BG_W).abs() < 0.01);
        assert!((single[0].h - BG_H).abs() < 0.01);
    }

    #[test]
    fn tiny_insert_area_clamps_margin() {
        let tiny = InsertRect {
            x: 100.0,
            y: 100.0,
            w: 120.0,
            h: 150.0,
        };
        assert_eq!(max_margin(tiny), 0.0);
        let t = compute_layout(LayoutKind::Grid, 4, 6.0, 120.0, tiny);
        for target in &t {
            assert!(target.w > 0.0 && target.h > 0.0);
            assert!(target_within_area(target, tiny, 0.01));
        }
    }

    #[test]
    fn insert_rect_normalizes_into_canvas() {
        let r = InsertRect {
            x: -50.0,
            y: 1700.0,
            w: 5000.0,
            h: 10.0,
        }
        .normalized(DocCanvas::PORTRAIT);
        assert_eq!(r.x, 0.0);
        assert_eq!(r.w, BG_W);
        assert_eq!(r.h, MIN_INSERT_SIDE);
        assert_eq!(r.y, BG_H - MIN_INSERT_SIDE);
        let fallback = InsertRect {
            x: f32::NAN,
            y: f32::INFINITY,
            w: f32::NAN,
            h: -3.0,
        }
        .normalized(DocCanvas::PORTRAIT);
        assert!(fallback.x.is_finite() && fallback.y.is_finite());
        assert_eq!(fallback.h, MIN_INSERT_SIDE);
    }

    #[test]
    fn canvas_follows_frame_artwork_orientation_and_aspect() {
        assert_eq!(DocCanvas::for_frame(1181, 1748), DocCanvas::PORTRAIT);
        assert!(!DocCanvas::PORTRAIT.is_landscape());
        // Landscape 1085×734 artwork → 1748×1183 canvas.
        let wide = DocCanvas::for_frame(1085, 734);
        assert!(wide.is_landscape());
        assert_eq!((wide.w, wide.h), (BG_H, 1183.0));
        // Square artwork → square canvas.
        let square = DocCanvas::for_frame(500, 500);
        assert_eq!((square.w, square.h), (BG_H, BG_H));
        // Portrait 4:5 artwork keeps a portrait canvas with matching aspect.
        let tall = DocCanvas::for_frame(800, 1000);
        assert_eq!((tall.w, tall.h), (1398.0, BG_H));
        // Extremely wide artwork clamps the short side.
        assert_eq!(
            DocCanvas::for_frame(10000, 100).h,
            DocCanvas::MIN_SHORT_SIDE
        );
        // Fallback for empty dimensions.
        assert_eq!(DocCanvas::for_frame(0, 100), DocCanvas::PORTRAIT);

        let landscape = wide.full();
        assert_eq!(
            (landscape.x, landscape.y, landscape.w, landscape.h),
            (0.0, 0.0, 1748.0, 1183.0)
        );
        assert_eq!(wide.pixel_size(2.0), (3496, 2366));

        // Insert rect helpers clamp against the active canvas.
        let loose = InsertRect {
            x: 1500.0,
            y: 900.0,
            w: 500.0,
            h: 500.0,
        }
        .normalized(wide);
        assert_eq!((loose.x + loose.w, loose.y + loose.h), (1748.0, 1183.0));
        let drawn = draw_insert_rect(100.0, 100.0, 5000.0, 5000.0, wide);
        assert_eq!((drawn.w, drawn.h), (1648.0, 1083.0));
        let moved = move_insert_rect(drawn, 0.0, 0.0, 5000.0, 5000.0, wide);
        assert_eq!((moved.x, moved.y), (100.0, 100.0));
        let resized = resize_insert_rect(moved, 2, 5000.0, 5000.0, wide);
        assert_eq!((resized.right(), resized.bottom()), (1748.0, 1183.0));
    }

    #[test]
    fn grid_layout_counts_and_bounds() {
        for n in 1..=36 {
            let targets = compute_layout(LayoutKind::Grid, n, 14.0, 20.0, InsertRect::DEFAULT);
            assert_eq!(targets.len(), n);
            for t in &targets {
                assert!(
                    target_within_area(t, InsertRect::DEFAULT, 0.5),
                    "grid n={n} target out of bounds: {t:?}"
                );
                assert!(t.w > 0.0 && t.h > 0.0);
                assert_eq!(t.border, 0.0);
                assert_eq!(t.radius, 0.0);
                assert!(!t.shadow);
            }
        }
    }

    #[test]
    fn grid_last_row_single_photo_spans_full_width() {
        let targets = compute_layout(LayoutKind::Grid, 3, 10.0, 0.0, InsertRect::DEFAULT);
        assert_eq!(targets.len(), 3);
        assert!((targets[2].w - SAFE_W).abs() < 0.01);
        assert!((targets[2].x - (SAFE_X + SAFE_W / 2.0)).abs() < 0.01);
    }

    #[test]
    fn landscape_area_flows_horizontally() {
        let area = InsertRect {
            x: 59.0,
            y: 110.0,
            w: 1621.0,
            h: 862.0,
        };
        let g2 = compute_layout(LayoutKind::Grid, 2, 14.0, 20.0, area);
        assert!((g2[0].y - g2[1].y).abs() < 0.01);
        assert!((g2[0].w - g2[1].w).abs() < 0.01 && g2[0].w < g2[0].h);
        assert!(g2[1].x > g2[0].x + g2[0].w / 2.0);
        let g3 = compute_layout(LayoutKind::Grid, 3, 14.0, 20.0, area);
        assert_eq!(g3.len(), 3);
        assert!((g3[2].w - g3[0].w).abs() < 0.01);
        assert!((g3[2].x - (area.x + area.w / 2.0)).abs() < 0.01);
        let h2 = compute_layout(LayoutKind::Hero, 2, 14.0, 20.0, area);
        assert!(h2[0].w > h2[1].w);
        assert!(h2[0].x < h2[1].x);
        let s2 = compute_layout(LayoutKind::Scatter, 2, 14.0, 20.0, area);
        assert!((s2[0].y - s2[1].y).abs() < 0.01);
        assert!((s2[0].x - s2[1].x).abs() > 100.0);
        let h3 = compute_layout(LayoutKind::Hero, 3, 14.0, 20.0, area);
        assert!(h3[0].x < h3[1].x);
        assert!((h3[1].x - h3[2].x).abs() < 0.01);
        assert!(h3[1].y < h3[2].y);
        assert!(
            h3[1].w > h3[1].h,
            "landscape hero side photos should not be squeezed into slivers: {:?}",
            h3[1]
        );
        for kind in [LayoutKind::Grid, LayoutKind::Hero, LayoutKind::Scatter] {
            for n in 1..=36 {
                let targets = compute_layout(kind, n, 14.0, 20.0, area);
                assert_eq!(targets.len(), n);
                for t in &targets {
                    assert!(
                        target_within_area(t, area, 12.0),
                        "{kind:?} n={n} out of bounds: {t:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn crop_rect_covers_tile_and_pans_within_slack() {
        let base = Style::default();
        // Landscape photo (1600×1000) in a portrait tile (400×600): cover fit crops horizontally.
        let (dw, dh, dx, dy) = crop_tile_rect(1600.0, 1000.0, 400.0, 600.0, &base);
        assert!((dh - 600.0).abs() < 0.01 && (dw - 960.0).abs() < 0.01);
        assert!((dx + 280.0).abs() < 0.01 && dy.abs() < 0.01);
        // Pan to the right extreme slides the photo so its left edge meets the tile's left edge.
        let right = Style {
            crop_x: 1.0,
            ..base
        };
        let (_, _, dx1, _) = crop_tile_rect(1600.0, 1000.0, 400.0, 600.0, &right);
        assert!(dx1.abs() < 0.01);
        // Zooming in enlarges the slack; pan and slack stay consistent.
        let zoomed = Style {
            crop_zoom: 2.0,
            crop_x: 1.0,
            ..base
        };
        let (dw2, _, dx2, _) = crop_tile_rect(1600.0, 1000.0, 400.0, 600.0, &zoomed);
        assert!((dw2 - 1920.0).abs() < 0.01);
        assert!(dx2.abs() < 0.01);
        let (sx, sy) = crop_slack(1600.0, 1000.0, 400.0, 600.0, 2.0);
        assert!((sx - 760.0).abs() < 0.01 && (sy - 300.0).abs() < 0.01);
        // Out-of-range values are clamped instead of panicking or exposing gaps.
        let wild = Style {
            crop_zoom: f32::NAN,
            crop_x: 9.0,
            crop_y: -9.0,
            ..base
        };
        let (dw3, _, dx3, dy3) = crop_tile_rect(1600.0, 1000.0, 400.0, 600.0, &wild);
        assert!((dw3 - 960.0).abs() < 0.01 && dx3.abs() < 0.01 && dy3.abs() < 0.01);
    }

    #[test]
    fn crop_zoom_keeps_the_center_point_fixed() {
        let (pw, ph, w, h) = (1600.0, 1000.0, 400.0, 600.0);
        let center_image_point = |style: &Style| -> (f32, f32) {
            let (dw, dh, dx, dy) = crop_tile_rect(pw, ph, w, h, style);
            ((w / 2.0 - dx) / (dw / pw), (h / 2.0 - dy) / (dh / ph))
        };
        let base = Style {
            crop_zoom: 2.0,
            crop_x: 0.4,
            crop_y: 0.3,
            ..Style::default()
        };
        let before = center_image_point(&base);
        for zoom in [1.5f32, 2.5, 3.5] {
            let (cx, cy) = crop_zoom_around_center(0.4, 0.3, 2.0, zoom, pw, ph, w, h);
            let after = Style {
                crop_zoom: zoom,
                crop_x: cx,
                crop_y: cy,
                ..base
            };
            let point = center_image_point(&after);
            assert!(
                (point.0 - before.0).abs() < 0.05 && (point.1 - before.1).abs() < 0.05,
                "zoom {zoom}: {before:?} -> {point:?}"
            );
            assert!(cx.abs() <= 1.0 && cy.abs() <= 1.0);
        }
        // Without overflow on an axis its pan collapses to centered; centered zoom stays put.
        assert_eq!(
            crop_zoom_around_center(0.8, -0.5, 1.0, 1.0, pw, ph, 1600.0, 1000.0),
            (0.0, 0.0)
        );
        let (cx, cy) = crop_zoom_around_center(0.0, 0.0, 1.0, 2.0, pw, ph, w, h);
        assert!(cx.abs() < 1e-4 && cy.abs() < 1e-4);
    }

    #[test]
    fn item_snapshot_keeps_crop_reframing() {
        let item = Item {
            id: 7,
            x: 300.0,
            y: 400.0,
            w: 500.0,
            h: 360.0,
            rot: 15.0,
            base_w: 500.0,
            base_h: 360.0,
            border: 8.0,
            radius: 4.0,
            shadow: true,
            flip_x: true,
            flip_y: false,
            crop_zoom: 2.35,
            crop_x: -0.4,
            crop_y: 0.8,
        };
        let restored = ItemSnapshot::from_item(&item).to_item();
        assert!((restored.crop_zoom - 2.35).abs() < 0.001);
        assert!((restored.crop_x + 0.4).abs() < 0.001);
        assert!((restored.crop_y - 0.8).abs() < 0.001);
        assert_eq!(restored.style(), item.style());
    }

    #[test]
    fn hero_layout_has_large_first_photo() {
        for n in 2..=36 {
            let targets = compute_layout(LayoutKind::Hero, n, 14.0, 20.0, InsertRect::DEFAULT);
            assert_eq!(targets.len(), n);
            assert!(targets[0].h > targets[1].h);
            for t in &targets {
                assert!(
                    target_within_area(t, InsertRect::DEFAULT, 0.5),
                    "hero n={n} out of bounds: {t:?}"
                );
            }
        }
    }

    #[test]
    fn scatter_layout_rotates_and_keeps_bounds() {
        for n in 2..=20 {
            let targets = compute_layout(LayoutKind::Scatter, n, 14.0, 20.0, InsertRect::DEFAULT);
            assert_eq!(targets.len(), n);
            for (i, t) in targets.iter().enumerate() {
                assert!(
                    target_within_area(t, InsertRect::DEFAULT, 12.0),
                    "scatter n={n} #{i} out of bounds: {t:?}"
                );
                assert!(t.shadow);
                assert!((t.rot - ROTATIONS[i % ROTATIONS.len()]).abs() < 0.001);
                assert!(t.border >= 4.0 && t.border <= 10.0);
                assert!(t.radius >= 2.0 && t.radius <= 5.0);
            }
        }
    }

    #[test]
    fn angles_normalize_and_display() {
        assert_eq!(normalize_angle(190.0), -170.0);
        assert_eq!(normalize_angle(-190.0), 170.0);
        assert_eq!(normalize_angle(180.0), -180.0);
        assert_eq!(normalize_angle(720.0 + 45.0), 45.0);
        assert_eq!(display_angle(-0.2), 0);
        assert_eq!(display_angle(89.6), 90);
    }

    #[test]
    fn snap_aligns_to_safe_and_neighbors() {
        let items = vec![Item {
            id: 1,
            x: 300.0,
            y: 400.0,
            w: 100.0,
            h: 80.0,
            rot: 0.0,
            base_w: 100.0,
            base_h: 80.0,
            border: 0.0,
            radius: 0.0,
            shadow: false,
            flip_x: false,
            flip_y: false,
            crop_zoom: 1.0,
            crop_x: 0.0,
            crop_y: 0.0,
        }];
        let moving = Item {
            id: 2,
            ..items[0].clone()
        };
        // Near the left safe edge: center should snap so the left edge hits SAFE_X.
        let r = compute_snap(
            &[items[0].clone(), moving.clone()],
            2,
            0.0,
            100.0,
            80.0,
            SAFE_X + 50.0 + 2.0,
            900.0,
            1.0,
            false,
            InsertRect::DEFAULT,
        );
        assert!((r.x - (SAFE_X + 50.0)).abs() < 0.001);
        assert_eq!(r.guide_v, Some(SAFE_X));
        // Alt disables snapping.
        let r = compute_snap(
            &[items[0].clone(), moving.clone()],
            2,
            0.0,
            100.0,
            80.0,
            SAFE_X + 52.0,
            900.0,
            1.0,
            true,
            InsertRect::DEFAULT,
        );
        assert_eq!(r.guide_v, None);
        assert!((r.x - (SAFE_X + 52.0)).abs() < 0.001);
        // Center snaps to other item's center line.
        let r = compute_snap(
            &[items[0].clone(), moving.clone()],
            2,
            0.0,
            100.0,
            80.0,
            303.0,
            402.0,
            1.0,
            false,
            InsertRect::DEFAULT,
        );
        assert!((r.x - 300.0).abs() < 0.001);
        assert!((r.y - 400.0).abs() < 0.001);
        // Snapping follows a custom insert area.
        let custom = InsertRect {
            x: 200.0,
            y: 300.0,
            w: 400.0,
            h: 500.0,
        };
        let r = compute_snap(
            &[moving.clone()],
            2,
            0.0,
            100.0,
            80.0,
            203.0,
            762.0,
            1.0,
            false,
            custom,
        );
        assert!((r.x - 200.0).abs() < 0.001);
        assert_eq!(r.guide_v, Some(200.0));
        assert!((r.y - 760.0).abs() < 0.001);
        assert_eq!(r.guide_h, Some(800.0));
    }

    #[test]
    fn history_undo_redo() {
        let mut h = History::new();
        let snap = |layout, margin| Snapshot {
            items: vec![],
            selected_id: None,
            layout,
            gap: 14.0,
            margin,
            batch_margin: margin,
            clip_to_frame: true,
            frame_choice: FrameChoice::Builtin,
            custom_frames: Vec::new(),
        };
        h.push_initial(snap(LayoutKind::Grid, 20.0));
        assert!(!h.can_undo());
        assert!(!h.record(snap(LayoutKind::Grid, 20.0)));
        assert!(h.record(snap(LayoutKind::Hero, 20.0)));
        assert!(h.can_undo());
        assert_eq!(h.undo().unwrap().layout, LayoutKind::Grid);
        assert!(h.can_redo());
        assert_eq!(h.redo().unwrap().layout, LayoutKind::Hero);
        assert!(h.record(snap(LayoutKind::Scatter, 30.0)));
        assert!(!h.can_redo());
        for i in 0..100 {
            h.record(snap(LayoutKind::Grid, i as f32));
        }
        let mut undos = 0;
        while h.undo().is_some() {
            undos += 1;
            if undos > 1000 {
                break;
            }
        }
        assert_eq!(undos, MAX_HISTORY - 1);
    }

    #[test]
    fn names_are_cleaned_and_sanitized() {
        assert_eq!(clean_name("IMG_0001.JPG"), "IMG_0001");
        assert_eq!(clean_name("  我的   照片  .png"), "我的 照片");
        assert_eq!(clean_name(""), "未命名");
        assert_eq!(
            sanitize_base_name("a/b:c*d?\"e<f>g|h.png"),
            "a b c d e f g h"
        );
        assert_eq!(sanitize_base_name("作品.JPG"), "作品");
        assert_eq!(sanitize_base_name("名字...  "), "名字");
        assert_eq!(sanitize_base_name("  "), "");
    }

    #[test]
    fn natural_sort_orders_numbers() {
        let mut v = vec!["p10", "p2", "p1", "P3", "p20"];
        v.sort_by(|a, b| natural_compare(a, b));
        assert_eq!(v, vec!["p1", "p2", "P3", "p10", "p20"]);
        assert_eq!(natural_compare("照片2", "照片10"), std::cmp::Ordering::Less);
    }

    #[test]
    fn move_item_reorders_both_directions() {
        let mut v = vec![0, 1, 2, 3];
        move_item(&mut v, 0, 2);
        assert_eq!(v, vec![1, 2, 0, 3]);
        move_item(&mut v, 3, 1);
        assert_eq!(v, vec![1, 3, 2, 0]);
        move_item(&mut v, 2, 2);
        assert_eq!(v, vec![1, 3, 2, 0]);
        move_item(&mut v, 0, 9);
        assert_eq!(v, vec![1, 3, 2, 0]);
    }

    #[test]
    fn batch_names_deduplicate() {
        let mut used = HashMap::new();
        assert_eq!(batch_output_name("a", 0, "", &mut used), "a");
        assert_eq!(batch_output_name("a", 1, "", &mut used), "a-2");
        assert_eq!(batch_output_name("a", 2, "pre", &mut used), "pre-a");
        assert_eq!(batch_output_name("", 0, "", &mut used), "照片-01");
    }

    #[test]
    fn batch_geometry_respects_margin() {
        let b = BatchSettings {
            margin: 0.0,
            ..Default::default()
        };
        let (_, _, w, h) = batch_geometry(&b, InsertRect::DEFAULT);
        assert!((w - SAFE_W).abs() < 0.01 && (h - SAFE_H).abs() < 0.01);
        let b = BatchSettings {
            margin: 120.0,
            ..Default::default()
        };
        let (_, _, w, h) = batch_geometry(&b, InsertRect::DEFAULT);
        assert!((w - (SAFE_W - 240.0)).abs() < 0.01 && (h - (SAFE_H - 240.0)).abs() < 0.01);
        let area = InsertRect {
            x: 150.0,
            y: 200.0,
            w: 500.0,
            h: 700.0,
        };
        let b = BatchSettings {
            margin: 10.0,
            ..Default::default()
        };
        let (cx, cy, w, h) = batch_geometry(&b, area);
        assert!((cx - 400.0).abs() < 0.01 && (cy - 550.0).abs() < 0.01);
        assert!((w - 480.0).abs() < 0.01 && (h - 680.0).abs() < 0.01);
        let full = batch_geometry(&b, InsertRect::FULL);
        assert!((full.2 - (BG_W - 20.0)).abs() < 0.01 && (full.3 - (BG_H - 20.0)).abs() < 0.01);
    }

    #[test]
    fn frame_editor_move_and_resize_stay_inside_canvas() {
        let start = InsertRect {
            x: 100.0,
            y: 120.0,
            w: 400.0,
            h: 500.0,
        };
        // Move with grab offset (10, 20): pointer at (210, 320) keeps rect at (200, 300).
        let moved = move_insert_rect(start, 10.0, 20.0, 210.0, 320.0, DocCanvas::PORTRAIT);
        assert_eq!((moved.x, moved.y), (200.0, 300.0));
        assert_eq!((moved.w, moved.h), (400.0, 500.0));
        // Moving past any edge clamps so the rect stays on the canvas.
        let clamped = move_insert_rect(start, 0.0, 0.0, -500.0, 5000.0, DocCanvas::PORTRAIT);
        assert_eq!((clamped.x, clamped.y), (0.0, BG_H - 500.0));
        let far = move_insert_rect(start, 0.0, 0.0, 5000.0, -500.0, DocCanvas::PORTRAIT);
        assert_eq!((far.x, far.y), (BG_W - 400.0, 0.0));

        // Corner BR (handle 2) drags right/bottom edges.
        let r = resize_insert_rect(start, 2, 600.0, 700.0, DocCanvas::PORTRAIT);
        assert_eq!((r.x, r.y, r.w, r.h), (100.0, 120.0, 500.0, 580.0));
        // Corner TL (handle 0) drags left/top edges.
        let r = resize_insert_rect(start, 0, 140.0, 160.0, DocCanvas::PORTRAIT);
        assert_eq!((r.x, r.y, r.w, r.h), (140.0, 160.0, 360.0, 460.0));
        // Top edge (handle 4) only changes y/h; right edge (handle 5) only changes w.
        let r = resize_insert_rect(start, 4, 999.0, 60.0, DocCanvas::PORTRAIT);
        assert_eq!((r.x, r.y, r.w, r.h), (100.0, 60.0, 400.0, 560.0));
        let r = resize_insert_rect(start, 5, 700.0, 999.0, DocCanvas::PORTRAIT);
        assert_eq!((r.x, r.y, r.w, r.h), (100.0, 120.0, 600.0, 500.0));
        // Dragging the TL handle past the opposite edges collapses to the minimum side
        // anchored at the bottom-right corner and never flips.
        let r = resize_insert_rect(start, 0, 5000.0, 5000.0, DocCanvas::PORTRAIT);
        assert_eq!(
            (r.x, r.y),
            (500.0 - MIN_INSERT_SIDE, 620.0 - MIN_INSERT_SIDE)
        );
        assert_eq!((r.w, r.h), (MIN_INSERT_SIDE, MIN_INSERT_SIDE));
        // Bottom-left corner (handle 3) drags the left and bottom edges.
        let r = resize_insert_rect(start, 3, 5000.0, 5000.0, DocCanvas::PORTRAIT);
        assert_eq!((r.x, r.y), (500.0 - MIN_INSERT_SIDE, 120.0));
        assert_eq!((r.w, r.h), (MIN_INSERT_SIDE, BG_H - 120.0));
        // Beyond canvas edges clamps to canvas bounds.
        let r = resize_insert_rect(start, 2, 9999.0, 9999.0, DocCanvas::PORTRAIT);
        assert_eq!((r.x + r.w, r.y + r.h), (BG_W, BG_H));
        let r = resize_insert_rect(start, 0, -50.0, -50.0, DocCanvas::PORTRAIT);
        assert_eq!((r.x, r.y), (0.0, 0.0));
    }

    #[test]
    fn drawing_insert_rect_clamps_direction_and_minimum_size() {
        let drawn = draw_insert_rect(100.0, 150.0, 300.0, 400.0, DocCanvas::PORTRAIT);
        assert_eq!(
            (drawn.x, drawn.y, drawn.w, drawn.h),
            (100.0, 150.0, 200.0, 250.0)
        );
        let reversed = draw_insert_rect(300.0, 400.0, 100.0, 150.0, DocCanvas::PORTRAIT);
        assert_eq!(reversed, drawn);

        let tiny = draw_insert_rect(300.0, 400.0, 301.0, 401.0, DocCanvas::PORTRAIT);
        assert_eq!((tiny.w, tiny.h), (MIN_INSERT_SIDE, MIN_INSERT_SIDE));
        assert_eq!((tiny.x, tiny.y), (300.0, 400.0));

        let corner = draw_insert_rect(
            BG_W - 10.0,
            BG_H - 10.0,
            5000.0,
            5000.0,
            DocCanvas::PORTRAIT,
        );
        assert_eq!((corner.w, corner.h), (MIN_INSERT_SIDE, MIN_INSERT_SIDE));
        assert_eq!((corner.right(), corner.bottom()), (BG_W, BG_H));

        let outside = draw_insert_rect(-100.0, -80.0, -10.0, -10.0, DocCanvas::PORTRAIT);
        assert!((outside.x, outside.y) == (0.0, 0.0));
        assert!((outside.w, outside.h) == (MIN_INSERT_SIDE, MIN_INSERT_SIDE));
    }

    #[test]
    fn local_native_roundtrip() {
        let it = Item {
            id: 1,
            x: 500.0,
            y: 600.0,
            w: 200.0,
            h: 100.0,
            rot: 33.0,
            base_w: 200.0,
            base_h: 100.0,
            border: 0.0,
            radius: 0.0,
            shadow: false,
            flip_x: false,
            flip_y: false,
            crop_zoom: 1.0,
            crop_x: 0.0,
            crop_y: 0.0,
        };
        let (nx, ny) = it.local_to_native(50.0, -20.0);
        let (lx, ly) = it.native_to_local(nx, ny);
        assert!((lx - 50.0).abs() < 0.001 && (ly + 20.0).abs() < 0.001);
    }
}
