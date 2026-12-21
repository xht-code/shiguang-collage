use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::RenderImage;
use tiny_skia::Pixmap;

use crate::model::{DocCanvas, InsertRect};
use crate::paint::{self, FrameArt};

pub const FRAME_THUMB_W: u32 = 96;
pub const FRAME_THUMB_H: u32 = 142;
pub const FRAME_IMAGE_MAX: u32 = 2400;

/// Preview card size for a frame artwork: landscape artwork gets a landscape card.
pub fn frame_thumb_pixmap_for(pixmap: &Pixmap) -> Pixmap {
    let (tw, th) = if pixmap.width() > pixmap.height() {
        (FRAME_THUMB_H, FRAME_THUMB_W)
    } else {
        (FRAME_THUMB_W, FRAME_THUMB_H)
    };
    paint::frame_thumb_pixmap(pixmap, tw, th)
}

#[derive(Clone)]
pub struct CustomFrame {
    pub id: String,
    pub name: String,
    pub insert: InsertRect,
    pub art: FrameArt,
    pub thumb: Arc<RenderImage>,
}

impl fmt::Debug for CustomFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomFrame")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("insert", &self.insert)
            .field("cutout", &self.art.cutout)
            .finish_non_exhaustive()
    }
}

impl PartialEq for CustomFrame {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.insert == other.insert
            && self.art.cutout == other.art.cutout
            && Arc::ptr_eq(&self.art.pixmap, &other.art.pixmap)
    }
}

impl CustomFrame {
    pub fn new(id: String, name: String, insert: InsertRect, art: FrameArt) -> Self {
        let canvas = DocCanvas::for_frame(art.pixmap.width(), art.pixmap.height());
        let thumb = paint::render_image_from_pixmap(&frame_thumb_pixmap_for(&art.pixmap));
        Self {
            id,
            name,
            insert: insert.normalized(canvas),
            art,
            thumb,
        }
    }
}

#[cfg(target_os = "macos")]
fn platform_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join("Library")
            .join("Application Support")
            .join("ShiguangCollage")
            .join("frames")
    })
}

#[cfg(target_os = "windows")]
fn platform_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("ShiguangCollage").join("frames"))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(|x| PathBuf::from(x).join("shiguang-collage").join("frames"))
        .or_else(|| {
            std::env::var_os("HOME").map(|h| {
                PathBuf::from(h)
                    .join(".config")
                    .join("shiguang-collage")
                    .join("frames")
            })
        })
}

pub fn frames_root() -> PathBuf {
    platform_dir().unwrap_or_else(|| std::env::temp_dir().join("shiguang-collage-frames"))
}

/// Collapses whitespace, strips control characters and clamps the length of a frame name.
pub fn clean_frame_name(input: &str) -> String {
    let filtered: String = input
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = filtered.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed: String = collapsed.chars().take(20).collect();
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        "我的相框".into()
    } else {
        trimmed.to_string()
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn meta_text(name: &str, insert: InsertRect, canvas: DocCanvas) -> String {
    let clean = name.replace(['\n', '\r'], " ");
    format!(
        "name={}\nx={}\ny={}\nw={}\nh={}\ncw={}\nch={}\n",
        clean, insert.x, insert.y, insert.w, insert.h, canvas.w, canvas.h
    )
}

pub fn parse_meta(text: &str) -> (Option<String>, Option<InsertRect>, Option<DocCanvas>) {
    let mut name: Option<String> = None;
    let mut x = None;
    let mut y = None;
    let mut w = None;
    let mut h = None;
    let mut cw = None;
    let mut ch = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "name" => name = Some(value.to_string()),
            "x" => x = value.parse::<f32>().ok(),
            "y" => y = value.parse::<f32>().ok(),
            "w" => w = value.parse::<f32>().ok(),
            "h" => h = value.parse::<f32>().ok(),
            "cw" => cw = value.parse::<f32>().ok(),
            "ch" => ch = value.parse::<f32>().ok(),
            _ => {}
        }
    }
    let canvas = match (cw, ch) {
        (Some(cw), Some(ch)) if cw.is_finite() && ch.is_finite() && cw > 0.0 && ch > 0.0 => {
            Some(DocCanvas { w: cw, h: ch })
        }
        _ => None,
    };
    let insert = match (x, y, w, h) {
        (Some(x), Some(y), Some(w), Some(h)) => Some(InsertRect { x, y, w, h }),
        _ => None,
    };
    (name.filter(|n| !n.trim().is_empty()), insert, canvas)
}

pub fn load_custom_frames() -> Vec<CustomFrame> {
    load_custom_frames_from(&frames_root())
}

pub fn load_custom_frames_from(root: &Path) -> Vec<CustomFrame> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(id) = dir.file_name().and_then(|n| n.to_str()).map(String::from) else {
            continue;
        };
        if !valid_id(&id) {
            continue;
        }
        let Ok(meta) = std::fs::read_to_string(dir.join("meta.txt")) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(dir.join("frame.png")) else {
            continue;
        };
        let Ok(img) = image::load_from_memory(&bytes) else {
            continue;
        };
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            continue;
        }
        let pixmap = Arc::new(paint::premultiply_rgba(&rgba));
        let canvas = DocCanvas::for_frame(w, h);
        let detected = detect_insert_rect(&pixmap);
        let cutout = detected.is_some();
        let (name, insert, meta_canvas) = parse_meta(&meta);
        let Some(insert) = insert else {
            continue;
        };
        let insert = match meta_canvas {
            Some(src) if (src.w - canvas.w).abs() < 0.5 && (src.h - canvas.h).abs() < 0.5 => {
                insert.normalized(canvas)
            }
            // Legacy meta.txt (portrait canvas coordinates) or a frame whose canvas changed:
            // re-project the rect through the artwork's normalized coordinates.
            other => remap_insert(insert, other.unwrap_or(DocCanvas::PORTRAIT), canvas, w, h),
        };
        let name = name
            .map(|n| clean_frame_name(&n))
            .unwrap_or_else(|| "自定义相框".into());
        out.push(CustomFrame::new(
            id,
            name,
            insert,
            FrameArt { pixmap, cutout },
        ));
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

pub fn save_custom_frame(
    id: &str,
    name: &str,
    insert: InsertRect,
    art: &FrameArt,
) -> Result<(), String> {
    save_custom_frame_in(&frames_root(), id, name, insert, art)
}

pub fn save_custom_frame_in(
    root: &Path,
    id: &str,
    name: &str,
    insert: InsertRect,
    art: &FrameArt,
) -> Result<(), String> {
    if !valid_id(id) {
        return Err("相框标识无效".into());
    }
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建目录：{e}"))?;
    let png = paint::encode_png(&art.pixmap)?;
    std::fs::write(dir.join("frame.png"), png).map_err(|e| format!("写入相框图片失败：{e}"))?;
    let canvas = DocCanvas::for_frame(art.pixmap.width(), art.pixmap.height());
    let meta = meta_text(&clean_frame_name(name), insert.normalized(canvas), canvas);
    std::fs::write(dir.join("meta.txt"), meta).map_err(|e| format!("写入相框信息失败：{e}"))?;
    Ok(())
}

pub fn delete_custom_frame(id: &str) -> Result<(), String> {
    delete_custom_frame_in(&frames_root(), id)
}

pub fn delete_custom_frame_in(root: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Ok(());
    }
    let dir = root.join(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("删除相框失败：{e}"))?;
    }
    Ok(())
}

pub fn sync_custom_frames(current: &[CustomFrame], target: &[CustomFrame]) -> Result<(), String> {
    sync_custom_frames_in(&frames_root(), current, target)
}

/// Makes the persisted frame library match `target`, saving additions and edits before removals.
pub fn sync_custom_frames_in(
    root: &Path,
    current: &[CustomFrame],
    target: &[CustomFrame],
) -> Result<(), String> {
    for frame in target {
        if !current.contains(frame) {
            save_custom_frame_in(root, &frame.id, &frame.name, frame.insert, &frame.art)?;
        }
    }
    for frame in current {
        if !target.iter().any(|candidate| candidate.id == frame.id) {
            delete_custom_frame_in(root, &frame.id)?;
        }
    }
    Ok(())
}

pub fn frame_dir_exists(id: &str) -> bool {
    valid_id(id) && frames_root().join(id).exists()
}

/// Maps an insert rect from one canvas coordinate system to another, assuming the artwork is
/// uniformly scaled and centered to fit each canvas (the same placement `scale_frame` uses).
fn remap_insert(rect: InsertRect, src: DocCanvas, dst: DocCanvas, fw: u32, fh: u32) -> InsertRect {
    let fw = fw.max(1) as f32;
    let fh = fh.max(1) as f32;
    let fit = |c: DocCanvas| {
        let s = (c.w / fw).min(c.h / fh);
        (s, (c.w - fw * s) / 2.0, (c.h - fh * s) / 2.0)
    };
    let (ss, sox, soy) = fit(src);
    let (ds, dox, doy) = fit(dst);
    let map = |x: f32, y: f32| (dox + (x - sox) / ss * ds, doy + (y - soy) / ss * ds);
    let (x0, y0) = map(rect.x, rect.y);
    let (x1, y1) = map(rect.right(), rect.bottom());
    InsertRect {
        x: x0.round(),
        y: y0.round(),
        w: (x1 - x0).round(),
        h: (y1 - y0).round(),
    }
    .normalized(dst)
}

/// Finds the transparent opening in a frame artwork (the connected transparent region
/// containing the canvas center, or the transparent pixel nearest to it) and maps it into
/// the frame canvas (orientation and aspect follow the artwork). Returns `None` when the
/// artwork has no usable opening.
pub fn detect_insert_rect(img: &Pixmap) -> Option<InsertRect> {
    let iw = img.width();
    let ih = img.height();
    if iw == 0 || ih == 0 {
        return None;
    }
    let canvas = DocCanvas::for_frame(iw, ih);
    let fw = iw as f32;
    let fh = ih as f32;
    let scale = (canvas.w / fw).min(canvas.h / fh);
    let off_x = (canvas.w - fw * scale) / 2.0;
    let off_y = (canvas.h - fh * scale) / 2.0;
    let pixels = img.pixels();
    const ALPHA_THRESHOLD: u8 = 24;

    let idx_of = |x: usize, y: usize| y * iw as usize + x;
    // Seed: transparent pixel closest to the artwork center.
    let (cx, cy) = (iw as i64 / 2, ih as i64 / 2);
    let mut seed: Option<(u32, u32)> = None;
    let mut best_dist = i64::MAX;
    for y in 0..ih {
        for x in 0..iw {
            if pixels[idx_of(x as usize, y as usize)].alpha() < ALPHA_THRESHOLD {
                let dx = x as i64 - cx;
                let dy = y as i64 - cy;
                let d = dx * dx + dy * dy;
                if d < best_dist {
                    best_dist = d;
                    seed = Some((x, y));
                }
            }
        }
    }
    let (sx, sy) = seed?;

    let mut visited = vec![false; (iw as usize) * (ih as usize)];
    let mut stack = vec![(sx, sy)];
    visited[idx_of(sx as usize, sy as usize)] = true;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (sx, sy, sx, sy);
    let mut count: u64 = 0;
    while let Some((x, y)) = stack.pop() {
        count += 1;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        let neighbors = [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ];
        for (nx, ny) in neighbors {
            if nx >= iw || ny >= ih {
                continue;
            }
            let idx = idx_of(nx as usize, ny as usize);
            if !visited[idx] && pixels[idx].alpha() < ALPHA_THRESHOLD {
                visited[idx] = true;
                stack.push((nx, ny));
            }
        }
    }
    let total = (iw as u64) * (ih as u64);
    if count < 64 || (count as f32) < total as f32 * 0.01 {
        return None;
    }
    let x0 = off_x + min_x as f32 * scale;
    let y0 = off_y + min_y as f32 * scale;
    let x1 = off_x + (max_x as f32 + 1.0) * scale;
    let y1 = off_y + (max_y as f32 + 1.0) * scale;
    let rect = InsertRect {
        x: x0.round(),
        y: y0.round(),
        w: (x1 - x0).round(),
        h: (y1 - y0).round(),
    }
    .normalized(canvas);
    if rect.w < 80.0 || rect.h < 80.0 {
        return None;
    }
    if rect.w * rect.h < canvas.w * canvas.h * 0.03 {
        return None;
    }
    Some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FrameChoice, History, LayoutKind, Snapshot};
    use crate::paint::premultiply_rgba;
    use tiny_skia::Color;

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "framely-test-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ))
    }

    fn frame_pixmap(w: u32, h: u32, hole: Option<(u32, u32, u32, u32)>) -> Pixmap {
        let mut rgba = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 180, 160, 255]));
        if let Some((x0, y0, hw, hh)) = hole {
            for y in y0..(y0 + hh).min(h) {
                for x in x0..(x0 + hw).min(w) {
                    rgba.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
                }
            }
        }
        premultiply_rgba(&rgba)
    }

    #[test]
    fn meta_roundtrip() {
        let insert = InsertRect {
            x: 120.5,
            y: 200.0,
            w: 600.0,
            h: 900.25,
        };
        let text = meta_text("我的\n相框", insert, DocCanvas::PORTRAIT);
        let (name, parsed, canvas) = parse_meta(&text);
        assert_eq!(name.as_deref(), Some("我的 相框"));
        let parsed = parsed.unwrap();
        assert!((parsed.x - 120.5).abs() < 0.001);
        assert!((parsed.h - 900.25).abs() < 0.001);
        assert_eq!(canvas, Some(DocCanvas::PORTRAIT));
        assert!(parse_meta("garbage").1.is_none());
        // Legacy meta without canvas keys still parses its rect.
        let (_, legacy, canvas) = parse_meta("name=旧相框\nx=1\ny=2\nw=3\nh=4\n");
        assert!(legacy.is_some());
        assert!(canvas.is_none());
    }

    #[test]
    fn save_load_delete_custom_frame_roundtrip() {
        let root = temp_root("roundtrip");
        let pix = frame_pixmap(300, 450, Some((60, 90, 180, 270)));
        let insert = InsertRect {
            x: 150.0,
            y: 180.0,
            w: 500.0,
            h: 700.0,
        };
        let art = FrameArt {
            pixmap: Arc::new(pix),
            cutout: true,
        };
        save_custom_frame_in(&root, "f-1", "  木纹 相框 ", insert, &art).unwrap();
        let loaded = load_custom_frames_from(&root);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "f-1");
        assert_eq!(loaded[0].name, "木纹 相框");
        assert!((loaded[0].insert.x - 150.0).abs() < 0.01);
        assert!((loaded[0].insert.w - 500.0).abs() < 0.01);
        assert!(loaded[0].art.cutout);
        assert_eq!(
            (loaded[0].art.pixmap.width(), loaded[0].art.pixmap.height()),
            (300, 450)
        );
        let px = loaded[0].art.pixmap.pixel(10, 10).unwrap();
        assert_eq!(
            (px.red(), px.green(), px.blue(), px.alpha()),
            (200, 180, 160, 255)
        );
        let hole = loaded[0].art.pixmap.pixel(100, 100).unwrap();
        assert_eq!(hole.alpha(), 0);

        delete_custom_frame_in(&root, "f-1").unwrap();
        assert!(load_custom_frames_from(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn save_rejects_unsafe_ids() {
        let root = temp_root("unsafe");
        let art = FrameArt {
            pixmap: Arc::new(frame_pixmap(50, 50, None)),
            cutout: false,
        };
        assert!(save_custom_frame_in(&root, "../evil", "x", InsertRect::DEFAULT, &art).is_err());
        assert!(delete_custom_frame_in(&root, "no/such").is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn load_requires_persisted_insert_metadata() {
        let root = temp_root("missing-meta");
        let art = FrameArt {
            pixmap: Arc::new(frame_pixmap(300, 450, Some((60, 90, 180, 270)))),
            cutout: true,
        };
        save_custom_frame_in(&root, "f-1", "相框", InsertRect::DEFAULT, &art).unwrap();
        std::fs::remove_file(root.join("f-1").join("meta.txt")).unwrap();
        assert!(load_custom_frames_from(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sync_custom_frames_restores_edits_and_removals() {
        let root = temp_root("sync");
        let art = FrameArt {
            pixmap: Arc::new(frame_pixmap(300, 450, Some((60, 90, 180, 270)))),
            cutout: true,
        };
        let original = CustomFrame::new(
            "f-1".into(),
            "原相框".into(),
            InsertRect::DEFAULT,
            art.clone(),
        );
        let edited = CustomFrame::new(
            "f-1".into(),
            "新相框".into(),
            InsertRect {
                x: 120.0,
                y: 160.0,
                w: 600.0,
                h: 900.0,
            },
            art,
        );

        sync_custom_frames_in(&root, &[], std::slice::from_ref(&original)).unwrap();
        let loaded = load_custom_frames_from(&root);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "原相框");

        let loaded = load_custom_frames_from(&root);
        sync_custom_frames_in(&root, &loaded, std::slice::from_ref(&edited)).unwrap();
        let loaded = load_custom_frames_from(&root);
        assert_eq!(loaded[0].name, "新相框");
        assert!((loaded[0].insert.w - 600.0).abs() < 0.01);

        sync_custom_frames_in(&root, &loaded, &[]).unwrap();
        assert!(load_custom_frames_from(&root).is_empty());
        assert!(!root.join("f-1").exists());

        sync_custom_frames_in(&root, &[], std::slice::from_ref(&original)).unwrap();
        let restored = load_custom_frames_from(&root);
        assert_eq!(restored[0].name, "原相框");
        assert!((restored[0].insert.w - InsertRect::DEFAULT.w).abs() < 0.01);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn frame_library_is_included_in_history_snapshots() {
        let art = FrameArt {
            pixmap: Arc::new(frame_pixmap(300, 450, Some((60, 90, 180, 270)))),
            cutout: true,
        };
        let frame = CustomFrame::new("f-1".into(), "我的相框".into(), InsertRect::DEFAULT, art);
        let snapshot = |choice: FrameChoice, frames: Vec<CustomFrame>| Snapshot {
            items: Vec::new(),
            selected_id: None,
            layout: LayoutKind::Grid,
            gap: 14.0,
            margin: 20.0,
            batch_margin: 20.0,
            clip_to_frame: true,
            frame_choice: choice,
            custom_frames: frames,
        };
        let mut history = History::new();
        history.push_initial(snapshot(FrameChoice::Builtin, Vec::new()));
        let with_frame = snapshot(FrameChoice::Custom("f-1".into()), vec![frame.clone()]);
        assert!(history.record(with_frame.clone()));
        assert!(
            !history.record(with_frame),
            "unchanged frame library deduplicates"
        );
        assert!(history.undo().unwrap().custom_frames.is_empty());
        let restored = history.redo().unwrap();
        assert_eq!(restored.frame_choice, FrameChoice::Custom("f-1".into()));
        assert_eq!(restored.custom_frames, vec![frame]);
    }

    #[test]
    fn detects_transparent_opening_in_canvas_coordinates() {
        // 1181×1748 artwork with a transparent hole at (200,300)-(700,1100).
        let pix = frame_pixmap(1181, 1748, Some((200, 300, 500, 800)));
        let rect = detect_insert_rect(&pix).unwrap();
        assert!((rect.x - 200.0).abs() <= 1.0, "{rect:?}");
        assert!((rect.y - 300.0).abs() <= 1.0, "{rect:?}");
        assert!((rect.w - 500.0).abs() <= 2.0, "{rect:?}");
        assert!((rect.h - 800.0).abs() <= 2.0, "{rect:?}");
    }

    #[test]
    fn detects_hole_on_scaled_artwork_and_ignores_outer_corners() {
        // 600×600 artwork on its square canvas (1748×1748): hole 100..500 in art pixels.
        let mut rgba = image::RgbaImage::from_pixel(600, 600, image::Rgba([180, 140, 100, 255]));
        for y in 100..500 {
            for x in 100..500 {
                rgba.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
            }
        }
        // Transparent outer corners must not enlarge the opening.
        for y in 0..10 {
            for x in 0..10 {
                rgba.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
            }
        }
        let pix = premultiply_rgba(&rgba);
        let rect = detect_insert_rect(&pix).unwrap();
        let canvas = DocCanvas::for_frame(600, 600);
        let scale = canvas.w / 600.0;
        let off_x = (canvas.w - 600.0 * scale) / 2.0;
        let off_y = (canvas.h - 600.0 * scale) / 2.0;
        assert!((rect.x - (off_x + 100.0 * scale)).abs() <= 2.0, "{rect:?}");
        assert!((rect.y - (off_y + 100.0 * scale)).abs() <= 2.0, "{rect:?}");
        assert!((rect.w - 400.0 * scale).abs() <= 4.0, "{rect:?}");
        assert!((rect.h - 400.0 * scale).abs() <= 4.0, "{rect:?}");
    }

    #[test]
    fn landscape_artwork_detects_hole_in_landscape_canvas() {
        // 1085×734 landscape artwork with a transparent opening at (50, 46)-(1040, 660).
        let pix = frame_pixmap(1085, 734, Some((50, 46, 990, 614)));
        let canvas = DocCanvas::for_frame(1085, 734);
        assert_eq!((canvas.w, canvas.h), (1748.0, 1183.0));
        let rect = detect_insert_rect(&pix).unwrap();
        let k = canvas.w / 1085.0;
        assert!((rect.x - 50.0 * k).abs() <= 2.0, "{rect:?}");
        assert!((rect.y - 46.0 * k).abs() <= 2.0, "{rect:?}");
        assert!((rect.w - 990.0 * k).abs() <= 3.0, "{rect:?}");
        assert!((rect.h - 614.0 * k).abs() <= 3.0, "{rect:?}");
        assert!(rect.w > canvas.w * 0.85 && rect.h > canvas.h * 0.8);
    }

    #[test]
    fn legacy_portrait_meta_is_remapped_for_landscape_frames() {
        let root = temp_root("legacy-landscape");
        let pix = frame_pixmap(1085, 734, Some((50, 46, 990, 614)));
        // Legacy meta recorded in portrait canvas coordinates (no cw/ch keys).
        let legacy_scale = (crate::model::BG_W / 1085.0).min(crate::model::BG_H / 734.0);
        let off_y = (crate::model::BG_H - 734.0 * legacy_scale) / 2.0;
        let legacy = InsertRect {
            x: (50.0 * legacy_scale).round(),
            y: (off_y + 46.0 * legacy_scale).round(),
            w: (990.0 * legacy_scale).round(),
            h: (614.0 * legacy_scale).round(),
        };
        let dir = root.join("f-1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("frame.png"), paint::encode_png(&pix).unwrap()).unwrap();
        std::fs::write(
            dir.join("meta.txt"),
            format!(
                "name=横版\nx={}\ny={}\nw={}\nh={}\n",
                legacy.x, legacy.y, legacy.w, legacy.h
            ),
        )
        .unwrap();
        let loaded = load_custom_frames_from(&root);
        assert_eq!(loaded.len(), 1);
        let insert = loaded[0].insert;
        // 990 art px wide of 1085 → 1595 canvas px wide of 1748.
        assert!(
            (insert.w - 990.0 / 1085.0 * 1748.0).abs() <= 3.0,
            "{insert:?}"
        );
        assert!(
            (insert.h - 614.0 / 734.0 * 1183.0).abs() <= 3.0,
            "{insert:?}"
        );
        assert!(insert.x >= 0.0 && insert.right() <= 1748.0);
        assert!(insert.y >= 0.0 && insert.bottom() <= 1183.0);
        // Landscape frames get a landscape thumbnail card.
        let thumb_size = loaded[0].thumb.size(0);
        assert!(thumb_size.width.0 > thumb_size.height.0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn opaque_artwork_has_no_detected_opening() {
        let pix = frame_pixmap(400, 600, None);
        assert!(detect_insert_rect(&pix).is_none());
    }

    #[test]
    fn clean_frame_name_trims_and_falls_back() {
        assert_eq!(clean_frame_name("  我的   相框  "), "我的 相框");
        assert_eq!(clean_frame_name("   "), "我的相框");
        assert_eq!(clean_frame_name("a\nb\tc"), "a b c");
        assert_eq!(clean_frame_name(&"长".repeat(40)).chars().count(), 20);
        let mut solid = Pixmap::new(4, 4).unwrap();
        solid.fill(Color::from_rgba8(255, 255, 255, 255));
        assert!(detect_insert_rect(&solid).is_none());
    }
}
