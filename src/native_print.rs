use tiny_skia::Pixmap;

use crate::model::DocCanvas;
use crate::print::PrintPreset;

pub fn payload(pix: &Pixmap, preset: &PrintPreset, _canvas: DocCanvas) -> Result<Vec<u8>, String> {
    #[cfg(target_os = "macos")]
    {
        crate::paint::encode_jpeg_with_dpi(pix, preset.dpi)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let jpeg = crate::paint::encode_jpeg_with_dpi(pix, preset.dpi)?;
        let (pw, ph) = preset.oriented_page_pt(_canvas);
        Ok(crate::pdf::single_image_pdf(
            &jpeg,
            pix.width(),
            pix.height(),
            pw,
            ph,
        ))
    }
}

#[cfg(target_os = "macos")]
pub fn printer_names() -> Vec<String> {
    use objc2_app_kit::NSPrinter;
    NSPrinter::printerNames()
        .to_vec()
        .iter()
        .map(|name| name.to_string())
        .collect()
}

#[cfg(not(target_os = "macos"))]
pub fn printer_names() -> Vec<String> {
    Vec::new()
}

#[cfg(target_os = "macos")]
pub fn printer_statuses() -> std::collections::HashMap<String, bool> {
    use std::collections::HashMap;
    use std::process::Command;

    let mut map = HashMap::new();
    let Ok(output) = Command::new("lpstat").args(["-l", "-p"]).output() else {
        return map;
    };
    if !output.status.success() {
        return map;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut blocks: Vec<String> = Vec::new();
    for line in text.lines() {
        if !line.starts_with(char::is_whitespace) {
            blocks.push(line.to_string());
        } else if let Some(block) = blocks.last_mut() {
            block.push('\n');
            block.push_str(line);
        }
    }
    for name in printer_names() {
        if let Some(block) = blocks.iter().find(|b| b.contains(&name)) {
            map.insert(name, !block.contains("offline-report"));
        }
    }
    map
}

#[cfg(not(target_os = "macos"))]
pub fn printer_statuses() -> std::collections::HashMap<String, bool> {
    std::collections::HashMap::new()
}

#[cfg(target_os = "macos")]
pub fn default_printer_name() -> Option<String> {
    use objc2_app_kit::NSPrintInfo;
    NSPrintInfo::defaultPrinter().map(|p| p.name().to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn default_printer_name() -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
pub fn print(
    data: &[u8],
    preset: &PrintPreset,
    canvas: DocCanvas,
    _title: &str,
    printer: Option<&str>,
    copies: u32,
) -> Result<String, String> {
    use objc2::{AnyThread as _, MainThreadMarker, MainThreadOnly as _};
    use objc2_app_kit::{
        NSImage, NSImageScaling, NSImageView, NSPaperOrientation, NSPrintCopies, NSPrintInfo,
        NSPrintOperation, NSPrinter,
    };
    use objc2_foundation::{NSData, NSNumber, NSPoint, NSRect, NSSize, NSString};

    let Some(mtm) = MainThreadMarker::new() else {
        return Err("打印需要在主线程运行".into());
    };
    let bytes = NSData::with_bytes(data);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &bytes) else {
        return Err("打印图像解码失败".into());
    };
    let (pw, ph) = preset.oriented_page_pt(canvas);
    let size = NSSize::new(pw as f64, ph as f64);
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), size);
    let view = NSImageView::initWithFrame(NSImageView::alloc(mtm), frame);
    view.setImage(Some(&image));
    view.setImageScaling(NSImageScaling::ScaleAxesIndependently);

    let info = NSPrintInfo::init(NSPrintInfo::alloc());
    info.setUpPrintOperationDefaultValues();
    // AppKit expects the paper size in portrait orientation; landscape output is requested
    // through the orientation flag so printer paper matching stays intact.
    let (paper_w, paper_h) = preset.page_pt();
    info.setPaperSize(NSSize::new(paper_w as f64, paper_h as f64));
    if canvas.is_landscape() {
        info.setOrientation(NSPaperOrientation::Landscape);
    }
    info.setLeftMargin(0.0);
    info.setRightMargin(0.0);
    info.setTopMargin(0.0);
    info.setBottomMargin(0.0);
    info.setHorizontallyCentered(true);
    info.setVerticallyCentered(true);
    info.setScalingFactor(1.0);
    if let Some(name) = printer {
        let ns_name = NSString::from_str(name);
        let Some(p) = NSPrinter::printerWithName(&ns_name) else {
            return Err(format!("找不到打印机：{name}"));
        };
        info.setPrinter(&p);
    }
    unsafe {
        let settings = info.printSettings();
        settings.insert(NSPrintCopies, &NSNumber::numberWithInt(copies as i32));
    }

    let op = NSPrintOperation::printOperationWithView_printInfo(&view, &info);
    op.setShowsPrintPanel(false);
    op.setShowsProgressPanel(true);
    if op.runOperation() {
        Ok("已提交打印任务".into())
    } else {
        Err("打印未完成，请检查打印机状态".into())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn print(
    data: &[u8],
    preset: &PrintPreset,
    _canvas: DocCanvas,
    title: &str,
    printer: Option<&str>,
    copies: u32,
) -> Result<String, String> {
    use crate::model::sanitize_base_name;

    let copies = copies.clamp(1, 10);
    let base = sanitize_base_name(title);
    let name = format!(
        "{}-{}.pdf",
        if base.is_empty() {
            "打印作品"
        } else {
            &base
        },
        preset.id
    );
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, data).map_err(|e| format!("写入打印文件失败：{e}"))?;

    #[cfg(target_os = "windows")]
    {
        let _ = printer;
        let escaped = path.display().to_string().replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference = 'Stop'; for ($i = 0; $i -lt {copies}; $i++) {{ Start-Process -FilePath '{escaped}' -Verb Print }}"
        );
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .status()
            .map_err(|e| format!("启动打印失败：{e}"))?;
        if !status.success() {
            return Err("启动打印失败，请检查默认打印机和 PDF 打开方式".into());
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let mut cmd = std::process::Command::new("lp");
        if let Some(p) = printer {
            cmd.arg("-d").arg(p);
        }
        let output = cmd
            .arg("-n")
            .arg(copies.to_string())
            .arg(&path)
            .output()
            .map_err(|e| format!("启动打印失败：{e}"))?;
        if !output.status.success() {
            let detail = String::from_utf8_lossy(&output.stderr);
            let detail = detail.trim();
            return Err(if detail.is_empty() {
                "提交打印任务失败".into()
            } else {
                format!("提交打印任务失败：{detail}")
            });
        }
    }

    Ok(format!("已提交打印任务 · {}", path.display()))
}
