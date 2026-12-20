#!/usr/bin/env python3
"""从 1024px 母版生成 macOS(.icns/.iconset) 与 Windows(.ico + PNG) 全套图标。

用法：
    python3 scripts/gen_icons.py

母版来源（assets/logo/src/）：
    master-macos-1024.png / master-macos-small-1024.png
        1024 画布，824×824 主体 + 四周 100px 透明留白 + 轻微投影（Apple 图标网格）
    master-windows-1024.png / master-windows-small-1024.png
        1024 满幅超椭圆圆角（Windows / Linux 通用），small 为 ≤64px 的简化版

重新渲染 SVG 母版（需要 Chrome）：
    CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    见 README「应用图标」一节
"""
from __future__ import annotations

import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "assets" / "logo" / "src"
OUT = ROOT / "assets" / "logo"

MAC_SIZES = {
    "icon_16x16.png": ("mac-small", 16),
    "icon_16x16@2x.png": ("mac-small", 32),
    "icon_32x32.png": ("mac-small", 32),
    "icon_32x32@2x.png": ("mac-small", 64),
    "icon_128x128.png": ("mac", 128),
    "icon_128x128@2x.png": ("mac", 256),
    "icon_256x256.png": ("mac", 256),
    "icon_256x256@2x.png": ("mac", 512),
    "icon_512x512.png": ("mac", 512),
    "icon_512x512@2x.png": ("mac", 1024),
}

WIN_PNGS = [
    ("icon-16.png", "win-small", 16),
    ("icon-20.png", "win-small", 20),
    ("icon-24.png", "win-small", 24),
    ("icon-32.png", "win-small", 32),
    ("icon-40.png", "win-small", 40),
    ("icon-48.png", "win-small", 48),
    ("icon-64.png", "win-small", 64),
    ("icon-128.png", "win", 128),
    ("icon-256.png", "win", 256),
    ("icon-512.png", "win", 512),
    ("icon-1024.png", "win", 1024),
]

# (size, source) — <128 用 BMP 条目兼容旧版 Shell，128/256 用 PNG 压缩条目
ICO_ENTRIES = [
    (16, "win-small"),
    (20, "win-small"),
    (24, "win-small"),
    (32, "win-small"),
    (40, "win-small"),
    (48, "win-small"),
    (64, "win-small"),
    (128, "win"),
    (256, "win"),
]


def resize(master: Image.Image, size: int) -> Image.Image:
    if master.size == (size, size):
        return master.copy()
    return master.resize((size, size), Image.Resampling.LANCZOS)


def load_masters() -> dict[str, Image.Image]:
    files = {
        "mac": "master-macos-1024.png",
        "mac-small": "master-macos-small-1024.png",
        "win": "master-windows-1024.png",
        "win-small": "master-windows-small-1024.png",
    }
    masters = {}
    for key, name in files.items():
        img = Image.open(SRC / name).convert("RGBA")
        assert img.size == (1024, 1024), f"{name} must be 1024x1024, got {img.size}"
        masters[key] = img
    return masters


def bmp_entry(img: Image.Image) -> bytes:
    """32-bit BGRA DIB + AND mask（ICO 小尺寸条目）。"""
    w, h = img.size
    px = img.load()
    rows = []
    mask_rows = []
    mask_row_bytes = ((w + 31) // 32) * 4
    for y in range(h - 1, -1, -1):
        row = bytearray()
        mask = bytearray(mask_row_bytes)
        for x in range(w):
            r, g, b, a = px[x, y]
            row += bytes((b, g, r, a))
            if a < 128:
                mask[x // 8] |= 0x80 >> (x % 8)
        rows.append(bytes(row))
        mask_rows.append(bytes(mask))
    image_bytes = b"".join(rows) + b"".join(mask_rows)
    header = struct.pack(
        "<IiiHHIIiiII",
        40,          # biSize
        w,           # biWidth
        h * 2,       # biHeight（XOR + AND 两倍）
        1,           # biPlanes
        32,          # biBitCount
        0,           # BI_RGB
        len(image_bytes),
        0, 0, 0, 0,
    )
    return header + image_bytes


def png_entry(img: Image.Image) -> bytes:
    import io

    buf = io.BytesIO()
    img.save(buf, format="PNG", optimize=True)
    return buf.getvalue()


def build_ico(masters: dict[str, Image.Image], out_path: Path) -> None:
    blobs = []
    for size, src in ICO_ENTRIES:
        img = resize(masters[src], size)
        blobs.append((size, png_entry(img) if size >= 128 else bmp_entry(img)))
    header = struct.pack("<HHH", 0, 1, len(blobs))
    offset = 6 + 16 * len(blobs)
    entries = b""
    for size, data in blobs:
        entries += struct.pack(
            "<BBBBHHII",
            0 if size == 256 else size,
            0 if size == 256 else size,
            0,
            0,
            1,
            32,
            len(data),
            offset,
        )
        offset += len(data)
    out_path.write_bytes(header + entries + b"".join(data for _, data in blobs))


def build_macos(masters: dict[str, Image.Image]) -> None:
    iconset = OUT / "AppIcon.iconset"
    if iconset.exists():
        shutil.rmtree(iconset)
    iconset.mkdir(parents=True)
    for name, (src, size) in MAC_SIZES.items():
        resize(masters[src], size).save(iconset / name, format="PNG")
    iconset_tmp = Path(tempfile.mkdtemp()) / "AppIcon.iconset"
    shutil.copytree(iconset, iconset_tmp)
    subprocess.run(
        ["iconutil", "-c", "icns", str(iconset_tmp), "-o", str(OUT / "AppIcon.icns")],
        check=True,
    )
    shutil.rmtree(iconset_tmp)
    shutil.rmtree(iconset)


def font(size: int, bold: bool = False) -> ImageFont.FreeTypeFont:
    candidates = [
        ("/System/Library/Fonts/PingFang.ttc", 2 if bold else 0),
        ("/System/Library/Fonts/Hiragino Sans GB.ttc", 1 if bold else 0),
        ("/System/Library/Fonts/STHeiti Medium.ttc", 0),
    ]
    for path, index in candidates:
        if Path(path).exists():
            try:
                return ImageFont.truetype(path, size, index=index)
            except OSError:
                try:
                    return ImageFont.truetype(path, size)
                except OSError:
                    continue
    return ImageFont.load_default()


def soft_shadow(img: Image.Image, blur: int, offset=(0, 14), opacity=0.3) -> Image.Image:
    alpha = img.split()[3]
    shadow = Image.new("RGBA", img.size, (46, 28, 18, 0))
    shadow.putalpha(alpha.point(lambda a: int(a * opacity)))
    canvas = Image.new("RGBA", (img.width + blur * 4, img.height + blur * 4), (0, 0, 0, 0))
    canvas.paste(shadow, (blur * 2 + offset[0], blur * 2 + offset[1]))
    return canvas.filter(ImageFilter.GaussianBlur(blur))


def build_preview(masters: dict[str, Image.Image]) -> None:
    W, H = 1600, 1000
    sheet = Image.new("RGBA", (W, H), (0xf5, 0xef, 0xe6, 255))
    d = ImageDraw.Draw(sheet)
    ink, muted, accent = (0x3b, 0x2d, 0x27), (0x94, 0x81, 0x75), (0xae, 0x5a, 0x47)

    d.text((72, 56), "拾光拼贴 · 应用图标", font=font(44, True), fill=ink)
    d.text((74, 118), "COLLAGE STUDIO  ·  macOS AppIcon.icns / Windows icon.ico", font=font(18), fill=muted)

    cards = [
        (72, 190, 690, 520, "macOS · AppIcon.icns", "1024 画布 · 824 主体 · 超椭圆圆角 · 系统留白与投影", "mac"),
        (832, 190, 696, 520, "Windows · icon.ico", "16 / 20 / 24 / 32 / 40 / 48 / 64 / 128 / 256 px · 满幅圆角", "win"),
    ]
    for x, y, w, h, title, sub, key in cards:
        d.rounded_rectangle([x, y, x + w, y + h], radius=28, fill=(0xfb, 0xf8, 0xf2, 255), outline=(0xe7, 0xdc, 0xcf, 255), width=2)
        icon = resize(masters[key], 360)
        big = icon.resize((360, 360), Image.Resampling.LANCZOS)
        if key == "mac":
            bg = Image.new("RGBA", (430, 430), (0, 0, 0, 0))
            bg.alpha_composite(soft_shadow(big, 16, (0, 12), 0.32), (35, 22))
            bg.alpha_composite(big, (35, 35 - 14))
            sheet.alpha_composite(bg, (x + (w - 430) // 2, y + 42))
        else:
            shadow = soft_shadow(big, 16, (0, 12), 0.26)
            sheet.alpha_composite(shadow, (x + (w - 360) // 2 - 32, y + 42 - 36))
            sheet.alpha_composite(big, (x + (w - 360) // 2, y + 62))
        d.text((x + 34, y + h - 78), title, font=font(24, True), fill=ink)
        d.text((x + 34, y + h - 42), sub, font=font(16), fill=muted)

    # 尺寸行：浅底 + 深底
    row_y = 756
    for dark in (False, True):
        bx = 72 if not dark else 832
        bw = 690 if not dark else 696
        bg_col = (0x3b, 0x2d, 0x27, 255) if dark else (0xfb, 0xf8, 0xf2, 255)
        outline = None if dark else (0xe7, 0xdc, 0xcf, 255)
        d.rounded_rectangle([bx, row_y, bx + bw, row_y + 180], radius=24, fill=bg_col, outline=outline, width=2 if outline else 0)
        x = bx + 34
        base = row_y + 128
        for size in (16, 24, 32, 48, 64, 128):
            src = masters["win-small"] if size <= 64 else masters["win"]
            ic = resize(src, size)
            sheet.alpha_composite(ic, (x, base - size))
            label = f"{size}" if not dark else f"{size}px"
            d.text((x, row_y + 140), label, font=font(13), fill=(200, 188, 176) if dark else muted)
            x += max(size, 34) + 28
        d.text((bx + bw - 250, row_y + 22), "深色背景" if dark else "浅色背景", font=font(16), fill=(200, 188, 176) if dark else muted)

    d.text((74, H - 40), "由 scripts/gen_icons.py 从 assets/logo/src 下 1024px 母版生成", font=font(14), fill=(0xb9, 0xa9, 0x9d))
    sheet.convert("RGB").save(OUT / "preview.png", optimize=True)


def main() -> int:
    masters = load_masters()
    png_dir = OUT / "png"
    png_dir.mkdir(parents=True, exist_ok=True)
    for name, src, size in WIN_PNGS:
        resize(masters[src], size).save(png_dir / name, format="PNG", optimize=True)
    resize(masters["mac"], 1024).save(png_dir / "icon-macos-1024.png", format="PNG", optimize=True)
    resize(masters["mac-small"], 256).save(png_dir / "icon-macos-256.png", format="PNG", optimize=True)
    build_ico(masters, OUT / "icon.ico")
    if sys.platform == "darwin" and shutil.which("iconutil"):
        build_macos(masters)
    else:
        print("skip AppIcon.icns (needs macOS iconutil); PNG set + icon.ico generated")
    build_preview(masters)
    print("done:", ", ".join(sorted(p.name for p in OUT.iterdir())))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
