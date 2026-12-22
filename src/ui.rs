use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tiny_skia::Pixmap;

use crate::app::*;
use crate::model::*;
use crate::native_print;
use crate::paint::{self, FrameArt, OverlayState, PlacedPhoto};
use crate::print::{self, FitMode, PrintPreset};

pub const PAPER: u32 = 0xf5efe6;
pub const PANEL: u32 = 0xfbf8f2;
pub const PANEL_STRONG: u32 = 0xfffdf9;
pub const INK: u32 = 0x3b2d27;
pub const INK_SOFT: u32 = 0x5e4d44;
pub const MUTED: u32 = 0x948175;
pub const FAINT: u32 = 0xb9a99d;
pub const LINE: u32 = 0xe7dccf;
pub const LINE_STRONG: u32 = 0xd8c8b8;
pub const ACCENT: u32 = 0xae5a47;
pub const ACCENT_DEEP: u32 = 0x8d4233;
pub const ACCENT_SOFT: u32 = 0xf4e3da;
pub const ACCENT_WASH: u32 = 0xfaf1ec;
pub const SAGE: u32 = 0x8ca588;
pub const DANGER: u32 = 0xa54637;
/// Above this many document pixels a settled redraw is slow enough to preview first.
const SLOW_RENDER_PIXELS: f32 = 1_200_000.0;

struct OwnedPhoto {
    pixmap: Arc<Pixmap>,
    cache_id: u64,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rot: f32,
    style: crate::model::Style,
}

struct OwnedOverlay {
    show_guides: bool,
    selected: Option<Item>,
    hover: Option<Item>,
    active_corner: Option<usize>,
    rotating: bool,
    guide_v: Option<f32>,
    guide_h: Option<f32>,
    quiet: bool,
    crop_mode: bool,
    insert: InsertRect,
}

struct SceneJob {
    seq: u64,
    key: u64,
    content_key: u64,
    content_key_without_hover: u64,
    s: f32,
    wg: WorldGeom,
    shell_w_px: u32,
    shell_h_px: u32,
    origin_x: f32,
    origin_y: f32,
    unit: f32,
    dpr_eff: f32,
    page: DocCanvas,
    frame_id: u64,
    frame_art: Option<FrameArt>,
    cached_bg: Option<(u64, u32, u32, Arc<Pixmap>)>,
    photos: Vec<OwnedPhoto>,
    clip: bool,
    insert: InsertRect,
    overlay: Option<OwnedOverlay>,
    editor_overlay: Option<(InsertRect, Option<usize>, Option<usize>)>,
    view: Option<[f32; 4]>,
}

struct SceneJobOutput {
    seq: u64,
    key: u64,
    content_key: u64,
    content_key_without_hover: u64,
    s: f32,
    wg: WorldGeom,
    image: Arc<RenderImage>,
    bg_cache: Option<(u64, u32, u32, Arc<Pixmap>)>,
    view: Option<[f32; 4]>,
}

fn run_scene_job(job: SceneJob) -> SceneJobOutput {
    let page = job.page;
    let (doc_w, doc_h) = page.pixel_size(job.unit);
    let bg_cache = job.frame_art.as_ref().map(|art| {
        let reuse = job
            .cached_bg
            .as_ref()
            .filter(|(fid, w, h, _)| *fid == job.frame_id && *w == doc_w && *h == doc_h);
        let pixmap = match reuse {
            Some((_, _, _, p)) => Arc::clone(p),
            None => Arc::new(paint::scale_frame(&art.pixmap, doc_w, doc_h)),
        };
        (job.frame_id, doc_w, doc_h, pixmap)
    });
    let scaled_frame = job.frame_art.as_ref().and_then(|art| {
        bg_cache.as_ref().map(|(_, _, _, p)| FrameArt {
            pixmap: Arc::clone(p),
            cutout: art.cutout,
        })
    });
    let photos: Vec<PlacedPhoto<'_>> = job
        .photos
        .iter()
        .map(|p| PlacedPhoto {
            photo: p.pixmap.as_ref(),
            cache_id: p.cache_id,
            x: p.x,
            y: p.y,
            w: p.w,
            h: p.h,
            rot: p.rot,
            style: p.style,
        })
        .collect();
    let overlay = job.overlay.as_ref().map(|o| OverlayState {
        show_guides: o.show_guides,
        selected: o.selected.as_ref(),
        hover: o.hover.as_ref(),
        active_corner: o.active_corner,
        rotating: o.rotating,
        guide_v: o.guide_v,
        guide_h: o.guide_h,
        quiet: o.quiet,
        crop_mode: o.crop_mode,
        insert: o.insert,
    });
    let mut pixmap = paint::render_shell(
        job.shell_w_px,
        job.shell_h_px,
        job.origin_x,
        job.origin_y,
        job.unit,
        job.dpr_eff,
        page,
        scaled_frame.as_ref(),
        &photos,
        job.clip,
        job.insert,
        overlay.as_ref(),
    );
    if let Some((rect, active_handle, hover_handle)) = job.editor_overlay {
        paint::paint_insert_editor(
            &mut pixmap,
            job.origin_x,
            job.origin_y,
            job.unit,
            job.dpr_eff,
            page,
            rect,
            active_handle,
            hover_handle,
        );
    }
    let image = paint::render_image_from_pixmap(&pixmap);
    SceneJobOutput {
        seq: job.seq,
        key: job.key,
        content_key: job.content_key,
        content_key_without_hover: job.content_key_without_hover,
        s: job.s,
        wg: job.wg,
        image,
        bg_cache,
        view: job.view,
    }
}

impl CollageApp {
    /* ------------------------------ frame prep ----------------------------- */

    pub fn prepare_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vp = window.viewport_size();
        let w = (vp.width.as_f32() - LEFT_W - RIGHT_W).max(200.0);
        let h = (vp.height.as_f32() - TOPBAR_H).max(200.0);
        self.vp_size = (w, h);
        let avail_w = (w - STAGE_PAD_X * 2.0 - SHELL_MARGIN * 2.0).max(1.0);
        let avail_h = (h - STAGE_PAD_TOP - STAGE_PAD_BOTTOM - SHELL_MARGIN * 2.0).max(1.0);
        let page = self.canvas();
        let fit = ((avail_w / page.w).min(avail_h / page.h)).max(0.08);
        if (fit - self.fit).abs() > 0.0005 {
            self.fit = fit;
            self.clamp_pan();
        }
        if let Some(name) = self.pending_frame_name.take() {
            if self.frame_editor.is_some() {
                self.frame_name_input
                    .update(cx, |s, cx| s.set_value(name, window, cx));
            }
        }
        self.ensure_scene(window.scale_factor(), cx);
        self.auto_sync_ui(window, cx);
    }

    /// Hash of every input that changes the picture, independent of preview resolution.
    fn scene_content_key(&self) -> u64 {
        self.scene_content_key_inner(true)
    }

    fn scene_content_key_without_hover(&self) -> u64 {
        self.scene_content_key_inner(false)
    }

    fn scene_content_key_inner(&self, include_hover: bool) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        macro_rules! mix {
            ($v:expr) => {{
                h ^= ($v as u64);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }};
        }
        macro_rules! mix_f {
            ($v:expr) => {
                mix!(($v as f32).to_bits())
            };
        }
        mix!(self.mode == Mode::Batch);
        mix_f!(self.fit);
        mix_f!(self.zoom);
        mix_f!(self.vp_size.0);
        mix_f!(self.vp_size.1);
        mix!(self.show_guides);
        let page = self.canvas();
        mix_f!(page.w);
        mix_f!(page.h);
        mix!(self.clip_to_frame);
        mix!(self.frame_cache_id());
        let insert = self.layout_insert();
        mix_f!(insert.x);
        mix_f!(insert.y);
        mix_f!(insert.w);
        mix_f!(insert.h);
        if let Some(ed) = &self.frame_editor {
            mix!(1u64);
            if let Some(rect) = ed.insert {
                mix!(1u64);
                mix_f!(rect.x);
                mix_f!(rect.y);
                mix_f!(rect.w);
                mix_f!(rect.h);
            } else {
                mix!(0u64);
            }
            mix!(ed.hover_handle.map_or(0, |h| h as u64 + 1));
            match ed.drag.as_ref().map(|d| &d.kind) {
                Some(FrameDragKind::Resize { handle }) => {
                    mix!(2u64);
                    mix!(*handle as u64 + 1);
                }
                Some(FrameDragKind::Move { .. }) => {
                    mix!(3u64);
                }
                Some(FrameDragKind::Draw { .. }) => {
                    mix!(4u64);
                }
                None => {
                    mix!(0u64);
                }
            }
        } else {
            mix!(0u64);
        }
        mix_f!(self.margin);
        mix_f!(self.gap);
        mix!(self.layout as u64);
        mix!(self.items.len());
        mix!(self.assets.len());
        mix!(self.selected_id.unwrap_or(0));
        if include_hover {
            mix!(self.hover_id.unwrap_or(0));
        }
        mix!(self.crop_edit.unwrap_or(0));
        for it in &self.items {
            mix!(it.id);
            let (x, y, w, hh, rot) = self.display_geom(it);
            mix_f!(x);
            mix_f!(y);
            mix_f!(w);
            mix_f!(hh);
            mix_f!(rot);
            mix_f!(it.border);
            mix_f!(it.radius);
            mix!(it.shadow);
            mix!(it.flip_x);
            mix!(it.flip_y);
            mix_f!(it.crop_zoom);
            mix_f!(it.crop_x);
            mix_f!(it.crop_y);
        }
        if let Some(anim) = &self.anim {
            mix_f!(anim.t);
            mix!(1u64);
        } else {
            mix!(0u64);
        }
        if let Some(drag) = &self.drag {
            mix!(drag.id);
            mix_f!(drag.guides_v.unwrap_or(-99999.0));
            mix_f!(drag.guides_h.unwrap_or(-99999.0));
            match &drag.kind {
                DragKind::Move { moved, .. } => {
                    mix!(1u64);
                    mix!(*moved);
                }
                DragKind::Resize { corner, moved, .. } => {
                    mix!(2u64);
                    mix!(*corner as u64);
                    mix!(*moved);
                }
                DragKind::Rotate { moved, .. } => {
                    mix!(3u64);
                    mix!(*moved);
                }
                DragKind::Pan { .. } => {
                    mix!(4u64);
                }
                DragKind::CropPan { moved, .. } => {
                    mix!(5u64);
                    mix!(*moved);
                }
                DragKind::CropZoom { corner, moved, .. } => {
                    mix!(6u64);
                    mix!(*corner as u64);
                    mix!(*moved);
                }
            }
        } else {
            mix!(0u64);
        }
        mix!(self.batch_items.len());
        mix!(self.batch_selected.unwrap_or(0));
        mix!(self.batch_preview.as_ref().map(|(id, _)| *id).unwrap_or(0));
        mix!(self.batch_preview.as_ref().map(|_| 1u64).unwrap_or(0));
        mix_f!(self.batch.margin);
        mix_f!(self.batch.radius);
        mix_f!(self.batch.border);
        mix_f!(self.batch.rot);
        mix!(self.batch.shadow);
        mix!(self.batch.clip_to_frame);
        h
    }

    fn scene_key(&self, dpr_eff: f32, view: Option<[u32; 4]>) -> u64 {
        let mut h = self.scene_content_key();
        macro_rules! mix {
            ($v:expr) => {{
                h ^= ($v as u64);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }};
        }
        mix!(dpr_eff.to_bits());
        mix!(view.is_some());
        if let Some([vx, vy, vw, vh]) = view {
            mix!(vx);
            mix!(vy);
            mix!(vw);
            mix!(vh);
        }
        h
    }

    fn interaction_overlay_state(&self) -> (Option<usize>, bool, Option<f32>, Option<f32>) {
        let (active_corner, rotating) = match self.drag.as_ref().map(|d| &d.kind) {
            Some(DragKind::Resize { corner, .. }) | Some(DragKind::CropZoom { corner, .. }) => {
                (Some(*corner), false)
            }
            Some(DragKind::Rotate { .. }) => (None, true),
            _ => (None, false),
        };
        (
            active_corner,
            rotating,
            self.drag.as_ref().and_then(|d| d.guides_v),
            self.drag.as_ref().and_then(|d| d.guides_h),
        )
    }

    /// World-space pixel rect that intersects the visible stage, so preview renders only
    /// rasterize the part of the document that can actually be seen.
    fn preview_view_px(&self, s: f32, dpr_eff: f32, wg: &WorldGeom) -> [u32; 4] {
        let stage_w = self.vp_size.0.max(1.0);
        let stage_h = self.vp_size.1.max(1.0);
        let page = self.canvas();
        let left = page.w * s / 2.0 + (wg.pad_left + SHELL_MARGIN) * s
            - self.pan.x.as_f32()
            - stage_w / 2.0;
        let top = page.h * s / 2.0 + (wg.pad_top + SHELL_MARGIN) * s
            - self.pan.y.as_f32()
            - stage_h / 2.0;
        let world_w = (wg.world_w * dpr_eff).round().max(1.0);
        let world_h = (wg.world_h * dpr_eff).round().max(1.0);
        const MARGIN: f32 = 24.0;
        let x0 = ((left - MARGIN) * dpr_eff)
            .floor()
            .clamp(0.0, world_w - 1.0);
        let y0 = ((top - MARGIN) * dpr_eff).floor().clamp(0.0, world_h - 1.0);
        let x1 = ((left + stage_w + MARGIN) * dpr_eff)
            .ceil()
            .clamp(x0 + 1.0, world_w);
        let y1 = ((top + stage_h + MARGIN) * dpr_eff)
            .ceil()
            .clamp(y0 + 1.0, world_h);
        [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32]
    }

    pub fn ensure_scene(&mut self, dpr: f32, cx: &mut Context<Self>) {
        if self.zooming && self.scene.is_some() {
            return;
        }
        let frame_dragging = self
            .frame_editor
            .as_ref()
            .is_some_and(|ed| ed.drag.is_some());
        let crop_dragging = matches!(
            self.drag.as_ref().map(|d| &d.kind),
            Some(DragKind::CropPan { .. } | DragKind::CropZoom { .. })
        );
        let wants_inline = self.drag.as_ref().is_some_and(|d| {
            !matches!(
                &d.kind,
                DragKind::Pan { .. } | DragKind::CropPan { .. } | DragKind::CropZoom { .. }
            )
        }) || self.anim.is_some()
            || frame_dragging;
        let s = self.fit * self.zoom;
        let page = self.canvas();
        let content_key = self.scene_content_key();
        let content_key_without_hover = self.scene_content_key_without_hover();
        let full_unit = s * dpr.clamp(1.0, 2.0);
        let full_px = page.w * page.h * full_unit * full_unit;
        let slow_render = full_px > SLOW_RENDER_PIXELS;
        let manual_preview = crop_dragging || self.slider_drag.is_some();
        let scene_ready = self.scene.is_some();
        let dpr_eff = dpr.clamp(1.0, 2.0);
        let unit = s * dpr_eff;
        let wg = self.world_geometry(s);
        let shell_w_px = ((wg.world_w * dpr_eff).round().max(1.0)) as u32;
        let shell_h_px = ((wg.world_h * dpr_eff).round().max(1.0)) as u32;
        let origin_x = (wg.pad_left + SHELL_MARGIN) * dpr_eff;
        let origin_y = (wg.pad_top + SHELL_MARGIN) * dpr_eff;
        let (doc_w, doc_h) = page.pixel_size(unit);
        let wanted_view = {
            let view = self.preview_view_px(s, dpr_eff, &wg);
            (view != [0, 0, shell_w_px, shell_h_px]).then_some(view)
        };
        let settled_preview = !wants_inline
            && !manual_preview
            && slow_render
            && self
                .scene
                .as_ref()
                // Canvas zoom already stretches the previous full-quality frame; rebuilding a
                // viewport preview first would only delay the sharp full-world frame.
                .is_some_and(|scene| {
                    (scene.scale - s).abs() <= 0.0005
                        && scene.content_key != content_key
                        && scene.content_key_without_hover != content_key_without_hover
                });
        // Crop drags and slider scrubs re-composite the photos, so they render asynchronously
        // in the visible viewport only; at high zoom a settled state change paints that same
        // full-resolution viewport frame first instead of leaving the old picture on screen.
        // Unchanged photo tiles are reused from the cache inside `build_tile`.
        let inline_preview = wants_inline && !(slow_render && scene_ready);
        // A view-limited scene only covers the viewport it was rendered for. Keep refreshing
        // that view while the follow-up full-world job is pending and the user pans or zooms
        // beyond it, otherwise the uncovered area would show through as blank.
        let preview_view_clipped = self.scene.as_ref().is_some_and(|scene| {
            let Some(view) = scene.view else {
                return false;
            };
            let Some([vx, vy, vw, vh]) = wanted_view else {
                return true;
            };
            // Compare in document-native coordinates so a padding change between zoom levels
            // does not masquerade as uncovered content.
            let old_left = (view[0] - scene.wg.pad_left - SHELL_MARGIN) / scene.scale;
            let old_top = (view[1] - scene.wg.pad_top - SHELL_MARGIN) / scene.scale;
            let old_right = old_left + view[2] / scene.scale;
            let old_bottom = old_top + view[3] / scene.scale;
            let new_left = (vx as f32 / dpr_eff - wg.pad_left - SHELL_MARGIN) / s;
            let new_top = (vy as f32 / dpr_eff - wg.pad_top - SHELL_MARGIN) / s;
            let new_right = new_left + vw as f32 / dpr_eff / s;
            let new_bottom = new_top + vh as f32 / dpr_eff / s;
            let eps = 0.01;
            new_left < old_left - eps
                || new_top < old_top - eps
                || new_right > old_right + eps
                || new_bottom > old_bottom + eps
        });
        let fast_preview = manual_preview
            || (wants_inline && slow_render && scene_ready)
            || settled_preview
            || preview_view_clipped;

        let frame_id = self.frame_cache_id();
        let frame_art: Option<FrameArt> = match &self.frame_editor {
            Some(ed) => Some(ed.art.clone()),
            None => self.active_frame_art(),
        };
        let preview_view = if self.scene.is_some() && !inline_preview && fast_preview {
            wanted_view
        } else {
            None
        };
        let key = self.scene_key(dpr_eff, preview_view);
        if let Some(scene) = &self.scene {
            if scene.key == key {
                if self.scene_job.take().is_some() {
                    self.scene_job_seq += 1;
                }
                self.scene_job_preview = false;
                return;
            }
        }

        let editor_waiting_for_insert = self
            .frame_editor
            .as_ref()
            .is_some_and(|ed| ed.insert.is_none());
        let (insert, clip, editor_overlay) = if let Some(ed) = &self.frame_editor {
            if let Some(rect) = ed.insert {
                let active_handle = match ed.drag.as_ref().map(|d| &d.kind) {
                    Some(FrameDragKind::Resize { handle }) => Some(*handle),
                    _ => None,
                };
                (rect, true, Some((rect, active_handle, ed.hover_handle)))
            } else {
                (page.full(), false, None)
            }
        } else if self.mode == Mode::Batch {
            (
                self.active_insert(),
                self.batch_clip_active() && !self.batch_items.is_empty(),
                None,
            )
        } else {
            (self.active_insert(), self.frame_clip_active(), None)
        };

        // Settled (non-interactive) redraws run off the UI thread so high-zoom renders
        // never freeze the window; the previous bitmap stays on screen (GPU-stretched)
        // until the fresh one is swapped in.
        if self.scene.is_some() && !inline_preview {
            // A cheap preview for the newest state may supersede a slow full-quality job
            // that is still baking for an older key; the old result is dropped by seq.
            if self.scene_job.is_some() && !(fast_preview && !self.scene_job_preview) {
                return;
            }
            let mut photos: Vec<OwnedPhoto> = Vec::new();
            if !editor_waiting_for_insert && self.mode == Mode::Collage {
                for it in &self.items {
                    if let Some(asset) = self.assets.get(&it.id) {
                        let (x, y, w, h, rot) = self.display_geom(it);
                        photos.push(OwnedPhoto {
                            pixmap: Arc::clone(&asset.proxy),
                            cache_id: it.id,
                            x,
                            y,
                            w,
                            h,
                            rot,
                            style: it.style(),
                        });
                    }
                }
            } else if !editor_waiting_for_insert {
                let (bx, by, bw, bh) = batch_geometry(&self.batch, insert);
                if let Some((id, pix)) = &self.batch_preview {
                    if Some(*id) == self.batch_selected {
                        photos.push(OwnedPhoto {
                            pixmap: Arc::clone(pix),
                            cache_id: *id,
                            x: bx,
                            y: by,
                            w: bw,
                            h: bh,
                            rot: self.batch.rot,
                            style: batch_style(&self.batch),
                        });
                    }
                }
            }
            let overlay = if self.mode == Mode::Batch || self.frame_editor.is_some() {
                None
            } else {
                let hover_item = self
                    .hover_id
                    .and_then(|id| self.items.iter().find(|it| it.id == id).cloned());
                let (active_corner, rotating, guide_v, guide_h) = self.interaction_overlay_state();
                Some(OwnedOverlay {
                    show_guides: self.show_guides,
                    selected: self.selected().cloned(),
                    hover: hover_item,
                    active_corner,
                    rotating,
                    guide_v,
                    guide_h,
                    quiet: self.anim.is_some(),
                    crop_mode: self.crop_edit.is_some(),
                    insert,
                })
            };
            self.scene_job_seq += 1;
            self.scene_job = Some(key);
            self.scene_job_preview = fast_preview;
            let view = preview_view.map(|[x, y, vw, vh]| {
                [
                    x as f32 / dpr_eff,
                    y as f32 / dpr_eff,
                    vw as f32 / dpr_eff,
                    vh as f32 / dpr_eff,
                ]
            });
            let (job_shell_w, job_shell_h, job_origin_x, job_origin_y) = match preview_view {
                Some([x, y, vw, vh]) => (vw, vh, origin_x - x as f32, origin_y - y as f32),
                None => (shell_w_px, shell_h_px, origin_x, origin_y),
            };
            let job = SceneJob {
                seq: self.scene_job_seq,
                key,
                content_key,
                content_key_without_hover,
                s,
                wg,
                shell_w_px: job_shell_w,
                shell_h_px: job_shell_h,
                origin_x: job_origin_x,
                origin_y: job_origin_y,
                unit,
                dpr_eff,
                page,
                frame_id,
                frame_art,
                cached_bg: self.bg_scaled_cache.clone(),
                photos,
                clip,
                insert,
                overlay,
                editor_overlay,
                view,
            };
            cx.spawn(async move |this, cx| {
                let out = cx
                    .background_executor()
                    .spawn(async move { run_scene_job(job) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.scene_job_seq != out.seq {
                        return;
                    }
                    app.scene_job = None;
                    app.scene_job_preview = false;
                    app.bg_scaled_cache = out.bg_cache;
                    app.scene = Some(CachedScene {
                        key: out.key,
                        content_key: out.content_key,
                        content_key_without_hover: out.content_key_without_hover,
                        image: out.image,
                        scale: out.s,
                        wg: out.wg,
                        view: out.view,
                    });
                    cx.refresh_windows();
                });
            })
            .detach();
            return;
        }

        self.scene_job = None;
        self.scene_job_preview = false;
        self.scene_job_seq += 1;
        if let Some(art) = frame_art.as_ref() {
            let need_bg = match &self.bg_scaled_cache {
                Some((fid, w, h, _)) => *fid != frame_id || *w != doc_w || *h != doc_h,
                None => true,
            };
            if need_bg {
                let scaled = paint::scale_frame(&art.pixmap, doc_w, doc_h);
                self.bg_scaled_cache = Some((frame_id, doc_w, doc_h, Arc::new(scaled)));
            }
        } else {
            self.bg_scaled_cache = None;
        }

        let mut pixmap = {
            let scaled_frame = frame_art.as_ref().and_then(|art| {
                self.bg_scaled_cache.as_ref().map(|(_, _, _, p)| FrameArt {
                    pixmap: p.clone(),
                    cutout: art.cutout,
                })
            });
            let mut photos: Vec<PlacedPhoto<'_>> = Vec::new();
            if !editor_waiting_for_insert && self.mode == Mode::Collage {
                for it in &self.items {
                    if let Some(asset) = self.assets.get(&it.id) {
                        let (x, y, w, h, rot) = self.display_geom(it);
                        photos.push(PlacedPhoto {
                            photo: asset.proxy.as_ref(),
                            cache_id: it.id,
                            x,
                            y,
                            w,
                            h,
                            rot,
                            style: it.style(),
                        });
                    }
                }
            } else if !editor_waiting_for_insert {
                let (bx, by, bw, bh) = batch_geometry(&self.batch, insert);
                if let Some((id, pix)) = &self.batch_preview {
                    if Some(*id) == self.batch_selected {
                        photos.push(PlacedPhoto {
                            photo: pix.as_ref(),
                            cache_id: *id,
                            x: bx,
                            y: by,
                            w: bw,
                            h: bh,
                            rot: self.batch.rot,
                            style: batch_style(&self.batch),
                        });
                    }
                }
            }
            let overlay = if self.mode == Mode::Batch || self.frame_editor.is_some() {
                None
            } else {
                let sel_item = self.selected();
                let hover_item = self
                    .hover_id
                    .and_then(|id| self.items.iter().find(|it| it.id == id));
                let (active_corner, rotating, guide_v, guide_h) = self.interaction_overlay_state();
                Some(OverlayState {
                    show_guides: self.show_guides,
                    selected: sel_item,
                    hover: hover_item,
                    active_corner,
                    rotating,
                    guide_v,
                    guide_h,
                    quiet: self.anim.is_some(),
                    crop_mode: self.crop_edit.is_some(),
                    insert,
                })
            };
            paint::render_shell(
                shell_w_px,
                shell_h_px,
                origin_x,
                origin_y,
                unit,
                dpr_eff,
                page,
                scaled_frame.as_ref(),
                &photos,
                clip,
                insert,
                overlay.as_ref(),
            )
        };
        if let Some((rect, active_handle, hover_handle)) = editor_overlay {
            paint::paint_insert_editor(
                &mut pixmap,
                origin_x,
                origin_y,
                unit,
                dpr_eff,
                page,
                rect,
                active_handle,
                hover_handle,
            );
        }
        let image = paint::render_image_from_pixmap(&pixmap);
        self.scene = Some(CachedScene {
            key,
            content_key,
            content_key_without_hover,
            image,
            scale: s,
            wg,
            view: None,
        });
    }

    /* --------------------------------- topbar ------------------------------- */

    /* --------------------------------- topbar ------------------------------- */

    fn topbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let in_batch = self.mode == Mode::Batch;
        let page = self.canvas();
        let mode_btn = |mode: Mode,
                        label: &'static str,
                        icon: IconName,
                        active: bool,
                        cx: &mut Context<Self>| {
            let color = if active { rgb(ACCENT_DEEP) } else { rgb(MUTED) };
            let mut el = h_flex()
                .id(SharedString::from(if mode == Mode::Batch {
                    "mode-batch"
                } else {
                    "mode-collage"
                }))
                .gap(px(5.))
                .items_center()
                .h(px(30.))
                .px(px(10.))
                .rounded(px(8.))
                .cursor_pointer()
                .child(Icon::new(icon).size(px(13.)).text_color(color))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(14.))
                        .text_color(color)
                        .child(label),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| this.set_mode(mode, cx)));
            if active {
                el = el.bg(rgb(PANEL_STRONG));
            }
            el
        };

        let brand = h_flex()
            .w(px(LEFT_W))
            .h_full()
            .flex_none()
            .pl(px(92.))
            .pr(px(20.))
            .gap(px(11.))
            .items_center()
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .size(px(38.))
                    .flex_none()
                    .rounded(px(19.))
                    .bg(rgb(ACCENT_WASH))
                    .border_1()
                    .border_color(rgb(0xecd4ca))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Heart)
                            .size(px(20.))
                            .text_color(rgb(ACCENT)),
                    ),
            )
            .child(
                v_flex()
                    .gap(px(1.))
                    .child(
                        div()
                            .font_family("Songti SC")
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .line_height(px(23.))
                            .text_color(rgb(INK))
                            .child("拾光拼贴"),
                    )
                    .child(
                        div()
                            .text_size(px(8.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(10.))
                            .text_color(rgb(MUTED))
                            .child("COLLAGE  STUDIO"),
                    ),
            );

        let title_group = h_flex().gap(px(10.)).items_center().min_w(px(0.)).child(
            div()
                .px(px(7.))
                .py(px(2.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgba_a(0xfffdf9, 0.6))
                .text_size(px(10.5))
                .line_height(px(15.))
                .text_color(rgb(MUTED))
                .child("作品"),
        );

        let title_group = if in_batch {
            title_group
        } else {
            title_group.child(
                div()
                    .h(px(36.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .hover(|s| s.bg(rgb(0xf5eee4)))
                    .child(
                        Input::new(&self.title_input)
                            .appearance(false)
                            .w(px(228.))
                            .text_size(px(17.))
                            .font_weight(FontWeight::BOLD)
                            .font_family("Songti SC")
                            .text_color(rgb(INK)),
                    ),
            )
        };

        let center = h_flex()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(22.))
            .child(title_group)
            .child(
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .flex_none()
                    .child(div().size(px(6.)).rounded(px(3.)).bg(rgb(SAGE)))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child(format!("原尺寸 {} × {} px", page.w, page.h)),
                    )
                    .child(icon_button(
                        "open-print",
                        IconName::Printer,
                        16.0,
                        true,
                        cx.listener(|this, _: &ClickEvent, _w, cx| this.open_print(cx)),
                    )),
            );

        let right = h_flex()
            .w(px(RIGHT_W))
            .h_full()
            .flex_none()
            .items_center()
            .justify_end()
            .gap(px(10.))
            .pl(px(22.))
            .pr(px(20.))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(
                h_flex()
                    .gap(px(2.))
                    .p(px(3.))
                    .rounded(px(11.))
                    .bg(rgb(0xf0e7dc))
                    .border_1()
                    .border_color(rgb(0xe6dacd))
                    .child(mode_btn(
                        Mode::Collage,
                        "拼贴",
                        IconName::Image,
                        !in_batch,
                        cx,
                    ))
                    .child(mode_btn(
                        Mode::Batch,
                        "批量处理",
                        IconName::Layers,
                        in_batch,
                        cx,
                    )),
            )
            .when(self.frame_editor.is_none(), |el| {
                el.child(btn_primary(
                    "open-export",
                    Some(IconName::Download),
                    if in_batch {
                        "批量导出"
                    } else {
                        "导出作品"
                    },
                    38.0,
                    18.0,
                    cx.listener(|this, _: &ClickEvent, window, cx| this.open_export(window, cx)),
                ))
            });

        h_flex()
            .h(px(TOPBAR_H))
            .w_full()
            .flex_none()
            .bg(rgba_a(0xfbf8f2, 0.97))
            .border_b_1()
            .border_color(rgb(LINE))
            .window_control_area(WindowControlArea::Drag)
            .child(brand)
            .child(center)
            .child(right)
    }

    /* ------------------------------ left panel ------------------------------ */

    fn dropzone(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let in_batch = self.mode == Mode::Batch;
        let has_photos = if in_batch {
            !self.batch_items.is_empty()
        } else {
            !self.items.is_empty()
        };

        if has_photos {
            return v_flex()
                .id("dropzone-compact")
                .w_full()
                .p(px(9.))
                .rounded(px(13.))
                .border(px(1.5))
                .border_dashed()
                .border_color(rgb(0xd7c5b4))
                .bg(rgb(0xfaf5ee))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .w_full()
                        .child(
                            btn_soft(
                                "dz-add",
                                Some(IconName::Image),
                                "添加照片",
                                34.0,
                                9.0,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    cx.stop_propagation();
                                    this.pick_photos(cx);
                                }),
                            )
                            .flex_1(),
                        )
                        .child(
                            btn_outline(
                                "dz-folder",
                                Some(IconName::Folder),
                                "选择文件夹",
                                34.0,
                                9.0,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    cx.stop_propagation();
                                    this.pick_folder(cx);
                                }),
                            )
                            .flex_1(),
                        ),
                );
        }

        let (title, sub) = if in_batch {
            ("选个文件夹，逐张套框", "文件夹里的照片会统一套用同一套设置")
        } else {
            ("把照片放进相框", "拖拽到这里，或从本机选择")
        };

        v_flex()
            .id("dropzone")
            .w_full()
            .pt(px(18.))
            .px(px(14.))
            .pb(px(14.))
            .items_center()
            .rounded(px(16.))
            .border(px(1.5))
            .border_dashed()
            .border_color(rgb(0xd7c5b4))
            .bg(linear_gradient(
                180.0,
                linear_color_stop(rgb(0xfdfaf5), 0.0),
                linear_color_stop(rgb(0xf8f2e9), 1.0),
            ))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| this.pick_photos(cx)))
            .child(img(self.drop_art.clone()).w(px(86.)).h(px(64.)).mb(px(5.)))
            .child(
                div()
                    .font_family("Songti SC")
                    .text_size(px(15.5))
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(22.))
                    .text_color(rgb(INK))
                    .child(title),
            )
            .child(
                div()
                    .mt(px(2.))
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(sub),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .mt(px(13.))
                    .w_full()
                    .child(
                        btn_soft(
                            "dz-add",
                            Some(IconName::Image),
                            "添加照片",
                            34.0,
                            6.0,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                cx.stop_propagation();
                                this.pick_photos(cx);
                            }),
                        )
                        .flex_1(),
                    )
                    .child(
                        btn_outline(
                            "dz-folder",
                            Some(IconName::Folder),
                            "选择文件夹",
                            34.0,
                            6.0,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                cx.stop_propagation();
                                this.pick_folder(cx);
                            }),
                        )
                        .flex_1(),
                    ),
            )
    }

    fn photo_card(
        &self,
        id_str: SharedString,
        item_id: ItemId,
        thumb: Arc<RenderImage>,
        index: usize,
        selected: bool,
        batch: bool,
        on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_drop: impl Fn(&PhotoDrag, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let group_name = SharedString::from(format!("card-hover-{}", id_str));
        let drag_thumb = thumb.clone();
        h_flex()
            .id(SharedString::from(format!("card-{}", id_str)))
            .group(group_name.clone())
            .relative()
            .w(px(PHOTO_CARD_W))
            .h(px(PHOTO_CARD_H))
            .flex_none()
            .rounded(px(11.))
            .overflow_hidden()
            .bg(rgb(0xeee5da))
            .border(px(2.))
            .border_color(if selected {
                rgb(ACCENT)
            } else {
                rgba_a(0x3c281c, 0.09)
            })
            .cursor_pointer()
            .child(img(thumb).size_full().object_fit(ObjectFit::Cover))
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .bottom(px(6.))
                    .h(px(19.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .bg(if selected {
                        rgb(ACCENT)
                    } else {
                        rgba_a(0x30221a, 0.56)
                    })
                    .flex()
                    .items_center()
                    .text_size(px(10.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xfff8f0))
                    .child(format!("{:02}", index + 1)),
            )
            .child(
                div()
                    .id(SharedString::from(format!("remove-{}", id_str)))
                    .absolute()
                    .top(px(5.))
                    .right(px(5.))
                    .size(px(22.))
                    .rounded(px(11.))
                    .bg(rgba_a(0x30221a, 0.58))
                    .invisible()
                    .group_hover(group_name, |s| s.visible())
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        Icon::new(IconName::X)
                            .size(px(12.))
                            .text_color(rgb(0xfff8f0)),
                    )
                    .on_click(move |ev, w, cx| {
                        cx.stop_propagation();
                        on_remove(ev, w, cx);
                    }),
            )
            .on_drag(
                PhotoDrag {
                    id: item_id,
                    thumb: drag_thumb,
                    batch,
                },
                |drag, _, _, cx| {
                    cx.new(|_| PhotoDragPreview {
                        thumb: drag.thumb.clone(),
                    })
                },
            )
            .drag_over::<PhotoDrag>(move |style, drag, _, _| {
                if drag.id != item_id && drag.batch == batch {
                    style.border_color(rgb(ACCENT)).shadow_md()
                } else {
                    style
                }
            })
            .on_drop(on_drop)
            .on_click(on_select)
    }

    fn library_section(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let in_batch = self.mode == Mode::Batch;
        let count = if in_batch {
            self.batch_items.len()
        } else {
            self.items.len()
        };
        let mut grid = div().flex().flex_wrap().gap(px(9.)).w_full();
        if in_batch {
            for (index, it) in self.batch_items.iter().enumerate() {
                let id = it.id;
                let selected = self.batch_selected == Some(it.id);
                grid = grid.child(self.photo_card(
                    SharedString::from(format!("b-{}", id)),
                    id,
                    it.thumb.clone(),
                    index,
                    selected,
                    true,
                    cx.listener(move |this, _: &ClickEvent, _w, cx| this.select_batch_item(id, cx)),
                    cx.listener(move |this, _: &ClickEvent, _w, cx| this.remove_batch_item(id, cx)),
                    cx.listener(move |this, drag: &PhotoDrag, _w, cx| {
                        if drag.batch {
                            this.reorder_batch_items(drag.id, id, cx);
                        }
                    }),
                ));
            }
        } else {
            for (index, it) in self.items.iter().enumerate() {
                let Some(asset) = self.assets.get(&it.id) else {
                    continue;
                };
                let id = it.id;
                let selected = self.selected_id == Some(id);
                grid = grid.child(self.photo_card(
                    SharedString::from(format!("p-{}", id)),
                    id,
                    asset.thumb.clone(),
                    index,
                    selected,
                    false,
                    cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.select_item(id, window, cx)
                    }),
                    cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.remove_item(id, window, cx)
                    }),
                    cx.listener(move |this, drag: &PhotoDrag, _window, cx| {
                        if !drag.batch {
                            this.reorder_items(drag.id, id, cx);
                        }
                    }),
                ));
            }
        }

        v_flex()
            .gap(px(10.))
            .w_full()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .w_full()
                    .child(
                        h_flex()
                            .gap(px(7.))
                            .items_center()
                            .child(dot())
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(INK))
                                    .child("照片库"),
                            )
                            .child(
                                div()
                                    .min_w(px(20.))
                                    .h(px(18.))
                                    .px(px(7.))
                                    .rounded(px(10.))
                                    .bg(rgb(ACCENT_SOFT))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(ACCENT_DEEP))
                                    .child(format!("{}", count)),
                            ),
                    )
                    .child(text_button(
                        "clear-library",
                        "清空",
                        None,
                        false,
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            if this.mode == Mode::Batch {
                                this.clear_batch(cx);
                            } else {
                                this.clear_all(window, cx);
                            }
                        }),
                    )),
            )
            .child(grid)
    }

    fn layout_thumb(&self, kind: LayoutKind) -> impl IntoElement + use<> {
        let active = self.layout == kind;
        let insert = self.layout_insert();
        let landscape = insert.w > insert.h;
        let ink: Rgba = if active { rgb(ACCENT) } else { rgb(0xb3a192) };
        let rect = |x: f32, y: f32, w: f32, h: f32, alpha: f32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .rounded(px(2.))
                .bg(ink.alpha(alpha))
        };
        let mut thumb = div().relative().w(px(52.)).h(px(44.)).child(
            div()
                .absolute()
                .left(px(2.))
                .top(px(1.))
                .w(px(48.))
                .h(px(42.))
                .rounded(px(5.))
                .border_1()
                .border_color(ink.alpha(0.24)),
        );
        thumb = match kind {
            LayoutKind::Grid => thumb
                .child(rect(7.0, 6.0, 16.0, 12.0, 0.86))
                .child(rect(26.0, 6.0, 16.0, 12.0, 0.86))
                .child(rect(7.0, 22.0, 16.0, 12.0, 0.86))
                .child(rect(26.0, 22.0, 16.0, 12.0, 0.86)),
            LayoutKind::Hero if landscape => thumb
                .child(rect(7.0, 5.0, 21.0, 32.0, 0.86))
                .child(rect(31.0, 5.0, 14.0, 15.0, 0.5))
                .child(rect(31.0, 22.0, 14.0, 15.0, 0.5)),
            LayoutKind::Hero => thumb
                .child(rect(7.0, 5.0, 35.0, 16.0, 0.86))
                .child(rect(7.0, 25.0, 16.5, 11.0, 0.5))
                .child(rect(25.5, 25.0, 16.5, 11.0, 0.5)),
            LayoutKind::Scatter => thumb
                .child(rect(10.0, 6.0, 15.0, 27.0, 0.84))
                .child(rect(29.0, 8.0, 16.0, 25.0, 0.5))
                .child(
                    div()
                        .absolute()
                        .left(px(20.))
                        .top(px(14.))
                        .w(px(13.))
                        .h(px(15.))
                        .rounded(px(2.))
                        .bg(rgb(0xfffaf4))
                        .border_1()
                        .border_color(ink.alpha(0.55)),
                ),
        };
        thumb
    }

    fn layout_section(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let empty = self.items.is_empty();
        let mut options = h_flex().gap(px(8.)).w_full();
        for kind in LayoutKind::ALL {
            let active = self.layout == kind;
            let mut card = v_flex()
                .id(SharedString::from(format!("layout-{:?}", kind)))
                .flex_1()
                .items_center()
                .gap(px(6.))
                .pt(px(9.))
                .pb(px(8.))
                .px(px(4.))
                .rounded(px(12.))
                .border_1()
                .border_color(if active { rgb(ACCENT) } else { rgb(LINE) })
                .bg(if active {
                    rgb(ACCENT_WASH)
                } else {
                    rgb(PANEL_STRONG)
                })
                .cursor_pointer()
                .child(self.layout_thumb(kind))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(14.))
                        .text_color(if active {
                            rgb(ACCENT_DEEP)
                        } else {
                            rgb(INK_SOFT)
                        })
                        .child(kind.label()),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    if this.items.is_empty() {
                        return;
                    }
                    this.apply_layout(kind, true, true, cx);
                    cx.refresh_windows();
                }));
            if empty {
                card = card.opacity(0.45);
            }
            options = options.child(card);
        }

        v_flex()
            .gap(px(11.))
            .w_full()
            .mt(px(4.))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .w_full()
                    .child(section_heading("排版样式"))
                    .child(text_button(
                        "shuffle",
                        "重新排版",
                        Some(IconName::RefreshCw),
                        empty,
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            if this.items.is_empty() {
                                return;
                            }
                            this.apply_layout(this.layout, true, true, cx);
                            cx.refresh_windows();
                        }),
                    )),
            )
            .child(options)
            .child(self.slider_row(SliderKind::Margin, "四周留白", format!("{} px", self.margin.round() as i32), cx))
            .child(self.slider_row(SliderKind::Gap, "照片间距", format!("{} px", self.gap.round() as i32), cx))
            .child(
                div()
                    .mt(px(9.))
                    .text_size(px(10.5))
                    .line_height(px(17.))
                    .text_color(rgb(FAINT))
                    .child("留白是照片与相框内沿的距离，间距只作用于照片之间；调整后会按当前样式重新排版。"),
            )
    }

    fn soft_slider(&self, kind: SliderKind, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (min, max) = self.slider_range(kind);
        let value = self.slider_value(kind);
        let pct = ((value - min) / (max - min).max(0.001)).clamp(0.0, 1.0);
        let bounds_map = self.slider_bounds.clone();
        let track = canvas(
            move |bounds, _window, _cx| {
                bounds_map.borrow_mut().insert(kind, bounds);
            },
            move |bounds, (), window, _cx| {
                let w = bounds.size.width.as_f32();
                let cy = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
                let ox = bounds.origin.x.as_f32();
                let pad = 8.0;
                let usable = (w - pad * 2.0).max(1.0);
                paint_bar(
                    window,
                    Bounds {
                        origin: point(px(ox + pad), px(cy - 2.0)),
                        size: size(px(usable), px(4.0)),
                    },
                    2.0,
                    rgb(0xe7dcd0),
                );
                let fw = usable * pct;
                if fw > 0.5 {
                    paint_bar(
                        window,
                        Bounds {
                            origin: point(px(ox + pad), px(cy - 2.0)),
                            size: size(px(fw), px(4.0)),
                        },
                        2.0,
                        rgb(ACCENT),
                    );
                }
                let tx = ox + pad + usable * pct;
                paint_bar(
                    window,
                    Bounds {
                        origin: point(px(tx - 8.0), px(cy - 8.0)),
                        size: size(px(16.0), px(16.0)),
                    },
                    8.0,
                    rgb(ACCENT),
                );
                paint_bar(
                    window,
                    Bounds {
                        origin: point(px(tx - 6.0), px(cy - 6.0)),
                        size: size(px(12.0), px(12.0)),
                    },
                    6.0,
                    rgb(0xfffdf9),
                );
            },
        )
        .size_full();

        div()
            .id(SharedString::from(format!("slider-{:?}", kind)))
            .h(px(22.))
            .w_full()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                    this.slider_begin(kind, ev.position, cx)
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _w, cx| {
                this.slider_move(kind, ev.position, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _w, cx| this.slider_end(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _w, cx| this.slider_end(cx)),
            )
            .child(track)
    }

    fn slider_row(
        &self,
        kind: SliderKind,
        label: &'static str,
        value: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let editing = self.slider_edit == Some(kind);
        let value_el = if editing {
            div()
                .id(SharedString::from(format!("slider-input-{:?}", kind)))
                .min_w(px(48.))
                .h(px(20.))
                .px(px(4.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(ACCENT))
                .bg(rgb(PANEL_STRONG))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    if ev.button != MouseButton::Left || this.slider_edit.is_none() {
                        return;
                    }
                    this.commit_slider_edit(cx);
                    this.release_slider_focus(window, cx);
                }))
                .child(
                    Input::new(&self.slider_input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .with_size(Size::XSmall)
                        .w(px(28.))
                        .px(px(0.))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(INK))
                        .text_align(TextAlign::Center),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(17.))
                        .text_color(rgb(INK))
                        .child(slider_unit(kind)),
                )
                .into_any_element()
        } else {
            div()
                .id(SharedString::from(format!("slider-value-{:?}", kind)))
                .min_w(px(48.))
                .px(px(7.))
                .h(px(20.))
                .rounded(px(5.))
                .bg(rgb(0xf3ece3))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(INK))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xece2d5)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.begin_slider_edit(kind, window, cx);
                }))
                .child(value)
                .into_any_element()
        };
        v_flex()
            .gap(px(3.))
            .w_full()
            .mb(px(10.))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(17.))
                            .text_color(rgb(INK_SOFT))
                            .child(label),
                    )
                    .child(value_el),
            )
            .child(self.soft_slider(kind, cx))
    }

    fn left_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let in_batch = self.mode == Mode::Batch;
        let count = if in_batch {
            self.batch_items.len()
        } else {
            self.items.len()
        };

        let mut scroll = v_flex()
            .pt(px(20.))
            .px(px(18.))
            .pb(px(28.))
            .gap(px(16.))
            .w_full()
            .child(self.dropzone(cx));

        if in_batch {
            scroll = scroll.child(
                div()
                    .mt(px(-3.))
                    .p(px(9.))
                    .px(px(11.))
                    .rounded(px(11.))
                    .bg(rgb(ACCENT_WASH))
                    .border_1()
                    .border_color(rgb(0xecd4ca))
                    .text_size(px(10.5))
                    .line_height(px(17.3))
                    .text_color(rgb(INK_SOFT))
                    .child("批量处理：先选一个文件夹（或一次添加多张照片），里面的照片会逐张套进相框，按右侧「统一设置」各自生成成品，完成后可一次全部导出。最多 200 张。"),
            );
        }

        if count > 0 {
            scroll = scroll.child(self.library_section(cx));
        }
        if !in_batch {
            scroll = scroll.child(self.layout_section(cx));
        }

        v_flex()
            .w(px(LEFT_W))
            .h_full()
            .flex_none()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .id("left-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .child(scroll),
            )
    }

    /* --------------------------------- stage -------------------------------- */

    fn stage(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let in_batch = self.mode == Mode::Batch;
        let scale = self.scale();
        let page = self.canvas();
        let shell_w = page.w * scale + SHELL_MARGIN * 2.0;
        let shell_h = page.h * scale + SHELL_MARGIN * 2.0;

        let vp_bounds = self.vp_bounds.clone();
        let image = self.scene.as_ref().map(|s| s.image.clone());
        let scene_geom = self.scene.as_ref().map(|s| (s.scale, s.wg, s.view));
        let pan = self.pan;
        let fit = self.fit;
        let zoom = self.zoom;

        let card_x = (self.vp_size.0 - shell_w) / 2.0 + pan.x.as_f32() + SHELL_MARGIN;
        let card_y = (self.vp_size.1 - shell_h) / 2.0 + pan.y.as_f32() + SHELL_MARGIN;
        let card_shadow = div()
            .absolute()
            .left(px(card_x))
            .top(px(card_y))
            .w(px(page.w * scale))
            .h(px(page.h * scale))
            .rounded(px(4.))
            .shadow(vec![
                BoxShadow::new(px(0.), px(11.), rgba_a(0x3e2718, 0.40).into()).blur_radius(px(11.)),
            ]);

        let scene_canvas = canvas(
            move |_bounds, _window, _cx| {},
            move |bounds, (), window, _cx| {
                vp_bounds.set(bounds);
                let Some(image) = image.clone() else { return };
                let Some((scene_s, scene_wg, scene_view)) = scene_geom else {
                    return;
                };
                let s = fit * zoom;
                let k = s / scene_s;
                let ox =
                    bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0 + pan.x.as_f32()
                        - page.w * s / 2.0
                        - (scene_wg.pad_left + SHELL_MARGIN) * k;
                let oy =
                    bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0 + pan.y.as_f32()
                        - page.h * s / 2.0
                        - (scene_wg.pad_top + SHELL_MARGIN) * k;
                let [vx, vy, vw, vh] =
                    scene_view.unwrap_or([0.0, 0.0, scene_wg.world_w, scene_wg.world_h]);
                let dest = Bounds {
                    origin: point(px(ox + vx * k), px(oy + vy * k)),
                    size: size(px(vw * k), px(vh * k)),
                };
                let _ = window.paint_image(dest, dest, Corners::default(), image, 0, false);
            },
        )
        .size_full();

        let palette = 0xfffcf7u32;
        let can_undo = self.history.can_undo();
        let can_redo = self.history.can_redo();

        let toolbar = div()
            .absolute()
            .top(px(14.))
            .left(px(18.))
            .right(px(18.))
            .h_flex()
            .justify_between()
            .items_center()
            .child(
                h_flex()
                    .occlude()
                    .id("tool-group")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .gap(px(2.))
                    .p(px(4.))
                    .rounded(px(12.))
                    .bg(rgba_a(palette, 0.86))
                    .border_1()
                    .border_color(rgba_a(0xdfd1c2, 0.85))
                    .child(tool_button(
                        "undo",
                        IconName::Undo2,
                        None,
                        false,
                        !can_undo,
                        cx.listener(|this, _: &ClickEvent, window, cx| this.undo(window, cx)),
                    ))
                    .child(tool_button(
                        "redo",
                        IconName::Redo2,
                        None,
                        false,
                        !can_redo,
                        cx.listener(|this, _: &ClickEvent, window, cx| this.redo(window, cx)),
                    ))
                    .child(div().w(px(1.)).h(px(16.)).bg(rgb(LINE)).mx(px(3.)))
                    .child(tool_button(
                        "guides",
                        IconName::Frame,
                        Some("参考线"),
                        self.show_guides,
                        false,
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.show_guides = !this.show_guides;
                            cx.refresh_windows();
                        }),
                    )),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .items_center()
                    .h(px(30.))
                    .px(px(11.))
                    .rounded(px(10.))
                    .bg(rgba_a(palette, 0.74))
                    .border_1()
                    .border_color(rgba_a(0xdfd1c2, 0.7))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(MUTED))
                            .child("撤销 ⌘Z"),
                    )
                    .child(div().text_size(px(10.5)).text_color(rgb(FAINT)).child("·"))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(MUTED))
                            .child("重做 ⇧⌘Z"),
                    ),
            );

        let zoom_pill = div()
            .absolute()
            .bottom(px(14.))
            .left(px(0.))
            .right(px(0.))
            .flex()
            .justify_center()
            .child(
                h_flex()
                    .occlude()
                    .id("zoom-pill")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .gap(px(1.))
                    .p(px(4.))
                    .rounded(px(12.))
                    .bg(rgba_a(palette, 0.92))
                    .border_1()
                    .border_color(rgba_a(0xdfd1c2, 0.85))
                    .child(tool_button(
                        "zoom-out",
                        IconName::Minus,
                        None,
                        false,
                        self.zoom <= MIN_ZOOM + 0.0001,
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.set_zoom_click(this.zoom - 0.1, cx);
                        }),
                    ))
                    .child(
                        div()
                            .min_w(px(42.))
                            .text_center()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(INK_SOFT))
                            .child(format!("{}%", (self.zoom * 100.0).round() as i32)),
                    )
                    .child(tool_button(
                        "zoom-in",
                        IconName::Plus,
                        None,
                        false,
                        self.zoom >= MAX_ZOOM - 0.0001,
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.set_zoom_click(this.zoom + 0.1, cx);
                        }),
                    ))
                    .child(div().w(px(1.)).h(px(16.)).bg(rgb(LINE)).mx(px(3.)))
                    .child(
                        div()
                            .id("zoom-fit")
                            .h(px(28.))
                            .px(px(9.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(0xf3eae0)))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(INK_SOFT))
                            .child("适应")
                            .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.set_zoom_click(1.0, cx);
                            })),
                    ),
            );

        // Empty state, centred on the active frame's insert area.
        let editing = self.frame_editor.is_some();
        let empty = !editing
            && if in_batch {
                self.batch_items.is_empty()
            } else {
                self.items.is_empty()
            };
        let insert = self.active_insert();
        let center_x = (self.vp_size.0 - shell_w) / 2.0
            + self.pan.x.as_f32()
            + SHELL_MARGIN
            + insert.x * scale
            + insert.w / 2.0 * scale;
        let center_y = (self.vp_size.1 - shell_h) / 2.0
            + self.pan.y.as_f32()
            + SHELL_MARGIN
            + insert.y * scale
            + insert.h / 2.0 * scale;
        let empty_scale = (((insert.w * scale - 16.0) / 280.0)
            .min((insert.h * scale - 16.0) / 236.0))
        .clamp(0.3, 1.0);

        let empty_state = div().when(empty, |el| {
            el.absolute()
                .left(px(center_x - 140.0 * empty_scale))
                .top(px(center_y - 118.0 * empty_scale))
                .w(px(280.0 * empty_scale))
                .v_flex()
                .items_center()
                .gap(px(0.))
                .child(
                    div()
                        .size(px(72.0 * empty_scale))
                        .mb(px(14.0 * empty_scale))
                        .rounded(px(36.0 * empty_scale))
                        .bg(rgb(0xfbf5ee))
                        .border(px((1.4 * empty_scale).max(1.0)))
                        .border_dashed()
                        .border_color(rgb(0xd6c2b1))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(if in_batch {
                                IconName::Layers
                            } else {
                                IconName::Image
                            })
                            .size(px(28.0 * empty_scale))
                            .text_color(rgb(ACCENT)),
                        ),
                )
                .child(
                    div()
                        .font_family("Songti SC")
                        .text_size(px(18.0 * empty_scale))
                        .font_weight(FontWeight::BOLD)
                        .line_height(px(25.6 * empty_scale))
                        .text_color(rgb(INK))
                        .text_center()
                        .child(if in_batch {
                            "选一个文件夹\n批量套框出图"
                        } else {
                            "把喜欢的瞬间\n拼进相框里"
                        }),
                )
                .child(
                    div()
                        .mt(px(7.0 * empty_scale))
                        .mb(px(16.0 * empty_scale))
                        .text_size(px(11.5 * empty_scale))
                        .line_height(px(20.7 * empty_scale))
                        .text_color(rgb(MUTED))
                        .text_center()
                        .child(if in_batch {
                            "文件夹里的每张照片都会套进相框，\n按同一套设置各自生成成品。"
                        } else {
                            "添加照片后会自动排版，\n你可以自由拖动、缩放与旋转。"
                        }),
                )
                .child(
                    h_flex()
                        .occlude()
                        .id("empty-actions")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .gap(px(8.0 * empty_scale))
                        .child(btn_primary_scaled(
                            "empty-add",
                            None,
                            "添加照片",
                            34.0,
                            14.0,
                            empty_scale,
                            cx.listener(|this, _: &ClickEvent, _w, cx| this.pick_photos(cx)),
                        ))
                        .child(btn_ghost_scaled(
                            "empty-folder",
                            None,
                            "选择文件夹",
                            34.0,
                            14.0,
                            empty_scale,
                            cx.listener(|this, _: &ClickEvent, _w, cx| this.pick_folder(cx)),
                        )),
                )
        });

        // Numeric badges shown while rotating / resizing.
        let mut badges = div();
        if let Some(drag) = &self.drag {
            if let Some(sel) = self.selected() {
                let (text, bx, by) = match &drag.kind {
                    DragKind::Rotate { .. } => {
                        let p = sel.local_to_native(0.0, -sel.h / 2.0 - ROT_OFFSET / scale);
                        let (vx, vy) = self.native_to_viewport(p.0, p.1);
                        (format!("旋转 {}°", display_angle(sel.rot)), vx, vy - 36.0)
                    }
                    DragKind::Resize { corner, .. } => {
                        let c = CORNERS[*corner];
                        let p = sel.local_to_native(c[0] * sel.w / 2.0, c[1] * sel.h / 2.0);
                        let (vx, vy) = self.native_to_viewport(p.0, p.1);
                        let (cx0, cy0) = self.native_to_viewport(sel.x, sel.y);
                        let dx = vx - cx0;
                        let dy = vy - cy0;
                        let len = (dx * dx + dy * dy).sqrt().max(1.0);
                        (
                            format!("缩放 {}%", ((sel.w / sel.base_w) * 100.0).round() as i32),
                            vx + dx / len * 28.0,
                            vy + dy / len * 28.0,
                        )
                    }
                    DragKind::CropZoom { corner, .. } => {
                        let c = CORNERS[*corner];
                        let p = sel.local_to_native(c[0] * sel.w / 2.0, c[1] * sel.h / 2.0);
                        let (vx, vy) = self.native_to_viewport(p.0, p.1);
                        let (cx0, cy0) = self.native_to_viewport(sel.x, sel.y);
                        let dx = vx - cx0;
                        let dy = vy - cy0;
                        let len = (dx * dx + dy * dy).sqrt().max(1.0);
                        (
                            format!("画面 {}%", (sel.crop_zoom * 100.0).round() as i32),
                            vx + dx / len * 28.0,
                            vy + dy / len * 28.0,
                        )
                    }
                    _ => (String::new(), 0.0, 0.0),
                };
                if !text.is_empty() {
                    badges = badges.child(
                        div()
                            .absolute()
                            .left(px(bx - 60.))
                            .top(px(by - 12.))
                            .w(px(120.))
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .px(px(9.))
                                    .h(px(22.))
                                    .rounded(px(8.))
                                    .bg(rgba_a(0x382a23, 0.94))
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xfff9f2))
                                    .child(text),
                            ),
                    );
                }
            }
        }

        let mut stage = div()
            .id("stage")
            .relative()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .overflow_hidden()
            .bg(linear_gradient(
                180.0,
                linear_color_stop(rgb(0xfbf6ef), 0.0),
                linear_color_stop(rgb(0xefe4d6), 1.0),
            ))
            .child(card_shadow)
            .child(scene_canvas);

        if !in_batch && !editing {
            stage = stage.child(toolbar);
        }
        stage = stage.child(zoom_pill).child(empty_state).child(badges);

        if self.importing {
            stage = stage.child(
                div()
                    .absolute()
                    .top(px(58.))
                    .left(px(0.))
                    .right(px(0.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(14.))
                            .h(px(32.))
                            .rounded(px(16.))
                            .bg(rgba_a(0x3b2d27, 0.9))
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .text_size(px(12.))
                            .text_color(rgb(0xfff9f2))
                            .child(
                                Icon::new(IconName::LoaderCircle)
                                    .size(px(14.))
                                    .text_color(rgb(0xfff9f2)),
                            )
                            .child("正在导入照片…"),
                    ),
            );
        }

        stage
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    this.on_pointer_down(ev, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.on_pointer_down(ev, window, cx)
                }),
            )
            .on_mouse_move(
                cx.listener(|this, ev: &MouseMoveEvent, _w, cx| this.on_pointer_move(ev, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.end_drag(Some(ev.position), window, cx)
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.end_drag(Some(ev.position), window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.end_drag(Some(ev.position), window, cx)
                }),
            )
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _w, cx| this.on_scroll(ev, cx)))
            .on_pinch(cx.listener(|this, ev: &PinchEvent, _w, cx| {
                if this.modal_open() {
                    return;
                }
                let factor = (1.0 + ev.delta).clamp(0.8, 1.25);
                this.set_zoom(this.zoom * factor, cx);
            }))
    }

    /* ------------------------------ right panel ----------------------------- */

    fn switch_card(
        &self,
        id: &'static str,
        title: &'static str,
        desc: &'static str,
        checked: bool,
        compact: bool,
        on_click: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        h_flex()
            .id(id)
            .justify_between()
            .items_center()
            .gap(px(12.))
            .w_full()
            .when(compact, |el| el.py(px(9.)).px(px(11.)))
            .when(!compact, |el| el.py(px(11.)).px(px(12.)))
            .rounded(px(12.))
            .bg(rgb(PANEL_STRONG))
            .border_1()
            .border_color(rgb(LINE))
            .child(
                v_flex()
                    .gap(px(1.))
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(17.))
                            .text_color(rgb(INK))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(15.2))
                            .text_color(rgb(MUTED))
                            .child(desc),
                    ),
            )
            .child(Switch::new(id).checked(checked).on_click(on_click))
    }

    fn frame_card(
        &self,
        id: SharedString,
        label: impl Into<SharedString>,
        thumb: Option<Arc<RenderImage>>,
        active: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let mut preview = div()
            .w_full()
            .h(px(68.))
            .rounded(px(8.))
            .overflow_hidden()
            .bg(rgb(0xffffff))
            .border_1()
            .border_color(rgb(0xf0e8dd))
            .flex()
            .items_center()
            .justify_center();
        if let Some(thumb) = thumb {
            preview = preview.child(img(thumb).size_full().object_fit(ObjectFit::Contain));
        } else {
            preview = preview.child(
                Icon::new(IconName::ImageOff)
                    .size(px(20.))
                    .text_color(rgb(FAINT)),
            );
        }
        v_flex()
            .id(id)
            .w(px(85.))
            .items_center()
            .gap(px(5.))
            .pt(px(5.))
            .pb(px(6.))
            .px(px(5.))
            .rounded(px(11.))
            .border_1()
            .border_color(if active { rgb(ACCENT) } else { rgb(LINE) })
            .bg(if active {
                rgb(ACCENT_WASH)
            } else {
                rgb(PANEL_STRONG)
            })
            .cursor_pointer()
            .when(!active, |el| el.hover(|s| s.border_color(rgb(0xcfbaaa))))
            .child(preview)
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_center()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(14.))
                    .text_color(if active {
                        rgb(ACCENT_DEEP)
                    } else {
                        rgb(INK_SOFT)
                    })
                    .child(label.into()),
            )
            .on_click(on_click)
    }

    fn frame_section(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let in_batch = self.mode == Mode::Batch;
        let page = self.canvas();
        let active = self.frame_choice.clone();
        let mut grid = div().flex().flex_wrap().gap(px(8.)).w_full();
        grid = grid.child(self.frame_card(
            SharedString::from("frame-none"),
            "无相框",
            None,
            active == FrameChoice::None,
            cx.listener(|this, _: &ClickEvent, _w, cx| this.set_frame(FrameChoice::None, cx)),
        ));
        grid = grid.child(self.frame_card(
            SharedString::from("frame-builtin"),
            "斑点相框",
            Some(self.bg_thumb.clone()),
            active == FrameChoice::Builtin,
            cx.listener(|this, _: &ClickEvent, _w, cx| this.set_frame(FrameChoice::Builtin, cx)),
        ));
        for f in &self.custom_frames {
            let id = f.id.clone();
            let chosen = active == FrameChoice::Custom(id.clone());
            grid = grid.child(self.frame_card(
                SharedString::from(format!("frame-{}", f.id)),
                f.name.clone(),
                Some(f.thumb.clone()),
                chosen,
                cx.listener(move |this, _: &ClickEvent, _w, cx| {
                    this.set_frame(FrameChoice::Custom(id.clone()), cx)
                }),
            ));
        }
        grid = grid.child(
            v_flex()
                .id("frame-new")
                .w(px(85.))
                .items_center()
                .gap(px(5.))
                .pt(px(5.))
                .pb(px(6.))
                .px(px(5.))
                .rounded(px(11.))
                .border_1()
                .border_dashed()
                .border_color(rgb(0xd7c5b4))
                .bg(rgb(0xfaf5ee))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(ACCENT)).bg(rgb(ACCENT_WASH)))
                .child(
                    div()
                        .w_full()
                        .h(px(68.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::ImagePlus)
                                .size(px(20.))
                                .text_color(rgb(ACCENT)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(14.))
                        .text_color(rgb(ACCENT_DEEP))
                        .child("新建相框"),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| this.pick_frame_image(cx))),
        );

        let mut sec = v_flex()
            .gap(px(0.))
            .w_full()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .w_full()
                    .mb(px(12.))
                    .child(section_heading("相框"))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(MUTED))
                            .child(format!("{} × {} px", page.w, page.h)),
                    ),
            )
            .child(grid);

        if let FrameChoice::Custom(id) = &active {
            let edit_id = id.clone();
            let del_id = id.clone();
            sec = sec.child(
                h_flex()
                    .gap(px(6.))
                    .w_full()
                    .mt(px(10.))
                    .child(
                        btn_outline(
                            "frame-adjust",
                            Some(IconName::Crop),
                            "调整插入范围",
                            32.0,
                            9.0,
                            cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.edit_custom_frame(&edit_id, window, cx)
                            }),
                        )
                        .flex_1(),
                    )
                    .child(
                        btn_outline(
                            "frame-delete",
                            Some(IconName::Trash),
                            "删除",
                            32.0,
                            9.0,
                            cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                this.delete_custom_frame(&del_id, cx)
                            }),
                        )
                        .flex_1(),
                    ),
            );
        }

        if active != FrameChoice::None {
            let checked = if in_batch {
                self.batch.clip_to_frame
            } else {
                self.clip_to_frame
            };
            sec = sec.child(div().mt(px(10.)).w_full().child(self.switch_card(
                if in_batch {
                    "batch-clip"
                } else {
                    "clip-toggle"
                },
                "相框遮挡",
                "照片压在相框下，只从内框露出",
                checked,
                false,
                cx.listener(|this, _: &bool, _w, cx| {
                    if this.mode == Mode::Batch {
                        this.batch.clip_to_frame = !this.batch.clip_to_frame;
                    } else {
                        this.toggle_clip();
                    }
                    cx.refresh_windows();
                }),
            )));
        }
        sec
    }

    fn frame_editor_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(ed) = self.frame_editor.as_ref() else {
            return v_flex().into_any_element();
        };
        let is_new = ed.id.is_none();
        let r = ed.insert;
        let stat = |label: &'static str, value: Option<f32>| -> Div {
            let value = value.map_or_else(|| "—".to_string(), |v| format!("{}", v.round() as i32));
            h_flex()
                .flex_1()
                .min_w(px(0.))
                .h(px(32.))
                .px(px(8.))
                .gap(px(5.))
                .items_center()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgb(PANEL_STRONG))
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(MUTED))
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(INK))
                        .child(value),
                )
        };
        let mut el = v_flex().gap(px(0.)).w_full();
        el = el
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .mb(px(12.))
                    .child(section_heading(if is_new {
                        "新建相框"
                    } else {
                        "调整插入范围"
                    })),
            )
            .child(
                h_flex()
                    .gap(px(10.))
                    .items_center()
                    .w_full()
                    .mb(px(4.))
                    .child(
                        div()
                            .w(px(54.))
                            .h(px(54.))
                            .flex_none()
                            .rounded(px(10.))
                            .overflow_hidden()
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(rgb(LINE))
                            .child(
                                img(ed.thumb.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap(px(4.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(MUTED))
                                    .child("相框名称"),
                            )
                            .child(
                                h_flex()
                                    .h(px(32.))
                                    .px(px(9.))
                                    .items_center()
                                    .w_full()
                                    .rounded(px(9.))
                                    .border_1()
                                    .border_color(rgb(LINE))
                                    .bg(rgb(PANEL_STRONG))
                                    .child(
                                        Input::new(&self.frame_name_input)
                                            .appearance(false)
                                            .flex_1()
                                            .min_w(px(0.))
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(INK)),
                                    ),
                            ),
                    ),
            )
            .child(
                self.prop_section()
                    .child(
                        h_flex()
                            .mb(px(10.))
                            .w_full()
                            .child(section_heading("插入范围")),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .w_full()
                            .mb(px(6.))
                            .child(stat("X", r.map(|rect| rect.x)))
                            .child(stat("Y", r.map(|rect| rect.y))),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .w_full()
                            .child(stat("宽", r.map(|rect| rect.w)))
                            .child(stat("高", r.map(|rect| rect.h))),
                    )
                    .child(
                        div()
                            .mt(px(10.))
                            .text_size(px(10.5))
                            .line_height(px(17.))
                            .text_color(if r.is_some() {
                                rgb(FAINT)
                            } else {
                                rgb(ACCENT_DEEP)
                            })
                            .child(if r.is_some() {
                                "在画布上拖动矩形可移动位置，拖动手柄调整范围。"
                            } else {
                                "未检测到透明内框。请在画布上按住并拖动，手动框出照片显示区域。"
                            }),
                    ),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .w_full()
                    .mt(px(16.))
                    .child(
                        btn_outline(
                            "frame-editor-cancel",
                            None,
                            "取消",
                            38.0,
                            14.0,
                            cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.cancel_frame_editor(cx)
                            }),
                        )
                        .flex_1(),
                    )
                    .child(
                        btn_primary(
                            "frame-editor-save",
                            Some(IconName::Save),
                            if is_new { "保存相框" } else { "保存" },
                            38.0,
                            14.0,
                            cx.listener(|this, _: &ClickEvent, _w, cx| this.save_frame_editor(cx)),
                        )
                        .flex_1(),
                    ),
            );
        el.into_any_element()
    }

    fn prop_section(&self) -> Div {
        v_flex()
            .gap(px(0.))
            .w_full()
            .mt(px(16.))
            .pt(px(16.))
            .border_t_1()
            .border_color(rgb(LINE))
    }

    fn sel_card(
        &self,
        name: String,
        meta: String,
        thumb: Arc<RenderImage>,
        close: Option<Stateful<Div>>,
    ) -> Div {
        h_flex()
            .gap(px(10.))
            .items_center()
            .w_full()
            .mb(px(8.))
            .child(
                div()
                    .size(px(62.))
                    .flex_none()
                    .rounded(px(11.))
                    .overflow_hidden()
                    .bg(rgb(0xefe5da))
                    .child(img(thumb).size_full().object_fit(ObjectFit::Cover)),
            )
            .child(
                v_flex()
                    .gap(px(1.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(18.))
                            .text_color(rgb(INK))
                            .child(name),
                    )
                    .child(div().text_size(px(10.5)).text_color(rgb(MUTED)).child(meta)),
            )
            .children(close)
    }

    fn inspector_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let Some(sel) = self.selected().cloned() else {
            return v_flex().into_any_element();
        };
        let Some(asset) = self.selected_asset().cloned() else {
            return v_flex().into_any_element();
        };
        let index = self.selected_index().unwrap_or(0);
        let total = self.items.len();
        let meta = format!(
            "第 {} 张 · {} × {} px",
            index + 1,
            asset.width,
            asset.height
        );
        let layer_meta = format!("第 {} 层 / 共 {} 层", index + 1, total);

        let close = icon_button(
            "deselect",
            IconName::X,
            15.0,
            false,
            cx.listener(|this, _: &ClickEvent, _w, cx| this.deselect_item(cx)),
        );

        let flip_x = sel.flip_x;
        let flip_y = sel.flip_y;
        let crop_mode = self.crop_edit == Some(sel.id);

        let mut el = v_flex().gap(px(0.)).w_full();
        el = el.child(self.sel_card(asset.name.clone(), meta, asset.thumb.clone(), Some(close)));

        let el = el
            .child(
                h_flex()
                    .gap(px(6.))
                    .items_start()
                    .ml(px(2.))
                    .mb(px(2.))
                    .child(
                        Icon::new(if crop_mode {
                            IconName::Crop
                        } else {
                            IconName::MousePointer2
                        })
                        .size(px(13.))
                        .text_color(if crop_mode {
                            rgb(ACCENT)
                        } else {
                            rgb(0xa08d80)
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(16.3))
                            .text_color(if crop_mode {
                                rgb(ACCENT_DEEP)
                            } else {
                                rgb(MUTED)
                            })
                            .child(if crop_mode {
                                "拖动移动画面 · 拖角放大缩小 · 双击完成"
                            } else {
                                "拖动移动 · 拖角缩放 · 拖顶部圆点旋转"
                            }),
                    ),
            )
            // 变换
            .child(
                self.prop_section()
                    .child(h_flex().mb(px(12.)).w_full().child(section_heading("变换")))
                    .child(self.slider_row(
                        SliderKind::Scale,
                        "大小",
                        format!("{}%", ((sel.w / sel.base_w) * 100.0).round() as i32),
                        cx,
                    ))
                    .child(self.slider_row(
                        SliderKind::Rot,
                        "旋转",
                        format!("{}°", display_angle(sel.rot)),
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .w_full()
                            .mt(px(2.))
                            .mb(px(14.))
                            .child(quick_button(
                                "rot-left",
                                IconName::RotateCcw,
                                "左转 90°",
                                false,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.rotate_selected_by(-90.0, cx);
                                    cx.refresh_windows();
                                }),
                            ))
                            .child(quick_button(
                                "rot-right",
                                IconName::RotateCw,
                                "右转 90°",
                                false,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.rotate_selected_by(90.0, cx);
                                    cx.refresh_windows();
                                }),
                            ))
                            .child(quick_button(
                                "flip-h",
                                IconName::FlipHorizontal2,
                                "水平翻转",
                                flip_x,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.toggle_flip(true);
                                    cx.refresh_windows();
                                }),
                            ))
                            .child(quick_button(
                                "flip-v",
                                IconName::FlipVertical2,
                                "垂直翻转",
                                flip_y,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.toggle_flip(false);
                                    cx.refresh_windows();
                                }),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .items_center()
                            .w_full()
                            .child(
                                div()
                                    .flex_none()
                                    .mr(px(1.))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(INK_SOFT))
                                    .child("位置"),
                            )
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h(px(32.))
                                    .px(px(7.))
                                    .gap(px(4.))
                                    .items_center()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(rgb(LINE))
                                    .bg(rgb(PANEL_STRONG))
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(MUTED))
                                            .child("X"),
                                    )
                                    .child(
                                        Input::new(&self.pos_x_input)
                                            .appearance(false)
                                            .flex_1()
                                            .min_w(px(0.))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(INK)),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h(px(32.))
                                    .px(px(7.))
                                    .gap(px(4.))
                                    .items_center()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(rgb(LINE))
                                    .bg(rgb(PANEL_STRONG))
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(MUTED))
                                            .child("Y"),
                                    )
                                    .child(
                                        Input::new(&self.pos_y_input)
                                            .appearance(false)
                                            .flex_1()
                                            .min_w(px(0.))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(INK)),
                                    ),
                            )
                            .child(btn_mini(
                                "center",
                                Some(IconName::Target),
                                "居中",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.center_selected(cx);
                                    this.sync_inspector_inputs(window, cx);
                                    cx.refresh_windows();
                                }),
                            )),
                    ),
            )
            // 画面
            .child(
                self.prop_section()
                    .child(h_flex().mb(px(12.)).w_full().child(section_heading("画面")))
                    .child(self.slider_row(
                        SliderKind::CropZoom,
                        "画面缩放",
                        format!("{}%", (sel.crop_zoom * 100.0).round() as i32),
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .w_full()
                            .mt(px(2.))
                            .child(quick_button(
                                "crop-toggle",
                                IconName::Crop,
                                "调整画面",
                                crop_mode,
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.toggle_crop_edit(window, cx);
                                }),
                            ))
                            .child(quick_button(
                                "crop-reset",
                                IconName::RefreshCcw,
                                "重置画面",
                                false,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.reset_selected_crop(cx);
                                }),
                            )),
                    ),
            )
            // 外观
            .child(
                self.prop_section()
                    .child(h_flex().mb(px(12.)).w_full().child(section_heading("外观")))
                    .child(self.slider_row(
                        SliderKind::Radius,
                        "圆角",
                        format!("{} px", sel.radius.round() as i32),
                        cx,
                    ))
                    .child(self.slider_row(
                        SliderKind::Border,
                        "相纸边框",
                        format!("{} px", sel.border.round() as i32),
                        cx,
                    ))
                    .child(self.switch_card(
                        "shadow-toggle",
                        "柔和投影",
                        "在照片下方添加自然阴影",
                        sel.shadow,
                        true,
                        cx.listener(|this, _: &bool, _w, cx| {
                            this.toggle_shadow();
                            cx.refresh_windows();
                        }),
                    )),
            )
            // 图层
            .child(
                self.prop_section()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .w_full()
                            .mb(px(12.))
                            .child(section_heading("图层"))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(MUTED))
                                    .child(layer_meta),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .w_full()
                            .child(layer_button(
                                "layer-back",
                                IconName::Download,
                                "置底",
                                index == 0,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.move_layer(0);
                                    cx.refresh_windows();
                                }),
                            ))
                            .child(layer_button(
                                "layer-down",
                                IconName::ArrowDown,
                                "下移",
                                index == 0,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.move_layer(1);
                                    cx.refresh_windows();
                                }),
                            ))
                            .child(layer_button(
                                "layer-up",
                                IconName::ArrowUp,
                                "上移",
                                index + 1 == total,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.move_layer(2);
                                    cx.refresh_windows();
                                }),
                            ))
                            .child(layer_button(
                                "layer-front",
                                IconName::Upload,
                                "置顶",
                                index + 1 == total,
                                cx.listener(|this, _: &ClickEvent, _w, cx| {
                                    this.move_layer(3);
                                    cx.refresh_windows();
                                }),
                            )),
                    ),
            )
            .child(btn_danger(
                "remove-item",
                Some(IconName::Trash),
                "从作品中移除",
                cx.listener(|this, _: &ClickEvent, window, cx| this.remove_selected(window, cx)),
            ));
        el.into_any_element()
    }

    fn batch_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let Some(sel) = self.batch_selected_item() else {
            return v_flex().into_any_element();
        };
        let idx = self
            .batch_items
            .iter()
            .position(|it| it.id == sel.id)
            .unwrap_or(0);
        let total = self.batch_items.len();
        let meta = format!(
            "第 {} / {} 张 · {} × {} px",
            idx + 1,
            total,
            sel.width,
            sel.height
        );

        let mut el = v_flex().gap(px(0.)).w_full();
        el = el.child(self.sel_card(sel.name.clone(), meta, sel.thumb.clone(), None));
        let el = el.child(
            h_flex()
                .gap(px(7.))
                .items_start()
                .w_full()
                .mb(px(2.))
                .p(px(9.))
                .px(px(11.))
                .rounded(px(11.))
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgb(0xf7f0e6))
                .child(Icon::new(IconName::Info).size(px(13.)).text_color(rgb(ACCENT)))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(10.5))
                        .line_height(px(17.3))
                        .text_color(rgb(INK_SOFT))
                        .child("以下设置对批量里的全部照片统一生效。点左侧缩略图只切换预览，不会单独改动某一张。"),
                ),
        )
        .child(
            self.prop_section()
                .child(h_flex().mb(px(12.)).w_full().child(section_heading("统一样式")))
                .child(self.slider_row(
                    SliderKind::BatchMargin,
                    "四周留白",
                    format!("{} px", self.batch.margin.round() as i32),
                    cx,
                ))
                .child(self.slider_row(
                    SliderKind::BatchRadius,
                    "圆角",
                    format!("{} px", self.batch.radius.round() as i32),
                    cx,
                ))
                .child(self.slider_row(
                    SliderKind::BatchBorder,
                    "相纸白边",
                    format!("{} px", self.batch.border.round() as i32),
                    cx,
                ))
                .child(self.slider_row(
                    SliderKind::BatchRot,
                    "统一旋转",
                    format!("{}°", display_angle(self.batch.rot)),
                    cx,
                ))
                .child(self.switch_card(
                    "batch-shadow-toggle",
                    "柔和投影",
                    "在照片下方添加自然阴影",
                    self.batch.shadow,
                    true,
                    cx.listener(|this, _: &bool, _w, cx| {
                        this.batch.shadow = !this.batch.shadow;
                        cx.refresh_windows();
                    }),
                )),
        )
        .child(
            div()
                .mt(px(14.))
                .text_size(px(10.5))
                .line_height(px(17.3))
                .text_color(rgb(FAINT))
                .child("导出可选 PNG 无损或 JPG 高质量、1× 或 2× 尺寸；多张成品会自动打包成一个 ZIP。"),
        );
        el.into_any_element()
    }

    fn right_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let in_batch = self.mode == Mode::Batch;
        let mut scroll = v_flex()
            .pt(px(20.))
            .px(px(20.))
            .pb(px(28.))
            .gap(px(0.))
            .w_full();

        if self.frame_editor.is_some() {
            scroll = scroll.child(self.frame_editor_panel(cx));
        } else {
            if in_batch {
                if self.batch_items.is_empty() {
                    scroll = scroll.child(
                    v_flex()
                        .gap(px(0.))
                        .items_center()
                        .pt(px(44.))
                        .child(
                            div()
                                .size(px(64.))
                                .mb(px(14.))
                                .rounded(px(32.))
                                .bg(rgb(ACCENT_WASH))
                                .border_1()
                                .border_color(rgb(0xf0e0d5))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Layers).size(px(26.)).text_color(rgb(ACCENT))),
                        )
                        .child(
                            div()
                                .font_family("Songti SC")
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .line_height(px(22.))
                                .text_color(rgb(INK))
                                .text_center()
                                .child("选一个文件夹\n批量套框处理"),
                        )
                        .child(
                            div()
                                .mt(px(7.))
                                .mb(px(16.))
                                .text_size(px(11.5))
                                .line_height(px(20.))
                                .text_color(rgb(MUTED))
                                .text_center()
                                .child("文件夹里的每张照片都会套用同一套设置，\n各自生成一张成品图，可一键全部导出。"),
                        )
                        .child(
                            h_flex()
                                .gap(px(8.))
                                .child(btn_primary(
                                    "batch-empty-folder",
                                    None,
                                    "选择文件夹",
                                    36.0,
                                    14.0,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| this.pick_folder(cx)),
                                ))
                                .child(btn_ghost(
                                    "batch-empty-add",
                                    None,
                                    "添加照片",
                                    36.0,
                                    14.0,
                                    cx.listener(|this, _: &ClickEvent, _w, cx| this.pick_photos(cx)),
                                )),
                        ),
                );
                } else {
                    scroll = scroll.child(self.batch_panel(cx));
                }
            } else if self.selected().is_some() {
                scroll = scroll.child(self.inspector_panel(cx));
            } else {
                scroll = scroll.child(
                    v_flex()
                        .gap(px(0.))
                        .items_center()
                        .pt(px(44.))
                        .child(
                            div()
                                .size(px(64.))
                                .mb(px(14.))
                                .rounded(px(32.))
                                .bg(rgb(ACCENT_WASH))
                                .border_1()
                                .border_color(rgb(0xf0e0d5))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::Image)
                                        .size(px(26.))
                                        .text_color(rgb(ACCENT)),
                                ),
                        )
                        .child(
                            div()
                                .font_family("Songti SC")
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(INK))
                                .child("选中一张照片"),
                        )
                        .child(
                            div()
                                .mt(px(7.))
                                .text_size(px(11.5))
                                .line_height(px(20.))
                                .text_color(rgb(MUTED))
                                .text_center()
                                .child(
                                    "在画布或照片库里点选照片，\n即可调整大小、旋转、位置与外观。",
                                ),
                        ),
                );
            }

            scroll = scroll.child(
                v_flex()
                    .gap(px(0.))
                    .w_full()
                    .mt(px(20.))
                    .pt(px(18.))
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(self.frame_section(cx)),
            );
        }

        v_flex()
            .w(px(RIGHT_W))
            .h_full()
            .flex_none()
            .bg(rgb(PANEL))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .id("right-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .child(scroll),
            )
    }

    /* ------------------------------ export modal ---------------------------- */

    fn export_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let dialog_max_h = (window.viewport_size().height.as_f32() - 44.0).min(824.0);
        let Some(export) = self.export.as_ref() else {
            return div().into_any_element();
        };
        let in_batch = self.mode == Mode::Batch;
        let format = export.format;
        let scale_v = export.scale;
        let busy = export.busy;
        let page = self.canvas();
        let (w, h) = page.pixel_size(scale_v as f32);
        let (w1, h1) = page.pixel_size(1.0);
        let (w2, h2) = page.pixel_size(2.0);
        let thumb_box_h = 83.0f32;
        let (thumb_w, thumb_h) = if page.w >= page.h {
            (
                thumb_box_h,
                (thumb_box_h * page.h / page.w).round().max(1.0),
            )
        } else {
            (
                (thumb_box_h * page.w / page.h).round().max(1.0),
                thumb_box_h,
            )
        };
        let count = if in_batch {
            self.batch_items.len()
        } else {
            self.items.len()
        };
        let prefix = sanitize_base_name(&self.export_name_value(cx));
        let title_text = if in_batch {
            if prefix.is_empty() {
                "批量套框".to_string()
            } else {
                prefix.clone()
            }
        } else if prefix.is_empty() {
            "未命名作品".to_string()
        } else {
            prefix.clone()
        };
        let meta_badge = format.badge();

        let format_card = |fmt: ExportFormat,
                           icon: IconName,
                           strong: &'static str,
                           em: &'static str,
                           small: &'static str,
                           cx: &mut Context<Self>| {
            let active = format == fmt;
            h_flex()
                .id(SharedString::from(format!("fmt-{:?}", fmt)))
                .relative()
                .flex_1()
                .min_w(px(0.))
                .gap(px(9.))
                .items_center()
                .py(px(11.))
                .px(px(10.))
                .rounded(px(13.))
                .border_1()
                .border_color(if active { rgb(ACCENT) } else { rgb(LINE) })
                .bg(if active {
                    rgb(ACCENT_WASH)
                } else {
                    rgb(PANEL_STRONG)
                })
                .cursor_pointer()
                .when(!active, |el| el.hover(|s| s.border_color(rgb(0xcfbaaa))))
                .child(
                    div()
                        .size(px(34.))
                        .flex_none()
                        .rounded(px(10.))
                        .bg(if active {
                            rgb(ACCENT_SOFT)
                        } else {
                            rgb(0xf3ebdf)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(icon).size(px(17.)).text_color(if active {
                            rgb(ACCENT_DEEP)
                        } else {
                            rgb(INK_SOFT)
                        })),
                )
                .child(
                    v_flex()
                        .gap(px(2.))
                        .flex_1()
                        .min_w(px(0.))
                        .pr(px(12.))
                        .child(
                            h_flex()
                                .gap(px(5.))
                                .items_center()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::BOLD)
                                        .line_height(px(18.))
                                        .text_color(rgb(INK))
                                        .child(strong),
                                )
                                .child(
                                    div()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(ACCENT_SOFT))
                                        .text_size(px(9.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(ACCENT_DEEP))
                                        .child(em),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .line_height(px(14.5))
                                .text_color(rgb(MUTED))
                                .child(small),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(9.))
                        .right(px(9.))
                        .size(px(14.))
                        .rounded(px(7.))
                        .border(px(1.5))
                        .border_color(if active { rgb(ACCENT) } else { rgb(0xd3c2b4) })
                        .bg(rgb(PANEL_STRONG))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(active, |el| {
                            el.child(div().size(px(6.)).rounded(px(3.)).bg(rgb(ACCENT)))
                        }),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                    if let Some(e) = this.export.as_mut() {
                        if !e.busy {
                            e.format = fmt;
                        }
                    }
                    cx.refresh_windows();
                }))
        };

        let size_btn = |label: &'static str, sub: String, val: u32, cx: &mut Context<Self>| {
            let active = scale_v == val;
            h_flex()
                .id(SharedString::from(format!("size-{}", val)))
                .flex_1()
                .h(px(36.))
                .gap(px(6.))
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .cursor_pointer()
                .when(active, |el| el.bg(rgb(PANEL_STRONG)))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if active {
                            rgb(ACCENT_DEEP)
                        } else {
                            rgb(INK_SOFT)
                        })
                        .child(label),
                )
                .child(div().text_size(px(10.5)).text_color(rgb(MUTED)).child(sub))
                .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                    if let Some(e) = this.export.as_mut() {
                        if !e.busy {
                            e.scale = val;
                        }
                    }
                    cx.refresh_windows();
                }))
        };

        let spec_text = if in_batch {
            format!(
                "{} · {} · 每张 {} × {} px · 共 {} 张",
                format.label(),
                format.spec(),
                w,
                h,
                count
            )
        } else {
            format!("{} · {} · {} × {} px", format.label(), format.spec(), w, h)
        };

        let header = modal_header(
            if in_batch { "BATCH EXPORT" } else { "EXPORT" },
            if in_batch {
                "批量导出作品"
            } else {
                "导出作品"
            },
            if in_batch {
                "按统一设置逐张生成成品，每张照片各自输出一张，原图像素渲染。"
            } else {
                "按原始像素逐层渲染，所见即所得。"
            },
        );

        let mut dialog_children = v_flex().gap(px(0.)).w_full();
        dialog_children = dialog_children
            .child(
                h_flex()
                    .gap(px(13.))
                    .items_center()
                    .mb(px(16.))
                    .py(px(10.))
                    .px(px(12.))
                    .w_full()
                    .rounded(px(14.))
                    .bg(rgb(PANEL_STRONG))
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .w(px(thumb_w))
                            .h(px(thumb_h))
                            .flex_none()
                            .rounded(px(4.))
                            .overflow_hidden()
                            .bg(rgb(0xf4ece3))
                            .when_some(export.thumb.clone(), |el, thumb| {
                                el.child(img(thumb).size_full().object_fit(ObjectFit::Cover))
                            }),
                    )
                    .child(
                        v_flex()
                            .gap(px(0.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().mb(px(2.)).text_size(px(10.)).line_height(px(14.)).text_color(rgb(MUTED)).child("即将导出"))
                            .child(
                                div()
                                    .font_family("Songti SC")
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .line_height(px(22.))
                                    .text_color(rgb(INK))
                                    .child(title_text),
                            )
                            .child(
                                h_flex()
                                    .gap(px(6.))
                                    .mt(px(3.))
                                    .items_center()
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(MUTED))
                                            .child(if in_batch {
                                                format!("{} 张照片 · 逐张输出", count)
                                            } else {
                                                format!("{} 张照片", count)
                                            }),
                                    )
                                    .child(div().size(px(3.)).rounded(px(2.)).bg(rgb(0xc0ad9f)))
                                    .child(div().text_size(px(10.5)).text_color(rgb(MUTED)).child(format!("{} × {} px", w, h))),
                            ),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .h(px(20.))
                            .rounded(px(10.))
                            .bg(rgb(ACCENT_SOFT))
                            .flex()
                            .items_center()
                            .flex_none()
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(ACCENT_DEEP))
                            .child(meta_badge),
                    ),
            )
            .child(
                v_flex()
                    .gap(px(0.))
                    .mb(px(14.))
                    .child(
                        div()
                            .mb(px(7.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(16.))
                            .text_color(rgb(INK_SOFT))
                            .child("文件格式"),
                    )
                    .child(
                        h_flex()
                            .gap(px(9.))
                            .w_full()
                            .child(format_card(ExportFormat::Png, IconName::Gem, "PNG", "无损", "无损压缩，适合收藏与冲印", cx))
                            .child(format_card(ExportFormat::Jpg, IconName::Image, "JPG", "高质量", "体积更小，质量设为 100", cx)),
                    )
                    .child(
                        div()
                            .mt(px(7.))
                            .ml(px(2.))
                            .text_size(px(10.5))
                            .line_height(px(16.3))
                            .text_color(rgb(MUTED))
                            .child(format.note()),
                    ),
            )
            .child(
                v_flex()
                    .gap(px(0.))
                    .mb(px(14.))
                    .child(
                        div()
                            .mb(px(7.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(16.))
                            .text_color(rgb(INK_SOFT))
                            .child("导出尺寸"),
                    )
                    .child(
                        h_flex()
                            .p(px(4.))
                            .gap(px(5.))
                            .w_full()
                            .rounded(px(12.))
                            .bg(rgb(0xf0e7dc))
                            .child(size_btn(
                                "1×",
                                format!("{} × {} · 原始尺寸", w1, h1),
                                1,
                                cx,
                            ))
                            .child(size_btn(
                                "2×",
                                format!("{} × {} · 超清放大", w2, h2),
                                2,
                                cx,
                            )),
                    ),
            )
            .child(
                v_flex()
                    .gap(px(0.))
                    .child(
                        div()
                            .mb(px(7.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(16.))
                            .text_color(rgb(INK_SOFT))
                            .child(if in_batch { "文件名前缀（可选）" } else { "文件名" }),
                    )
                    .child(
                        h_flex()
                            .h(px(40.))
                            .px(px(12.))
                            .gap(px(4.))
                            .items_center()
                            .w_full()
                            .rounded(px(11.))
                            .border_1()
                            .border_color(rgb(LINE))
                            .bg(rgb(PANEL_STRONG))
                            .child(
                                Input::new(&self.export_name_input)
                                    .appearance(false)
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(INK)),
                            )
                            .when(!in_batch, |el| {
                                el.child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(MUTED))
                                        .child(format.ext()),
                                )
                            }),
                    )
                    .when(in_batch, |el| {
                        el.child(
                            div()
                                .mt(px(7.))
                                .ml(px(2.))
                                .text_size(px(10.5))
                                .line_height(px(16.3))
                                .text_color(rgb(MUTED))
                                .child(if count > 1 {
                                    "每张照片按原文件名单独保存，填写前缀后输出为「前缀-原文件名」；多张成品会自动打包成一个 ZIP。"
                                } else {
                                    "成品按原文件名保存，填写前缀后输出为「前缀-原文件名」。"
                                }),
                        )
                    }),
            )
            .child(modal_footer(
                busy,
                spec_text,
                "cancel-export",
                cx.listener(|this, _: &ClickEvent, _w, cx| {
                    if !this.is_exporting() {
                        this.close_export(cx);
                    }
                }),
                {
                    let label = if busy {
                        export.progress.clone().unwrap_or_else(|| "正在生成…".into())
                    } else if in_batch && count > 1 {
                        format!("导出 {} 张", count)
                    } else {
                        format!("导出 {}", format.label())
                    };
                    btn_primary(
                        "confirm-export",
                        Some(IconName::Download),
                        label,
                        38.0,
                        16.0,
                        cx.listener(|this, _: &ClickEvent, _w, cx| this.confirm_export(cx)),
                    )
                    .when(busy, |el| el.opacity(0.6))
                    .into_any_element()
                },
            ));

        modal_shell(
            "export-backdrop",
            "export-dialog",
            "close-export",
            dialog_max_h,
            header,
            dialog_children,
            cx.listener(|this, _: &MouseDownEvent, _w, cx| this.close_export(cx)),
            cx.listener(|this, _: &ClickEvent, _w, cx| {
                if !this.is_exporting() {
                    this.close_export(cx);
                }
            }),
        )
    }

    fn print_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let dialog_max_h = (window.viewport_size().height.as_f32() - 44.0).min(824.0);
        let Some(ui) = self.print.as_ref() else {
            return div().into_any_element();
        };
        let preset = ui.preset;
        let fit = ui.fit;
        let busy = ui.busy;
        let page = self.canvas();
        let (tw, th) = preset.oriented_pixel_size(page);
        let preview_scale = (210.0 / th as f32).min(240.0 / tw as f32);
        let preview_w = tw as f32 * preview_scale;
        let preview_h = th as f32 * preview_scale;
        let safe = preset.safe_px() * preview_scale;

        let preset_card = |p: &'static PrintPreset, cx: &mut Context<Self>| {
            let active = preset.id == p.id;
            let (w, h) = p.oriented_pixel_size(page);
            h_flex()
                .id(SharedString::from(format!("print-preset-{}", p.id)))
                .h(px(44.))
                .gap(px(10.))
                .items_center()
                .w_full()
                .px(px(12.))
                .rounded(px(11.))
                .border_1()
                .border_color(if active { rgb(ACCENT) } else { rgb(LINE) })
                .bg(if active {
                    rgb(ACCENT_WASH)
                } else {
                    rgb(PANEL_STRONG)
                })
                .cursor_pointer()
                .when(!active, |el| el.hover(|s| s.border_color(rgb(0xcfbaaa))))
                .child(
                    div()
                        .size(px(8.))
                        .flex_none()
                        .rounded(px(4.))
                        .bg(if active { rgb(ACCENT) } else { rgb(0xd9cbbd) }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(INK))
                        .child(p.name),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(10.5))
                        .text_color(rgb(MUTED))
                        .child(format!("{} × {} px", w, h)),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                    if let Some(ui) = this.print.as_mut() {
                        if !ui.busy {
                            ui.preset = p;
                            ui.fit = p.fit;
                        }
                    }
                    this.refresh_print_preview(cx);
                }))
        };

        let fit_btn = |mode: FitMode, cx: &mut Context<Self>| {
            let active = fit == mode;
            div()
                .id(SharedString::from(format!("print-fit-{:?}", mode)))
                .flex_1()
                .h(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .cursor_pointer()
                .when(active, |el| el.bg(rgb(PANEL_STRONG)))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(if active {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            rgb(ACCENT_DEEP)
                        } else {
                            rgb(INK_SOFT)
                        })
                        .child(mode.label()),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                    if let Some(ui) = this.print.as_mut() {
                        if !ui.busy {
                            ui.fit = mode;
                        }
                    }
                    this.refresh_print_preview(cx);
                }))
        };

        let (paper_w, paper_h) = preset.oriented_paper_mm(page);
        let spec_text = format!(
            "{} × {} mm · {} dpi · {} × {} px · {}",
            paper_w,
            paper_h,
            preset.dpi,
            tw,
            th,
            if preset.borderless {
                "无边框"
            } else {
                "有边距"
            }
        );

        let mut preset_cards: Vec<Stateful<Div>> = Vec::new();
        for p in print::PRESETS {
            preset_cards.push(preset_card(p, cx));
        }

        let status_badge = |online: bool| {
            h_flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .child(div().size(px(6.)).rounded(px(3.)).bg(rgb(if online {
                    SAGE
                } else {
                    FAINT
                })))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(MUTED))
                        .child(if online { "在线" } else { "离线" }),
                )
        };

        let mut printer_options: Vec<Stateful<Div>> = Vec::new();
        for (i, name) in ui.printers.iter().enumerate() {
            let selected = ui.printer.as_deref() == Some(name.as_str());
            let online = ui.printer_online.get(name).copied().unwrap_or(true);
            let value = name.clone();
            printer_options.push(
                div()
                    .id(SharedString::from(format!("print-printer-{}", i)))
                    .h(px(34.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(if selected { rgb(ACCENT) } else { rgb(LINE) })
                    .bg(if selected {
                        rgb(ACCENT_WASH)
                    } else {
                        rgb(PANEL_STRONG)
                    })
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if selected {
                        rgb(ACCENT_DEEP)
                    } else {
                        rgb(INK_SOFT)
                    })
                    .child(value.clone())
                    .child(div().flex_1())
                    .child(status_badge(online))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                        if let Some(p) = this.print.as_mut() {
                            if !p.busy {
                                p.printer = Some(value.clone());
                                p.printer_open = false;
                            }
                        }
                        cx.refresh_windows();
                    })),
            );
        }

        let printer_popup = v_flex()
            .id("print-printer-popup")
            .occlude()
            .w(px(381.))
            .gap(px(5.))
            .p(px(6.))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL_STRONG))
            .children(printer_options);

        let printer_trigger = div()
            .id("print-printer-toggle")
            .h(px(38.))
            .px(px(12.))
            .gap(px(8.))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL_STRONG))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(INK))
                    .child(
                        ui.printer
                            .clone()
                            .unwrap_or_else(|| "系统默认打印机".into()),
                    ),
            )
            .when(!ui.printers.is_empty(), |el| {
                let online = ui
                    .printer
                    .as_ref()
                    .and_then(|name| ui.printer_online.get(name))
                    .copied()
                    .unwrap_or(true);
                el.cursor_pointer().child(status_badge(online)).child(
                    Icon::new(IconName::ChevronDown)
                        .size(px(13.))
                        .text_color(rgb(MUTED)),
                )
            });

        let printer_popover = gpui_kit::base::Popover::new("print-printer-popover")
            .flex_1()
            .min_w(px(0.))
            .offset(px(6.))
            .open(ui.printer_open && !ui.printers.is_empty())
            .on_open_change(
                window.listener_for(&cx.entity(), |this, open: &bool, _w, cx| {
                    if let Some(p) = this.print.as_mut() {
                        if !p.printers.is_empty() && !p.busy {
                            p.printer_open = *open;
                            if *open {
                                p.printer_online = native_print::printer_statuses();
                            }
                        }
                    }
                    cx.refresh_windows();
                }),
            )
            .trigger_with(move |_, _, _| printer_trigger.into_any_element())
            .content(move |_, _, _| printer_popup);

        let copies_control = h_flex()
            .h(px(38.))
            .flex_none()
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL_STRONG))
            .child(
                div()
                    .id("print-copies-minus")
                    .w(px(34.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(ui.copies <= 1, |el| el.opacity(0.4))
                    .child(
                        Icon::new(IconName::Minus)
                            .size(px(12.))
                            .text_color(rgb(INK_SOFT)),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| {
                        if let Some(p) = this.print.as_mut() {
                            if !p.busy {
                                p.copies = p.copies.saturating_sub(1).max(1);
                            }
                        }
                        cx.refresh_windows();
                    })),
            )
            .child(
                div()
                    .w(px(30.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(INK))
                    .child(ui.copies.to_string()),
            )
            .child(
                div()
                    .id("print-copies-plus")
                    .w(px(34.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(ui.copies >= 10, |el| el.opacity(0.4))
                    .child(
                        Icon::new(IconName::Plus)
                            .size(px(12.))
                            .text_color(rgb(INK_SOFT)),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| {
                        if let Some(p) = this.print.as_mut() {
                            if !p.busy {
                                p.copies = (p.copies + 1).min(10);
                            }
                        }
                        cx.refresh_windows();
                    })),
            );

        let header = modal_header(
            "PRINT",
            "打印预览",
            "按相纸规格生成精确像素并写入 DPI 元数据的打印文件。",
        );

        let mut dialog_children = v_flex().gap(px(0.)).w_full();
        dialog_children = dialog_children
            .child(
                h_flex()
                    .gap(px(16.))
                    .items_center()
                    .mb(px(16.))
                    .py(px(12.))
                    .px(px(14.))
                    .w_full()
                    .rounded(px(14.))
                    .bg(rgb(PANEL_STRONG))
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .relative()
                            .w(px(preview_w))
                            .h(px(preview_h))
                            .flex_none()
                            .rounded(px(4.))
                            .overflow_hidden()
                            .bg(rgb(0xffffff))
                            .when_some(ui.thumb.clone(), |el, thumb| {
                                el.child(img(thumb).size_full())
                            })
                            .child(
                                div()
                                    .absolute()
                                    .top(px(safe))
                                    .left(px(safe))
                                    .w(px((preview_w - safe * 2.0).max(0.0)))
                                    .h(px((preview_h - safe * 2.0).max(0.0)))
                                    .border_1()
                                    .border_color(rgba_a(ACCENT, 0.5)),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap(px(5.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .line_height(px(14.))
                                    .text_color(rgb(MUTED))
                                    .child("纸张规格"),
                            )
                            .child(
                                div()
                                    .font_family("Songti SC")
                                    .text_size(px(17.))
                                    .font_weight(FontWeight::BOLD)
                                    .line_height(px(23.))
                                    .text_color(rgb(INK))
                                    .child(preset.name),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(17.))
                                    .text_color(rgb(INK_SOFT))
                                    .child(spec_text),
                            )
                            .child(
                                div()
                                    .mt(px(2.))
                                    .px(px(7.))
                                    .h(px(20.))
                                    .flex_none()
                                    .rounded(px(6.))
                                    .bg(rgb(ACCENT_SOFT))
                                    .flex()
                                    .items_center()
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(ACCENT_DEEP))
                                    .child(if preset.exact_for(page) {
                                        "1:1 原生像素"
                                    } else {
                                        "按比例适配"
                                    }),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap(px(0.))
                    .mb(px(14.))
                    .child(
                        div()
                            .mb(px(7.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(16.))
                            .text_color(rgb(INK_SOFT))
                            .child("打印格式"),
                    )
                    .child(v_flex().gap(px(6.)).w_full().children(preset_cards)),
            )
            .child(
                v_flex()
                    .gap(px(0.))
                    .mb(px(14.))
                    .child(
                        div()
                            .mb(px(7.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(16.))
                            .text_color(rgb(INK_SOFT))
                            .child("适配方式"),
                    )
                    .child(
                        h_flex()
                            .p(px(4.))
                            .gap(px(5.))
                            .w_full()
                            .rounded(px(12.))
                            .bg(rgb(0xf0e7dc))
                            .child(fit_btn(FitMode::Exact, cx))
                            .child(fit_btn(FitMode::Contain, cx))
                            .child(fit_btn(FitMode::Cover, cx)),
                    ),
            )
            .child(
                v_flex()
                    .gap(px(0.))
                    .mb(px(14.))
                    .child(
                        div()
                            .mb(px(7.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(16.))
                            .text_color(rgb(INK_SOFT))
                            .child("打印机与份数"),
                    )
                    .child(
                        h_flex()
                            .gap(px(9.))
                            .w_full()
                            .items_center()
                            .child(printer_popover)
                            .child(copies_control),
                    ),
            )
            .child(modal_footer(
                busy,
                format!("{} dpi · {}", preset.dpi, fit.label()),
                "cancel-print",
                cx.listener(|this, _: &ClickEvent, _w, cx| {
                    if !this.is_printing() {
                        this.close_print(cx);
                    }
                }),
                {
                    let label = if busy {
                        "正在生成…".to_string()
                    } else {
                        "打印".to_string()
                    };
                    btn_primary(
                        "confirm-native-print",
                        Some(IconName::Printer),
                        label,
                        38.0,
                        16.0,
                        cx.listener(|this, _: &ClickEvent, _w, cx| this.confirm_native_print(cx)),
                    )
                    .when(busy, |el| el.opacity(0.6))
                    .into_any_element()
                },
            ));

        modal_shell(
            "print-backdrop",
            "print-dialog",
            "close-print",
            dialog_max_h,
            header,
            dialog_children,
            cx.listener(|this, _: &MouseDownEvent, _w, cx| this.close_print(cx)),
            cx.listener(|this, _: &ClickEvent, _w, cx| {
                if !this.is_printing() {
                    this.close_print(cx);
                }
            }),
        )
    }

    fn toasts(&self) -> impl IntoElement + use<> {
        div()
            .absolute()
            .top(px(TOPBAR_H + 57.0))
            .left(px(0.))
            .right(px(0.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .children(self.toasts.iter().map(|t| {
                h_flex()
                    .max_w(px(460.))
                    .gap(px(8.))
                    .items_center()
                    .px(px(14.))
                    .py(px(9.))
                    .rounded(px(12.))
                    .bg(rgba_a(0x382a23, 0.95))
                    .child(
                        Icon::new(if t.error {
                            IconName::TriangleAlert
                        } else {
                            IconName::CircleCheck
                        })
                        .size(px(15.))
                        .text_color(rgb(if t.error {
                            0xffb39e
                        } else {
                            0xf0b7a3
                        })),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(18.))
                            .text_color(rgb(0xfff9f2))
                            .child(t.message.clone()),
                    )
            }))
    }
}

/* ------------------------------- widgets ---------------------------------- */

fn rgba_a(hex: u32, a: f32) -> Rgba {
    rgb(hex).alpha(a)
}

fn dot() -> impl IntoElement + use<> {
    div()
        .w(px(5.))
        .h(px(5.))
        .flex_none()
        .rounded(px(3.))
        .bg(rgb(ACCENT))
}

fn section_heading(title: &'static str) -> impl IntoElement + use<> {
    h_flex().gap(px(7.)).items_center().child(dot()).child(
        div()
            .text_size(px(12.5))
            .font_weight(FontWeight::BOLD)
            .line_height(px(17.5))
            .text_color(rgb(INK))
            .child(title),
    )
}

fn modal_header(
    eyebrow: &'static str,
    title: &'static str,
    description: &'static str,
) -> impl IntoElement + use<> {
    v_flex()
        .gap(px(0.))
        .px(px(26.))
        .pr(px(60.))
        .child(
            div()
                .mb(px(2.))
                .text_size(px(9.5))
                .font_weight(FontWeight::BOLD)
                .line_height(px(14.))
                .text_color(rgb(ACCENT))
                .child(eyebrow),
        )
        .child(
            div()
                .mb(px(4.))
                .font_family("Songti SC")
                .text_size(px(24.))
                .font_weight(FontWeight::BOLD)
                .line_height(px(32.))
                .text_color(rgb(INK))
                .child(title),
        )
        .child(
            div()
                .mb(px(16.))
                .text_size(px(12.))
                .line_height(px(19.))
                .text_color(rgb(MUTED))
                .child(description),
        )
}

fn modal_shell(
    backdrop_id: &'static str,
    dialog_id: &'static str,
    close_id: &'static str,
    max_h: f32,
    header: impl IntoElement + 'static,
    body: impl IntoElement + 'static,
    on_backdrop_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(backdrop_id)
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .size_full()
        .occlude()
        .bg(rgba_a(0x2d1f17, 0.46))
        .flex()
        .items_center()
        .justify_center()
        .p(px(22.))
        .on_mouse_down(MouseButton::Left, on_backdrop_down)
        .child(
            div()
                .id(dialog_id)
                .relative()
                .w(px(542.))
                .max_h(px(max_h))
                .flex()
                .flex_col()
                .pt(px(26.))
                .pb(px(22.))
                .rounded(px(22.))
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgba_a(0xffffff, 0.65))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .absolute()
                        .top(px(16.))
                        .right(px(16.))
                        .child(icon_button(close_id, IconName::X, 15.0, true, on_close)),
                )
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.))
                        .overflow_y_scrollbar()
                        .px(px(26.))
                        .child(body),
                ),
        )
        .into_any_element()
}

fn modal_footer(
    busy: bool,
    info: String,
    cancel_id: &'static str,
    on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    primary: AnyElement,
) -> AnyElement {
    h_flex()
        .justify_between()
        .items_center()
        .gap(px(12.))
        .mt(px(17.))
        .pt(px(16.))
        .border_t_1()
        .border_color(rgb(LINE))
        .w_full()
        .child(
            h_flex()
                .gap(px(6.))
                .items_start()
                .flex_1()
                .min_w(px(0.))
                .child(
                    Icon::new(IconName::Info)
                        .size(px(14.))
                        .text_color(rgb(0xa18d7e)),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(10.5))
                        .line_height(px(15.8))
                        .text_color(rgb(MUTED))
                        .child(info),
                ),
        )
        .child(
            h_flex()
                .gap(px(8.))
                .flex_none()
                .child(
                    div()
                        .id(cancel_id)
                        .h(px(38.))
                        .px(px(16.))
                        .flex_none()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(LINE))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .when(!busy, |el| {
                            el.hover(|s| s.bg(rgb(0xf3ebe1)).border_color(rgb(LINE_STRONG)))
                        })
                        .when(busy, |el| el.opacity(0.6))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(INK_SOFT))
                        .child("取消")
                        .on_click(on_cancel),
                )
                .child(primary),
        )
        .into_any_element()
}

fn paint_bar(window: &mut Window, bounds: Bounds<Pixels>, radius: f32, color: Rgba) {
    window.paint_quad(PaintQuad {
        bounds,
        corner_radii: Corners::all(px(radius)),
        background: color.into(),
        border_widths: Edges::default(),
        border_color: transparent_black(),
        border_style: BorderStyle::default(),
    });
}

fn btn_primary(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    height: f32,
    px_pad: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    btn_primary_scaled(id, icon, label, height, px_pad, 1.0, on_click)
}

fn btn_primary_scaled(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    height: f32,
    px_pad: f32,
    scale: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = h_flex()
        .id(id)
        .h(px(height * scale))
        .px(px(px_pad * scale))
        .gap(px(6. * scale))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(10. * scale))
        .bg(rgb(ACCENT))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(ACCENT_DEEP)));
    if let Some(icon) = icon {
        el = el.child(
            Icon::new(icon)
                .size(px(15. * scale))
                .text_color(rgb(0xfffaf5)),
        );
    }
    el.child(
        div()
            .text_size(px(12.5 * scale))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(16. * scale))
            .text_color(rgb(0xfffaf5))
            .child(label.into()),
    )
    .on_click(on_click)
}

fn btn_soft(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    height: f32,
    px_pad: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = h_flex()
        .id(id)
        .h(px(height))
        .px(px(px_pad))
        .gap(px(6.))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(rgb(ACCENT_SOFT))
        .border_1()
        .border_color(rgb(0xecd0c5))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xf0d5ca)).border_color(rgb(0xe5c1b4)));
    if let Some(icon) = icon {
        el = el.child(Icon::new(icon).size(px(15.)).text_color(rgb(ACCENT_DEEP)));
    }
    el.child(
        div()
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(16.))
            .text_color(rgb(ACCENT_DEEP))
            .child(label.into()),
    )
    .on_click(on_click)
}

fn btn_outline(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    height: f32,
    px_pad: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = h_flex()
        .id(id)
        .h(px(height))
        .px(px(px_pad))
        .gap(px(6.))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(rgb(PANEL_STRONG))
        .border_1()
        .border_color(rgb(LINE_STRONG))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xfffaf6)).border_color(rgb(0xcfae9f)));
    if let Some(icon) = icon {
        el = el.child(Icon::new(icon).size(px(15.)).text_color(rgb(INK_SOFT)));
    }
    el.child(
        div()
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(16.))
            .text_color(rgb(INK_SOFT))
            .child(label.into()),
    )
    .on_click(on_click)
}

fn btn_ghost(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    height: f32,
    px_pad: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    btn_ghost_scaled(id, icon, label, height, px_pad, 1.0, on_click)
}

fn btn_ghost_scaled(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    height: f32,
    px_pad: f32,
    scale: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = h_flex()
        .id(id)
        .h(px(height * scale))
        .px(px(px_pad * scale))
        .gap(px(6. * scale))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(10. * scale))
        .bg(rgba_a(0x000000, 0.0))
        .border_1()
        .border_color(rgb(LINE))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xf3ebe1)).border_color(rgb(LINE_STRONG)));
    if let Some(icon) = icon {
        el = el.child(
            Icon::new(icon)
                .size(px(15. * scale))
                .text_color(rgb(INK_SOFT)),
        );
    }
    el.child(
        div()
            .text_size(px(12.5 * scale))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(16. * scale))
            .text_color(rgb(INK_SOFT))
            .child(label.into()),
    )
    .on_click(on_click)
}

fn btn_danger(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = h_flex()
        .id(id)
        .w_full()
        .h(px(38.))
        .mt(px(18.))
        .gap(px(6.))
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(rgba_a(0xfffdf9, 0.55))
        .border_1()
        .border_color(rgba_a(0xa54637, 0.22))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xfbede9)).border_color(rgba_a(0xa54637, 0.36)));
    if let Some(icon) = icon {
        el = el.child(Icon::new(icon).size(px(15.)).text_color(rgb(DANGER)));
    }
    el.child(
        div()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(16.))
            .text_color(rgb(DANGER))
            .child(label.into()),
    )
    .on_click(on_click)
}

fn btn_mini(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = h_flex()
        .id(id)
        .h(px(32.))
        .px(px(9.))
        .gap(px(4.))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(rgb(PANEL_STRONG))
        .border_1()
        .border_color(rgb(LINE))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xfffaf6)).border_color(rgb(0xd5b6a8)));
    if let Some(icon) = icon {
        el = el.child(Icon::new(icon).size(px(13.)).text_color(rgb(INK_SOFT)));
    }
    el.child(
        div()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(14.))
            .text_color(rgb(INK_SOFT))
            .child(label.into()),
    )
    .on_click(on_click)
}

fn text_button(
    id: &'static str,
    label: &'static str,
    icon: Option<IconName>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = h_flex()
        .id(id)
        .gap(px(4.))
        .items_center()
        .px(px(4.))
        .py(px(2.))
        .rounded(px(5.))
        .cursor_pointer()
        .when(disabled, |el| el.opacity(0.38))
        .when(!disabled, |el| el.hover(|s| s.bg(rgb(0xf3ebe1))));
    if let Some(icon) = icon {
        el = el.child(Icon::new(icon).size(px(12.)).text_color(rgb(MUTED)));
    }
    el.child(
        div()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .line_height(px(15.))
            .text_color(rgb(MUTED))
            .child(label),
    )
    .on_click(move |ev, w, cx| {
        if !disabled {
            on_click(ev, w, cx);
        }
    })
}

fn icon_button(
    id: &'static str,
    icon: IconName,
    icon_size: f32,
    filled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .size(px(28.))
        .flex_none()
        .rounded(px(6.))
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(filled, |el| {
            el.bg(rgb(0xf2e9de)).hover(|s| s.bg(rgb(0xeaded1)))
        })
        .when(!filled, |el| el.hover(|s| s.bg(rgb(0xf1e8dd))))
        .child(
            Icon::new(icon)
                .size(px(icon_size))
                .text_color(rgb(if filled { INK_SOFT } else { MUTED })),
        )
        .on_click(on_click)
}

fn tool_button(
    id: &'static str,
    icon: IconName,
    label: Option<&'static str>,
    active: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let color = if active {
        rgb(ACCENT_DEEP)
    } else {
        rgb(INK_SOFT)
    };
    let mut el = h_flex()
        .id(id)
        .h(px(30.))
        .when(label.is_none(), |el| el.w(px(30.)))
        .when(label.is_some(), |el| el.px(px(8.)))
        .gap(px(5.))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .cursor_pointer()
        .when(active, |el| el.bg(rgb(ACCENT_WASH)))
        .when(!active, |el| el.hover(|s| s.bg(rgb(0xf3eae0))))
        .when(disabled, |el| el.opacity(0.32))
        .child(Icon::new(icon).size(px(15.)).text_color(if active {
            rgb(ACCENT)
        } else {
            rgb(INK_SOFT)
        }));
    if let Some(label) = label {
        el = el.child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .line_height(px(14.))
                .text_color(color)
                .child(label),
        );
    }
    el.on_click(move |ev, w, cx| {
        if !disabled {
            on_click(ev, w, cx);
        }
    })
}

fn quick_button(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    v_flex()
        .id(id)
        .flex_1()
        .h(px(49.))
        .items_center()
        .justify_center()
        .gap(px(4.))
        .rounded(px(10.))
        .border_1()
        .border_color(if active { rgb(0xd9b3a4) } else { rgb(LINE) })
        .bg(if active {
            rgb(ACCENT_WASH)
        } else {
            rgb(PANEL_STRONG)
        })
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xfffaf6)).border_color(rgb(0xd1b9a9)))
        .child(Icon::new(icon).size(px(15.)).text_color(if active {
            rgb(ACCENT)
        } else {
            rgb(0x8c7668)
        }))
        .child(
            div()
                .text_size(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .line_height(px(12.))
                .text_color(if active {
                    rgb(ACCENT_DEEP)
                } else {
                    rgb(INK_SOFT)
                })
                .child(label),
        )
        .on_click(on_click)
}

fn layer_button(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = v_flex()
        .id(id)
        .flex_1()
        .h(px(47.))
        .items_center()
        .justify_center()
        .gap(px(4.))
        .rounded(px(10.))
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(PANEL_STRONG))
        .cursor_pointer()
        .when(!disabled, |el| {
            el.hover(|s| s.bg(rgb(0xfffaf6)).border_color(rgb(0xd1b9a9)))
        })
        .when(disabled, |el| el.opacity(0.35))
        .child(Icon::new(icon).size(px(15.)).text_color(rgb(0x8c7668)))
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .line_height(px(13.))
                .text_color(rgb(INK_SOFT))
                .child(label),
        );
    el = el.on_click(move |ev, w, cx| {
        if !disabled {
            on_click(ev, w, cx);
        }
    });
    el
}

impl Render for CollageApp {
    #[allow(refining_impl_trait)]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.prepare_frame(window, cx);
        let topbar = self.topbar(cx);
        let left = self.left_panel(cx);
        let stage = self.stage(cx);
        let right = self.right_panel(cx);
        let has_export = self.export.is_some();
        let has_print = self.print.is_some();
        let modal = self.export_modal(window, cx);
        let print_modal = self.print_modal(window, cx);
        let toasts = self.toasts();

        div()
            .id("root")
            .relative()
            .size_full()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .text_size(px(13.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(
                cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key_down(ev, window, cx)),
            )
            .on_key_up(
                cx.listener(|this, ev: &KeyUpEvent, window, cx| this.on_key_up(ev, window, cx)),
            )
            .on_drop(cx.listener(|this, path: &PathBuf, _window, cx| {
                if !this.importing && !this.modal_open() {
                    this.start_import(vec![path.clone()], false, cx);
                }
            }))
            .child(topbar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .child(left)
                    .child(stage)
                    .child(right),
            )
            .when(has_export, |el| el.child(modal))
            .when(has_print, |el| el.child(print_modal))
            .child(toasts)
    }
}

fn slider_unit(kind: SliderKind) -> &'static str {
    match kind {
        SliderKind::Scale | SliderKind::CropZoom => "%",
        SliderKind::Rot | SliderKind::BatchRot => "°",
        _ => "px",
    }
}

struct PhotoDragPreview {
    thumb: Arc<RenderImage>,
}

impl Render for PhotoDragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(PHOTO_CARD_W))
            .h(px(PHOTO_CARD_H))
            .rounded(px(11.))
            .overflow_hidden()
            .border(px(2.))
            .border_color(rgb(ACCENT))
            .shadow_lg()
            .opacity(0.92)
            .child(
                img(self.thumb.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
    }
}
