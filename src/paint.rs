use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::RenderImage;
use image::{
    ExtendedColorType, ImageEncoder, RgbaImage,
    codecs::jpeg::{JpegEncoder, PixelDensity},
    codecs::png::PngEncoder,
};
use tiny_skia::*;

use crate::model::{
    CORNERS, DocCanvas, FRAME_HANDLES, InsertRect, Item, ROT_OFFSET, Style, crop_tile_rect,
};

pub const ACCENT: (u8, u8, u8) = (174, 90, 71);
const SHADOW_PAD: f32 = 60.0;

/// Frame artwork with its compositing behavior. Cutout frames carry their own transparent
/// opening and are layered over the photos as-is; opaque frames act as a mat window, masking
/// the photos to the insert rect.
#[derive(Clone)]
pub struct FrameArt {
    pub pixmap: Arc<Pixmap>,
    pub cutout: bool,
}

fn color(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba8(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

pub fn premultiply_rgba(img: &RgbaImage) -> Pixmap {
    let (w, h) = img.dimensions();
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for px in img.pixels() {
        let [r, g, b, a] = px.0;
        if a == 255 {
            data.extend_from_slice(&[r, g, b, 255]);
        } else if a == 0 {
            data.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let af = a as f32 / 255.0;
            data.extend_from_slice(&[
                (r as f32 * af).round() as u8,
                (g as f32 * af).round() as u8,
                (b as f32 * af).round() as u8,
                a,
            ]);
        }
    }
    Pixmap::from_vec(data, IntSize::from_wh(w, h).unwrap()).unwrap()
}

/// 16-bit fixed-point bilinear tap positions for mapping `src_len` onto `dst_len`.
fn lerp_taps(src_len: usize, dst_len: usize) -> Vec<(usize, usize, u32)> {
    let mut taps = Vec::with_capacity(dst_len);
    let scale = dst_len as f32 / src_len.max(1) as f32;
    let last = src_len.saturating_sub(1) as f32;
    for i in 0..dst_len {
        let p = ((i as f32 + 0.5) / scale - 0.5).clamp(0.0, last);
        let i0 = p.floor() as usize;
        let i1 = (i0 + 1).min(src_len.saturating_sub(1));
        let w = ((p - i0 as f32) * 65536.0).round() as u32;
        taps.push((i0, i1, w));
    }
    taps
}

/// Separable bilinear resize on premultiplied RGBA, matching pixel-center sampling.
fn draw_scaled(src: &Pixmap, tw: u32, th: u32) -> Pixmap {
    let tw = tw.max(1) as usize;
    let th = th.max(1) as usize;
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let sdata = src.data();
    let xt = lerp_taps(sw, tw);
    let mut tmp = vec![0u8; tw * sh * 4];
    for y in 0..sh {
        let srow = &sdata[y * sw * 4..(y + 1) * sw * 4];
        let trow = &mut tmp[y * tw * 4..(y + 1) * tw * 4];
        for (x, &(i0, i1, f)) in xt.iter().enumerate() {
            let p0 = &srow[i0 * 4..i0 * 4 + 4];
            let p1 = &srow[i1 * 4..i1 * 4 + 4];
            let o = x * 4;
            let g = 65536 - f;
            for c in 0..4 {
                let v = p0[c] as u32 * g + p1[c] as u32 * f;
                trow[o + c] = ((v + 32768) >> 16) as u8;
            }
        }
    }
    let mut dst = Pixmap::new(tw as u32, th as u32).unwrap();
    let ddata = dst.data_mut();
    let yt = lerp_taps(sh, th);
    let row = tw * 4;
    for (y, &(j0, j1, f)) in yt.iter().enumerate() {
        let r0 = &tmp[j0 * row..(j0 + 1) * row];
        let r1 = &tmp[j1 * row..(j1 + 1) * row];
        let drow = &mut ddata[y * row..(y + 1) * row];
        let g = 65536 - f;
        for i in 0..row {
            let v = r0[i] as u32 * g + r1[i] as u32 * f;
            drow[i] = ((v + 32768) >> 16) as u8;
        }
    }
    dst
}

/// Fills a rect with opaque white (premultiplied RGBA 0xFFFFFFFF).
fn fill_rect_white(canvas: &mut Pixmap, x: i32, y: i32, w: u32, h: u32) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let xs = x.max(0);
    let xe = (x + w as i32).min(cw);
    let ys = y.max(0);
    let ye = (y + h as i32).min(ch);
    if xs >= xe || ys >= ye {
        return;
    }
    let stride = cw as usize * 4;
    let data = canvas.data_mut();
    for gy in ys..ye {
        let start = gy as usize * stride + xs as usize * 4;
        data[start..start + (xe - xs) as usize * 4].fill(0xFF);
    }
}

/// Source-over blit of a premultiplied pixmap at an integer offset.
fn blit_premul_src_over(canvas: &mut Pixmap, src: &Pixmap, dx: i32, dy: i32) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let xs = dx.max(0);
    let xe = (dx + src.width() as i32).min(cw);
    let ys = dy.max(0);
    let ye = (dy + src.height() as i32).min(ch);
    if xs >= xe || ys >= ye {
        return;
    }
    let count = (xe - xs) as usize;
    let sstride = src.width() as usize * 4;
    let cstride = cw as usize * 4;
    let sdata = src.data();
    let ddata = canvas.data_mut();
    for gy in ys..ye {
        let sy = (gy - dy) as usize;
        let sx0 = (xs - dx) as usize;
        let srow = &sdata[sy * sstride + sx0 * 4..sy * sstride + (sx0 + count) * 4];
        let doff = gy as usize * cstride + xs as usize * 4;
        let drow = &mut ddata[doff..doff + count * 4];
        for (sp, dp) in srow.chunks_exact(4).zip(drow.chunks_exact_mut(4)) {
            let a = sp[3] as u32;
            if a == 255 {
                dp.copy_from_slice(sp);
            } else if a != 0 {
                let inv = 255 - a;
                for c in 0..3 {
                    let v = sp[c] as u32 + (dp[c] as u32 * inv + 127) / 255;
                    dp[c] = v.min(255) as u8;
                }
                let v = a + (dp[3] as u32 * inv + 127) / 255;
                dp[3] = v.min(255) as u8;
            }
        }
    }
}

/// Resize with progressive halving so large downscales stay smooth.
pub fn resize_pixmap(src: &Pixmap, tw: u32, th: u32) -> Pixmap {
    let tw = tw.max(1);
    let th = th.max(1);
    let mut cur: Option<Pixmap> = None;
    let mut cw = src.width();
    let mut ch = src.height();
    while cw > tw * 2 || ch > th * 2 {
        let sw = (cw / 2).max(tw);
        let sh = (ch / 2).max(th);
        let next = draw_scaled(cur.as_ref().unwrap_or(src), sw, sh);
        cur = Some(next);
        cw = sw;
        ch = sh;
    }
    draw_scaled(cur.as_ref().unwrap_or(src), tw, th)
}

pub fn round_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    let r = radius.max(0.0).min(w.abs() / 2.0).min(h.abs() / 2.0);
    let mut pb = PathBuilder::new();
    if r <= 0.0 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
    } else {
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.quad_to(x + w, y, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.quad_to(x + w, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.quad_to(x, y + h, x, y + h - r);
        pb.line_to(x, y + r);
        pb.quad_to(x, y, x + r, y);
    }
    pb.finish()
}

fn inside_round_rect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    if px < x || py < y || px > x + w || py > y + h {
        return false;
    }
    let r = r.min(w / 2.0).min(h / 2.0);
    let ix = px.max(x + r).min(x + w - r);
    let iy = py.max(y + r).min(y + h - r);
    let dx = px - ix;
    let dy = py - iy;
    dx * dx + dy * dy <= r * r
}

fn box_blur(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let div = (radius * 2 + 1) as f32;
    let mut tmp = vec![0f32; w * h];
    let mut out = vec![0f32; w * h];
    let mut prefix = vec![0f32; w.max(h) + 1];
    for y in 0..h {
        prefix[0] = 0.0;
        for x in 0..w {
            prefix[x + 1] = prefix[x] + src[y * w + x];
        }
        for x in 0..w {
            let l = x.saturating_sub(radius);
            let r = (x + radius + 1).min(w);
            tmp[y * w + x] = (prefix[r] - prefix[l]) / div;
        }
    }
    for x in 0..w {
        prefix[0] = 0.0;
        for y in 0..h {
            prefix[y + 1] = prefix[y] + tmp[y * w + x];
        }
        for y in 0..h {
            let l = y.saturating_sub(radius);
            let r = (y + radius + 1).min(h);
            out[y * w + x] = (prefix[r] - prefix[l]) / div;
        }
    }
    out
}

/// Soft drop shadow (rgba(74,46,28,0.28), blur 30, offset-y 13) rasterized at 1/4 scale then blurred.
fn make_soft_shadow(
    wpx: u32,
    hpx: u32,
    rpx: f32,
    pad: u32,
    sigma_px: f32,
    dy_px: f32,
    rgb: (f32, f32, f32),
    alpha: f32,
) -> Pixmap {
    let (small, tw, th) = soft_shadow_small(wpx, hpx, rpx, pad, sigma_px, dy_px, rgb, alpha);
    draw_scaled(&small, tw, th)
}

/// Quarter-resolution blurred shadow plate plus its full target size.
fn soft_shadow_small(
    wpx: u32,
    hpx: u32,
    rpx: f32,
    pad: u32,
    sigma_px: f32,
    dy_px: f32,
    rgb: (f32, f32, f32),
    alpha: f32,
) -> (Pixmap, u32, u32) {
    let tw = wpx + pad * 2;
    let th = hpx + pad * 2;
    let k = 4usize;
    let mw = ((tw as usize) + k - 1) / k;
    let mh = ((th as usize) + k - 1) / k;
    let mut alpha_buf = vec![0f32; mw * mh];
    let fk = k as f32;
    let rx = wpx as f32 / fk;
    let ry = hpx as f32 / fk;
    let rr = rpx / fk;
    let ox = pad as f32 / fk;
    let oy = ox + dy_px / fk;
    for y in 0..mh {
        for x in 0..mw {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            if inside_round_rect(px, py, ox, oy, rx, ry, rr) {
                alpha_buf[y * mw + x] = 1.0;
            }
        }
    }
    let sigma = sigma_px / fk;
    let r = ((sigma / 1.15).round() as usize).max(1);
    for _ in 0..3 {
        alpha_buf = box_blur(&alpha_buf, mw, mh, r);
    }
    let (cr, cg, cb) = rgb;
    let mut data = vec![0u8; mw * mh * 4];
    for (i, a) in alpha_buf.iter().enumerate() {
        let a = a.clamp(0.0, 1.0) * alpha;
        data[i * 4] = (cr * a * 255.0).round() as u8;
        data[i * 4 + 1] = (cg * a * 255.0).round() as u8;
        data[i * 4 + 2] = (cb * a * 255.0).round() as u8;
        data[i * 4 + 3] = (a * 255.0).round() as u8;
    }
    let small = Pixmap::from_vec(data, IntSize::from_wh(mw as u32, mh as u32).unwrap()).unwrap();
    (small, tw, th)
}

/// Soft drop shadow (rgba(74,46,28,0.28), blur 30, offset-y 13) rasterized at 1/4 scale then blurred.
fn make_shadow(wpx: u32, hpx: u32, rpx: f32, pad: u32, ppu: f32) -> Pixmap {
    make_soft_shadow(
        wpx,
        hpx,
        rpx,
        pad,
        15.0 * ppu,
        13.0 * ppu,
        (74.0 / 255.0, 46.0 / 255.0, 28.0 / 255.0),
        0.28,
    )
}

struct Tile {
    pixmap: Pixmap,
    offset_x_px: f32,
    offset_y_px: f32,
}

struct TileCacheEntry {
    params: u64,
    pixels: usize,
    used: u64,
    tile: Arc<Tile>,
}

#[derive(Default)]
struct TileCache {
    tick: u64,
    total_pixels: usize,
    entries: HashMap<u64, TileCacheEntry>,
}

const TILE_CACHE_MAX_PIXELS: usize = 16_000_000;
const TILE_CACHE_MAX_ENTRIES: usize = 64;

fn tile_cache() -> &'static Mutex<TileCache> {
    static CACHE: OnceLock<Mutex<TileCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(TileCache::default()))
}

fn tile_params(photo: &Pixmap, w: f32, h: f32, style: &Style, ppu: f32) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    macro_rules! mix {
        ($v:expr) => {{
            hash ^= $v as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }};
    }
    let data = photo.data();
    let step = (data.len() / 256).max(1);
    let mut i = 0;
    while i < data.len() {
        mix!(data[i]);
        i += step;
    }
    mix!(photo.width());
    mix!(photo.height());
    mix!(data.len());
    mix!(w.abs().to_bits());
    mix!(h.abs().to_bits());
    mix!(ppu.to_bits());
    mix!(style.radius.to_bits());
    mix!(style.border.to_bits());
    mix!(style.shadow);
    mix!(style.flip_x);
    mix!(style.flip_y);
    mix!(style.crop_zoom_eff().to_bits());
    mix!(style.crop_x_eff().to_bits());
    mix!(style.crop_y_eff().to_bits());
    hash
}

/// Rasterizes a photo tile, reusing the last tile when only its position/rotation changed.
/// `cache_id` identifies a photo for its whole lifetime; 0 falls back to the buffer address.
fn build_tile(
    photo: &Pixmap,
    cache_id: u64,
    w: f32,
    h: f32,
    style: &Style,
    ppu: f32,
    preshrink: bool,
) -> Arc<Tile> {
    if preshrink {
        return Arc::new(rasterize_tile(photo, w, h, style, ppu, preshrink));
    }
    let key = if cache_id == 0 {
        photo as *const Pixmap as usize as u64
    } else {
        cache_id
    };
    let params = tile_params(photo, w, h, style, ppu);
    {
        let mut cache = tile_cache().lock().unwrap_or_else(|e| e.into_inner());
        cache.tick = cache.tick.wrapping_add(1);
        let tick = cache.tick;
        if let Some(entry) = cache.entries.get_mut(&key) {
            if entry.params == params {
                entry.used = tick;
                return Arc::clone(&entry.tile);
            }
        }
    }
    let tile = Arc::new(rasterize_tile(photo, w, h, style, ppu, preshrink));
    let pixels = (tile.pixmap.width() as usize) * (tile.pixmap.height() as usize);
    let mut cache = tile_cache().lock().unwrap_or_else(|e| e.into_inner());
    cache.tick = cache.tick.wrapping_add(1);
    let tick = cache.tick;
    if let Some(old) = cache.entries.insert(
        key,
        TileCacheEntry {
            params,
            pixels,
            used: tick,
            tile: Arc::clone(&tile),
        },
    ) {
        cache.total_pixels = cache.total_pixels.saturating_sub(old.pixels);
    }
    cache.total_pixels += pixels;
    while cache.entries.len() > TILE_CACHE_MAX_ENTRIES || cache.total_pixels > TILE_CACHE_MAX_PIXELS
    {
        let Some(old_key) = cache
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.used)
            .map(|(key, _)| *key)
        else {
            break;
        };
        if let Some(old) = cache.entries.remove(&old_key) {
            cache.total_pixels = cache.total_pixels.saturating_sub(old.pixels);
        }
    }
    tile
}

/// Bakes cover-crop, flip, rounded corners, border and shadow into a small tile.
fn rasterize_tile(
    photo: &Pixmap,
    w: f32,
    h: f32,
    style: &Style,
    ppu: f32,
    preshrink: bool,
) -> Tile {
    let wpx = ((w.abs() * ppu).round() as u32).max(1);
    let hpx = ((h.abs() * ppu).round() as u32).max(1);
    let radius = style.radius.max(0.0).min(w.abs() / 2.0).min(h.abs() / 2.0);
    let rrpx = radius * ppu;
    let bw = if style.border > 0.0 {
        style.border.min(w.abs().min(h.abs()) * 0.18) * ppu
    } else {
        0.0
    };
    let pad = if style.shadow {
        (SHADOW_PAD * ppu).ceil() as u32
    } else {
        0
    };
    let tw = wpx + pad * 2;
    let th = hpx + pad * 2;
    let mut tile = Pixmap::new(tw, th).unwrap();
    if style.shadow {
        let shadow = make_shadow(wpx, hpx, rrpx, pad, ppu);
        tile.draw_pixmap(
            0,
            0,
            shadow.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    let mut scratch = Pixmap::new(wpx, hpx).unwrap();
    let nw = photo.width() as f32;
    let nh = photo.height() as f32;
    if nw > 0.0 && nh > 0.0 {
        let zoom = style.crop_zoom_eff();
        let cover0 = (wpx as f32 / nw).max(hpx as f32 / nh) * zoom;
        let pre = if preshrink && cover0 < 0.5 {
            let pw = ((nw * cover0 * 2.0).ceil() as u32).max(wpx * 2);
            let ph = ((nh * cover0 * 2.0).ceil() as u32).max(hpx * 2);
            Some(resize_pixmap(photo, pw, ph))
        } else {
            None
        };
        let src = pre.as_ref().unwrap_or(photo);
        let nw = src.width() as f32;
        let nh = src.height() as f32;
        let cover = (wpx as f32 / nw).max(hpx as f32 / nh) * zoom;
        let (dw, dh, dx, dy) = crop_tile_rect(nw, nh, wpx as f32, hpx as f32, style);
        let fx = if style.flip_x { -1.0 } else { 1.0 };
        let fy = if style.flip_y { -1.0 } else { 1.0 };
        let tx = dx + if fx < 0.0 { dw } else { 0.0 };
        let ty = dy + if fy < 0.0 { dh } else { 0.0 };
        let ts = Transform::from_row(fx * cover, 0.0, 0.0, fy * cover, tx, ty);
        scratch.draw_pixmap(
            0,
            0,
            src.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..Default::default()
            },
            ts,
            None,
        );
    }
    if radius > 0.0 {
        if let Some(path) = round_rect_path(0.0, 0.0, wpx as f32, hpx as f32, rrpx) {
            if let Some(mut mask) = Mask::new(wpx, hpx) {
                mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
                scratch.apply_mask(&mask);
            }
        }
    }
    if bw > 0.0 {
        let inset = bw / 2.0;
        if let Some(path) = round_rect_path(
            inset,
            inset,
            wpx as f32 - bw,
            hpx as f32 - bw,
            (rrpx - inset).max(0.0),
        ) {
            let stroke = Stroke {
                width: bw,
                ..Default::default()
            };
            scratch.stroke_path(
                &path,
                &paint(color(255, 253, 248, 1.0)),
                &stroke,
                Transform::identity(),
                None,
            );
        }
    }
    tile.draw_pixmap(
        pad as i32,
        pad as i32,
        scratch.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    Tile {
        pixmap: tile,
        offset_x_px: pad as f32 + wpx as f32 / 2.0,
        offset_y_px: pad as f32 + hpx as f32 / 2.0,
    }
}

/// Draws one photo (already tiled) into `canvas`, with the document origin at `origin` px.
fn draw_photo(
    canvas: &mut Pixmap,
    photo: &Pixmap,
    cache_id: u64,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rot: f32,
    style: &Style,
    ppu: f32,
    origin: (f32, f32),
    mask: Option<&Mask>,
    preshrink: bool,
) {
    if w.abs() < 0.01 || h.abs() < 0.01 {
        return;
    }
    let tile = build_tile(photo, cache_id, w, h, style, ppu, preshrink);
    let rad = rot.to_radians();
    let (sin, cos) = rad.sin_cos();
    let cx = origin.0 + x * ppu;
    let cy = origin.1 + y * ppu;
    let ox = -tile.offset_x_px;
    let oy = -tile.offset_y_px;
    let tx = cx + cos * ox - sin * oy;
    let ty = cy + sin * ox + cos * oy;
    let ts = Transform::from_row(cos, sin, -sin, cos, tx, ty);
    canvas.draw_pixmap(
        0,
        0,
        tile.pixmap.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        },
        ts,
        mask,
    );
}

/// A photo placed on the document, in canvas-native units.
pub struct PlacedPhoto<'a> {
    pub photo: &'a Pixmap,
    pub cache_id: u64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rot: f32,
    pub style: Style,
}

fn insert_mask(doc_w: u32, doc_h: u32, ppu: f32, insert: InsertRect) -> Option<Mask> {
    let mut mask = Mask::new(doc_w, doc_h)?;
    let path = round_rect_path(insert.x, insert.y, insert.w, insert.h, 0.0)?;
    mask.fill_path(
        &path,
        FillRule::Winding,
        false,
        Transform::from_scale(ppu, ppu),
    );
    Some(mask)
}

fn outside_insert_mask(
    doc_w: u32,
    doc_h: u32,
    ppu: f32,
    insert: InsertRect,
    page: DocCanvas,
) -> Option<Mask> {
    let mut mask = Mask::new(doc_w, doc_h)?;
    let mut pb = PathBuilder::new();
    pb.push_rect(Rect::from_xywh(0.0, 0.0, page.w, page.h)?);
    if let Some(inner) = Rect::from_xywh(insert.x, insert.y, insert.w, insert.h) {
        pb.push_rect(inner);
    }
    let path = pb.finish()?;
    mask.fill_path(
        &path,
        FillRule::EvenOdd,
        true,
        Transform::from_scale(ppu, ppu),
    );
    Some(mask)
}

/// Flat document render used for export, batch preview and thumbnails.
pub fn render_document(
    unit: f32,
    page: DocCanvas,
    frame: Option<&FrameArt>,
    photos: &[PlacedPhoto<'_>],
    clip_to_frame: bool,
    insert: InsertRect,
) -> Pixmap {
    let (w, h) = page.pixel_size(unit);
    let mut canvas = Pixmap::new(w, h).unwrap();
    canvas.fill(color(255, 255, 255, 1.0));
    if let Some(frame) = frame {
        if frame.cutout || !clip_to_frame {
            canvas.draw_pixmap(
                0,
                0,
                (*frame.pixmap).as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    let mask = if clip_to_frame {
        insert_mask(w, h, unit, insert)
    } else {
        None
    };
    for p in photos {
        draw_photo(
            &mut canvas,
            p.photo,
            0,
            p.x,
            p.y,
            p.w,
            p.h,
            p.rot,
            &p.style,
            unit,
            (0.0, 0.0),
            mask.as_ref(),
            true,
        );
    }
    if clip_to_frame {
        if let Some(frame) = frame {
            if frame.cutout {
                if !photos.is_empty() {
                    canvas.draw_pixmap(
                        0,
                        0,
                        (*frame.pixmap).as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    );
                }
            } else if let Some(outer) = outside_insert_mask(w, h, unit, insert, page) {
                canvas.draw_pixmap(
                    0,
                    0,
                    (*frame.pixmap).as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    Some(&outer),
                );
            }
        }
    }
    canvas
}

/// Scales frame artwork onto a canvas-sized pixmap. Artwork matching the canvas aspect is
/// stretched to fill; other aspect ratios are uniformly scaled and centered (transparent padding).
pub fn scale_frame(frame: &Pixmap, w: u32, h: u32) -> Pixmap {
    let w = w.max(1);
    let h = h.max(1);
    if frame.width() == w && frame.height() == h {
        return frame.clone();
    }
    let fw = frame.width() as f32;
    let fh = frame.height() as f32;
    let target_aspect = w as f32 / h as f32;
    let src_aspect = fw / fh.max(1.0);
    if fw <= 0.0 || fh <= 0.0 || (src_aspect - target_aspect).abs() <= target_aspect * 0.012 {
        return draw_scaled(frame, w, h);
    }
    let scale = (w as f32 / fw).min(h as f32 / fh);
    let dw = ((fw * scale).round() as u32).clamp(1, w);
    let dh = ((fh * scale).round() as u32).clamp(1, h);
    let scaled = resize_pixmap(frame, dw, dh);
    let mut out = Pixmap::new(w, h).unwrap();
    out.draw_pixmap(
        ((w - dw) / 2) as i32,
        ((h - dh) / 2) as i32,
        scaled.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    out
}

/// 96×142 preview card for a frame artwork, composited over white.
pub fn frame_thumb_pixmap(frame: &Pixmap, tw: u32, th: u32) -> Pixmap {
    let tw = tw.max(1);
    let th = th.max(1);
    let mut canvas = Pixmap::new(tw, th).unwrap();
    canvas.fill(color(255, 255, 255, 1.0));
    let scaled = scale_frame(frame, tw, th);
    canvas.draw_pixmap(
        0,
        0,
        scaled.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    canvas
}

#[derive(Clone, Debug)]
pub struct OverlayState<'a> {
    pub show_guides: bool,
    pub selected: Option<&'a Item>,
    pub hover: Option<&'a Item>,
    pub active_corner: Option<usize>,
    pub rotating: bool,
    pub guide_v: Option<f32>,
    pub guide_h: Option<f32>,
    pub quiet: bool,
    pub crop_mode: bool,
    pub insert: InsertRect,
}

fn stroke(
    canvas: &mut Pixmap,
    path: &Path,
    c: Color,
    width: f32,
    transform: Transform,
    dash: Option<Vec<f32>>,
) {
    let dash = dash.and_then(|d| StrokeDash::new(d, 0.0));
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        dash,
        ..Default::default()
    };
    canvas.stroke_path(path, &paint(c), &stroke, transform, None);
}

fn fill(canvas: &mut Pixmap, path: &Path, c: Color, transform: Transform) {
    canvas.fill_path(path, &paint(c), FillRule::Winding, transform, None);
}

/// Draws the editing overlay (guides, selection frame, handles) in shell pixel space.
pub fn paint_overlay(
    canvas: &mut Pixmap,
    origin_x: f32,
    origin_y: f32,
    unit: f32,
    dpr: f32,
    ov: &OverlayState<'_>,
) {
    let accent = color(ACCENT.0, ACCENT.1, ACCENT.2, 1.0);
    let light = color(255, 252, 247, 0.9);

    if ov.show_guides && !ov.quiet {
        if let Some(path) = round_rect_path(
            origin_x + ov.insert.x * unit + 0.5 * dpr,
            origin_y + ov.insert.y * unit + 0.5 * dpr,
            ov.insert.w * unit - 1.0 * dpr,
            ov.insert.h * unit - 1.0 * dpr,
            0.0,
        ) {
            stroke(
                canvas,
                &path,
                color(ACCENT.0, ACCENT.1, ACCENT.2, 0.56),
                1.0 * dpr,
                Transform::identity(),
                Some(vec![4.0 * dpr, 4.0 * dpr]),
            );
        }
    }

    if ov.quiet {
        return;
    }

    if let Some(hit) = ov.hover {
        if ov.selected.map_or(true, |s| s.id != hit.id) {
            let cx = origin_x + hit.x * unit;
            let cy = origin_y + hit.y * unit;
            let rad = hit.rot.to_radians();
            let (sin, cos) = rad.sin_cos();
            let ts = Transform::from_row(cos, sin, -sin, cos, cx, cy);
            if let Some(path) = round_rect_path(
                -hit.w / 2.0 * unit,
                -hit.h / 2.0 * unit,
                hit.w * unit,
                hit.h * unit,
                0.0,
            ) {
                stroke(
                    canvas,
                    &path,
                    color(ACCENT.0, ACCENT.1, ACCENT.2, 0.6),
                    1.2 * dpr,
                    ts,
                    Some(vec![5.0 * dpr, 4.0 * dpr]),
                );
            }
        }
    }

    if let Some(sel) = ov.selected {
        let cx = origin_x + sel.x * unit;
        let cy = origin_y + sel.y * unit;
        let rad = sel.rot.to_radians();
        let (sin, cos) = rad.sin_cos();
        let rot = Transform::from_row(cos, sin, -sin, cos, cx, cy);
        let hw = (sel.w / 2.0) * unit;
        let hh = (sel.h / 2.0) * unit;

        if ov.crop_mode {
            let grid = color(255, 252, 247, 0.46);
            for t in [1.0f32 / 3.0, 2.0 / 3.0] {
                let gx = -hw + hw * 2.0 * t;
                let mut pb = PathBuilder::new();
                pb.move_to(gx, -hh);
                pb.line_to(gx, hh);
                if let Some(path) = pb.finish() {
                    stroke(canvas, &path, grid, 1.0 * dpr, rot, None);
                }
                let gy = -hh + hh * 2.0 * t;
                let mut pb = PathBuilder::new();
                pb.move_to(-hw, gy);
                pb.line_to(hw, gy);
                if let Some(path) = pb.finish() {
                    stroke(canvas, &path, grid, 1.0 * dpr, rot, None);
                }
            }
        }

        if let Some(path) = round_rect_path(-hw, -hh, hw * 2.0, hh * 2.0, 0.0) {
            stroke(canvas, &path, light, 3.6 * dpr, rot, None);
            stroke(canvas, &path, accent, 1.5 * dpr, rot, None);
        }

        if !ov.crop_mode {
            let knob_y = -hh - ROT_OFFSET * dpr;
            let mut pb = PathBuilder::new();
            pb.move_to(0.0, -hh);
            pb.line_to(0.0, knob_y + 6.0 * dpr);
            if let Some(path) = pb.finish() {
                stroke(canvas, &path, light, 3.2 * dpr, rot, None);
                stroke(canvas, &path, accent, 1.3 * dpr, rot, None);
            }
        }

        for (i, corner) in CORNERS.iter().enumerate() {
            let cxp = corner[0] * hw;
            let cyp = corner[1] * hh;
            let hs = 4.8 * dpr;
            if let Some(shadow_path) = round_rect_path(
                cxp - hs,
                cyp - hs + 1.0 * dpr,
                hs * 2.0,
                hs * 2.0,
                2.4 * dpr,
            ) {
                fill(canvas, &shadow_path, color(40, 24, 14, 0.2), rot);
            }
            if let Some(path) = round_rect_path(cxp - hs, cyp - hs, hs * 2.0, hs * 2.0, 2.4 * dpr) {
                let active = ov.active_corner == Some(i);
                let c = if active || ov.crop_mode {
                    accent
                } else {
                    color(255, 253, 249, 1.0)
                };
                fill(canvas, &path, c, rot);
                let edge = if ov.crop_mode {
                    color(255, 252, 247, 0.92)
                } else {
                    accent
                };
                stroke(canvas, &path, edge, 1.6 * dpr, rot, None);
            }
        }

        if ov.crop_mode {
            return;
        }

        let knob_y = -hh - ROT_OFFSET * dpr;
        let kr = 7.4 * dpr;
        let mut pb = PathBuilder::new();
        pb.push_circle(0.0, knob_y, kr);
        if let Some(path) = pb.finish() {
            let mut p2 = PathBuilder::new();
            p2.push_circle(0.0, knob_y + 1.2 * dpr, kr);
            if let Some(sp) = p2.finish() {
                fill(canvas, &sp, color(40, 24, 14, 0.16), rot);
            }
            fill(
                canvas,
                &path,
                if ov.rotating {
                    accent
                } else {
                    color(255, 253, 249, 1.0)
                },
                rot,
            );
            stroke(canvas, &path, accent, 1.8 * dpr, rot, None);
        }
        let mut pb = PathBuilder::new();
        pb.push_circle(0.0, knob_y, 2.3 * dpr);
        if let Some(path) = pb.finish() {
            fill(
                canvas,
                &path,
                if ov.rotating {
                    color(255, 253, 249, 1.0)
                } else {
                    accent
                },
                rot,
            );
        }
    }

    let line_light = color(255, 252, 247, 0.82);
    let accent_line = color(ACCENT.0, ACCENT.1, ACCENT.2, 0.95);
    if let Some(gx) = ov.guide_v {
        let p = origin_x + gx * unit;
        let mut pb = PathBuilder::new();
        pb.move_to(p, origin_y + ov.insert.y * unit);
        pb.line_to(p, origin_y + ov.insert.bottom() * unit);
        if let Some(path) = pb.finish() {
            stroke(
                canvas,
                &path,
                line_light,
                3.5 * dpr,
                Transform::identity(),
                None,
            );
            stroke(
                canvas,
                &path,
                accent_line,
                1.2 * dpr,
                Transform::identity(),
                None,
            );
        }
    }
    if let Some(gy) = ov.guide_h {
        let p = origin_y + gy * unit;
        let mut pb = PathBuilder::new();
        pb.move_to(origin_x + ov.insert.x * unit, p);
        pb.line_to(origin_x + ov.insert.right() * unit, p);
        if let Some(path) = pb.finish() {
            stroke(
                canvas,
                &path,
                line_light,
                3.5 * dpr,
                Transform::identity(),
                None,
            );
            stroke(
                canvas,
                &path,
                accent_line,
                1.2 * dpr,
                Transform::identity(),
                None,
            );
        }
    }
}

/// Draws the frame-insert editing overlay: dimmed outside, border, thirds grid and 8 handles.
pub fn paint_insert_editor(
    canvas: &mut Pixmap,
    origin_x: f32,
    origin_y: f32,
    unit: f32,
    dpr: f32,
    page: DocCanvas,
    rect: InsertRect,
    active_handle: Option<usize>,
    hover_handle: Option<usize>,
) {
    let accent = color(ACCENT.0, ACCENT.1, ACCENT.2, 1.0);
    let canvas_x = origin_x;
    let canvas_y = origin_y;
    let canvas_w = page.w * unit;
    let canvas_h = page.h * unit;
    let rx = origin_x + rect.x * unit;
    let ry = origin_y + rect.y * unit;
    let rw = rect.w * unit;
    let rh = rect.h * unit;

    let mut pb = PathBuilder::new();
    let mut push = |x: f32, y: f32, w: f32, h: f32| {
        if w > 0.01 && h > 0.01 {
            if let Some(r) = Rect::from_xywh(x, y, w, h) {
                pb.push_rect(r);
            }
        }
    };
    push(canvas_x, canvas_y, canvas_w, ry - canvas_y);
    push(canvas_x, ry + rh, canvas_w, canvas_y + canvas_h - (ry + rh));
    push(canvas_x, ry, rx - canvas_x, rh);
    push(rx + rw, ry, canvas_x + canvas_w - (rx + rw), rh);
    if let Some(path) = pb.finish() {
        fill(
            canvas,
            &path,
            color(44, 30, 22, 0.46),
            Transform::identity(),
        );
    }

    let grid = color(255, 252, 247, 0.4);
    for t in [1.0f32 / 3.0, 2.0 / 3.0] {
        let gx = rx + rw * t;
        let mut pb = PathBuilder::new();
        pb.move_to(gx, ry + 0.5 * dpr);
        pb.line_to(gx, ry + rh - 0.5 * dpr);
        if let Some(path) = pb.finish() {
            stroke(canvas, &path, grid, 1.0 * dpr, Transform::identity(), None);
        }
        let gy = ry + rh * t;
        let mut pb = PathBuilder::new();
        pb.move_to(rx + 0.5 * dpr, gy);
        pb.line_to(rx + rw - 0.5 * dpr, gy);
        if let Some(path) = pb.finish() {
            stroke(canvas, &path, grid, 1.0 * dpr, Transform::identity(), None);
        }
    }

    let light = color(255, 252, 247, 0.92);
    if let Some(path) = round_rect_path(rx, ry, rw, rh, 0.0) {
        stroke(canvas, &path, light, 3.4 * dpr, Transform::identity(), None);
        stroke(
            canvas,
            &path,
            accent,
            1.6 * dpr,
            Transform::identity(),
            None,
        );
    }

    for (i, h) in FRAME_HANDLES.iter().enumerate() {
        let hx = if h[0] < 0.0 {
            rx
        } else if h[0] > 0.0 {
            rx + rw
        } else {
            rx + rw / 2.0
        };
        let hy = if h[1] < 0.0 {
            ry
        } else if h[1] > 0.0 {
            ry + rh
        } else {
            ry + rh / 2.0
        };
        let hs = if i < 4 { 5.0 } else { 4.2 } * dpr;
        if let Some(path) = round_rect_path(hx - hs, hy - hs, hs * 2.0, hs * 2.0, 2.2 * dpr) {
            let hot = active_handle == Some(i) || hover_handle == Some(i);
            fill(
                canvas,
                &path,
                if hot {
                    accent
                } else {
                    color(255, 253, 249, 1.0)
                },
                Transform::identity(),
            );
            stroke(
                canvas,
                &path,
                accent,
                1.6 * dpr,
                Transform::identity(),
                None,
            );
        }
    }
}

/// Full preview frame: document (bg → photos → frame) + overlay, on a transparent margin.
#[allow(clippy::too_many_arguments)]
pub fn render_shell(
    shell_w: u32,
    shell_h: u32,
    origin_x: f32,
    origin_y: f32,
    unit: f32,
    dpr: f32,
    page: DocCanvas,
    scaled_frame: Option<&FrameArt>,
    photos: &[PlacedPhoto<'_>],
    clip_to_frame: bool,
    insert: InsertRect,
    overlay: Option<&OverlayState<'_>>,
) -> Pixmap {
    let mut canvas = Pixmap::new(shell_w, shell_h).unwrap();
    let (doc_w, doc_h) = page.pixel_size(unit);
    let ox = origin_x.round();
    let oy = origin_y.round();

    let oxi = ox as i32;
    let oyi = oy as i32;

    // White card under the artwork so any transparent frame pixels resolve to white.
    fill_rect_white(&mut canvas, oxi, oyi, doc_w, doc_h);
    if let Some(frame) = scaled_frame {
        if frame.cutout || !clip_to_frame {
            blit_premul_src_over(&mut canvas, &frame.pixmap, oxi, oyi);
        }
    }

    let mask = if clip_to_frame && !photos.is_empty() {
        insert_mask_with_origin(shell_w, shell_h, ox, oy, unit, insert)
    } else {
        None
    };
    for p in photos {
        draw_photo(
            &mut canvas,
            p.photo,
            p.cache_id,
            p.x,
            p.y,
            p.w,
            p.h,
            p.rot,
            &p.style,
            unit,
            (origin_x, origin_y),
            mask.as_ref(),
            false,
        );
    }
    if clip_to_frame {
        if let Some(frame) = scaled_frame {
            if frame.cutout {
                if !photos.is_empty() {
                    blit_premul_src_over(&mut canvas, &frame.pixmap, oxi, oyi);
                }
            } else if let Some(outer) =
                outside_insert_mask_with_origin(shell_w, shell_h, ox, oy, unit, insert, page)
            {
                canvas.draw_pixmap(
                    oxi,
                    oyi,
                    (*frame.pixmap).as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    Some(&outer),
                );
            }
        }
    }
    if let Some(ov) = overlay {
        paint_overlay(&mut canvas, origin_x, origin_y, unit, dpr, ov);
    }
    canvas
}

fn insert_mask_with_origin(
    w: u32,
    h: u32,
    ox: f32,
    oy: f32,
    ppu: f32,
    insert: InsertRect,
) -> Option<Mask> {
    let mut mask = Mask::new(w, h)?;
    let path = round_rect_path(insert.x, insert.y, insert.w, insert.h, 0.0)?;
    mask.fill_path(
        &path,
        FillRule::Winding,
        false,
        Transform::from_row(ppu, 0.0, 0.0, ppu, ox, oy),
    );
    Some(mask)
}

fn outside_insert_mask_with_origin(
    w: u32,
    h: u32,
    ox: f32,
    oy: f32,
    ppu: f32,
    insert: InsertRect,
    page: DocCanvas,
) -> Option<Mask> {
    let mut mask = Mask::new(w, h)?;
    let mut pb = PathBuilder::new();
    pb.push_rect(Rect::from_xywh(0.0, 0.0, page.w, page.h)?);
    if let Some(inner) = Rect::from_xywh(insert.x, insert.y, insert.w, insert.h) {
        pb.push_rect(inner);
    }
    let path = pb.finish()?;
    mask.fill_path(
        &path,
        FillRule::EvenOdd,
        true,
        Transform::from_row(ppu, 0.0, 0.0, ppu, ox, oy),
    );
    Some(mask)
}

pub fn render_image_from_pixmap(p: &Pixmap) -> Arc<RenderImage> {
    let w = p.width();
    let h = p.height();
    let src = p.data();
    let mut data = vec![0u8; (w * h * 4) as usize];
    for (dst, px) in data.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let a = px[3] as u32;
        if a == 255 {
            dst.copy_from_slice(&[px[2], px[1], px[0], 255]);
        } else if a != 0 {
            let demul = |c: u8| (c as u32 * 255 + a / 2) / a;
            dst[0] = demul(px[2]).min(255) as u8;
            dst[1] = demul(px[1]).min(255) as u8;
            dst[2] = demul(px[0]).min(255) as u8;
            dst[3] = a as u8;
        }
    }
    let buf =
        image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w, h, data).expect("pixel buffer");
    Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
}

pub fn encode_png(p: &Pixmap) -> Result<Vec<u8>, String> {
    let w = p.width();
    let h = p.height();
    let data = p.clone().take_demultiplied();
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&data, w, h, ExtendedColorType::Rgba8)
        .map_err(|e| format!("PNG 编码失败：{e}"))?;
    Ok(out)
}

fn encode_jpeg_inner(p: &Pixmap, dpi: Option<u32>) -> Result<Vec<u8>, String> {
    let w = p.width();
    let h = p.height();
    let data = p.clone().take_demultiplied();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in data.chunks_exact(4) {
        rgb.extend_from_slice(&px[0..3]);
    }
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, 100);
    if let Some(dpi) = dpi {
        enc.set_pixel_density(PixelDensity::dpi(dpi as u16));
    }
    enc.encode(&rgb, w, h, ExtendedColorType::Rgb8)
        .map_err(|e| format!("JPG 编码失败：{e}"))?;
    Ok(out)
}

pub fn encode_jpeg(p: &Pixmap) -> Result<Vec<u8>, String> {
    encode_jpeg_inner(p, None)
}

pub fn encode_jpeg_with_dpi(p: &Pixmap, dpi: u32) -> Result<Vec<u8>, String> {
    encode_jpeg_inner(p, Some(dpi))
}

pub fn fit_to_target(src: &Pixmap, tw: u32, th: u32, inset: u32) -> Pixmap {
    let tw = tw.max(1);
    let th = th.max(1);
    let inset_x = inset.min((tw - 1) / 2);
    let inset_y = inset.min((th - 1) / 2);
    let content = fit_to_size(src, tw - inset_x * 2, th - inset_y * 2);
    if inset_x == 0 && inset_y == 0 {
        return content;
    }
    let mut out = Pixmap::new(tw, th).unwrap();
    out.fill(color(255, 255, 255, 1.0));
    out.draw_pixmap(
        inset_x as i32,
        inset_y as i32,
        content.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    out
}

fn fit_to_size(src: &Pixmap, tw: u32, th: u32) -> Pixmap {
    let mut out = Pixmap::new(tw, th).unwrap();
    out.fill(color(255, 255, 255, 1.0));
    let x = (tw as i32 - src.width() as i32) / 2;
    let y = (th as i32 - src.height() as i32) / 2;
    out.draw_pixmap(
        x,
        y,
        src.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    out
}

/// A fully-resolved photo for export/composition (photo pixmap + geometry in native units).
#[derive(Clone)]
pub struct ExportPhotoSpec {
    pub pixmap: Arc<Pixmap>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rot: f32,
    pub style: Style,
}

/// Composes a flat document at `scale` (1.0 = canvas native size, e.g. 1181×1748 portrait
/// or 1748×1183 landscape depending on the active frame).
pub fn compose_document(
    scale: f32,
    page: DocCanvas,
    frame: Option<&FrameArt>,
    photos: &[ExportPhotoSpec],
    clip_to_frame: bool,
    insert: InsertRect,
) -> Pixmap {
    let (w, h) = page.pixel_size(scale);
    let scaled_frame = frame.map(|f| {
        let pixmap = if f.pixmap.width() == w && f.pixmap.height() == h {
            (*f.pixmap).clone()
        } else {
            scale_frame(&f.pixmap, w, h)
        };
        FrameArt {
            pixmap: Arc::new(pixmap),
            cutout: f.cutout,
        }
    });
    let placed: Vec<PlacedPhoto<'_>> = photos
        .iter()
        .map(|p| PlacedPhoto {
            photo: p.pixmap.as_ref(),
            cache_id: 0,
            x: p.x,
            y: p.y,
            w: p.w,
            h: p.h,
            rot: p.rot,
            style: p.style,
        })
        .collect();
    render_document(
        scale,
        page,
        scaled_frame.as_ref(),
        &placed,
        clip_to_frame,
        insert,
    )
}

/// Export-dialog preview thumbnail: long side 332 px (224×332 for the portrait canvas,
/// landscape canvases get a landscape thumbnail).
pub fn document_thumb(
    page: DocCanvas,
    frame: Option<&FrameArt>,
    photos: &[ExportPhotoSpec],
    clip_to_frame: bool,
    insert: InsertRect,
) -> Pixmap {
    let k = 332.0 / page.w.max(page.h);
    let doc = compose_document(k, page, frame, photos, clip_to_frame, insert);
    let tw = ((page.w * k).round() as u32).max(1);
    let th = ((page.h * k).round() as u32).max(1);
    resize_pixmap(&doc, tw, th)
}

/// Illustration for the empty drop zone (two polaroid photos + plus badge), 86×64 logical px.
pub fn drop_art_pixmap(scale: f32) -> Pixmap {
    let w = (86.0 * scale).ceil() as u32;
    let h = (64.0 * scale).ceil() as u32;
    let mut pm = Pixmap::new(w.max(1), h.max(1)).unwrap();
    let s = scale;
    let circle = |pm: &mut Pixmap,
                  cx: f32,
                  cy: f32,
                  r: f32,
                  fill: (u8, u8, u8),
                  stroke: Option<((u8, u8, u8), f32)>| {
        let mut pb = PathBuilder::new();
        pb.push_circle(cx * s, cy * s, r * s);
        if let Some(path) = pb.finish() {
            pm.fill_path(
                &path,
                &paint(color(fill.0, fill.1, fill.2, 1.0)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            if let Some((sc, sw)) = stroke {
                let st = Stroke {
                    width: sw * s,
                    ..Default::default()
                };
                pm.stroke_path(
                    &path,
                    &paint(color(sc.0, sc.1, sc.2, 1.0)),
                    &st,
                    Transform::identity(),
                    None,
                );
            }
        }
    };
    let rr = |pm: &mut Pixmap,
              x: f32,
              y: f32,
              w: f32,
              h: f32,
              r: f32,
              fill: (u8, u8, u8),
              stroke: Option<((u8, u8, u8), f32)>| {
        if let Some(path) = round_rect_path(x * s, y * s, w * s, h * s, r * s) {
            pm.fill_path(
                &path,
                &paint(color(fill.0, fill.1, fill.2, 1.0)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            if let Some((sc, sw)) = stroke {
                let st = Stroke {
                    width: sw * s,
                    ..Default::default()
                };
                pm.stroke_path(
                    &path,
                    &paint(color(sc.0, sc.1, sc.2, 1.0)),
                    &st,
                    Transform::identity(),
                    None,
                );
            }
        }
    };

    // Back polaroid, rotated -8° around (30, 34).
    {
        let rad = (-8.0f32).to_radians();
        let (sin, cos) = rad.sin_cos();
        let cx = 30.0 * s;
        let cy = 34.0 * s;
        let t = Transform::from_row(
            cos,
            sin,
            -sin,
            cos,
            cx - (cos * cx - sin * cy),
            cy - (sin * cx + cos * cy),
        );
        if let Some(path) = round_rect_path(12.0 * s, 12.0 * s, 38.0 * s, 44.0 * s, 4.5 * s) {
            pm.fill_path(
                &path,
                &paint(color(234, 216, 200, 1.0)),
                FillRule::Winding,
                t,
                None,
            );
            let st = Stroke {
                width: 1.2 * s,
                ..Default::default()
            };
            pm.stroke_path(&path, &paint(color(215, 191, 169, 1.0)), &st, t, None);
        }
        let mut pb = PathBuilder::new();
        pb.push_circle(22.0 * s, 23.0 * s, 3.2 * s);
        if let Some(path) = pb.finish() {
            pm.fill_path(
                &path,
                &paint(color(248, 238, 228, 1.0)),
                FillRule::Winding,
                t,
                None,
            );
        }
    }
    // Front polaroid, rotated 5° around (54, 32).
    {
        let rad = 5.0f32.to_radians();
        let (sin, cos) = rad.sin_cos();
        let cx = 54.0 * s;
        let cy = 32.0 * s;
        let t = Transform::from_row(
            cos,
            sin,
            -sin,
            cos,
            cx - (cos * cx - sin * cy),
            cy - (sin * cx + cos * cy),
        );
        let mut card = Pixmap::new(w.max(1), h.max(1)).unwrap();
        rr(
            &mut card,
            35.0,
            9.0,
            42.0,
            46.0,
            5.0,
            (255, 253, 249),
            Some(((176, 90, 72), 1.6)),
        );
        rr(
            &mut card,
            40.5,
            14.5,
            31.0,
            35.0,
            2.5,
            (246, 232, 223),
            None,
        );
        circle(&mut card, 50.0, 24.0, 4.0, (213, 145, 125), None);
        let mut pb = PathBuilder::new();
        pb.move_to(41.0 * s, 46.5 * s);
        pb.line_to(51.0 * s, 35.5 * s);
        pb.line_to(57.2 * s, 41.7 * s);
        pb.line_to(61.7 * s, 36.9 * s);
        pb.line_to(70.7 * s, 46.5 * s);
        if let Some(path) = pb.finish() {
            let st = Stroke {
                width: 1.8 * s,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            card.stroke_path(
                &path,
                &paint(color(176, 90, 72, 1.0)),
                &st,
                Transform::identity(),
                None,
            );
        }
        pm.draw_pixmap(0, 0, card.as_ref(), &PixmapPaint::default(), t, None);
    }
    // Plus badge at (69, 12).
    {
        let mut pb = PathBuilder::new();
        pb.push_circle(69.0 * s, 12.0 * s, 9.5 * s);
        if let Some(path) = pb.finish() {
            pm.fill_path(
                &path,
                &paint(color(174, 90, 71, 1.0)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            let st = Stroke {
                width: 2.5 * s,
                ..Default::default()
            };
            pm.stroke_path(
                &path,
                &paint(color(251, 245, 238, 1.0)),
                &st,
                Transform::identity(),
                None,
            );
        }
        let mut pb = PathBuilder::new();
        pb.move_to(65.0 * s, 12.0 * s);
        pb.line_to(73.0 * s, 12.0 * s);
        pb.move_to(69.0 * s, 8.0 * s);
        pb.line_to(69.0 * s, 16.0 * s);
        if let Some(path) = pb.finish() {
            let st = Stroke {
                width: 1.8 * s,
                line_cap: LineCap::Round,
                ..Default::default()
            };
            pm.stroke_path(
                &path,
                &paint(color(255, 250, 244, 1.0)),
                &st,
                Transform::identity(),
                None,
            );
        }
    }
    pm
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        BG_H, BG_W, DocCanvas, InsertRect, MIN_INSERT_SIDE, SAFE_H, SAFE_W, SAFE_X, SAFE_Y,
    };

    fn solid_pixmap(w: u32, h: u32, r: u8, g: u8, b: u8) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        p.fill(Color::from_rgba8(r, g, b, 255));
        p
    }

    fn bg() -> FrameArt {
        FrameArt {
            pixmap: Arc::new(crate::app::load_bg_pixmap()),
            cutout: true,
        }
    }

    fn check_shell_against_reference(page: DocCanvas, cutout: bool) {
        let s = 0.2f32;
        let dpr = 1.0f32;
        let unit = s * dpr;
        let shell_w = ((page.w * s + 80.0) * dpr).round() as u32;
        let shell_h = ((page.h * s + 80.0) * dpr).round() as u32;
        let origin = 40.0 * dpr;
        let (doc_w, doc_h) = page.pixel_size(unit);
        let art = bg();
        let frame = FrameArt {
            pixmap: Arc::new(scale_frame(&art.pixmap, doc_w, doc_h)),
            cutout,
        };
        let fast = render_shell(
            shell_w,
            shell_h,
            origin,
            origin,
            unit,
            dpr,
            page,
            Some(&frame),
            &[],
            true,
            InsertRect::DEFAULT,
            None,
        );

        let mut canvas = Pixmap::new(shell_w, shell_h).unwrap();
        let mut blank = Pixmap::new(doc_w, doc_h).unwrap();
        blank.fill(color(255, 255, 255, 1.0));
        canvas.draw_pixmap(
            origin as i32,
            origin as i32,
            blank.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        if cutout {
            canvas.draw_pixmap(
                origin as i32,
                origin as i32,
                (*frame.pixmap).as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        } else {
            let outer = outside_insert_mask_with_origin(
                shell_w,
                shell_h,
                origin.round(),
                origin.round(),
                unit,
                InsertRect::DEFAULT,
                page,
            )
            .unwrap();
            canvas.draw_pixmap(
                origin as i32,
                origin as i32,
                (*frame.pixmap).as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                Some(&outer),
            );
        }

        assert_eq!(
            (fast.width(), fast.height()),
            (canvas.width(), canvas.height())
        );
        let mut max_diff = 0i32;
        for (a, b) in fast
            .data()
            .chunks_exact(4)
            .zip(canvas.data().chunks_exact(4))
        {
            for c in 0..4 {
                max_diff = max_diff.max((a[c] as i32 - b[c] as i32).abs());
            }
        }
        assert!(max_diff <= 3, "max channel diff {max_diff}");
    }

    #[test]
    fn fast_shell_matches_reference_portrait() {
        check_shell_against_reference(DocCanvas::PORTRAIT, true);
    }

    #[test]
    fn fast_shell_matches_reference_landscape_opaque_frame() {
        check_shell_against_reference(
            DocCanvas {
                w: 1748.0,
                h: 1183.0,
            },
            false,
        );
    }

    #[test]
    fn fast_bilinear_matches_tiny_skia() {
        let (sw, sh) = (64u32, 46u32);
        let mut src = Pixmap::new(sw, sh).unwrap();
        for y in 0..sh {
            for x in 0..sw {
                let a = ((x * 7 + y * 5 + 40) % 256) as u8;
                let r = (((x * 13 + y * 3) % 256) as u8).min(a);
                let g = (((x * 5 + y * 17 + 90) % 256) as u8).min(a);
                let b = (((x * 11 + y * 29 + 7) % 256) as u8).min(a);
                let idx = ((y * sw + x) * 4) as usize;
                src.data_mut()[idx..idx + 4].copy_from_slice(&[r, g, b, a]);
            }
        }
        for (tw, th) in [(150u32, 110u32), (27u32, 19u32)] {
            let fast = draw_scaled(&src, tw, th);
            let mut slow = Pixmap::new(tw, th).unwrap();
            slow.draw_pixmap(
                0,
                0,
                src.as_ref(),
                &PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                },
                Transform::from_scale(tw as f32 / sw as f32, th as f32 / sh as f32),
                None,
            );
            let mut max_diff = 0i32;
            for (a, b) in fast.data().chunks_exact(4).zip(slow.data().chunks_exact(4)) {
                for c in 0..4 {
                    max_diff = max_diff.max((a[c] as i32 - b[c] as i32).abs());
                }
            }
            assert!(max_diff <= 2, "{tw}x{th} max channel diff {max_diff}");
        }
    }

    #[test]
    fn empty_document_is_opaque_and_scaled() {
        let bg = bg();
        let doc = compose_document(
            0.25,
            DocCanvas::PORTRAIT,
            Some(&bg),
            &[],
            false,
            InsertRect::DEFAULT,
        );
        assert_eq!(
            (doc.width(), doc.height()),
            ((BG_W * 0.25).round() as u32, (BG_H * 0.25).round() as u32)
        );
        assert!(doc.data().chunks_exact(4).all(|px| px[3] == 255));
        let cx = (SAFE_X + SAFE_W / 2.0) * 0.25;
        let cy = (SAFE_Y + SAFE_H / 2.0) * 0.25;
        let px = doc.pixel(cx as u32, cy as u32).unwrap();
        assert_eq!((px.red(), px.green(), px.blue()), (255, 255, 255));
    }

    #[test]
    fn photo_fills_safe_area_and_is_covered_by_frame() {
        let bg = bg();
        let photo = solid_pixmap(400, 300, 200, 80, 40);
        let spec = ExportPhotoSpec {
            pixmap: Arc::new(photo),
            x: SAFE_X + SAFE_W / 2.0,
            y: SAFE_Y + SAFE_H / 2.0,
            w: SAFE_W - 40.0,
            h: SAFE_H - 40.0,
            rot: 0.0,
            style: Style {
                radius: 0.0,
                border: 0.0,
                shadow: false,
                flip_x: false,
                flip_y: false,
                ..Style::default()
            },
        };
        let doc = compose_document(
            0.5,
            DocCanvas::PORTRAIT,
            Some(&bg),
            &[spec.clone()],
            true,
            InsertRect::DEFAULT,
        );
        let px = doc
            .pixel(
                ((SAFE_X + SAFE_W / 2.0) * 0.5) as u32,
                ((SAFE_Y + SAFE_H / 2.0) * 0.5) as u32,
            )
            .unwrap();
        assert_eq!((px.red(), px.green(), px.blue()), (200, 80, 40));
        let edge = doc
            .pixel(
                ((SAFE_X + 20.0 + 3.0) * 0.5) as u32,
                ((SAFE_Y + 200.0) * 0.5) as u32,
            )
            .unwrap();
        assert_eq!((edge.red(), edge.green(), edge.blue()), (200, 80, 40));
        let deco = doc
            .pixel((140.0 * 0.5) as u32, (128.0 * 0.5) as u32)
            .unwrap();
        assert_ne!((deco.red(), deco.green(), deco.blue()), (200, 80, 40));

        let big = ExportPhotoSpec {
            w: BG_W,
            h: BG_H,
            ..spec
        };
        let doc = compose_document(
            0.5,
            DocCanvas::PORTRAIT,
            Some(&bg),
            &[big],
            false,
            InsertRect::DEFAULT,
        );
        let outside = doc
            .pixel((40.0 * 0.5) as u32, (300.0 * 0.5) as u32)
            .unwrap();
        assert_eq!(
            (outside.red(), outside.green(), outside.blue()),
            (200, 80, 40)
        );
    }

    #[test]
    fn rounded_border_shadow_and_rotation_render() {
        let bg = bg();
        let photo = solid_pixmap(200, 200, 30, 120, 60);
        let spec = ExportPhotoSpec {
            pixmap: Arc::new(photo),
            x: SAFE_X + SAFE_W / 2.0,
            y: SAFE_Y + SAFE_H / 2.0,
            w: 300.0,
            h: 300.0,
            rot: 25.0,
            style: Style {
                radius: 24.0,
                border: 12.0,
                shadow: true,
                flip_x: true,
                flip_y: false,
                ..Style::default()
            },
        };
        let doc = compose_document(
            0.4,
            DocCanvas::PORTRAIT,
            Some(&bg),
            &[spec],
            true,
            InsertRect::DEFAULT,
        );
        assert!(doc.data().chunks_exact(4).all(|px| px[3] == 255));
        let center = doc
            .pixel(
                ((SAFE_X + SAFE_W / 2.0) * 0.4) as u32,
                ((SAFE_Y + SAFE_H / 2.0) * 0.4) as u32,
            )
            .unwrap();
        assert_eq!((center.red(), center.green(), center.blue()), (30, 120, 60));
    }

    #[test]
    fn crop_pan_and_zoom_reframe_photo_inside_tile() {
        let bg = bg();
        let cx = SAFE_X + SAFE_W / 2.0;
        let cy = SAFE_Y + SAFE_H / 2.0;
        let mut split = Pixmap::new(200, 100).unwrap();
        split.fill(color(0, 200, 0, 1.0));
        split.fill_rect(
            Rect::from_xywh(100.0, 0.0, 100.0, 100.0).unwrap(),
            &paint(color(0, 0, 200, 1.0)),
            Transform::identity(),
            None,
        );
        let spec = ExportPhotoSpec {
            pixmap: Arc::new(split),
            x: cx,
            y: cy,
            w: 100.0,
            h: 200.0,
            rot: 0.0,
            style: Style::default(),
        };
        let sample = |style: Style, fx: f32, fy: f32| -> (u8, u8, u8) {
            let spec = ExportPhotoSpec {
                style,
                ..spec.clone()
            };
            let doc = compose_document(
                0.5,
                DocCanvas::PORTRAIT,
                Some(&bg),
                &[spec],
                true,
                InsertRect::DEFAULT,
            );
            let (vx, vy) = (cx + (fx - 0.5) * 100.0, cy + (fy - 0.5) * 200.0);
            let px = doc.pixel((vx * 0.5) as u32, (vy * 0.5) as u32).unwrap();
            (px.red(), px.green(), px.blue())
        };
        // Cover fit crops horizontally: panning right reveals the green left half,
        // panning left reveals the blue right half.
        assert_eq!(
            sample(
                Style {
                    crop_x: 1.0,
                    ..Style::default()
                },
                0.5,
                0.5
            ),
            (0, 200, 0)
        );
        assert_eq!(
            sample(
                Style {
                    crop_x: -1.0,
                    ..Style::default()
                },
                0.5,
                0.5
            ),
            (0, 0, 200)
        );

        let mut bands = Pixmap::new(200, 100).unwrap();
        for (y0, y1, c) in [
            (0.0, 30.0, (0, 200, 0)),
            (30.0, 70.0, (0, 0, 200)),
            (70.0, 100.0, (200, 0, 0)),
        ] {
            bands.fill_rect(
                Rect::from_xywh(0.0, y0, 200.0, y1 - y0).unwrap(),
                &paint(color(c.0, c.1, c.2, 1.0)),
                Transform::identity(),
                None,
            );
        }
        let band_spec = ExportPhotoSpec {
            pixmap: Arc::new(bands),
            ..spec.clone()
        };
        let band_sample = |style: Style| -> (u8, u8, u8) {
            let spec = ExportPhotoSpec {
                style,
                ..band_spec.clone()
            };
            let doc = compose_document(
                0.5,
                DocCanvas::PORTRAIT,
                Some(&bg),
                &[spec],
                true,
                InsertRect::DEFAULT,
            );
            let (vx, vy) = (cx, cy + (0.2 - 0.5) * 200.0);
            let px = doc.pixel((vx * 0.5) as u32, (vy * 0.5) as u32).unwrap();
            (px.red(), px.green(), px.blue())
        };
        // At cover fit the top 20% of the tile shows the green band; zooming 2× around the
        // center pushes that band out of view so the blue band fills the same spot.
        assert_eq!(band_sample(Style::default()), (0, 200, 0));
        assert_eq!(
            band_sample(Style {
                crop_zoom: 2.0,
                ..Style::default()
            }),
            (0, 0, 200)
        );
    }

    #[test]
    fn encodes_png_and_jpeg() {
        let bg = bg();
        let doc = compose_document(
            0.2,
            DocCanvas::PORTRAIT,
            Some(&bg),
            &[],
            false,
            InsertRect::DEFAULT,
        );
        let png = encode_png(&doc).unwrap();
        assert_eq!(
            &png[0..8],
            &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]
        );
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (doc.width(), doc.height()));
        let jpg = encode_jpeg(&doc).unwrap();
        assert_eq!(&jpg[0..2], &[0xff, 0xd8]);
        let decoded_jpg = image::load_from_memory(&jpg).unwrap().to_rgba8();
        assert_eq!(decoded_jpg.dimensions(), (doc.width(), doc.height()));
    }

    #[test]
    fn fit_to_target_respects_inset_and_centers() {
        let src = solid_pixmap(4, 2, 200, 80, 40);
        let out = fit_to_target(&src, 10, 10, 2);
        assert_eq!((out.width(), out.height()), (10, 10));
        let corner = out.pixel(1, 1).unwrap();
        assert_eq!(
            (corner.red(), corner.green(), corner.blue()),
            (255, 255, 255)
        );
        let center = out.pixel(4, 4).unwrap();
        assert_eq!((center.red(), center.green(), center.blue()), (200, 80, 40));

        let big = solid_pixmap(8, 4, 200, 80, 40);
        let clipped = fit_to_target(&big, 10, 10, 2);
        let inside = clipped.pixel(2, 4).unwrap();
        assert_eq!((inside.red(), inside.green(), inside.blue()), (200, 80, 40));
        let outside = clipped.pixel(8, 4).unwrap();
        assert_eq!(
            (outside.red(), outside.green(), outside.blue()),
            (255, 255, 255)
        );
    }

    #[test]
    fn non_square_photo_is_centered_in_its_item_rect() {
        let bg = bg();
        let photo = solid_pixmap(400, 300, 200, 80, 40);
        let style = Style {
            radius: 0.0,
            border: 0.0,
            shadow: false,
            flip_x: false,
            flip_y: false,
            ..Style::default()
        };
        for (w, h, rot) in [
            (300.0f32, 600.0f32, 0.0f32),
            (600.0, 300.0, 0.0),
            (320.0, 560.0, 0.0),
        ] {
            let cx = SAFE_X + SAFE_W / 2.0;
            let cy = SAFE_Y + SAFE_H / 2.0;
            let spec = ExportPhotoSpec {
                pixmap: Arc::new(photo.clone()),
                x: cx,
                y: cy,
                w,
                h,
                rot,
                style,
            };
            let doc = compose_document(
                1.0 / 3.0,
                DocCanvas::PORTRAIT,
                Some(&bg),
                &[spec],
                false,
                InsertRect::DEFAULT,
            );
            let k = 1.0 / 3.0;
            let px = |nx: f32, ny: f32| {
                let p = doc.pixel((nx * k) as u32, (ny * k) as u32).unwrap();
                (p.red(), p.green(), p.blue())
            };
            // Inside top and bottom edges of the item rect the photo must show.
            assert_eq!(
                px(cx, cy - h / 2.0 + 2.0),
                (200, 80, 40),
                "top edge w={w} h={h}"
            );
            assert_eq!(
                px(cx, cy + h / 2.0 - 2.0),
                (200, 80, 40),
                "bottom edge w={w} h={h}"
            );
            assert_eq!(
                px(cx - w / 2.0 + 2.0, cy),
                (200, 80, 40),
                "left edge w={w} h={h}"
            );
            assert_eq!(
                px(cx + w / 2.0 - 2.0, cy),
                (200, 80, 40),
                "right edge w={w} h={h}"
            );
            // Just outside the item rect is not photo.
            assert_ne!(
                px(cx, cy - h / 2.0 - 3.0),
                (200, 80, 40),
                "above w={w} h={h}"
            );
            assert_ne!(
                px(cx, cy + h / 2.0 + 3.0),
                (200, 80, 40),
                "below w={w} h={h}"
            );
        }
    }

    fn plain_spec(x: f32, y: f32, w: f32, h: f32) -> ExportPhotoSpec {
        ExportPhotoSpec {
            pixmap: Arc::new(solid_pixmap(400, 300, 200, 80, 40)),
            x,
            y,
            w,
            h,
            rot: 0.0,
            style: Style {
                radius: 0.0,
                border: 0.0,
                shadow: false,
                flip_x: false,
                flip_y: false,
                ..Style::default()
            },
        }
    }

    #[test]
    fn frameless_document_has_no_frame_and_uses_full_canvas() {
        let spec = plain_spec(BG_W / 2.0, BG_H / 2.0, BG_W, BG_H);
        let doc = compose_document(
            0.5,
            DocCanvas::PORTRAIT,
            None,
            &[spec],
            true,
            InsertRect::FULL,
        );
        let px = |nx: f32, ny: f32| {
            let p = doc.pixel((nx * 0.5) as u32, (ny * 0.5) as u32).unwrap();
            (p.red(), p.green(), p.blue())
        };
        // No frame decoration anywhere: the corner of the canvas shows the photo.
        assert_eq!(px(20.0, 20.0), (200, 80, 40));
        assert_eq!(px(40.0, 300.0), (200, 80, 40));
        assert_eq!(px(BG_W - 20.0, BG_H - 20.0), (200, 80, 40));

        // Without any photo the frameless document is plain white.
        let empty = compose_document(0.5, DocCanvas::PORTRAIT, None, &[], true, InsertRect::FULL);
        let p = empty.pixel(10, 10).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (255, 255, 255));
    }

    #[test]
    fn custom_insert_rect_clips_photos_under_frame() {
        // Opaque frame art (canvas aspect) acts as a mat: photos show only inside the insert rect.
        let frame = FrameArt {
            pixmap: Arc::new(solid_pixmap(
                (BG_W * 0.5) as u32,
                (BG_H * 0.5) as u32,
                90,
                60,
                40,
            )),
            cutout: false,
        };
        let insert = InsertRect {
            x: 100.0,
            y: 200.0,
            w: 300.0,
            h: 400.0,
        };
        let spec = plain_spec(BG_W / 2.0, BG_H / 2.0, BG_W, BG_H);
        let doc = compose_document(
            0.5,
            DocCanvas::PORTRAIT,
            Some(&frame),
            &[spec],
            true,
            insert,
        );
        let px = |nx: f32, ny: f32| {
            let p = doc.pixel((nx * 0.5) as u32, (ny * 0.5) as u32).unwrap();
            (p.red(), p.green(), p.blue())
        };
        // Inside the custom insert rect the photo shows through the frame.
        assert_eq!(px(250.0, 400.0), (200, 80, 40));
        // Right at the edges of the insert rect (inside) still photo.
        assert_eq!(px(105.0, 205.0), (200, 80, 40));
        assert_eq!(px(395.0, 595.0), (200, 80, 40));
        // Just outside the insert rect the frame covers the photo.
        assert_eq!(px(95.0, 400.0), (90, 60, 40));
        assert_eq!(px(405.0, 400.0), (90, 60, 40));
        assert_eq!(px(250.0, 195.0), (90, 60, 40));
        assert_eq!(px(250.0, 605.0), (90, 60, 40));
        // The opaque artwork is only the frame: uncovered parts of the insert stay white.
        let empty = compose_document(0.5, DocCanvas::PORTRAIT, Some(&frame), &[], true, insert);
        let inside = empty.pixel(125, 200).unwrap();
        assert_eq!(
            (inside.red(), inside.green(), inside.blue()),
            (255, 255, 255)
        );
        let outside = empty.pixel(20, 20).unwrap();
        assert_eq!(
            (outside.red(), outside.green(), outside.blue()),
            (90, 60, 40)
        );
        let small = plain_spec(250.0, 400.0, 100.0, 100.0);
        let gapped = compose_document(
            0.5,
            DocCanvas::PORTRAIT,
            Some(&frame),
            &[small],
            true,
            insert,
        );
        let gap = gapped.pixel(60, 120).unwrap();
        assert_eq!((gap.red(), gap.green(), gap.blue()), (255, 255, 255));
        // With clipping disabled the photo sits above the frame.
        let spec = plain_spec(BG_W / 2.0, BG_H / 2.0, BG_W, BG_H);
        let doc = compose_document(
            0.5,
            DocCanvas::PORTRAIT,
            Some(&frame),
            &[spec],
            false,
            insert,
        );
        let p = doc.pixel(20, 20).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (200, 80, 40));
    }

    #[test]
    fn opaque_frame_preview_matches_export_with_gaps() {
        let scale = 0.5;
        let w = (BG_W * scale).round() as u32;
        let h = (BG_H * scale).round() as u32;
        let frame = FrameArt {
            pixmap: Arc::new(solid_pixmap(w, h, 90, 60, 40)),
            cutout: false,
        };
        let insert = InsertRect {
            x: 100.0,
            y: 200.0,
            w: 500.0,
            h: 700.0,
        };
        let spec = plain_spec(300.0, 450.0, 120.0, 140.0);
        let expected = compose_document(
            scale,
            DocCanvas::PORTRAIT,
            Some(&frame),
            std::slice::from_ref(&spec),
            true,
            insert,
        );
        let photo = spec.pixmap.clone();
        let placed = [PlacedPhoto {
            photo: photo.as_ref(),
            cache_id: 0,
            x: spec.x,
            y: spec.y,
            w: spec.w,
            h: spec.h,
            rot: spec.rot,
            style: spec.style,
        }];
        let preview = render_shell(
            w,
            h,
            0.0,
            0.0,
            scale,
            1.0,
            DocCanvas::PORTRAIT,
            Some(&frame),
            &placed,
            true,
            insert,
            None,
        );
        assert_eq!(preview.data(), expected.data());
        let gap = preview.pixel(60, 120).unwrap();
        assert_eq!((gap.red(), gap.green(), gap.blue()), (255, 255, 255));
    }

    #[test]
    fn cutout_frame_overlay_covers_photo_outside_its_opening() {
        // 400×600 cutout frame: opaque border, transparent opening in the middle.
        let mut frame_px = Pixmap::new(400, 600).unwrap();
        frame_px.fill(Color::from_rgba8(90, 60, 40, 255));
        let hole = Pixmap::new(200, 300).unwrap();
        frame_px.draw_pixmap(
            100,
            150,
            hole.as_ref(),
            &PixmapPaint {
                blend_mode: BlendMode::Source,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
        let frame = FrameArt {
            pixmap: Arc::new(frame_px),
            cutout: true,
        };
        let insert = InsertRect::FULL;
        let spec = plain_spec(BG_W / 2.0, BG_H / 2.0, BG_W, BG_H);
        let doc = compose_document(
            0.5,
            DocCanvas::PORTRAIT,
            Some(&frame),
            &[spec],
            true,
            insert,
        );
        let px = |nx: f32, ny: f32| {
            let p = doc.pixel((nx * 0.5) as u32, (ny * 0.5) as u32).unwrap();
            (p.red(), p.green(), p.blue())
        };
        // Inside the transparent opening the photo shows.
        assert_eq!(px(BG_W / 2.0, BG_H / 2.0), (200, 80, 40));
        // Outside the opening the cutout frame is composited on top of the photo.
        assert_eq!(px(40.0, 40.0), (90, 60, 40));
    }

    #[test]
    fn scale_frame_contains_non_canvas_aspect_artwork() {
        // A square frame artwork on a taller target canvas is centered with transparent bands.
        let square = solid_pixmap(400, 400, 20, 140, 220);
        let scaled = scale_frame(&square, 600, 800);
        assert_eq!((scaled.width(), scaled.height()), (600, 800));
        let p = scaled.pixel(300, 400).unwrap();
        assert_eq!(
            (p.red(), p.green(), p.blue(), p.alpha()),
            (20, 140, 220, 255)
        );
        let top = scaled.pixel(300, 20).unwrap();
        assert_eq!(top.alpha(), 0);
        let bottom = scaled.pixel(300, 780).unwrap();
        assert_eq!(bottom.alpha(), 0);
        // A narrow artwork on a square canvas gets transparent side bands.
        let narrow = solid_pixmap(300, 600, 20, 140, 220);
        let scaled = scale_frame(&narrow, 600, 600);
        let side = scaled.pixel(5, 300).unwrap();
        assert_eq!(side.alpha(), 0);
        let center = scaled.pixel(300, 300).unwrap();
        assert_eq!(center.alpha(), 255);
        // Canvas-aspect artwork stretches edge to edge.
        let tall = solid_pixmap(200, 300, 250, 250, 250);
        let stretched = scale_frame(&tall, 400, 600);
        let corner = stretched.pixel(2, 2).unwrap();
        assert_eq!(corner.alpha(), 255);
    }

    #[test]
    fn frame_thumb_renders_artwork_over_white() {
        let square = solid_pixmap(200, 200, 10, 20, 30);
        let thumb = frame_thumb_pixmap(&square, 96, 142);
        assert_eq!((thumb.width(), thumb.height()), (96, 142));
        let top = thumb.pixel(48, 4).unwrap();
        assert_eq!((top.red(), top.green(), top.blue()), (255, 255, 255));
        let center = thumb.pixel(48, 71).unwrap();
        assert_eq!((center.red(), center.green(), center.blue()), (10, 20, 30));
    }

    #[test]
    fn insert_editor_overlay_dims_outside_and_draws_border() {
        let mut canvas = solid_pixmap(400, 500, 255, 255, 255);
        let rect = InsertRect {
            x: 200.0,
            y: 300.0,
            w: 400.0,
            h: 600.0,
        };
        // unit = 0.5 → rect spans (100,150)-(300,450) in the 400×400 canvas buffer.
        paint_insert_editor(
            &mut canvas,
            0.0,
            0.0,
            0.5,
            1.0,
            DocCanvas::PORTRAIT,
            rect,
            Some(2),
            None,
        );
        let outside = canvas.pixel(10, 10).unwrap();
        assert!(outside.red() < 200, "outside should be dimmed: {outside:?}");
        let inside = canvas.pixel(200, 300).unwrap();
        assert_eq!(
            (inside.red(), inside.green(), inside.blue()),
            (255, 255, 255)
        );
        // Border pixel picks up the accent color (reddish, unlike plain white).
        let border = canvas.pixel(100, 300).unwrap();
        assert_ne!(
            (border.red(), border.green(), border.blue()),
            (255, 255, 255)
        );
        // Active corner handle (index 2 = bottom-right at 300,450) is filled with accent.
        let handle = canvas.pixel(300, 450).unwrap();
        assert!(handle.red() > handle.blue());
    }

    #[test]
    fn insert_rect_full_constant_matches_canvas() {
        assert_eq!(InsertRect::FULL.x, 0.0);
        assert_eq!(InsertRect::FULL.w, BG_W);
        assert_eq!(InsertRect::FULL.h, BG_H);
        assert!(InsertRect::DEFAULT.normalized(DocCanvas::PORTRAIT) == InsertRect::DEFAULT);
        assert!(MIN_INSERT_SIDE > 0.0);
    }

    #[test]
    fn landscape_canvas_composes_landscape_document_and_thumbnail() {
        let page = DocCanvas::for_frame(1085, 734);
        assert_eq!((page.w, page.h), (1748.0, 1183.0));
        // Opaque 1085×734 frame art (aspect matches the canvas) fills the landscape canvas.
        let frame = FrameArt {
            pixmap: Arc::new(solid_pixmap(1085, 734, 90, 60, 40)),
            cutout: false,
        };
        let insert = InsertRect {
            x: 100.0,
            y: 100.0,
            w: 1548.0,
            h: 983.0,
        };
        let spec = plain_spec(874.0, 591.5, 400.0, 300.0);
        let doc = compose_document(1.0, page, Some(&frame), &[spec], true, insert);
        assert_eq!((doc.width(), doc.height()), (1748, 1183));
        // Center (inside the insert) shows the photo.
        let center = doc.pixel(874, 591).unwrap();
        assert_eq!((center.red(), center.green(), center.blue()), (200, 80, 40));
        // Outside the insert the frame covers the photo.
        let edge = doc.pixel(40, 40).unwrap();
        assert_eq!((edge.red(), edge.green(), edge.blue()), (90, 60, 40));
        // 2× export doubles both sides.
        let doc2 = compose_document(2.0, page, Some(&frame), &[], true, insert);
        assert_eq!((doc2.width(), doc2.height()), (3496, 2366));
        // Export dialog thumbnail keeps the landscape aspect (long side 332).
        let thumb = document_thumb(page, Some(&frame), &[], true, insert);
        assert_eq!((thumb.width(), thumb.height()), (332, 225));
        // The frame in a full-canvas insert still shows the photo everywhere inside.
        let free = compose_document(
            1.0,
            page,
            None,
            &[plain_spec(874.0, 591.5, 1748.0, 1183.0)],
            true,
            page.full(),
        );
        assert_eq!(free.width(), 1748);
        let corner = free.pixel(10, 10).unwrap();
        assert_eq!((corner.red(), corner.green(), corner.blue()), (200, 80, 40));
    }

    #[test]
    fn tile_cache_separates_photos_with_identical_pixels() {
        let photo = solid_pixmap(32, 24, 200, 80, 40);
        let style = Style::default();
        let first = build_tile(&photo, 101, 100.0, 80.0, &style, 1.0, false);
        let second = build_tile(&photo, 102, 100.0, 80.0, &style, 1.0, false);
        assert!(!Arc::ptr_eq(&first, &second));
    }
}
