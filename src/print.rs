use crate::model::DocCanvas;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FitMode {
    Exact,
    Contain,
    Cover,
}

impl FitMode {
    pub fn label(self) -> &'static str {
        match self {
            FitMode::Exact => "原尺寸",
            FitMode::Contain => "完整显示",
            FitMode::Cover => "填满纸张",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PrintPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub paper_mm: (f32, f32),
    pub dpi: u32,
    pub borderless: bool,
    pub fit: FitMode,
    pub safe_mm: f32,
}

impl PrintPreset {
    pub fn pixel_size(&self) -> (u32, u32) {
        let k = self.dpi as f32 / 25.4;
        (
            (self.paper_mm.0 * k).round().max(1.0) as u32,
            (self.paper_mm.1 * k).round().max(1.0) as u32,
        )
    }

    pub fn page_pt(&self) -> (f32, f32) {
        (self.paper_mm.0 / 25.4 * 72.0, self.paper_mm.1 / 25.4 * 72.0)
    }

    /// 纸张四周留白的像素宽度；无边距打印时为 0。
    pub fn content_margin_px(&self) -> f32 {
        if self.borderless {
            0.0
        } else {
            self.safe_px().round()
        }
    }

    /// 可用于排版的像素尺寸，有边距纸会扣除四周的安全区。
    pub fn content_size(&self) -> (f32, f32) {
        let (w, h) = self.pixel_size();
        let margin = self.content_margin_px();
        (
            (w as f32 - margin * 2.0).max(1.0),
            (h as f32 - margin * 2.0).max(1.0),
        )
    }

    /// Paper size in pixels, rotated to match a landscape canvas.
    pub fn oriented_pixel_size(&self, canvas: DocCanvas) -> (u32, u32) {
        let (w, h) = self.pixel_size();
        if canvas.is_landscape() && w < h {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Page size in points, rotated to match a landscape canvas.
    pub fn oriented_page_pt(&self, canvas: DocCanvas) -> (f32, f32) {
        let (w, h) = self.page_pt();
        if canvas.is_landscape() && w < h {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Paper size in millimetres, rotated to match a landscape canvas.
    pub fn oriented_paper_mm(&self, canvas: DocCanvas) -> (f32, f32) {
        if canvas.is_landscape() && self.paper_mm.0 < self.paper_mm.1 {
            (self.paper_mm.1, self.paper_mm.0)
        } else {
            self.paper_mm
        }
    }

    pub fn unit(&self, canvas: DocCanvas, fit: FitMode) -> f32 {
        let (w, h) = if canvas.is_landscape() {
            let (tw, th) = self.oriented_pixel_size(canvas);
            let margin = self.content_margin_px();
            (
                (tw as f32 - margin * 2.0).max(1.0),
                (th as f32 - margin * 2.0).max(1.0),
            )
        } else {
            self.content_size()
        };
        let sx = w / canvas.w;
        let sy = h / canvas.h;
        match fit {
            FitMode::Exact => 1.0,
            FitMode::Contain => sx.min(sy),
            FitMode::Cover => sx.max(sy),
        }
    }

    pub fn safe_px(&self) -> f32 {
        self.safe_mm * self.dpi as f32 / 25.4
    }

    pub fn exact_for(&self, canvas: DocCanvas) -> bool {
        self.oriented_pixel_size(canvas) == (canvas.w as u32, canvas.h as u32)
    }
}

pub const PRESETS: &[PrintPreset] = &[
    PrintPreset {
        id: "mi-6",
        name: "小米照片打印机 · 6 寸",
        paper_mm: (100.0, 148.0),
        dpi: 300,
        borderless: true,
        fit: FitMode::Exact,
        safe_mm: 3.0,
    },
    PrintPreset {
        id: "mi-3",
        name: "小米 · 3 寸背胶",
        paper_mm: (86.0, 102.0),
        dpi: 300,
        borderless: true,
        fit: FitMode::Cover,
        safe_mm: 3.0,
    },
    PrintPreset {
        id: "4x6",
        name: "4 × 6 无边框",
        paper_mm: (101.6, 152.4),
        dpi: 300,
        borderless: true,
        fit: FitMode::Cover,
        safe_mm: 3.0,
    },
    PrintPreset {
        id: "a4",
        name: "A4 照片纸",
        paper_mm: (210.0, 297.0),
        dpi: 300,
        borderless: false,
        fit: FitMode::Contain,
        safe_mm: 5.0,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BG_H, BG_W};

    fn preset(id: &str) -> &'static PrintPreset {
        PRESETS.iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn preset_pixels_and_printable_area_are_consistent() {
        let six = preset("mi-6");
        assert_eq!(six.pixel_size(), (1181, 1748));
        assert_eq!(six.content_margin_px(), 0.0);
        assert_eq!(six.content_size(), (1181.0, 1748.0));
        assert!(six.exact_for(DocCanvas::PORTRAIT));

        let a4 = preset("a4");
        assert_eq!(a4.pixel_size(), (2480, 3508));
        assert_eq!(a4.content_margin_px(), 59.0);
        assert_eq!(a4.content_size(), (2362.0, 3390.0));
        assert!(!a4.exact_for(DocCanvas::PORTRAIT));
        assert!((a4.unit(DocCanvas::PORTRAIT, FitMode::Contain) - 3390.0 / BG_H).abs() < 1e-4);
        assert_eq!(a4.unit(DocCanvas::PORTRAIT, FitMode::Cover), 2362.0 / BG_W);
        assert_eq!(a4.unit(DocCanvas::PORTRAIT, FitMode::Exact), 1.0);
    }

    #[test]
    fn landscape_canvas_rotates_paper_and_units() {
        let page = DocCanvas::for_frame(1085, 734);
        assert_eq!((page.w, page.h), (1748.0, 1183.0));
        let six = preset("mi-6");
        // 100×148mm paper rotates to 148×100mm for a landscape canvas.
        assert_eq!(six.oriented_pixel_size(page), (1748, 1181));
        assert_eq!(six.oriented_paper_mm(page), (148.0, 100.0));
        assert_eq!(
            six.oriented_page_pt(page),
            (148.0 / 25.4 * 72.0, 100.0 / 25.4 * 72.0)
        );
        assert_eq!(six.unit(page, FitMode::Exact), 1.0);
        assert!((six.unit(page, FitMode::Contain) - 1181.0 / 1183.0).abs() < 1e-4);
        let a4 = preset("a4");
        assert_eq!(a4.oriented_pixel_size(page), (3508, 2480));
        assert!((a4.unit(page, FitMode::Contain) - 3390.0 / page.w).abs() < 1e-4);
        assert_eq!(a4.unit(page, FitMode::Cover), 2362.0 / page.h);
    }
}
