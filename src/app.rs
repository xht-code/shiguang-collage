use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use tiny_skia::Pixmap;

use crate::frames::{self, CustomFrame};
use crate::model::*;
use crate::native_print;
use crate::paint::{self, ExportPhotoSpec, FrameArt};
use crate::print::{self, FitMode, PrintPreset};
use crate::zip::{self, ZipEntry};

pub const TOPBAR_H: f32 = 64.0;
pub const LEFT_W: f32 = 296.0;
pub const RIGHT_W: f32 = 320.0;
pub const STAGE_PAD_X: f32 = 16.0;
pub const STAGE_PAD_TOP: f32 = 54.0;
pub const STAGE_PAD_BOTTOM: f32 = 52.0;
pub const MIN_ZOOM: f32 = 0.6;
pub const MAX_ZOOM: f32 = 3.0;
pub const ZOOM_SETTLE_CLICK_MS: u64 = 50;
pub const ZOOM_SETTLE_GESTURE_MS: u64 = 100;
const ZOOM_SETTLE_POLL_MS: u64 = 16;

pub struct PhotoAsset {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub full: Arc<Pixmap>,
    pub proxy: Arc<Pixmap>,
    pub thumb: Arc<RenderImage>,
}

pub struct BatchItem {
    pub id: ItemId,
    pub path: PathBuf,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub thumb: Arc<RenderImage>,
}

#[derive(Clone)]
pub struct PhotoDrag {
    pub id: ItemId,
    pub thumb: Arc<RenderImage>,
    pub batch: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportFormat {
    Png,
    Jpg,
}

impl ExportFormat {
    pub fn label(self) -> &'static str {
        match self {
            ExportFormat::Png => "PNG",
            ExportFormat::Jpg => "JPG",
        }
    }
    pub fn badge(self) -> &'static str {
        match self {
            ExportFormat::Png => "PNG 无损",
            ExportFormat::Jpg => "JPG 高质量",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            ExportFormat::Png => ".png",
            ExportFormat::Jpg => ".jpg",
        }
    }
    pub fn note(self) -> &'static str {
        match self {
            ExportFormat::Png => "PNG 为无损格式，文字、边缘与细节会完整保留。",
            ExportFormat::Jpg => "JPG 为有损格式，将以最高质量 100 输出，文件体积更小。",
        }
    }
    pub fn spec(self) -> &'static str {
        match self {
            ExportFormat::Png => "无损压缩",
            ExportFormat::Jpg => "质量 100",
        }
    }
    pub fn encode(self, pixmap: &Pixmap) -> Result<Vec<u8>, String> {
        match self {
            ExportFormat::Png => paint::encode_png(pixmap),
            ExportFormat::Jpg => paint::encode_jpeg(pixmap),
        }
    }
}

pub struct ExportUi {
    pub format: ExportFormat,
    pub scale: u32,
    pub busy: bool,
    pub thumb: Option<Arc<RenderImage>>,
    pub progress: Option<String>,
}

pub struct PrintUi {
    pub preset: &'static PrintPreset,
    pub fit: FitMode,
    pub printers: Vec<String>,
    pub printer_online: HashMap<String, bool>,
    pub printer: Option<String>,
    pub printer_open: bool,
    pub copies: u32,
    pub busy: bool,
    pub thumb: Option<Arc<RenderImage>>,
}

pub struct Toast {
    pub id: u64,
    pub message: String,
    pub error: bool,
}

pub enum DragKind {
    Move {
        off_x: f32,
        off_y: f32,
        start_x: f32,
        start_y: f32,
        moved: bool,
    },
    Resize {
        corner: usize,
        signs: [f32; 2],
        start_w: f32,
        start_h: f32,
        start_rot: f32,
        ax: f32,
        ay: f32,
        moved: bool,
    },
    Rotate {
        start_rot: f32,
        angle0: f32,
        moved: bool,
    },
    Pan {
        start_pan: Point<Pixels>,
        start_mouse: Point<Pixels>,
        moved: bool,
        deselect_on_click: bool,
    },
    /// Reframing mode: drag inside the card to slide the photo within its crop window.
    CropPan {
        start_nx: f32,
        start_ny: f32,
        start_crop_x: f32,
        start_crop_y: f32,
        moved: bool,
    },
    /// Reframing mode: drag a corner to zoom the photo inside the fixed card.
    CropZoom {
        corner: usize,
        start_zoom: f32,
        start_crop_x: f32,
        start_crop_y: f32,
        start_dist: f32,
        moved: bool,
    },
}

pub struct DragState {
    pub id: ItemId,
    pub kind: DragKind,
    pub guides_v: Option<f32>,
    pub guides_h: Option<f32>,
}

pub struct AnimState {
    pub from: HashMap<ItemId, (f32, f32, f32, f32, f32)>,
    pub start: Instant,
    pub duration: f32,
    pub t: f32,
    pub generation: u64,
}

pub struct CachedScene {
    pub key: u64,
    pub content_key: u64,
    pub content_key_without_hover: u64,
    pub image: Arc<RenderImage>,
    pub scale: f32,
    pub wg: WorldGeom,
    /// World-space CSS rect covered by the bitmap; `None` means the whole world.
    pub view: Option<[f32; 4]>,
}

#[derive(Clone, Copy, Debug)]
pub enum FrameDragKind {
    Move { off_x: f32, off_y: f32 },
    Resize { handle: usize },
    Draw { origin_x: f32, origin_y: f32 },
}

pub struct FrameDrag {
    pub kind: FrameDragKind,
    pub start_insert: Option<InsertRect>,
    pub moved: bool,
}

/// Interactive insert-region editor shown while creating or adjusting a custom frame.
pub struct FrameEditor {
    pub id: Option<String>,
    pub art: FrameArt,
    pub thumb: Arc<RenderImage>,
    pub insert: Option<InsertRect>,
    pub drag: Option<FrameDrag>,
    pub hover_handle: Option<usize>,
    pub cache_id: u64,
}

pub struct DecodedFrameArt {
    pub name: String,
    pub art: FrameArt,
    pub thumb: Arc<RenderImage>,
    pub insert: Option<InsertRect>,
}

pub fn frame_id_hash(id: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h | (1u64 << 63)
}

fn clamp_margins(area: InsertRect, collage_margin: &mut f32, batch_margin: &mut f32) {
    *collage_margin = clamp_margin(area, *collage_margin);
    *batch_margin = clamp_margin(area, *batch_margin);
}

fn parse_slider_input(raw: &str) -> Option<f32> {
    let t = raw.trim();
    let t = t
        .strip_suffix("px")
        .or_else(|| t.strip_suffix('%'))
        .or_else(|| t.strip_suffix('°'))
        .unwrap_or(t)
        .trim();
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SliderKind {
    Margin,
    Gap,
    Scale,
    Rot,
    Radius,
    Border,
    CropZoom,
    BatchMargin,
    BatchRadius,
    BatchBorder,
    BatchRot,
}

pub struct DecodedCollage {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub full: Pixmap,
    pub proxy: Pixmap,
    pub thumb: Arc<RenderImage>,
}

pub struct DecodedBatch {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub thumb: Arc<RenderImage>,
    pub path: PathBuf,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldGeom {
    pub pad_left: f32,
    pub pad_top: f32,
    pub pad_right: f32,
    pub pad_bottom: f32,
    pub world_w: f32,
    pub world_h: f32,
}

/// Extent of the stage pixmap around the canvas shell, including any photo (with its handles and
/// rotate knob allowance) that sticks out beyond the canvas card, so it can still be scrolled to.
pub fn content_world(
    items: &[Item],
    selected: Option<ItemId>,
    s: f32,
    page: DocCanvas,
) -> WorldGeom {
    let shell_w = page.w * s + SHELL_MARGIN * 2.0;
    let shell_h = page.h * s + SHELL_MARGIN * 2.0;
    let mut min_x = -SHELL_MARGIN;
    let mut max_x = page.w * s + SHELL_MARGIN;
    let mut min_y = -SHELL_MARGIN;
    let mut max_y = page.h * s + SHELL_MARGIN;
    for it in items {
        let rad = it.rot.to_radians();
        let (sin, cos) = rad.sin_cos();
        let hx = (cos.abs() * it.w + sin.abs() * it.h) / 2.0 * s;
        let hy = (sin.abs() * it.w + cos.abs() * it.h) / 2.0 * s;
        let cx = it.x * s;
        let cy = it.y * s;
        let shadow = if it.shadow { 46.0 * s } else { 0.0 };
        let handle = 14.0;
        let knob = if selected == Some(it.id) {
            ROT_OFFSET + 16.0
        } else {
            0.0
        };
        min_x = min_x.min(cx - hx - handle - shadow);
        max_x = max_x.max(cx + hx + handle + shadow);
        min_y = min_y.min(cy - hy - handle - shadow - knob);
        max_y = max_y.max(cy + hy + handle + shadow);
    }
    let pad_left = (-SHELL_MARGIN - min_x).max(0.0).ceil();
    let pad_top = (-SHELL_MARGIN - min_y).max(0.0).ceil();
    let pad_right = (max_x - (shell_w - SHELL_MARGIN)).max(0.0).ceil();
    let pad_bottom = (max_y - (shell_h - SHELL_MARGIN)).max(0.0).ceil();
    WorldGeom {
        pad_left,
        pad_top,
        pad_right,
        pad_bottom,
        world_w: shell_w + pad_left + pad_right,
        world_h: shell_h + pad_top + pad_bottom,
    }
}

/// Allowed pan offsets on one axis so every part of the world can be scrolled into the usable area.
pub fn pan_axis_range(pad_a: f32, pad_b: f32, shell: f32, usable: f32) -> (f32, f32) {
    let a = pad_a + (shell - usable) / 2.0;
    let b = -pad_b + (usable - shell) / 2.0;
    (a.min(b), a.max(b))
}

pub struct CollageApp {
    pub bg: Arc<Pixmap>,
    pub bg_thumb: Arc<RenderImage>,
    pub custom_frames: Vec<CustomFrame>,
    pub frame_choice: FrameChoice,
    pub frame_editor: Option<FrameEditor>,
    /// Items and pan saved when entering a frame editor whose canvas differs, restored on cancel.
    pub frame_editor_backup: Option<(Vec<Item>, Point<Pixels>)>,
    pub frame_name_input: Entity<InputState>,
    pub pending_frame_name: Option<String>,
    pub mode: Mode,
    pub items: Vec<Item>,
    pub selected_id: Option<ItemId>,
    pub hover_id: Option<ItemId>,
    /// Photo being reframed: drag pans the photo, corners zoom it inside the fixed card.
    pub crop_edit: Option<ItemId>,
    pub layout: LayoutKind,
    pub gap: f32,
    pub margin: f32,
    pub clip_to_frame: bool,
    pub show_guides: bool,
    pub zoom: f32,
    pub pan: Point<Pixels>,
    pub fit: f32,
    pub vp_size: (f32, f32),
    pub title: String,
    pub history: History,
    pub assets: HashMap<ItemId, Rc<PhotoAsset>>,
    pub next_id: u64,
    pub batch: BatchSettings,
    pub batch_items: Vec<BatchItem>,
    pub batch_selected: Option<ItemId>,
    pub batch_preview: Option<(ItemId, Arc<Pixmap>)>,
    pub batch_preview_gen: u64,
    pub drag: Option<DragState>,
    pub space_down: bool,
    pub anim: Option<AnimState>,
    pub anim_gen: u64,
    pub importing: bool,
    pub export: Option<ExportUi>,
    pub print: Option<PrintUi>,
    pub title_input: Entity<InputState>,
    pub export_name_input: Entity<InputState>,
    pub pos_x_input: Entity<InputState>,
    pub pos_y_input: Entity<InputState>,
    pub slider_input: Entity<InputState>,
    pub slider_edit: Option<SliderKind>,
    pub slider_drag: Option<SliderKind>,
    pub slider_bounds: Rc<RefCell<HashMap<SliderKind, Bounds<Pixels>>>>,
    pub drop_art: Arc<RenderImage>,
    pub zooming: bool,
    pub last_zoom_event: Instant,
    pub zoom_settle_ms: u64,
    pub scene: Option<CachedScene>,
    pub scene_job: Option<u64>,
    pub scene_job_preview: bool,
    pub scene_job_seq: u64,
    pub bg_scaled_cache: Option<(u64, u32, u32, Arc<Pixmap>)>,
    pub toasts: Vec<Toast>,
    pub toast_seq: u64,
    pub vp_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub focus_handle: FocusHandle,
    pub _subs: Vec<Subscription>,
    pub nudge_dirty: bool,
    pub sync_key: u64,
}

impl CollageApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let bg_pixmap = load_bg_pixmap();
        let bg_thumb = {
            let small =
                paint::frame_thumb_pixmap(&bg_pixmap, frames::FRAME_THUMB_W, frames::FRAME_THUMB_H);
            paint::render_image_from_pixmap(&small)
        };
        let custom_frames = frames::load_custom_frames();
        let drop_art = {
            let scale = window.scale_factor().clamp(1.0, 2.0) * 1.5;
            paint::render_image_from_pixmap(&paint::drop_art_pixmap(scale))
        };
        let bg = Arc::new(bg_pixmap);

        let title_input = cx.new(|cx| InputState::new(window, cx).default_value(DEFAULT_TITLE));
        let export_name_input = cx.new(|cx| InputState::new(window, cx));
        let pos_x_input = cx.new(|cx| InputState::new(window, cx));
        let pos_y_input = cx.new(|cx| InputState::new(window, cx));
        let slider_input = cx.new(|cx| InputState::new(window, cx));
        let frame_name_input = cx.new(|cx| InputState::new(window, cx));

        let focus_handle = cx.focus_handle();

        let mut this = Self {
            bg,
            bg_thumb,
            custom_frames,
            frame_choice: FrameChoice::Builtin,
            frame_editor: None,
            frame_editor_backup: None,
            frame_name_input,
            pending_frame_name: None,
            mode: Mode::Collage,
            items: Vec::new(),
            selected_id: None,
            hover_id: None,
            crop_edit: None,
            layout: LayoutKind::Grid,
            gap: DEFAULT_GAP,
            margin: DEFAULT_MARGIN,
            clip_to_frame: true,
            show_guides: true,
            zoom: 1.0,
            pan: point(px(0.0), px(0.0)),
            fit: 0.4,
            vp_size: (600.0, 600.0),
            title: DEFAULT_TITLE.to_string(),
            history: History::new(),
            assets: HashMap::new(),
            next_id: 0,
            batch: BatchSettings::default(),
            batch_items: Vec::new(),
            batch_selected: None,
            batch_preview: None,
            batch_preview_gen: 0,
            drag: None,
            space_down: false,
            anim: None,
            anim_gen: 0,
            importing: false,
            export: None,
            print: None,
            title_input,
            export_name_input,
            pos_x_input,
            pos_y_input,
            slider_input,
            slider_edit: None,
            slider_drag: None,
            slider_bounds: Rc::new(RefCell::new(HashMap::new())),
            drop_art,
            zooming: false,
            last_zoom_event: Instant::now(),
            zoom_settle_ms: ZOOM_SETTLE_GESTURE_MS,
            scene: None,
            scene_job: None,
            scene_job_preview: false,
            scene_job_seq: 0,
            bg_scaled_cache: None,
            toasts: Vec::new(),
            toast_seq: 0,
            vp_bounds: Rc::new(Cell::new(Bounds::default())),
            focus_handle,
            _subs: Vec::new(),
            nudge_dirty: false,
            sync_key: u64::MAX,
        };

        this.record_history();
        let subs = &mut this._subs;

        subs.push(cx.subscribe_in(
            &this.export_name_input,
            window,
            |_this, _, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.refresh_windows();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &this.pos_x_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_position_inputs(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &this.pos_y_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_position_inputs(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &this.slider_input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => {
                    if this.slider_edit.is_some() {
                        this.commit_slider_edit(cx);
                        this.release_slider_focus(window, cx);
                    }
                }
                InputEvent::Blur => {
                    if this.slider_edit.is_some() {
                        this.commit_slider_edit(cx);
                    }
                }
                _ => {}
            },
        ));

        this
    }

    /* ------------------------------- basics ------------------------------- */

    pub fn scale(&self) -> f32 {
        (self.fit * self.zoom).clamp(0.01, 20.0)
    }

    pub fn selected(&self) -> Option<&Item> {
        let id = self.selected_id?;
        self.items.iter().find(|it| it.id == id)
    }

    pub fn selected_index(&self) -> Option<usize> {
        let id = self.selected_id?;
        self.items.iter().position(|it| it.id == id)
    }

    pub fn batch_selected_item(&self) -> Option<&BatchItem> {
        let id = self.batch_selected?;
        self.batch_items.iter().find(|it| it.id == id)
    }

    pub fn selected_asset(&self) -> Option<&Rc<PhotoAsset>> {
        self.selected_id.and_then(|id| self.assets.get(&id))
    }

    pub fn export_name_value(&self, cx: &App) -> String {
        self.export_name_input.read(cx).value().to_string()
    }

    pub fn is_exporting(&self) -> bool {
        self.export.as_ref().map_or(false, |e| e.busy)
    }

    pub fn is_printing(&self) -> bool {
        self.print.as_ref().map_or(false, |p| p.busy)
    }

    pub fn modal_open(&self) -> bool {
        self.export.is_some() || self.print.is_some()
    }

    pub fn sync_inspector_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.selected().cloned() else {
            return;
        };
        self.pos_x_input.update(cx, |s, cx| {
            s.set_value(format!("{}", sel.x.round() as i32), window, cx)
        });
        self.pos_y_input.update(cx, |s, cx| {
            s.set_value(format!("{}", sel.y.round() as i32), window, cx)
        });
    }

    /* ------------------------------- history ------------------------------ */

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            items: self.items.iter().map(ItemSnapshot::from_item).collect(),
            selected_id: self.selected_id,
            layout: self.layout,
            gap: self.gap,
            margin: self.margin,
            batch_margin: self.batch.margin,
            clip_to_frame: self.clip_to_frame,
            frame_choice: self.frame_choice.clone(),
            custom_frames: self.custom_frames.clone(),
        }
    }

    pub fn record_history(&mut self) -> bool {
        let snap = self.snapshot();
        self.history.record(snap)
    }

    pub fn restore_snapshot(&mut self, snap: &Snapshot) -> Result<(), String> {
        frames::sync_custom_frames(&self.custom_frames, &snap.custom_frames)
            .map_err(|err| format!("恢复相框失败：{err}"))?;
        self.finish_animation(true);
        self.custom_frames = snap.custom_frames.clone();
        self.items = snap.items.iter().map(ItemSnapshot::to_item).collect();
        self.selected_id = snap
            .selected_id
            .filter(|id| self.items.iter().any(|it| it.id == *id));
        self.layout = snap.layout;
        self.gap = snap.gap;
        self.margin = if snap.margin.is_finite() {
            snap.margin
        } else {
            DEFAULT_MARGIN
        };
        self.batch.margin = snap.batch_margin;
        self.clip_to_frame = snap.clip_to_frame;
        self.frame_choice = snap.frame_choice.clone();
        self.hover_id = None;
        self.drag = None;
        self.crop_edit = None;
        self.normalize_margins();
        Ok(())
    }

    /* -------------------------------- frames ------------------------------- */

    pub fn custom_frame(&self, id: &str) -> Option<&CustomFrame> {
        self.custom_frames.iter().find(|f| f.id == id)
    }

    /// Document canvas for the active frame (or the frame being edited): orientation and
    /// aspect follow the frame artwork, so landscape frames use a landscape canvas.
    pub fn canvas(&self) -> DocCanvas {
        if let Some(ed) = &self.frame_editor {
            return DocCanvas::for_frame(ed.art.pixmap.width(), ed.art.pixmap.height());
        }
        match &self.frame_choice {
            FrameChoice::Custom(id) => self
                .custom_frame(id)
                .map(|f| DocCanvas::for_frame(f.art.pixmap.width(), f.art.pixmap.height()))
                .unwrap_or(DocCanvas::PORTRAIT),
            _ => DocCanvas::PORTRAIT,
        }
    }

    pub fn active_insert(&self) -> InsertRect {
        match &self.frame_choice {
            FrameChoice::None => self.canvas().full(),
            FrameChoice::Builtin => InsertRect::DEFAULT,
            FrameChoice::Custom(id) => {
                self.custom_frame(id)
                    .expect("active custom frame must exist")
                    .insert
            }
        }
    }

    /// Insert rect for layout: follows the editor while a frame is being edited.
    pub fn layout_insert(&self) -> InsertRect {
        if let Some(ed) = &self.frame_editor {
            return ed.insert.unwrap_or_else(|| self.canvas().full());
        }
        self.active_insert()
    }

    pub fn active_frame_art(&self) -> Option<FrameArt> {
        match &self.frame_choice {
            FrameChoice::None => None,
            FrameChoice::Builtin => Some(FrameArt {
                pixmap: self.bg.clone(),
                cutout: true,
            }),
            FrameChoice::Custom(id) => Some(
                self.custom_frame(id)
                    .expect("active custom frame must exist")
                    .art
                    .clone(),
            ),
        }
    }

    pub fn frame_clip_active(&self) -> bool {
        matches!(self.frame_choice, FrameChoice::None) || self.clip_to_frame
    }

    pub fn batch_clip_active(&self) -> bool {
        matches!(self.frame_choice, FrameChoice::None) || self.batch.clip_to_frame
    }

    pub fn frame_cache_id(&self) -> u64 {
        if let Some(ed) = &self.frame_editor {
            return ed.cache_id;
        }
        match &self.frame_choice {
            FrameChoice::None => 0,
            FrameChoice::Builtin => 1,
            FrameChoice::Custom(id) => frame_id_hash(id),
        }
    }

    pub fn margin_slider_max(&self) -> f32 {
        max_margin(self.layout_insert()).min(120.0)
    }

    pub fn normalize_margins(&mut self) {
        let area = self.active_insert();
        clamp_margins(area, &mut self.margin, &mut self.batch.margin);
    }

    pub fn set_frame(&mut self, choice: FrameChoice, cx: &mut Context<Self>) {
        if self.frame_choice == choice || self.frame_editor.is_some() {
            return;
        }
        if let FrameChoice::Custom(id) = &choice {
            if self.custom_frame(id).is_none() {
                return;
            }
        }
        self.finish_animation(true);
        self.drag = None;
        self.hover_id = None;
        self.crop_edit = None;
        let previous_canvas = self.canvas();
        self.frame_choice = choice;
        if self.canvas() != previous_canvas {
            self.pan = point(px(0.0), px(0.0));
        }
        self.normalize_margins();
        if !self.items.is_empty() {
            let animate = self.mode == Mode::Collage;
            self.apply_layout(self.layout, animate, true, cx);
        } else {
            self.record_history();
        }
        cx.refresh_windows();
    }

    pub fn pick_frame_image(&mut self, cx: &mut Context<Self>) {
        if self.importing || self.modal_open() || self.frame_editor.is_some() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let Some(path) = paths.into_iter().next() else {
                    return;
                };
                let decoded = cx
                    .background_spawn(async move { decode_frame_art(&path) })
                    .await;
                this.update(cx, |app, cx| match decoded {
                    Ok(art) => app.begin_new_frame_editor(art, cx),
                    Err(_) => {
                        app.show_toast("这张图片无法解码，请换成 PNG、JPG 或 WebP 格式", true, cx)
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn begin_new_frame_editor(&mut self, art: DecodedFrameArt, cx: &mut Context<Self>) {
        self.finish_animation(true);
        self.drag = None;
        self.hover_id = None;
        self.crop_edit = None;
        let previous_canvas = self.canvas();
        let editor_canvas = DocCanvas::for_frame(art.art.pixmap.width(), art.art.pixmap.height());
        let canvas_changed = editor_canvas != previous_canvas;
        self.frame_editor_backup = if canvas_changed {
            Some((self.items.clone(), self.pan))
        } else {
            None
        };
        let cache_id = (Arc::as_ptr(&art.art.pixmap) as usize as u64) | (1u64 << 62);
        let needs_manual_insert = art.insert.is_none();
        self.pending_frame_name = Some(art.name.clone());
        self.frame_editor = Some(FrameEditor {
            id: None,
            art: art.art,
            thumb: art.thumb,
            insert: art.insert,
            drag: None,
            hover_handle: None,
            cache_id,
        });
        if canvas_changed {
            self.reset_for_canvas_change(cx);
        }
        if needs_manual_insert {
            self.show_toast(
                "未检测到透明内框，请在画布上按住并拖动，手动框出照片显示区域",
                true,
                cx,
            );
        }
        cx.refresh_windows();
    }

    /// Re-centers the view and re-flows photos after the canvas orientation/aspect changed.
    fn reset_for_canvas_change(&mut self, cx: &mut Context<Self>) {
        self.pan = point(px(0.0), px(0.0));
        self.clamp_pan();
        self.normalize_margins();
        if !self.items.is_empty() {
            self.apply_layout(self.layout, false, false, cx);
        }
    }

    pub fn edit_custom_frame(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.frame_editor.is_some() {
            return;
        }
        let Some(frame) = self.custom_frame(id).cloned() else {
            return;
        };
        self.finish_animation(true);
        self.drag = None;
        self.hover_id = None;
        self.crop_edit = None;
        let previous_canvas = self.canvas();
        let editor_canvas =
            DocCanvas::for_frame(frame.art.pixmap.width(), frame.art.pixmap.height());
        let canvas_changed = editor_canvas != previous_canvas;
        self.frame_editor_backup = if canvas_changed {
            Some((self.items.clone(), self.pan))
        } else {
            None
        };
        self.frame_name_input
            .update(cx, |s, cx| s.set_value(frame.name.clone(), window, cx));
        self.frame_editor = Some(FrameEditor {
            id: Some(frame.id.clone()),
            cache_id: frame_id_hash(&frame.id),
            art: frame.art.clone(),
            thumb: frame.thumb.clone(),
            insert: Some(frame.insert),
            drag: None,
            hover_handle: None,
        });
        if canvas_changed {
            self.reset_for_canvas_change(cx);
        }
        cx.refresh_windows();
    }

    pub fn cancel_frame_editor(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.frame_editor.take() else {
            return;
        };
        self.pending_frame_name = None;
        self.drag = None;
        let editor_canvas = DocCanvas::for_frame(ed.art.pixmap.width(), ed.art.pixmap.height());
        if editor_canvas != self.canvas() {
            if let Some((items, pan)) = self.frame_editor_backup.take() {
                // Photos imported while editing are kept and re-flowed on the restored canvas.
                let known: std::collections::HashSet<ItemId> =
                    items.iter().map(|it| it.id).collect();
                let mut extra: Vec<Item> = self
                    .items
                    .iter()
                    .filter(|it| !known.contains(&it.id))
                    .cloned()
                    .collect();
                let mut restored = items;
                let order: Vec<ItemId> = self.items.iter().map(|it| it.id).collect();
                let mut reordered = false;
                if restored.iter().all(|it| order.contains(&it.id)) {
                    let before: Vec<ItemId> = restored.iter().map(|it| it.id).collect();
                    restored.sort_by_key(|it| {
                        order
                            .iter()
                            .position(|id| *id == it.id)
                            .unwrap_or(usize::MAX)
                    });
                    reordered = restored.iter().map(|it| it.id).ne(before);
                }
                let added = !extra.is_empty();
                if added || reordered {
                    let known_len = restored.len();
                    let total = known_len + extra.len();
                    let targets = compute_layout(
                        self.layout,
                        total,
                        self.gap,
                        self.margin,
                        self.active_insert(),
                    );
                    if reordered {
                        apply_targets(&mut restored, &targets[..known_len]);
                    }
                    apply_targets(&mut extra, &targets[known_len..]);
                    restored.extend(extra);
                }
                self.items = restored;
                self.pan = pan;
                self.normalize_margins();
                if added || reordered {
                    self.record_history();
                }
            } else {
                self.reset_for_canvas_change(cx);
            }
        } else {
            self.frame_editor_backup = None;
        }
        cx.refresh_windows();
    }

    fn next_frame_id(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let base = format!("f{:x}{:03x}", now.as_secs(), now.subsec_millis());
        let mut id = base.clone();
        let mut n = 2;
        while self.custom_frames.iter().any(|f| f.id == id) || frames::frame_dir_exists(&id) {
            id = format!("{}-{}", base, n);
            n += 1;
        }
        id
    }

    pub fn save_frame_editor(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.frame_editor.as_ref() else {
            return;
        };
        let name = frames::clean_frame_name(&self.frame_name_input.read(cx).value().to_string());
        let id = match &ed.id {
            Some(id) => id.clone(),
            None => self.next_frame_id(),
        };
        let Some(insert) = ed.insert else {
            self.show_toast("请先在画布上按住并拖动，框出照片显示区域", true, cx);
            cx.refresh_windows();
            return;
        };
        let insert = insert.normalized(self.canvas());
        let art = ed.art.clone();
        let thumb = ed.thumb.clone();
        let editing_existing = ed.id.is_some();
        if let Err(err) = frames::save_custom_frame(&id, &name, insert, &art) {
            self.show_toast(format!("保存相框失败：{}", err), true, cx);
            cx.refresh_windows();
            return;
        }
        let frame = CustomFrame {
            id: id.clone(),
            name: name.clone(),
            insert,
            art,
            thumb,
        };
        if let Some(existing) = self.custom_frames.iter_mut().find(|f| f.id == id) {
            *existing = frame;
        } else {
            self.custom_frames.push(frame);
            self.custom_frames.sort_by(|a, b| a.id.cmp(&b.id));
        }
        self.frame_editor = None;
        self.frame_editor_backup = None;
        self.pending_frame_name = None;
        self.drag = None;
        self.frame_choice = FrameChoice::Custom(id);
        self.normalize_margins();
        if !self.items.is_empty() {
            let animate = self.mode == Mode::Collage;
            self.apply_layout(self.layout, animate, true, cx);
        } else {
            self.record_history();
        }
        let msg = if editing_existing {
            format!("已更新相框「{}」", name)
        } else {
            format!("已保存相框「{}」", name)
        };
        self.show_toast(msg, false, cx);
        cx.refresh_windows();
    }

    pub fn delete_custom_frame(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.frame_editor.is_some() {
            return;
        }
        let Some(pos) = self.custom_frames.iter().position(|f| f.id == id) else {
            return;
        };
        let removed = self.custom_frames[pos].clone();
        if let Err(err) = frames::delete_custom_frame(id) {
            self.show_toast(format!("删除相框失败：{}", err), true, cx);
            cx.refresh_windows();
            return;
        }
        self.custom_frames.remove(pos);
        let was_active = self.frame_choice == FrameChoice::Custom(id.to_string());
        if was_active {
            self.frame_choice = FrameChoice::Builtin;
            self.normalize_margins();
            if !self.items.is_empty() {
                let animate = self.mode == Mode::Collage;
                self.apply_layout(self.layout, animate, true, cx);
            } else {
                self.record_history();
            }
        } else {
            self.record_history();
        }
        self.show_toast(format!("已删除相框「{}」", removed.name), false, cx);
        cx.refresh_windows();
    }

    fn ui_sync_key(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        macro_rules! mix {
            ($v:expr) => {{
                h ^= ($v as u64);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }};
        }
        macro_rules! mix_f {
            ($v:expr) => {
                mix!(($v as f32 * 100.0).round() as i64 as u64)
            };
        }
        mix!(self.selected_id.unwrap_or(0));
        if let Some(sel) = self.selected() {
            mix_f!(sel.x);
            mix_f!(sel.y);
            mix_f!(sel.w);
            mix_f!(sel.h);
            mix_f!(sel.rot);
        }
        h
    }

    pub fn auto_sync_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.ui_sync_key();
        if key == self.sync_key {
            return;
        }
        self.sync_key = key;
        self.sync_inspector_inputs(window, cx);
    }

    pub fn undo(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(snap) = self.history.undo().cloned() else {
            return;
        };
        if let Err(err) = self.restore_snapshot(&snap) {
            self.history.redo();
            self.show_toast(format!("撤销失败：{err}"), true, cx);
            return;
        }
        cx.refresh_windows();
    }

    pub fn redo(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(snap) = self.history.redo().cloned() else {
            return;
        };
        if let Err(err) = self.restore_snapshot(&snap) {
            self.history.undo();
            self.show_toast(format!("重做失败：{err}"), true, cx);
            return;
        }
        cx.refresh_windows();
    }

    pub fn capture_geom(&self) -> HashMap<ItemId, (f32, f32, f32, f32, f32)> {
        self.items
            .iter()
            .map(|it| (it.id, (it.x, it.y, it.w, it.h, it.rot)))
            .collect()
    }

    /* ------------------------------- layout ------------------------------- */

    pub fn apply_layout(
        &mut self,
        kind: LayoutKind,
        animate: bool,
        record: bool,
        cx: &mut Context<Self>,
    ) {
        if self.items.is_empty() {
            self.layout = kind;
            return;
        }
        self.finish_animation(true);
        let from = if animate {
            Some(self.capture_geom())
        } else {
            None
        };
        self.layout = kind;
        let targets = compute_layout(
            kind,
            self.items.len(),
            self.gap,
            self.margin,
            self.layout_insert(),
        );
        apply_targets(&mut self.items, &targets);
        if let Some(id) = self.selected_id {
            if !self.items.iter().any(|it| it.id == id) {
                self.selected_id = None;
            }
        }
        self.hover_id = None;
        let changed = if record { self.record_history() } else { true };
        if animate && changed {
            if let Some(from) = from {
                self.animate_from(from, 460, cx);
            }
        }
    }

    /* ------------------------------ animation ------------------------------ */

    pub fn display_geom(&self, item: &Item) -> (f32, f32, f32, f32, f32) {
        let Some(anim) = &self.anim else {
            return (item.x, item.y, item.w, item.h, item.rot);
        };
        let Some(from) = anim.from.get(&item.id) else {
            return (item.x, item.y, item.w, item.h, item.rot);
        };
        let t = ease_in_out_cubic(anim.t);
        let dr = ((item.rot - from.4 + 540.0) % 360.0) - 180.0;
        (
            from.0 + (item.x - from.0) * t,
            from.1 + (item.y - from.1) * t,
            from.2 + (item.w - from.2) * t,
            from.3 + (item.h - from.3) * t,
            from.4 + dr * t,
        )
    }

    pub fn animate_from(
        &mut self,
        from: HashMap<ItemId, (f32, f32, f32, f32, f32)>,
        duration: u64,
        cx: &mut Context<Self>,
    ) {
        let differs = self.items.iter().any(|it| {
            let Some(f) = from.get(&it.id) else {
                return false;
            };
            (f.0 - it.x).abs() > 0.05
                || (f.1 - it.y).abs() > 0.05
                || (f.2 - it.w).abs() > 0.05
                || (f.3 - it.h).abs() > 0.05
                || normalize_angle(f.4 - it.rot).abs() > 0.05
        });
        if !differs {
            self.anim = None;
            return;
        }
        self.anim_gen += 1;
        let generation = self.anim_gen;
        self.anim = Some(AnimState {
            from,
            start: Instant::now(),
            duration: duration as f32,
            t: 0.0,
            generation,
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let cont = this
                    .update(cx, |app, cx| {
                        let cont = app.tick_animation(generation);
                        cx.refresh_windows();
                        cont
                    })
                    .unwrap_or(false);
                if !cont {
                    break;
                }
            }
        })
        .detach();
        cx.refresh_windows();
    }

    pub fn finish_animation(&mut self, _silent: bool) {
        if self.anim.is_some() {
            self.anim = None;
            self.anim_gen += 1;
        }
    }

    pub fn tick_animation(&mut self, generation: u64) -> bool {
        let Some(anim) = self.anim.as_mut() else {
            return false;
        };
        if anim.generation != generation {
            return false;
        }
        let t = (anim.start.elapsed().as_secs_f32() * 1000.0) / anim.duration;
        anim.t = t.min(1.0);
        if t >= 1.0 {
            self.anim = None;
            return false;
        }
        true
    }

    /* ------------------------------- toast -------------------------------- */

    pub fn show_toast(&mut self, message: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.toast_seq += 1;
        let id = self.toast_seq;
        self.toasts.push(Toast {
            id,
            message: message.into(),
            error,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2600))
                .await;
            this.update(cx, |app, cx| {
                app.toasts.retain(|t| t.id != id);
                cx.refresh_windows();
            })
            .ok();
        })
        .detach();
        cx.refresh_windows();
    }

    /* ------------------------------ geometry ------------------------------- */

    pub fn screen_to_native(&self, pos: Point<Pixels>) -> (f32, f32) {
        let b = self.vp_bounds.get();
        let s = self.scale();
        let page = self.canvas();
        let shell_w = page.w * s + SHELL_MARGIN * 2.0;
        let shell_h = page.h * s + SHELL_MARGIN * 2.0;
        let ox = b.origin.x.as_f32()
            + (b.size.width.as_f32() - shell_w) / 2.0
            + self.pan.x.as_f32()
            + SHELL_MARGIN;
        let oy = b.origin.y.as_f32()
            + (b.size.height.as_f32() - shell_h) / 2.0
            + self.pan.y.as_f32()
            + SHELL_MARGIN;
        ((pos.x.as_f32() - ox) / s, (pos.y.as_f32() - oy) / s)
    }

    pub fn native_to_viewport(&self, nx: f32, ny: f32) -> (f32, f32) {
        let b = self.vp_bounds.get();
        let s = self.scale();
        let page = self.canvas();
        let shell_w = page.w * s + SHELL_MARGIN * 2.0;
        let shell_h = page.h * s + SHELL_MARGIN * 2.0;
        let ox = b.origin.x.as_f32()
            + (b.size.width.as_f32() - shell_w) / 2.0
            + self.pan.x.as_f32()
            + SHELL_MARGIN;
        let oy = b.origin.y.as_f32()
            + (b.size.height.as_f32() - shell_h) / 2.0
            + self.pan.y.as_f32()
            + SHELL_MARGIN;
        (
            ox - b.origin.x.as_f32() + nx * s,
            oy - b.origin.y.as_f32() + ny * s,
        )
    }

    pub fn world_geometry(&self, s: f32) -> WorldGeom {
        let page = self.canvas();
        if self.mode == Mode::Batch || self.frame_editor.is_some() {
            return content_world(&[], None, s, page);
        }
        let effective: Vec<Item> = self
            .items
            .iter()
            .map(|it| {
                let (x, y, w, h, rot) = self.display_geom(it);
                Item {
                    x,
                    y,
                    w,
                    h,
                    rot,
                    ..it.clone()
                }
            })
            .collect();
        content_world(&effective, self.selected_id, s, page)
    }

    pub fn can_pan(&self) -> bool {
        let s = self.scale();
        let wg = self.world_geometry(s);
        let usable_w = self.vp_size.0 - STAGE_PAD_X * 2.0;
        let usable_h = self.vp_size.1 - STAGE_PAD_TOP - STAGE_PAD_BOTTOM;
        wg.world_w > usable_w + 0.5 || wg.world_h > usable_h + 0.5
    }

    pub fn clamp_pan(&mut self) {
        let s = self.scale();
        if !self.can_pan() {
            self.pan = point(px(0.0), px(0.0));
            return;
        }
        let wg = self.world_geometry(s);
        let usable_w = self.vp_size.0 - STAGE_PAD_X * 2.0;
        let usable_h = self.vp_size.1 - STAGE_PAD_TOP - STAGE_PAD_BOTTOM;
        let page = self.canvas();
        let shell_w = page.w * s + SHELL_MARGIN * 2.0;
        let shell_h = page.h * s + SHELL_MARGIN * 2.0;
        let (lo_x, hi_x) = pan_axis_range(wg.pad_left, wg.pad_right, shell_w, usable_w);
        let (lo_y, hi_y) = pan_axis_range(wg.pad_top, wg.pad_bottom, shell_h, usable_h);
        self.pan.x = px(self.pan.x.as_f32().clamp(lo_x, hi_x));
        self.pan.y = px(self.pan.y.as_f32().clamp(lo_y, hi_y));
    }

    pub fn set_zoom(&mut self, value: f32, cx: &mut Context<Self>) {
        self.set_zoom_with_settle(value, ZOOM_SETTLE_GESTURE_MS, cx);
    }

    pub fn set_zoom_click(&mut self, value: f32, cx: &mut Context<Self>) {
        self.set_zoom_with_settle(value, ZOOM_SETTLE_CLICK_MS, cx);
    }

    fn set_zoom_with_settle(&mut self, value: f32, settle_ms: u64, cx: &mut Context<Self>) {
        let next = ((value * 1000.0).round() / 1000.0).clamp(MIN_ZOOM, MAX_ZOOM);
        self.zoom_settle_ms = settle_ms;
        self.last_zoom_event = Instant::now();
        if (next - self.zoom).abs() < 0.0005 {
            return;
        }
        let old_zoom = self.zoom;
        self.zoom = next;
        let k = next / old_zoom;
        self.pan.x = px(self.pan.x.as_f32() * k);
        self.pan.y = px(self.pan.y.as_f32() * k);
        self.clamp_pan();

        // 连续缩放期间复用现有画布位图（由 GPU 拉伸显示），停手后再按新尺寸重绘清晰帧。
        if !self.zooming {
            self.zooming = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(ZOOM_SETTLE_POLL_MS))
                        .await;
                    let cont = this
                        .update(cx, |app, cx| {
                            if !app.zooming {
                                return false;
                            }
                            if app.last_zoom_event.elapsed()
                                >= Duration::from_millis(app.zoom_settle_ms)
                            {
                                app.zooming = false;
                                cx.refresh_windows();
                                return false;
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !cont {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.refresh_windows();
    }

    fn hit_handle_at(&self, cx: f32, cy: f32) -> Option<HandleKind> {
        let sel = self.selected()?;
        let s = self.scale();
        // The rotation knob is hidden while reframing; its hit area must not steal crop drags.
        if self.crop_edit.is_none() {
            let knob = sel.local_to_native(0.0, -sel.h / 2.0 - ROT_OFFSET / s);
            let kx = knob.0 * s;
            let ky = knob.1 * s;
            if ((cx - kx).powi(2) + (cy - ky).powi(2)).sqrt() <= 13.0 {
                return Some(HandleKind::Rotate);
            }
        }
        for (i, c) in CORNERS.iter().enumerate() {
            let p = sel.local_to_native(c[0] * sel.w / 2.0, c[1] * sel.h / 2.0);
            if (cx - p.0 * s).abs() <= 11.0 && (cy - p.1 * s).abs() <= 11.0 {
                return Some(HandleKind::Corner(i));
            }
        }
        None
    }

    pub fn hit_item_at(&self, nx: f32, ny: f32) -> Option<&Item> {
        let page = self.canvas();
        if nx < 0.0 || nx > page.w || ny < 0.0 || ny > page.h {
            return None;
        }
        let insert = self.active_insert();
        if self.frame_clip_active() && !insert.contains(nx, ny) {
            return None;
        }
        for it in self.items.iter().rev() {
            let (lx, ly) = it.native_to_local(nx, ny);
            if lx.abs() <= it.w / 2.0 && ly.abs() <= it.h / 2.0 {
                return Some(it);
            }
        }
        None
    }

    /* --------------------------- selection & edits ------------------------- */

    pub fn select_item(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.assets.contains_key(&id) || self.selected_id == Some(id) {
            return;
        }
        self.finish_animation(true);
        self.selected_id = Some(id);
        self.hover_id = None;
        if self.crop_edit.is_some_and(|cid| cid != id) {
            self.crop_edit = None;
        }
        self.sync_inspector_inputs(window, cx);
        cx.refresh_windows();
    }

    pub fn deselect_item(&mut self, cx: &mut Context<Self>) {
        if self.selected_id.is_none() {
            return;
        }
        self.finish_animation(true);
        self.selected_id = None;
        self.hover_id = None;
        self.crop_edit = None;
        cx.refresh_windows();
    }

    pub fn remove_item(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.items.iter().position(|it| it.id == id) else {
            return;
        };
        self.finish_animation(true);
        let name = self
            .assets
            .get(&id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "照片".into());
        self.items.remove(index);
        if self.selected_id == Some(id) {
            self.selected_id = None;
        }
        if self.hover_id == Some(id) {
            self.hover_id = None;
        }
        if self.crop_edit == Some(id) {
            self.crop_edit = None;
        }
        self.drag = None;
        self.record_history();
        self.sync_inspector_inputs(window, cx);
        self.show_toast(format!("已移除「{}」", name), false, cx);
    }

    pub fn remove_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id {
            self.remove_item(id, window, cx);
        }
    }

    pub fn clear_all(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        self.finish_animation(true);
        let n = self.items.len();
        self.items.clear();
        self.selected_id = None;
        self.hover_id = None;
        self.crop_edit = None;
        self.drag = None;
        self.record_history();
        self.show_toast(format!("已清空 {} 张照片，可按 ⌘Z 撤销", n), false, cx);
    }

    pub fn commit_geom_change(
        &mut self,
        f: impl FnOnce(&mut Item),
        duration: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(sel) = self.selected().cloned() else {
            return;
        };
        self.finish_animation(true);
        let from = self.capture_geom();
        if let Some(it) = self.items.iter_mut().find(|it| it.id == sel.id) {
            f(it);
        }
        if self.record_history() {
            self.animate_from(from, duration, cx);
        }
    }

    pub fn rotate_selected_by(&mut self, deg: f32, cx: &mut Context<Self>) {
        self.commit_geom_change(|sel| sel.rot = normalize_angle(sel.rot + deg), 260, cx);
    }

    pub fn toggle_flip(&mut self, axis_x: bool) {
        let Some(id) = self.selected_id else { return };
        self.finish_animation(true);
        if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
            if axis_x {
                it.flip_x = !it.flip_x;
            } else {
                it.flip_y = !it.flip_y;
            }
        }
        self.record_history();
    }

    pub fn center_selected(&mut self, cx: &mut Context<Self>) {
        let (cx0, cy0) = self.active_insert().center();
        self.commit_geom_change(
            |sel| {
                sel.x = cx0;
                sel.y = cy0;
            },
            260,
            cx,
        );
    }

    pub fn move_layer(&mut self, kind: i32) {
        // 0 = back, 1 = down, 2 = up, 3 = front
        let Some(sel) = self.selected().cloned() else {
            return;
        };
        self.finish_animation(true);
        let Some(i) = self.items.iter().position(|it| it.id == sel.id) else {
            return;
        };
        let last = self.items.len() as isize - 1;
        let j = match kind {
            0 => 0,
            3 => last,
            1 => (i as isize - 1).max(0),
            _ => ((i as isize + 1).min(last)).max(0),
        } as usize;
        if j == i {
            return;
        }
        self.items.remove(i);
        self.items.insert(j, sel);
        if self.record_history() {
            self.hover_id = None;
        }
    }

    pub fn reorder_items(&mut self, from: ItemId, to: ItemId, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let (Some(from_idx), Some(to_idx)) = (
            self.items.iter().position(|it| it.id == from),
            self.items.iter().position(|it| it.id == to),
        ) else {
            return;
        };
        self.finish_animation(true);
        move_item(&mut self.items, from_idx, to_idx);
        self.apply_layout(self.layout, true, false, cx);
        if self.frame_editor_backup.is_none() {
            self.record_history();
        }
        cx.refresh_windows();
    }

    pub fn reorder_batch_items(&mut self, from: ItemId, to: ItemId, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let (Some(from_idx), Some(to_idx)) = (
            self.batch_items.iter().position(|it| it.id == from),
            self.batch_items.iter().position(|it| it.id == to),
        ) else {
            return;
        };
        move_item(&mut self.batch_items, from_idx, to_idx);
        cx.refresh_windows();
    }

    pub fn toggle_shadow(&mut self) {
        let Some(id) = self.selected_id else { return };
        self.finish_animation(true);
        if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
            it.shadow = !it.shadow;
        }
        self.record_history();
    }

    /* ----------------------------- crop reframing --------------------------- */

    pub fn enter_crop_edit(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.assets.contains_key(&id) {
            return;
        }
        self.finish_animation(true);
        self.selected_id = Some(id);
        self.crop_edit = Some(id);
        self.drag = None;
        self.hover_id = None;
        self.sync_inspector_inputs(window, cx);
        cx.refresh_windows();
    }

    pub fn toggle_crop_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id else { return };
        if self.crop_edit == Some(id) {
            self.crop_edit = None;
            cx.refresh_windows();
        } else {
            self.enter_crop_edit(id, window, cx);
        }
    }

    pub fn reset_selected_crop(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id else { return };
        self.finish_animation(true);
        let Some(it) = self.items.iter_mut().find(|it| it.id == id) else {
            return;
        };
        if it.crop_zoom == 1.0 && it.crop_x == 0.0 && it.crop_y == 0.0 {
            return;
        }
        it.crop_zoom = 1.0;
        it.crop_x = 0.0;
        it.crop_y = 0.0;
        self.record_history();
        cx.refresh_windows();
    }

    pub fn toggle_clip(&mut self) {
        self.finish_animation(true);
        self.clip_to_frame = !self.clip_to_frame;
        self.record_history();
    }

    pub fn nudge_selected(&mut self, dx: f32, dy: f32) {
        let Some(id) = self.selected_id else { return };
        self.finish_animation(true);
        if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
            it.x += dx;
            it.y += dy;
        }
    }

    /* ----------------------------- pointer events -------------------------- */

    /// Returns the frame-editor handle under a native-space point, in screen pixels.
    pub fn hit_frame_handle(&self, insert: InsertRect, nx: f32, ny: f32) -> Option<usize> {
        let s = self.scale();
        for (i, h) in FRAME_HANDLES.iter().enumerate() {
            let hx = if h[0] < 0.0 {
                insert.x
            } else if h[0] > 0.0 {
                insert.right()
            } else {
                insert.x + insert.w / 2.0
            };
            let hy = if h[1] < 0.0 {
                insert.y
            } else if h[1] > 0.0 {
                insert.bottom()
            } else {
                insert.y + insert.h / 2.0
            };
            if ((nx - hx) * s).abs() <= 11.0 && ((ny - hy) * s).abs() <= 11.0 {
                return Some(i);
            }
        }
        None
    }

    /// Starts drawing, moving or resizing the insert rect. Returns false when the pointer missed it.
    fn frame_editor_pointer_down(&mut self, nx: f32, ny: f32) -> bool {
        let Some(insert) = self.frame_editor.as_ref().and_then(|ed| ed.insert) else {
            let page = self.canvas();
            if self.frame_editor.is_none()
                || !(0.0..=page.w).contains(&nx)
                || !(0.0..=page.h).contains(&ny)
            {
                return false;
            }
            let ed = self.frame_editor.as_mut().expect("frame editor exists");
            ed.drag = Some(FrameDrag {
                kind: FrameDragKind::Draw {
                    origin_x: nx,
                    origin_y: ny,
                },
                start_insert: None,
                moved: false,
            });
            ed.hover_handle = None;
            return true;
        };
        let handle = self.hit_frame_handle(insert, nx, ny);
        let ed = self.frame_editor.as_mut().expect("frame editor exists");
        if let Some(handle) = handle {
            ed.drag = Some(FrameDrag {
                kind: FrameDragKind::Resize { handle },
                start_insert: Some(insert),
                moved: false,
            });
            ed.hover_handle = Some(handle);
            return true;
        }
        if insert.contains(nx, ny) {
            ed.drag = Some(FrameDrag {
                kind: FrameDragKind::Move {
                    off_x: nx - insert.x,
                    off_y: ny - insert.y,
                },
                start_insert: Some(insert),
                moved: false,
            });
            ed.hover_handle = None;
            return true;
        }
        false
    }

    fn update_frame_editor_pointer(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (nx, ny) = self.screen_to_native(ev.position);
        if self
            .frame_editor
            .as_ref()
            .is_some_and(|ed| ed.drag.is_some())
        {
            let page = self.canvas();
            let Some(ed) = self.frame_editor.as_mut() else {
                return;
            };
            let Some((kind, start)) = ed.drag.as_ref().map(|drag| (drag.kind, drag.start_insert))
            else {
                return;
            };
            let next = match kind {
                FrameDragKind::Move { off_x, off_y } => {
                    let Some(start) = start else {
                        return;
                    };
                    Some(move_insert_rect(start, off_x, off_y, nx, ny, page))
                }
                FrameDragKind::Resize { handle } => {
                    let Some(start) = start else {
                        return;
                    };
                    Some(resize_insert_rect(start, handle, nx, ny, page))
                }
                FrameDragKind::Draw { origin_x, origin_y } => {
                    Some(draw_insert_rect(origin_x, origin_y, nx, ny, page))
                }
            };
            let previous = ed.insert;
            if let Some(next) = next {
                ed.insert = Some(next);
            }
            let changed = ed.insert != previous;
            if let Some(drag) = ed.drag.as_mut() {
                drag.moved |= changed;
            }
            ed.hover_handle = match kind {
                FrameDragKind::Resize { handle } => Some(handle),
                FrameDragKind::Move { .. } | FrameDragKind::Draw { .. } => None,
            };
            if changed {
                cx.refresh_windows();
            }
            return;
        }
        let hover = self
            .frame_editor
            .as_ref()
            .and_then(|ed| ed.insert)
            .and_then(|insert| self.hit_frame_handle(insert, nx, ny));
        if let Some(ed) = self.frame_editor.as_mut() {
            if ed.hover_handle != hover {
                ed.hover_handle = hover;
                cx.refresh_windows();
            }
        }
    }

    pub fn on_pointer_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_open() {
            return;
        }
        let to_native = self.screen_to_native(ev.position);
        let (nx, ny) = to_native;
        let s = self.scale();
        let wants_pan = self.space_down || ev.button == MouseButton::Middle;
        if wants_pan && self.can_pan() {
            self.start_pan(ev.position, false);
            cx.refresh_windows();
            return;
        }
        if self.frame_editor.is_some() {
            if ev.button == MouseButton::Left {
                if !self.frame_editor_pointer_down(nx, ny) && self.can_pan() {
                    self.start_pan(ev.position, false);
                }
                cx.refresh_windows();
            }
            return;
        }
        if self.mode == Mode::Batch {
            if ev.button == MouseButton::Left && self.can_pan() {
                self.start_pan(ev.position, false);
            }
            cx.refresh_windows();
            return;
        }
        if ev.button != MouseButton::Left {
            return;
        }
        self.finish_animation(true);
        let cx_px = nx * s;
        let cy_px = ny * s;
        let hit_id = self.hit_item_at(nx, ny).map(|it| it.id);
        if ev.click_count >= 2 {
            if let Some(id) = hit_id {
                if self.crop_edit == Some(id) {
                    self.crop_edit = None;
                    self.drag = None;
                    cx.refresh_windows();
                } else {
                    self.enter_crop_edit(id, window, cx);
                }
                return;
            }
        }
        if let Some(crop_id) = self.crop_edit {
            let corner = match self.hit_handle_at(cx_px, cy_px) {
                Some(HandleKind::Corner(i)) => Some(i),
                _ => None,
            };
            if hit_id == Some(crop_id) || corner.is_some() {
                let Some(sel) = self.selected().cloned() else {
                    return;
                };
                if sel.id != crop_id {
                    self.enter_crop_edit(crop_id, window, cx);
                    return;
                }
                let kind = match corner {
                    Some(i) => {
                        let dist = ((nx - sel.x).powi(2) + (ny - sel.y).powi(2))
                            .sqrt()
                            .max(0.001);
                        DragKind::CropZoom {
                            corner: i,
                            start_zoom: sel.crop_zoom,
                            start_crop_x: sel.crop_x,
                            start_crop_y: sel.crop_y,
                            start_dist: dist,
                            moved: false,
                        }
                    }
                    None => DragKind::CropPan {
                        start_nx: nx,
                        start_ny: ny,
                        start_crop_x: sel.crop_x,
                        start_crop_y: sel.crop_y,
                        moved: false,
                    },
                };
                self.drag = Some(DragState {
                    id: sel.id,
                    kind,
                    guides_v: None,
                    guides_h: None,
                });
                self.hover_id = None;
                cx.refresh_windows();
                return;
            }
            self.crop_edit = None;
        }
        let handle = self.hit_handle_at(cx_px, cy_px);
        if let (Some(handle), Some(sel)) = (handle, self.selected().cloned()) {
            let kind = match handle {
                HandleKind::Rotate => {
                    let angle0 = ((ny - sel.y).atan2(nx - sel.x)).to_degrees();
                    DragKind::Rotate {
                        start_rot: sel.rot,
                        angle0,
                        moved: false,
                    }
                }
                HandleKind::Corner(i) => {
                    let signs = CORNERS[i];
                    let rad = sel.rot.to_radians();
                    let (sin, cos) = rad.sin_cos();
                    let ax =
                        sel.x + cos * (-signs[0] * sel.w / 2.0) - sin * (-signs[1] * sel.h / 2.0);
                    let ay =
                        sel.y + sin * (-signs[0] * sel.w / 2.0) + cos * (-signs[1] * sel.h / 2.0);
                    DragKind::Resize {
                        corner: i,
                        signs,
                        start_w: sel.w,
                        start_h: sel.h,
                        start_rot: sel.rot,
                        ax,
                        ay,
                        moved: false,
                    }
                }
            };
            self.drag = Some(DragState {
                id: sel.id,
                kind,
                guides_v: None,
                guides_h: None,
            });
            self.hover_id = None;
            cx.refresh_windows();
            return;
        }

        let hit = self.hit_item_at(nx, ny).cloned();
        if let Some(hit) = hit {
            if self.selected_id != Some(hit.id) {
                self.selected_id = Some(hit.id);
                self.sync_inspector_inputs(window, cx);
            }
            self.drag = Some(DragState {
                id: hit.id,
                kind: DragKind::Move {
                    off_x: nx - hit.x,
                    off_y: ny - hit.y,
                    start_x: hit.x,
                    start_y: hit.y,
                    moved: false,
                },
                guides_v: None,
                guides_h: None,
            });
            self.hover_id = None;
            cx.refresh_windows();
            return;
        }

        if self.can_pan() {
            self.start_pan(ev.position, true);
            cx.refresh_windows();
            return;
        }
        if self.selected_id.is_some() {
            self.selected_id = None;
            self.hover_id = None;
            cx.refresh_windows();
        }
    }

    fn start_pan(&mut self, pos: Point<Pixels>, deselect_on_click: bool) {
        self.drag = Some(DragState {
            id: 0,
            kind: DragKind::Pan {
                start_pan: self.pan,
                start_mouse: pos,
                moved: false,
                deselect_on_click,
            },
            guides_v: None,
            guides_h: None,
        });
        self.hover_id = None;
    }

    pub fn on_pointer_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.modal_open() {
            return;
        }
        let panning = matches!(
            self.drag.as_ref().map(|d| &d.kind),
            Some(DragKind::Pan { .. })
        );
        if self.frame_editor.is_some() && !panning {
            self.update_frame_editor_pointer(ev, cx);
            return;
        }
        if self.drag.is_none() {
            self.update_hover(ev.position, cx);
            return;
        }
        let s = self.scale();
        let (nx, ny) = self.screen_to_native(ev.position);
        let alt = ev.modifiers.alt;
        let snap_area = self.layout_insert();

        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        match &mut drag.kind {
            DragKind::Pan {
                start_pan,
                start_mouse,
                moved,
                ..
            } => {
                let dx = ev.position.x.as_f32() - start_mouse.x.as_f32();
                let dy = ev.position.y.as_f32() - start_mouse.y.as_f32();
                if (dx * dx + dy * dy).sqrt() > 3.0 {
                    *moved = true;
                }
                self.pan.x = px(start_pan.x.as_f32() + dx);
                self.pan.y = px(start_pan.y.as_f32() + dy);
                self.clamp_pan();
                cx.refresh_windows();
            }
            DragKind::Move {
                off_x,
                off_y,
                start_x,
                start_y,
                moved,
            } => {
                let mut x = nx - *off_x;
                let mut y = ny - *off_y;
                if ((x - *start_x).powi(2) + (y - *start_y).powi(2)).sqrt() > 0.25 / s {
                    *moved = true;
                }
                let id = drag.id;
                let geom = self
                    .items
                    .iter()
                    .find(|it| it.id == id)
                    .map(|it| (it.rot, it.w, it.h));
                if let Some((rot, w, h)) = geom {
                    let snap = compute_snap(&self.items, id, rot, w, h, x, y, s, alt, snap_area);
                    x = snap.x;
                    y = snap.y;
                    drag.guides_v = snap.guide_v;
                    drag.guides_h = snap.guide_h;
                    if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                        it.x = x;
                        it.y = y;
                    }
                }
                cx.refresh_windows();
            }
            DragKind::Rotate {
                start_rot,
                angle0,
                moved,
            } => {
                let id = drag.id;
                let Some(it) = self.items.iter_mut().find(|it| it.id == id) else {
                    return;
                };
                let angle = (ny - it.y).atan2(nx - it.x).to_degrees();
                let mut diff = angle - *angle0;
                diff = ((((diff + 180.0) % 360.0) + 360.0) % 360.0) - 180.0;
                let mut rot = normalize_angle(*start_rot + diff);
                if !alt {
                    let snapped = (rot / 15.0).round() * 15.0;
                    if (rot - snapped).abs() <= 3.5 {
                        rot = normalize_angle(snapped);
                    }
                }
                it.rot = (rot * 10.0).round() / 10.0;
                *moved = true;
                cx.refresh_windows();
            }
            DragKind::Resize {
                signs,
                start_w,
                start_h,
                start_rot,
                ax,
                ay,
                moved,
                ..
            } => {
                let id = drag.id;
                let (s0w, s0h, s0rot) = (*start_w, *start_h, *start_rot);
                let rad = s0rot.to_radians();
                let (sin, cos) = rad.sin_cos();
                let sx = signs[0];
                let sy = signs[1];
                let (ax, ay) = (*ax, *ay);
                let vx = nx - ax;
                let vy = ny - ay;
                let lvx = cos * vx + sin * vy;
                let lvy = -sin * vx + cos * vy;
                let mut sc = (lvx * sx * s0w + lvy * sy * s0h) / (s0w * s0w + s0h * s0h);
                let min_sc = MIN_SCALE
                    .max(MIN_VISIBLE_SIDE / s0w)
                    .max(MIN_VISIBLE_SIDE / s0h);
                sc = sc.clamp(min_sc, MAX_SCALE);
                let nw = s0w * sc;
                let nh = s0h * sc;
                if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                    it.w = nw;
                    it.h = nh;
                    it.x = ax + cos * (sx * nw / 2.0) - sin * (sy * nh / 2.0);
                    it.y = ay + sin * (sx * nw / 2.0) + cos * (sy * nh / 2.0);
                }
                *moved = (sc - 1.0).abs() > 0.002;
                cx.refresh_windows();
            }
            DragKind::CropPan {
                start_nx,
                start_ny,
                start_crop_x,
                start_crop_y,
                moved,
            } => {
                let id = drag.id;
                let Some(it) = self.items.iter().find(|it| it.id == id).cloned() else {
                    return;
                };
                let Some(asset) = self.assets.get(&id) else {
                    return;
                };
                let (sx, sy) = crop_slack(
                    asset.proxy.width() as f32,
                    asset.proxy.height() as f32,
                    it.w,
                    it.h,
                    it.crop_zoom,
                );
                let rad = it.rot.to_radians();
                let (sin, cos) = rad.sin_cos();
                let (dnx, dny) = (nx - *start_nx, ny - *start_ny);
                let dlx = cos * dnx + sin * dny;
                let dly = -sin * dnx + cos * dny;
                if (dnx * dnx + dny * dny).sqrt() > 0.25 / s {
                    *moved = true;
                }
                let mut out_x = *start_crop_x;
                let mut out_y = *start_crop_y;
                if sx > 0.01 {
                    out_x = clamp(*start_crop_x + dlx / sx, -1.0, 1.0);
                }
                if sy > 0.01 {
                    out_y = clamp(*start_crop_y + dly / sy, -1.0, 1.0);
                }
                if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                    it.crop_x = out_x;
                    it.crop_y = out_y;
                }
                cx.refresh_windows();
            }
            DragKind::CropZoom {
                start_zoom,
                start_crop_x,
                start_crop_y,
                start_dist,
                moved,
                ..
            } => {
                let id = drag.id;
                let dist = self
                    .items
                    .iter()
                    .find(|it| it.id == id)
                    .map(|it| ((nx - it.x).powi(2) + (ny - it.y).powi(2)).sqrt())
                    .unwrap_or(0.0);
                let factor = (dist / start_dist.max(0.001)).clamp(0.05, 20.0);
                let zoom = clamp(*start_zoom * factor, 1.0, MAX_CROP_ZOOM);
                let dims = self
                    .assets
                    .get(&id)
                    .map(|asset| (asset.proxy.width() as f32, asset.proxy.height() as f32));
                if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                    it.crop_zoom = zoom;
                    if let Some((pw, ph)) = dims {
                        let (cx, cy) = crop_zoom_around_center(
                            *start_crop_x,
                            *start_crop_y,
                            *start_zoom,
                            zoom,
                            pw,
                            ph,
                            it.w,
                            it.h,
                        );
                        it.crop_x = cx;
                        it.crop_y = cy;
                    }
                }
                if (zoom - *start_zoom).abs() > 0.004 {
                    *moved = true;
                }
                cx.refresh_windows();
            }
        }
    }

    pub fn update_hover(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.mode == Mode::Batch || self.frame_editor.is_some() || self.crop_edit.is_some() {
            if self.hover_id.is_some() {
                self.hover_id = None;
                cx.refresh_windows();
            }
            return;
        }
        let s = self.scale();
        let (nx, ny) = self.screen_to_native(pos);
        let handle = self.hit_handle_at(nx * s, ny * s);
        let hover = if handle.is_some() {
            None
        } else {
            self.hit_item_at(nx, ny).map(|it| it.id)
        };
        if hover != self.hover_id {
            self.hover_id = hover;
            cx.refresh_windows();
        }
    }

    pub fn end_drag(
        &mut self,
        pos: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.is_none() {
            if let Some(ed) = self.frame_editor.as_mut() {
                if ed.drag.take().is_some() {
                    cx.refresh_windows();
                    return;
                }
            }
        }
        let Some(drag) = self.drag.take() else { return };
        match drag.kind {
            DragKind::Pan {
                moved,
                deselect_on_click,
                ..
            } => {
                if !moved
                    && deselect_on_click
                    && self.selected_id.is_some()
                    && self.mode == Mode::Collage
                {
                    self.selected_id = None;
                }
                if let Some(pos) = pos {
                    self.update_hover(pos, cx);
                }
                cx.refresh_windows();
            }
            DragKind::Move { moved, .. }
            | DragKind::Rotate { moved, .. }
            | DragKind::Resize { moved, .. }
            | DragKind::CropPan { moved, .. }
            | DragKind::CropZoom { moved, .. } => {
                if moved {
                    self.record_history();
                    self.sync_inspector_inputs(window, cx);
                }
                if let Some(pos) = pos {
                    self.update_hover(pos, cx);
                }
                cx.refresh_windows();
            }
        }
    }

    pub fn on_scroll(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        if self.modal_open() {
            return;
        }
        if ev.modifiers.secondary(cx) || ev.modifiers.control {
            let dy = match ev.delta {
                ScrollDelta::Pixels(p) => p.y.as_f32(),
                ScrollDelta::Lines(p) => p.y * 24.0,
            };
            let factor = if dy < 0.0 { 1.08 } else { 0.93 };
            self.set_zoom(self.zoom * factor, cx);
            return;
        }
        if self.can_pan() {
            let (dx, dy) = match ev.delta {
                ScrollDelta::Pixels(p) => (p.x.as_f32(), p.y.as_f32()),
                ScrollDelta::Lines(p) => (p.x * 24.0, p.y * 24.0),
            };
            self.pan.x = px(self.pan.x.as_f32() + dx);
            self.pan.y = px(self.pan.y.as_f32() + dy);
            self.clamp_pan();
            cx.refresh_windows();
        }
    }

    /* ------------------------------- sliders ------------------------------- */

    pub fn slider_range(&self, kind: SliderKind) -> (f32, f32) {
        match kind {
            SliderKind::Margin | SliderKind::BatchMargin => (0.0, self.margin_slider_max()),
            SliderKind::Gap => (0.0, 40.0),
            SliderKind::Scale => {
                let min = match self.selected() {
                    Some(sel) => ((MIN_VISIBLE_SIDE * 100.0) / sel.base_w.min(sel.base_h))
                        .ceil()
                        .max(10.0),
                    None => 10.0,
                };
                (min.min(500.0), 500.0)
            }
            SliderKind::Rot | SliderKind::BatchRot => (-180.0, 180.0),
            SliderKind::Radius | SliderKind::BatchRadius => (0.0, 120.0),
            SliderKind::Border | SliderKind::BatchBorder => (0.0, 40.0),
            SliderKind::CropZoom => (100.0, MAX_CROP_ZOOM * 100.0),
        }
    }

    pub fn slider_value(&self, kind: SliderKind) -> f32 {
        match kind {
            SliderKind::Margin => self.margin,
            SliderKind::Gap => self.gap,
            SliderKind::Scale => self
                .selected()
                .map(|s| (s.w / s.base_w) * 100.0)
                .unwrap_or(100.0),
            SliderKind::Rot => self.selected().map(|s| s.rot).unwrap_or(0.0),
            SliderKind::Radius => self.selected().map(|s| s.radius).unwrap_or(0.0),
            SliderKind::Border => self.selected().map(|s| s.border).unwrap_or(0.0),
            SliderKind::CropZoom => self
                .selected()
                .map(|s| s.crop_zoom * 100.0)
                .unwrap_or(100.0),
            SliderKind::BatchMargin => self.batch.margin,
            SliderKind::BatchRadius => self.batch.radius,
            SliderKind::BatchBorder => self.batch.border,
            SliderKind::BatchRot => self.batch.rot,
        }
    }

    pub fn slider_set(&mut self, kind: SliderKind, value: f32, cx: &mut Context<Self>) {
        let value = value.round();
        match kind {
            SliderKind::Margin | SliderKind::Gap => {
                if kind == SliderKind::Margin {
                    self.margin = clamp_margin(self.layout_insert(), value);
                } else {
                    self.gap = value;
                }
                if !self.items.is_empty() {
                    self.apply_layout(self.layout, false, false, cx);
                }
            }
            SliderKind::Scale => {
                let Some(id) = self.selected_id else { return };
                self.finish_animation(true);
                if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                    it.w = it.base_w * value / 100.0;
                    it.h = it.base_h * value / 100.0;
                }
            }
            SliderKind::Rot => {
                let Some(id) = self.selected_id else { return };
                self.finish_animation(true);
                if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                    it.rot = value;
                }
            }
            SliderKind::Radius => {
                let Some(id) = self.selected_id else { return };
                self.finish_animation(true);
                if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                    it.radius = value;
                }
            }
            SliderKind::Border => {
                let Some(id) = self.selected_id else { return };
                self.finish_animation(true);
                if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                    it.border = value;
                }
            }
            SliderKind::CropZoom => {
                let Some(id) = self.selected_id else { return };
                self.finish_animation(true);
                let dims = self
                    .assets
                    .get(&id)
                    .map(|asset| (asset.proxy.width() as f32, asset.proxy.height() as f32));
                if let Some(it) = self.items.iter_mut().find(|it| it.id == id) {
                    let new_zoom = clamp(value / 100.0, 1.0, MAX_CROP_ZOOM);
                    if let Some((pw, ph)) = dims {
                        let (cx, cy) = crop_zoom_around_center(
                            it.crop_x,
                            it.crop_y,
                            it.crop_zoom,
                            new_zoom,
                            pw,
                            ph,
                            it.w,
                            it.h,
                        );
                        it.crop_x = cx;
                        it.crop_y = cy;
                    }
                    it.crop_zoom = new_zoom;
                }
            }
            SliderKind::BatchMargin => {
                self.batch.margin = clamp_margin(self.layout_insert(), value)
            }
            SliderKind::BatchRadius => self.batch.radius = value,
            SliderKind::BatchBorder => self.batch.border = value,
            SliderKind::BatchRot => self.batch.rot = value,
        }
        cx.refresh_windows();
    }

    fn slider_set_from_pos(
        &mut self,
        kind: SliderKind,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(b) = self.slider_bounds.borrow().get(&kind).copied() else {
            return;
        };
        let (min, max) = self.slider_range(kind);
        let usable = (b.size.width.as_f32() - 16.0).max(1.0);
        let pct = ((pos.x.as_f32() - b.origin.x.as_f32() - 8.0) / usable).clamp(0.0, 1.0);
        let value = (min + pct * (max - min)).round().clamp(min, max);
        self.slider_set(kind, value, cx);
    }

    pub fn slider_begin(&mut self, kind: SliderKind, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.slider_drag = Some(kind);
        self.slider_set_from_pos(kind, pos, cx);
    }

    pub fn slider_move(&mut self, kind: SliderKind, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.slider_drag == Some(kind) {
            self.slider_set_from_pos(kind, pos, cx);
        }
    }

    pub fn slider_end(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.slider_drag.take() else {
            return;
        };
        if !matches!(
            kind,
            SliderKind::BatchRadius | SliderKind::BatchBorder | SliderKind::BatchRot
        ) {
            self.record_history();
        }
        cx.refresh_windows();
    }

    pub fn slider_raw_value(&self, kind: SliderKind) -> String {
        let v = self.slider_value(kind);
        match kind {
            SliderKind::Rot | SliderKind::BatchRot => display_angle(v).to_string(),
            _ => (v.round() as i32).to_string(),
        }
    }

    pub fn begin_slider_edit(
        &mut self,
        kind: SliderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.slider_edit == Some(kind) {
            return;
        }
        if self.slider_edit.is_some() {
            self.commit_slider_edit(cx);
        }
        self.slider_edit = Some(kind);
        let raw = self.slider_raw_value(kind);
        self.slider_input.update(cx, |state, cx| {
            state.set_value(raw, window, cx);
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.refresh_windows();
    }

    pub fn commit_slider_edit(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.slider_edit.take() else {
            return;
        };
        let raw = self.slider_input.read(cx).value().to_string();
        if let Some(value) = parse_slider_input(&raw) {
            let (min, max) = self.slider_range(kind);
            let value = match kind {
                SliderKind::Rot | SliderKind::BatchRot => {
                    let a = normalize_angle(value.round());
                    if a == -180.0 && value > 0.0 { 180.0 } else { a }
                }
                _ => value.clamp(min, max),
            };
            self.slider_set(kind, value, cx);
            if !matches!(
                kind,
                SliderKind::BatchRadius | SliderKind::BatchBorder | SliderKind::BatchRot
            ) {
                self.record_history();
            }
        }
        cx.refresh_windows();
    }

    pub fn release_slider_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |this, window, cx| {
            if this.slider_edit.is_some() {
                return;
            }
            if this
                .slider_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            {
                window.focus(&this.focus_handle, cx);
            }
        });
    }

    pub fn commit_position_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.selected().cloned() else {
            return;
        };
        let xv = self.pos_x_input.read(cx).value().trim().to_string();
        let yv = self.pos_y_input.read(cx).value().trim().to_string();
        let (Ok(nx), Ok(ny)) = (xv.parse::<f32>(), yv.parse::<f32>()) else {
            self.sync_inspector_inputs(window, cx);
            return;
        };
        if !nx.is_finite() || !ny.is_finite() {
            self.sync_inspector_inputs(window, cx);
            return;
        }
        let page = self.canvas();
        let tx = nx.clamp(-4000.0, page.w + 4000.0);
        let ty = ny.clamp(-4000.0, page.h + 4000.0);
        if (tx - sel.x).abs() < 0.01 && (ty - sel.y).abs() < 0.01 {
            self.sync_inspector_inputs(window, cx);
            return;
        }
        self.commit_geom_change(
            |s| {
                s.x = tx;
                s.y = ty;
            },
            240,
            cx,
        );
        self.sync_inspector_inputs(window, cx);
    }

    /* ------------------------------- importing ----------------------------- */

    pub fn pick_photos(&mut self, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                this.update(cx, |app, cx| app.start_import(paths, false, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub fn pick_folder(&mut self, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                this.update(cx, |app, cx| app.start_import(paths, true, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub fn start_import(&mut self, paths: Vec<PathBuf>, from_folder: bool, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        let mut files: Vec<PathBuf> = Vec::new();
        if from_folder {
            for p in &paths {
                collect_images_recursive(p, &mut files);
            }
            files.sort_by(|a, b| natural_compare(&a.to_string_lossy(), &b.to_string_lossy()));
        } else {
            for p in &paths {
                if p.is_dir() {
                    collect_images_recursive(p, &mut files);
                } else if is_image_path(p) {
                    files.push(p.clone());
                }
            }
            if paths.len() > 1 || paths.iter().any(|p| p.is_dir()) {
                files.sort_by(|a, b| natural_compare(&a.to_string_lossy(), &b.to_string_lossy()));
            }
        }
        if files.is_empty() {
            let all = paths.len();
            self.show_toast(
                if all > 0 {
                    "没有找到可用的图片文件"
                } else {
                    "没有可添加的文件"
                },
                true,
                cx,
            );
            return;
        }
        if self.mode == Mode::Batch {
            let room = MAX_BATCH.saturating_sub(self.batch_items.len());
            if room == 0 {
                self.show_toast(
                    format!("批量处理最多 {} 张照片，请先清空或移除一些", MAX_BATCH),
                    true,
                    cx,
                );
                return;
            }
            let picked: Vec<PathBuf> = files.iter().take(room).cloned().collect();
            let overflow = files.len() - picked.len();
            self.importing = true;
            cx.refresh_windows();
            cx.spawn(async move |this, cx| {
                let (decoded, failed) = cx
                    .background_spawn(async move { decode_batch_paths(picked) })
                    .await;
                this.update(cx, |app, cx| {
                    app.importing = false;
                    app.finish_batch_import(decoded, failed, overflow, cx);
                    cx.refresh_windows();
                })
                .ok();
            })
            .detach();
        } else {
            let room = MAX_PHOTOS.saturating_sub(self.items.len());
            if room == 0 {
                self.show_toast(
                    format!("最多同时拼贴 {} 张照片，请先移除一些", MAX_PHOTOS),
                    true,
                    cx,
                );
                return;
            }
            let picked: Vec<PathBuf> = files.iter().take(room).cloned().collect();
            let overflow = files.len() - picked.len();
            self.importing = true;
            cx.refresh_windows();
            cx.spawn(async move |this, cx| {
                let (decoded, failed) = cx
                    .background_spawn(async move { decode_collage_paths(picked) })
                    .await;
                this.update(cx, |app, cx| {
                    app.importing = false;
                    app.finish_collage_import(decoded, failed, overflow, cx);
                    cx.refresh_windows();
                })
                .ok();
            })
            .detach();
        }
    }

    pub fn finish_collage_import(
        &mut self,
        decoded: Vec<DecodedCollage>,
        failed: usize,
        overflow: usize,
        cx: &mut Context<Self>,
    ) {
        if decoded.is_empty() {
            self.show_toast("这些图片无法解码，请换成 JPG、PNG 或 WebP 格式", true, cx);
            return;
        }
        let loaded = decoded.len();
        let had_items = !self.items.is_empty();
        let mut first_id = None;
        for d in decoded {
            self.next_id += 1;
            let id = self.next_id;
            if first_id.is_none() {
                first_id = Some(id);
            }
            self.assets.insert(
                id,
                Rc::new(PhotoAsset {
                    name: d.name,
                    width: d.width,
                    height: d.height,
                    full: Arc::new(d.full),
                    proxy: Arc::new(d.proxy),
                    thumb: d.thumb,
                }),
            );
            let (ix, iy) = self.layout_insert().center();
            self.items.push(Item {
                id,
                x: ix,
                y: iy,
                w: 240.0,
                h: 180.0,
                rot: 0.0,
                base_w: 240.0,
                base_h: 180.0,
                border: 0.0,
                radius: 0.0,
                shadow: false,
                flip_x: false,
                flip_y: false,
                crop_zoom: 1.0,
                crop_x: 0.0,
                crop_y: 0.0,
            });
        }
        self.selected_id = first_id;
        self.hover_id = None;
        if first_id.is_some() && self.crop_edit != first_id {
            self.crop_edit = None;
        }
        self.apply_layout(self.layout, false, false, cx);
        // While editing a frame on a different canvas the layout follows the editor canvas,
        // so a history entry here would mix canvases; the editor exit records it instead.
        if self.frame_editor_backup.is_none() {
            self.record_history();
        }
        let mut msg = if had_items {
            format!("已添加 {} 张照片，并已重新排版", loaded)
        } else {
            format!("已添加 {} 张照片，已自动排版", loaded)
        };
        let mut extras = Vec::new();
        if failed > 0 {
            extras.push(format!("{} 张无法识别", failed));
        }
        if overflow > 0 {
            extras.push(format!("{} 张超出 {} 张上限", overflow, MAX_PHOTOS));
        }
        if !extras.is_empty() {
            msg.push_str(&format!("（{}）", extras.join("，")));
        }
        self.show_toast(msg, false, cx);
    }

    pub fn finish_batch_import(
        &mut self,
        decoded: Vec<DecodedBatch>,
        failed: usize,
        overflow: usize,
        cx: &mut Context<Self>,
    ) {
        if decoded.is_empty() {
            self.show_toast("这些图片无法解码，请换成 JPG、PNG 或 WebP 格式", true, cx);
            return;
        }
        let loaded = decoded.len();
        let mut first_id = None;
        for d in decoded {
            self.next_id += 1;
            let id = self.next_id;
            if first_id.is_none() {
                first_id = Some(id);
            }
            self.batch_items.push(BatchItem {
                id,
                path: d.path,
                name: d.name,
                width: d.width,
                height: d.height,
                thumb: d.thumb,
            });
        }
        if self.batch_selected.is_none() {
            self.batch_selected = first_id;
        }
        let need_preview = self
            .batch_selected
            .filter(|id| self.batch_preview.as_ref().map(|(pid, _)| pid) != Some(id));
        if let Some(id) = need_preview {
            self.load_batch_preview(id, cx);
        }
        let mut msg = format!("已加入 {} 张照片，全部套用同一套设置", loaded);
        let mut extras = Vec::new();
        if failed > 0 {
            extras.push(format!("{} 张无法识别", failed));
        }
        if overflow > 0 {
            extras.push(format!("{} 张超出 {} 张上限", overflow, MAX_BATCH));
        }
        if !extras.is_empty() {
            msg.push_str(&format!("（{}）", extras.join("，")));
        }
        self.show_toast(msg, false, cx);
    }

    pub fn select_batch_item(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.batch_selected == Some(id) || !self.batch_items.iter().any(|it| it.id == id) {
            return;
        }
        self.batch_selected = Some(id);
        self.batch_preview = None;
        self.load_batch_preview(id, cx);
        cx.refresh_windows();
    }

    pub fn remove_batch_item(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(index) = self.batch_items.iter().position(|it| it.id == id) else {
            return;
        };
        let removed = self.batch_items.remove(index);
        if self.batch_selected == Some(id) {
            let next = self
                .batch_items
                .get(index.min(self.batch_items.len().saturating_sub(1)))
                .map(|it| it.id);
            self.batch_selected = next;
            self.batch_preview = None;
            if let Some(next) = next {
                self.load_batch_preview(next, cx);
            }
        }
        self.show_toast(format!("已移除「{}」", removed.name), false, cx);
        cx.refresh_windows();
    }

    pub fn clear_batch(&mut self, cx: &mut Context<Self>) {
        if self.batch_items.is_empty() {
            return;
        }
        self.batch_items.clear();
        self.batch_selected = None;
        self.batch_preview = None;
        self.batch_preview_gen += 1;
        self.show_toast("已清空批量照片", false, cx);
        cx.refresh_windows();
    }

    pub fn load_batch_preview(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(path) = self
            .batch_items
            .iter()
            .find(|it| it.id == id)
            .map(|it| it.path.clone())
        else {
            return;
        };
        self.batch_preview_gen += 1;
        let generation = self.batch_preview_gen;
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_spawn(async move { decode_batch_preview(&path) })
                .await;
            if let Ok(pix) = decoded {
                this.update(cx, |app, cx| {
                    if app.batch_preview_gen == generation && app.batch_selected == Some(id) {
                        app.batch_preview = Some((id, Arc::new(pix)));
                        if app.print.is_some() {
                            app.refresh_print_preview(cx);
                        } else {
                            cx.refresh_windows();
                        }
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.importing || self.modal_open() || self.mode == mode {
            return;
        }
        self.finish_animation(true);
        self.drag = None;
        self.hover_id = None;
        self.crop_edit = None;
        self.space_down = false;
        self.mode = mode;
        self.normalize_margins();
        if mode == Mode::Batch {
            if let Some(id) = self.batch_selected {
                if self.batch_preview.as_ref().map(|(pid, _)| *pid) != Some(id) {
                    self.load_batch_preview(id, cx);
                }
            }
        }
        cx.refresh_windows();
    }

    /* -------------------------------- export ------------------------------- */

    pub fn collage_export_specs(&self) -> Vec<ExportPhotoSpec> {
        self.items
            .iter()
            .filter_map(|it| {
                let asset = self.assets.get(&it.id)?;
                let (x, y, w, h, rot) = self.display_geom(it);
                Some(ExportPhotoSpec {
                    pixmap: asset.full.clone(),
                    x,
                    y,
                    w,
                    h,
                    rot,
                    style: it.style(),
                })
            })
            .collect()
    }

    fn batch_photo_layout(&self) -> BatchPhotoLayout {
        let insert = self.active_insert();
        let (_, _, w, h) = batch_geometry(&self.batch, insert);
        let (x, y) = insert.center();
        BatchPhotoLayout {
            x,
            y,
            w,
            h,
            rot: self.batch.rot,
            style: batch_style(&self.batch),
        }
    }

    pub fn current_export_specs(&self) -> (Vec<ExportPhotoSpec>, bool) {
        match self.mode {
            Mode::Collage => (self.collage_export_specs(), self.frame_clip_active()),
            Mode::Batch => {
                let specs: Vec<ExportPhotoSpec> = match &self.batch_preview {
                    Some((id, pix)) if Some(*id) == self.batch_selected => {
                        vec![self.batch_photo_layout().spec(pix.clone())]
                    }
                    _ => Vec::new(),
                };
                let clip = self.batch_clip_active() && !specs.is_empty();
                (specs, clip)
            }
        }
    }

    pub fn current_thumb_pixmap(&self) -> Pixmap {
        let frame = self.active_frame_art();
        let insert = self.active_insert();
        let (specs, clip) = self.current_export_specs();
        paint::document_thumb(self.canvas(), frame.as_ref(), &specs, clip, insert)
    }

    pub fn print_preview_pixmap(&self, preset: &PrintPreset, fit: FitMode) -> Pixmap {
        let page = self.canvas();
        let (_, th) = preset.oriented_pixel_size(page);
        let scale = 260.0 / th.max(1) as f32;
        let frame = self.active_frame_art();
        let insert = self.active_insert();
        let (specs, clip) = self.current_export_specs();
        compose_print_pixmap(
            preset,
            fit,
            scale,
            page,
            frame.as_ref(),
            &specs,
            clip,
            insert,
        )
    }

    pub fn open_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_exporting() || self.print.is_some() || self.frame_editor.is_some() {
            return;
        }
        if self.mode == Mode::Batch && self.batch_items.is_empty() {
            self.show_toast("请先选择文件夹或添加照片，再进行批量导出", true, cx);
            return;
        }
        self.finish_animation(true);
        let initial = match self.mode {
            Mode::Collage => {
                let base = sanitize_base_name(&self.title);
                if base.is_empty() {
                    DEFAULT_TITLE.to_string()
                } else {
                    base
                }
            }
            Mode::Batch => String::new(),
        };
        self.export_name_input
            .update(cx, |s, cx| s.set_value(initial, window, cx));
        let thumb_pix = self.current_thumb_pixmap();
        let thumb = paint::render_image_from_pixmap(&thumb_pix);
        self.export = Some(ExportUi {
            format: ExportFormat::Png,
            scale: 1,
            busy: false,
            thumb: Some(thumb),
            progress: None,
        });
        cx.refresh_windows();
    }

    pub fn close_export(&mut self, cx: &mut Context<Self>) {
        if self.is_exporting() {
            return;
        }
        self.export = None;
        cx.refresh_windows();
    }

    pub fn confirm_export(&mut self, cx: &mut Context<Self>) {
        if self.is_exporting() {
            return;
        }
        let Some(export) = self.export.as_ref() else {
            return;
        };
        let format = export.format;
        let scale = export.scale;
        let prefix = sanitize_base_name(&self.export_name_value(cx));

        // Snapshot everything needed by the background task.
        let canvas = self.canvas();
        let frame = self.active_frame_art();
        let insert = self.active_insert();
        let job = match self.mode {
            Mode::Collage => {
                let base = if prefix.is_empty() {
                    let t = sanitize_base_name(&self.title);
                    if t.is_empty() {
                        DEFAULT_TITLE.to_string()
                    } else {
                        t
                    }
                } else {
                    prefix
                };
                ExportJob::Collage {
                    scale,
                    format,
                    canvas,
                    frame,
                    insert,
                    specs: self.collage_export_specs(),
                    clip: self.frame_clip_active(),
                    file_name: format!("{}{}", base, format.ext()),
                }
            }
            Mode::Batch => {
                let items: Vec<(PathBuf, String)> = self
                    .batch_items
                    .iter()
                    .map(|it| (it.path.clone(), it.name.clone()))
                    .collect();
                let count = items.len();
                let zip_name = format!(
                    "{}.zip",
                    if prefix.is_empty() {
                        "批量拼贴".to_string()
                    } else {
                        prefix.clone()
                    }
                );
                ExportJob::Batch {
                    scale,
                    format,
                    canvas,
                    frame,
                    insert,
                    items,
                    settings: self.batch.clone(),
                    prefix,
                    zip_name,
                    count,
                }
            }
        };

        if let Some(e) = self.export.as_mut() {
            e.busy = true;
            e.progress = Some(match &job {
                ExportJob::Batch { count, .. } => format!("正在生成 0 / {}", count),
                _ => "正在生成…".to_string(),
            });
        }
        cx.refresh_windows();

        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { run_export(job) }).await;
            this.update(cx, |app, cx| {
                match result {
                    Ok(msg) => {
                        app.export = None;
                        app.show_toast(msg, false, cx);
                    }
                    Err(err) => {
                        if let Some(e) = app.export.as_mut() {
                            e.busy = false;
                            e.progress = None;
                        }
                        app.show_toast(err, true, cx);
                    }
                }
                cx.refresh_windows();
            })
            .ok();
        })
        .detach();
    }

    pub fn open_print(&mut self, cx: &mut Context<Self>) {
        if self.is_printing() || self.export.is_some() || self.frame_editor.is_some() {
            return;
        }
        if self.mode == Mode::Batch {
            if self.batch_items.is_empty() {
                self.show_toast("请先选择文件夹或添加照片，再进行打印", true, cx);
                return;
            }
            let Some(id) = self.batch_selected_item().map(|it| it.id) else {
                self.show_toast("请先选择要打印的照片", true, cx);
                return;
            };
            if self.batch_preview.as_ref().map(|(pid, _)| *pid) != Some(id) {
                self.load_batch_preview(id, cx);
            }
        }
        self.finish_animation(true);
        let preset = &print::PRESETS[0];
        let thumb = paint::render_image_from_pixmap(&self.print_preview_pixmap(preset, preset.fit));
        let printers = native_print::printer_names();
        let printer_online = native_print::printer_statuses();
        let printer = native_print::default_printer_name()
            .filter(|name| printers.contains(name))
            .or_else(|| printers.first().cloned());
        self.print = Some(PrintUi {
            preset,
            fit: preset.fit,
            printers,
            printer_online,
            printer,
            printer_open: false,
            copies: 1,
            busy: false,
            thumb: Some(thumb),
        });
        cx.refresh_windows();
    }

    pub fn close_print(&mut self, cx: &mut Context<Self>) {
        if self.is_printing() {
            return;
        }
        self.print = None;
        cx.refresh_windows();
    }

    pub fn refresh_print_preview(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.print.as_ref() else {
            return;
        };
        let pix = self.print_preview_pixmap(ui.preset, ui.fit);
        let thumb = paint::render_image_from_pixmap(&pix);
        if let Some(ui) = self.print.as_mut() {
            ui.thumb = Some(thumb);
        }
        cx.refresh_windows();
    }

    fn print_job(&self) -> Option<PrintJob> {
        let ui = self.print.as_ref()?;
        let (specs, clip, batch) = if self.mode == Mode::Batch {
            let item = self.batch_selected_item()?;
            (
                Vec::new(),
                self.batch_clip_active(),
                Some(BatchPrintSource {
                    path: item.path.clone(),
                    layout: self.batch_photo_layout(),
                }),
            )
        } else {
            let (specs, clip) = self.current_export_specs();
            (specs, clip, None)
        };
        Some(PrintJob {
            preset: ui.preset,
            fit: ui.fit,
            canvas: self.canvas(),
            frame: self.active_frame_art(),
            insert: self.active_insert(),
            specs,
            clip,
            batch,
        })
    }

    fn begin_print(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.print.as_mut() {
            p.busy = true;
        }
        cx.refresh_windows();
    }

    pub fn confirm_native_print(&mut self, cx: &mut Context<Self>) {
        if self.is_printing() {
            return;
        }
        let Some(job) = self.print_job() else {
            return;
        };
        let preset = job.preset;
        let canvas = job.canvas;
        let title = sanitize_base_name(&self.title);
        let (printer, copies) = self
            .print
            .as_ref()
            .map(|p| (p.printer.clone(), p.copies))
            .unwrap_or((None, 1));
        self.begin_print(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { run_native_print(job) })
                .await;
            this.update(cx, |app, cx| {
                let outcome = match result {
                    Ok(payload) => native_print::print(
                        &payload,
                        preset,
                        canvas,
                        &title,
                        printer.as_deref(),
                        copies,
                    ),
                    Err(err) => Err(err),
                };
                match outcome {
                    Ok(msg) => {
                        app.print = None;
                        if !msg.is_empty() {
                            app.show_toast(msg, false, cx);
                        }
                    }
                    Err(err) => {
                        if let Some(p) = app.print.as_mut() {
                            p.busy = false;
                        }
                        app.show_toast(err, true, cx);
                    }
                }
                cx.refresh_windows();
            })
            .ok();
        })
        .detach();
    }
}

enum HandleKind {
    Rotate,
    Corner(usize),
}

pub struct PrintJob {
    pub preset: &'static PrintPreset,
    pub fit: FitMode,
    pub canvas: DocCanvas,
    pub frame: Option<FrameArt>,
    pub insert: InsertRect,
    pub specs: Vec<ExportPhotoSpec>,
    pub clip: bool,
    batch: Option<BatchPrintSource>,
}

struct BatchPrintSource {
    path: PathBuf,
    layout: BatchPhotoLayout,
}

#[derive(Clone, Copy)]
struct BatchPhotoLayout {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rot: f32,
    style: crate::model::Style,
}

impl BatchPhotoLayout {
    fn spec(&self, pixmap: Arc<Pixmap>) -> ExportPhotoSpec {
        ExportPhotoSpec {
            pixmap,
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
            rot: self.rot,
            style: self.style,
        }
    }
}

pub enum ExportJob {
    Collage {
        scale: u32,
        format: ExportFormat,
        canvas: DocCanvas,
        frame: Option<FrameArt>,
        insert: InsertRect,
        specs: Vec<ExportPhotoSpec>,
        clip: bool,
        file_name: String,
    },
    Batch {
        scale: u32,
        format: ExportFormat,
        canvas: DocCanvas,
        frame: Option<FrameArt>,
        insert: InsertRect,
        items: Vec<(PathBuf, String)>,
        settings: BatchSettings,
        prefix: String,
        zip_name: String,
        count: usize,
    },
}

fn downloads_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dl = home.join("Downloads");
    if dl.is_dir() { dl } else { home }
}

fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let candidate = dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "导出".into());
    let ext = path.extension().map(|s| s.to_string_lossy().to_string());
    for i in 2..10_000 {
        let name = match &ext {
            Some(ext) => format!("{}-{}.{}", stem, i, ext),
            None => format!("{}-{}", stem, i),
        };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
    }
    dir.join(file_name)
}

fn run_export(job: ExportJob) -> Result<String, String> {
    let dir = downloads_dir();
    match job {
        ExportJob::Collage {
            scale,
            format,
            canvas,
            frame,
            insert,
            specs,
            clip,
            file_name,
        } => {
            let pix =
                paint::compose_document(scale as f32, canvas, frame.as_ref(), &specs, clip, insert);
            let bytes = format.encode(&pix)?;
            let path = unique_path(&dir, &file_name);
            std::fs::write(&path, &bytes).map_err(|e| format!("写入文件失败：{e}"))?;
            let shown = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or(file_name);
            let (pw, ph) = canvas.pixel_size(scale as f32);
            Ok(format!(
                "已导出 {} · {} × {} px · {}",
                format.label(),
                pw,
                ph,
                shown
            ))
        }
        ExportJob::Batch {
            scale,
            format,
            canvas,
            frame,
            insert,
            items,
            settings,
            prefix,
            zip_name,
            count,
        } => {
            let mut used: HashMap<String, usize> = HashMap::new();
            let mut entries: Vec<ZipEntry> = Vec::new();
            let (cx, cy, w, h) = batch_geometry(&settings, insert);
            let style = batch_style(&settings);
            let clipped = frame.is_none() || settings.clip_to_frame;
            for (i, (path, name)) in items.iter().enumerate() {
                let decoded =
                    decode_full_pixmap(path).map_err(|e| format!("「{}」读取失败：{}", name, e))?;
                let spec = ExportPhotoSpec {
                    pixmap: Arc::new(decoded),
                    x: cx,
                    y: cy,
                    w,
                    h,
                    rot: settings.rot,
                    style,
                };
                let pix = paint::compose_document(
                    scale as f32,
                    canvas,
                    frame.as_ref(),
                    &[spec],
                    clipped,
                    insert,
                );
                let bytes = format.encode(&pix)?;
                let base = batch_output_name(name, i, &prefix, &mut used);
                entries.push(ZipEntry {
                    name: format!("{}{}", base, format.ext()),
                    data: bytes,
                });
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if entries.len() == 1 {
                let entry = entries.remove(0);
                let path = unique_path(&dir, &entry.name);
                std::fs::write(&path, &entry.data).map_err(|e| format!("写入文件失败：{e}"))?;
                let shown = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| entry.name.clone());
                let (pw, ph) = canvas.pixel_size(scale as f32);
                return Ok(format!(
                    "已导出 {} · {} × {} px · {}",
                    entry.name, pw, ph, shown
                ));
            }
            let zip_bytes = zip::build_zip(&entries, now);
            let path = unique_path(&dir, &zip_name);
            std::fs::write(&path, &zip_bytes).map_err(|e| format!("写入 ZIP 失败：{e}"))?;
            let (pw, ph) = canvas.pixel_size(scale as f32);
            Ok(format!(
                "已导出 {} 张成品 · {} · {} × {} px · {}",
                count,
                format.label(),
                pw,
                ph,
                zip_name
            ))
        }
    }
}

fn render_print_pix(job: &PrintJob) -> Pixmap {
    let (tw, th) = job.preset.oriented_pixel_size(job.canvas);
    let ss = if tw as u64 * th as u64 * 4 <= 16_000_000 {
        2.0
    } else {
        1.0
    };
    let hi = compose_print_pixmap(
        job.preset,
        job.fit,
        ss,
        job.canvas,
        job.frame.as_ref(),
        &job.specs,
        job.clip,
        job.insert,
    );
    if ss > 1.0 {
        paint::resize_pixmap(&hi, tw, th)
    } else {
        hi
    }
}

fn compose_print_pixmap(
    preset: &PrintPreset,
    fit: FitMode,
    scale: f32,
    canvas: DocCanvas,
    frame: Option<&FrameArt>,
    specs: &[ExportPhotoSpec],
    clip: bool,
    insert: InsertRect,
) -> Pixmap {
    let (tw, th) = preset.oriented_pixel_size(canvas);
    let pw = (tw as f32 * scale).round().max(1.0) as u32;
    let ph = (th as f32 * scale).round().max(1.0) as u32;
    let inset = (preset.content_margin_px() * scale).round() as u32;
    let doc = paint::compose_document(
        preset.unit(canvas, fit) * scale,
        canvas,
        frame,
        specs,
        clip,
        insert,
    );
    if inset == 0 && doc.width() == pw && doc.height() == ph {
        return doc;
    }
    paint::fit_to_target(&doc, pw, ph, inset)
}

fn run_native_print(mut job: PrintJob) -> Result<Vec<u8>, String> {
    if let Some(batch) = job.batch.take() {
        let pix = Arc::new(decode_full_pixmap(&batch.path)?);
        job.specs.push(batch.layout.spec(pix));
    }
    let pix = render_print_pix(&job);
    native_print::payload(&pix, job.preset, job.canvas)
}

/* ---------------------------------- decoding ---------------------------------- */

pub fn load_bg_pixmap() -> Pixmap {
    let bytes: &[u8] = include_bytes!("../assets/frame-bg.png");
    let img = image::load_from_memory(bytes)
        .expect("embedded frame background decodes")
        .to_rgba8();
    paint::premultiply_rgba(&img)
}

fn decode_rgba(path: &Path) -> Result<image::RgbaImage, String> {
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let img = reader.decode().map_err(|e| e.to_string())?;
    Ok(img.to_rgba8())
}

fn resize_rgba(
    img: &image::RgbaImage,
    tw: u32,
    th: u32,
    filter: image::imageops::FilterType,
) -> image::RgbaImage {
    image::imageops::resize(img, tw.max(1), th.max(1), filter)
}

fn scaled_dims(w: u32, h: u32, max_side: u32) -> (u32, u32) {
    let ratio = (max_side as f32 / w.max(h).max(1) as f32).min(1.0);
    (
        ((w as f32 * ratio).round() as u32).max(1),
        ((h as f32 * ratio).round() as u32).max(1),
    )
}

fn thumb_render_image(rgba: &image::RgbaImage) -> Arc<RenderImage> {
    let pix = paint::premultiply_rgba(rgba);
    paint::render_image_from_pixmap(&pix)
}

fn card_thumb_dims(w: u32, h: u32) -> (u32, u32) {
    let scale = (PHOTO_CARD_W * 2.0 / w as f32)
        .max(PHOTO_CARD_H * 2.0 / h as f32)
        .min(1.0);
    let mut tw = ((w as f32 * scale).round() as u32).max(1);
    let mut th = ((h as f32 * scale).round() as u32).max(1);
    let cap = (THUMB_MAX_SIDE as f32 / tw.max(th) as f32).min(1.0);
    if cap < 1.0 {
        tw = ((tw as f32 * cap).round() as u32).max(1);
        th = ((th as f32 * cap).round() as u32).max(1);
    }
    (tw, th)
}

fn thumb_resize(src: &image::RgbaImage, tw: u32, th: u32) -> image::RgbaImage {
    let (w, h) = src.dimensions();
    if tw >= w || th >= h || (w / tw < 4 && h / th < 4) {
        return resize_rgba(src, tw, th, image::imageops::FilterType::CatmullRom);
    }
    let mid = image::imageops::thumbnail(src, (tw * 2).min(w), (th * 2).min(h));
    resize_rgba(&mid, tw, th, image::imageops::FilterType::CatmullRom)
}

fn decode_collage_one(path: &Path) -> Result<DecodedCollage, String> {
    let rgba = decode_rgba(path)?;
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    let name = clean_name(&file_name_of(path));
    let (tw, th) = scaled_dims(w, h, PROXY_MAX);
    let proxy_rgba = if w.max(h) > PROXY_MAX {
        resize_rgba(&rgba, tw, th, image::imageops::FilterType::CatmullRom)
    } else {
        rgba.clone()
    };
    let (ttw, tth) = card_thumb_dims(w, h);
    let thumb_rgba = thumb_resize(&proxy_rgba, ttw, tth);
    Ok(DecodedCollage {
        name,
        width: w,
        height: h,
        full: paint::premultiply_rgba(&rgba),
        proxy: paint::premultiply_rgba(&proxy_rgba),
        thumb: thumb_render_image(&thumb_rgba),
    })
}

fn decode_batch_one(path: &Path) -> Result<DecodedBatch, String> {
    let rgba = decode_rgba(path)?;
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    let name = clean_name(&file_name_of(path));
    let (tw, th) = card_thumb_dims(w, h);
    let thumb_rgba = thumb_resize(&rgba, tw, th);
    Ok(DecodedBatch {
        name,
        width: w,
        height: h,
        thumb: thumb_render_image(&thumb_rgba),
        path: path.to_path_buf(),
    })
}

fn decode_in_parallel<T: Send>(
    paths: Vec<PathBuf>,
    f: fn(&Path) -> Result<T, String>,
) -> (Vec<T>, usize) {
    let n = paths.len();
    if n == 0 {
        return (Vec::new(), 0);
    }
    if n == 1 {
        let ok = f(&paths[0]).into_iter().collect::<Vec<_>>();
        let failed = 1 - ok.len();
        return (ok, failed);
    }
    let threads = std::thread::available_parallelism()
        .map(|p| p.get())
        .unwrap_or(2)
        .min(4)
        .min(n);
    let slots: Vec<std::sync::Mutex<Option<Result<T, String>>>> =
        (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let paths_ref = &paths;
    let slots_ref = &slots;
    let next_ref = &next;
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(move || {
                loop {
                    let i = next_ref.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if i >= n {
                        break;
                    }
                    let res = f(&paths_ref[i]);
                    *slots_ref[i].lock().unwrap() = Some(res);
                }
            });
        }
    });
    let mut ok = Vec::new();
    let mut failed = 0usize;
    for m in slots {
        match m.into_inner().unwrap() {
            Some(Ok(v)) => ok.push(v),
            _ => failed += 1,
        }
    }
    (ok, failed)
}

fn decode_collage_paths(paths: Vec<PathBuf>) -> (Vec<DecodedCollage>, usize) {
    decode_in_parallel(paths, decode_collage_one)
}

fn decode_batch_paths(paths: Vec<PathBuf>) -> (Vec<DecodedBatch>, usize) {
    decode_in_parallel(paths, decode_batch_one)
}

fn decode_batch_preview(path: &Path) -> Result<Pixmap, String> {
    let rgba = decode_rgba(path)?;
    let (w, h) = rgba.dimensions();
    if w.max(h) > PROXY_MAX {
        let (tw, th) = scaled_dims(w, h, PROXY_MAX);
        let small = resize_rgba(&rgba, tw, th, image::imageops::FilterType::CatmullRom);
        Ok(paint::premultiply_rgba(&small))
    } else {
        Ok(paint::premultiply_rgba(&rgba))
    }
}

fn decode_full_pixmap(path: &Path) -> Result<Pixmap, String> {
    let rgba = decode_rgba(path)?;
    Ok(paint::premultiply_rgba(&rgba))
}

fn decode_frame_art(path: &Path) -> Result<DecodedFrameArt, String> {
    let rgba = decode_rgba(path)?;
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    let rgba = if w.max(h) > frames::FRAME_IMAGE_MAX {
        let (tw, th) = scaled_dims(w, h, frames::FRAME_IMAGE_MAX);
        resize_rgba(&rgba, tw, th, image::imageops::FilterType::CatmullRom)
    } else {
        rgba
    };
    let pixmap = Arc::new(paint::premultiply_rgba(&rgba));
    let insert = frames::detect_insert_rect(&pixmap);
    let cutout = insert.is_some();
    let thumb_pix = frames::frame_thumb_pixmap_for(&pixmap);
    let thumb = paint::render_image_from_pixmap(&thumb_pix);
    let name = frames::clean_frame_name(&clean_name(&file_name_of(path)));
    Ok(DecodedFrameArt {
        name,
        art: FrameArt { pixmap, cutout },
        thumb,
        insert,
    })
}

fn collect_images_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_images_recursive(&p, out);
        } else if is_image_path(&p) {
            out.push(p);
        }
    }
}

impl CollageApp {
    fn any_input_focused(&self, window: &Window, cx: &App) -> bool {
        let handles = [
            self.title_input.read(cx).focus_handle(cx),
            self.export_name_input.read(cx).focus_handle(cx),
            self.pos_x_input.read(cx).focus_handle(cx),
            self.pos_y_input.read(cx).focus_handle(cx),
            self.slider_input.read(cx).focus_handle(cx),
            self.frame_name_input.read(cx).focus_handle(cx),
        ];
        handles.iter().any(|h| h.contains_focused(window, cx))
    }

    pub fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let m = &ev.keystroke.modifiers;
        let cmd = m.secondary(cx);

        if self.export.is_some() {
            if key == "escape" {
                self.close_export(cx);
            }
            return;
        }
        if self.print.is_some() {
            if key == "escape" {
                self.close_print(cx);
            }
            return;
        }
        if self.slider_edit.is_some() && key == "escape" {
            self.slider_edit = None;
            self.release_slider_focus(window, cx);
            cx.refresh_windows();
            cx.stop_propagation();
            return;
        }
        if self.any_input_focused(window, cx) {
            return;
        }
        if self.frame_editor.is_some() {
            if key == "escape" {
                let mut restored = false;
                if let Some(ed) = self.frame_editor.as_mut() {
                    if let Some(drag) = ed.drag.take() {
                        ed.insert = drag.start_insert;
                        restored = true;
                    }
                }
                if restored {
                    cx.refresh_windows();
                } else {
                    self.cancel_frame_editor(cx);
                }
                return;
            }
            if key == "space" {
                self.space_down = true;
                cx.stop_propagation();
            }
            return;
        }
        if cmd && key == "z" {
            if m.shift {
                self.redo(window, cx);
            } else {
                self.undo(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if cmd && key == "y" {
            self.redo(window, cx);
            cx.stop_propagation();
            return;
        }
        if cmd && key == "0" {
            self.set_zoom_click(1.0, cx);
            cx.stop_propagation();
            return;
        }
        if cmd && key == "s" {
            self.open_export(window, cx);
            cx.stop_propagation();
            return;
        }
        if cmd && key == "p" {
            self.open_print(cx);
            cx.stop_propagation();
            return;
        }
        if key == "escape" {
            if self.drag.is_some() {
                self.end_drag(None, window, cx);
            } else if self.crop_edit.is_some() {
                self.crop_edit = None;
                cx.refresh_windows();
            } else if self.mode == Mode::Collage {
                self.deselect_item(cx);
            }
            return;
        }
        if key == "space" {
            self.space_down = true;
            cx.stop_propagation();
            return;
        }
        if self.mode == Mode::Batch {
            return;
        }
        if self.selected_id.is_none() {
            return;
        }
        if key == "delete" || key == "backspace" {
            self.remove_selected(window, cx);
            cx.stop_propagation();
            return;
        }
        let step = if m.shift { 10.0 } else { 1.0 };
        let (dx, dy) = match key {
            "arrowleft" => (-step, 0.0),
            "arrowright" => (step, 0.0),
            "arrowup" => (0.0, -step),
            "arrowdown" => (0.0, step),
            _ => (0.0, 0.0),
        };
        if dx != 0.0 || dy != 0.0 {
            self.nudge_selected(dx, dy);
            self.nudge_dirty = true;
            cx.stop_propagation();
            cx.refresh_windows();
        }
    }

    pub fn on_key_up(&mut self, ev: &KeyUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if key == "space" {
            self.space_down = false;
            cx.refresh_windows();
            return;
        }
        if key.starts_with("arrow") && self.nudge_dirty {
            self.nudge_dirty = false;
            self.record_history();
            cx.refresh_windows();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{card_thumb_dims, clamp_margins, content_world, pan_axis_range, thumb_resize};
    use crate::model::{
        BG_H, BG_W, DocCanvas, InsertRect, Item, MIN_INSERT_SIDE, PHOTO_CARD_H, PHOTO_CARD_W,
        SAFE_H, SAFE_W, SAFE_X, SAFE_Y, SHELL_MARGIN, THUMB_MAX_SIDE,
    };

    fn single_item(x: f32, y: f32, w: f32, h: f32) -> Item {
        Item {
            id: 1,
            x,
            y,
            w,
            h,
            rot: 0.0,
            base_w: w,
            base_h: h,
            border: 0.0,
            radius: 0.0,
            shadow: false,
            flip_x: false,
            flip_y: false,
            crop_zoom: 1.0,
            crop_x: 0.0,
            crop_y: 0.0,
        }
    }

    #[test]
    fn default_single_photo_stays_inside_shell() {
        let s = 0.36;
        let item = single_item(SAFE_X + SAFE_W / 2.0, SAFE_Y + SAFE_H / 2.0, 953.0, 1296.0);
        let wg = content_world(&[item.clone()], Some(1), s, DocCanvas::PORTRAIT);
        assert_eq!(
            (wg.pad_left, wg.pad_top, wg.pad_right, wg.pad_bottom),
            (0.0, 0.0, 0.0, 0.0)
        );
        assert_eq!(wg.world_w, BG_W * s + SHELL_MARGIN * 2.0);
        assert_eq!(wg.world_h, BG_H * s + SHELL_MARGIN * 2.0);
    }

    #[test]
    fn photo_moved_outside_canvas_expands_world_padding() {
        let s = 0.36;
        let shell_w = BG_W * s + SHELL_MARGIN * 2.0;
        let shell_h = BG_H * s + SHELL_MARGIN * 2.0;
        // Photo dragged above the canvas top (and left beyond the left edge).
        let item = single_item(60.0, 120.0, 400.0, 500.0);
        let wg = content_world(&[item.clone()], Some(1), s, DocCanvas::PORTRAIT);
        assert!(
            wg.pad_top > 60.0,
            "top overflow should be reachable: {:?}",
            wg
        );
        assert!(
            wg.pad_left > 20.0,
            "left overflow should be reachable: {:?}",
            wg
        );
        // Selected item reserves room for the rotate knob above the frame.
        let unselected = content_world(&[item], None, s, DocCanvas::PORTRAIT);
        assert!((wg.pad_top - unselected.pad_top - 44.0).abs() <= 1.0);
        assert_eq!(wg.world_h, shell_h + wg.pad_top + wg.pad_bottom);
        assert_eq!(wg.world_w, shell_w + wg.pad_left + wg.pad_right);
        // Enough room to scroll the whole photo (incl. knob) into view.
        let (lo_y, hi_y) = pan_axis_range(wg.pad_top, wg.pad_bottom, shell_h, shell_h);
        assert_eq!(lo_y, 0.0);
        assert!((hi_y - wg.pad_top).abs() < 0.001);
    }

    #[test]
    fn pan_axis_range_scrolls_to_every_edge() {
        // Fits exactly: only zero pan keeps it in place.
        assert_eq!(pan_axis_range(0.0, 0.0, 600.0, 600.0), (0.0, 0.0));
        // Zooms in symmetrically: can pan half the overflow each way.
        assert_eq!(pan_axis_range(0.0, 0.0, 800.0, 600.0), (-100.0, 100.0));
        // Content only sticks out on top: positive pan reveals it, slight negative allowed for shadow/right slack.
        let (lo, hi) = pan_axis_range(200.0, 0.0, 600.0, 600.0);
        assert_eq!((lo, hi), (0.0, 200.0));
        let (lo, hi) = pan_axis_range(0.0, 60.0, 600.0, 600.0);
        assert_eq!((lo, hi), (-60.0, 0.0));
    }

    #[test]
    fn landscape_canvas_world_matches_landscape_frame() {
        let s = 0.36;
        let page = DocCanvas::for_frame(1085, 734);
        // A photo laid out inside the landscape canvas stays within the shell bounds.
        let item = single_item(874.0, 591.5, 700.0, 500.0);
        let wg = content_world(&[item], Some(1), s, page);
        assert_eq!(
            (wg.pad_left, wg.pad_top, wg.pad_right, wg.pad_bottom),
            (0.0, 0.0, 0.0, 0.0)
        );
        assert_eq!(wg.world_w, page.w * s + SHELL_MARGIN * 2.0);
        assert_eq!(wg.world_h, page.h * s + SHELL_MARGIN * 2.0);
        assert!(wg.world_w > wg.world_h);
    }

    #[test]
    fn shrinking_insert_area_clamps_both_margins() {
        let mut collage_margin = 120.0;
        let mut batch_margin = 90.0;
        clamp_margins(InsertRect::DEFAULT, &mut collage_margin, &mut batch_margin);
        assert_eq!((collage_margin, batch_margin), (120.0, 90.0));

        let tiny = InsertRect {
            x: 300.0,
            y: 300.0,
            w: MIN_INSERT_SIDE,
            h: MIN_INSERT_SIDE,
        };
        clamp_margins(tiny, &mut collage_margin, &mut batch_margin);
        assert_eq!((collage_margin, batch_margin), (0.0, 0.0));

        let mut collage_margin = 120.0;
        let mut batch_margin = 120.0;
        clamp_margins(
            InsertRect {
                x: 0.0,
                y: 0.0,
                w: 300.0,
                h: 400.0,
            },
            &mut collage_margin,
            &mut batch_margin,
        );
        assert_eq!((collage_margin, batch_margin), (90.0, 90.0));
    }

    #[test]
    fn card_thumb_dims_cover_the_retina_card() {
        let min_w = (PHOTO_CARD_W * 2.0) as u32;
        let min_h = (PHOTO_CARD_H * 2.0) as u32;
        for (w, h) in [(1080, 2280), (1920, 1080), (3000, 4000), (1080, 1080)] {
            let (tw, th) = card_thumb_dims(w, h);
            assert!(tw >= min_w && th >= min_h, "{w}x{h} -> {tw}x{th}");
            assert!(tw.max(th) <= THUMB_MAX_SIDE);
            let ratio_diff = (tw as f32 / th as f32 - w as f32 / h as f32).abs();
            assert!(ratio_diff < 0.01, "{w}x{h} -> {tw}x{th}");
        }
        assert_eq!(card_thumb_dims(1080, 2280), (250, 528));
        assert_eq!(card_thumb_dims(1920, 1080), (277, 156));
        assert_eq!(card_thumb_dims(40, 30), (40, 30));
        assert_eq!(card_thumb_dims(1000, 10000), (64, 640));
    }

    #[test]
    fn thumb_resize_matches_card_dims() {
        let src = image::RgbaImage::from_pixel(1080, 2280, image::Rgba([200, 100, 50, 255]));
        let (tw, th) = card_thumb_dims(1080, 2280);
        let out = thumb_resize(&src, tw, th);
        assert_eq!(out.dimensions(), (tw, th));
        let px = out.get_pixel(tw / 2, th / 2).0;
        assert!(px[0].abs_diff(200) <= 1 && px[1].abs_diff(100) <= 1 && px[2].abs_diff(50) <= 1);
        assert_eq!(px[3], 255);
        let small = image::RgbaImage::from_pixel(40, 30, image::Rgba([10, 20, 30, 255]));
        assert_eq!(thumb_resize(&small, 40, 30).dimensions(), (40, 30));
    }
}
