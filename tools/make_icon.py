"""Draws the VoxLink icon and writes every platform's asset from one geometry.

Design: a dark-grey rounded square (matching the grey UI) holding a bold "V" and a
three-bar sound wave in light grey. Everything is drawn at 4x and downsampled, so the
edges stay clean at 16 px.

Outputs:
  windows/src-tauri/icons/{icon.png,128x128.png,128x128@2x.png,32x32.png,tray.png,icon.ico}
  windows/ui/icon.png                      (sidebar logo)
  android/app/src/main/res/drawable-*/ic_launcher_foreground.png  (adaptive foreground)
  android/app/src/main/res/mipmap-*/ic_launcher.png               (legacy square icon)

    python tools/make_icon.py
"""

from pathlib import Path

from PIL import Image, ImageDraw

REPO = Path(__file__).resolve().parents[1]
WIN_ICONS = REPO / "windows" / "src-tauri" / "icons"
WIN_UI = REPO / "windows" / "ui"
ANDROID_RES = REPO / "android" / "app" / "src" / "main" / "res"

SIZE = 512
SS = 4  # supersampling factor
TOP = (53, 53, 53)        # #353535
BOTTOM = (22, 22, 22)     # #161616
V_COLOR = (245, 245, 245)
WAVE_COLOR = (208, 208, 208)
RADIUS = 112              # corner radius in 512-unit space

DENSITIES = {"mdpi": 1.0, "hdpi": 1.5, "xhdpi": 2.0, "xxhdpi": 3.0, "xxxhdpi": 4.0}


def gradient(size, top, bottom):
    strip = Image.new("RGB", (1, size))
    for y in range(size):
        t = y / (size - 1)
        strip.putpixel((0, y), tuple(round(top[i] + (bottom[i] - top[i]) * t) for i in range(3)))
    return strip.resize((size, size))


def rounded_mask(size, radius):
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, size - 1, size - 1], radius=radius, fill=255)
    return mask


def draw_glyph(size):
    """V + sound wave on a transparent canvas, centred inside `size`."""
    s = size / 512.0
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    def P(x, y):
        return (x * s, y * s)

    def line(points, width, color, caps):
        d.line([P(*p) for p in points], fill=color + (255,), width=int(width * s), joint="curve")
        r = width * s / 2
        for x, y in caps:
            cx, cy = P(x, y)
            d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=color + (255,))

    # Bold V.
    apex = (186, 368)
    line([(116, 146), apex, (256, 146)], 56, V_COLOR, [(116, 146), (256, 146)])

    # Three sound bars, vertically centred.
    for cx, height in ((326, 96), (382, 176), (438, 232)):
        top = 256 - height / 2
        bottom = 256 + height / 2
        half = 16 * s
        x = cx * s
        d.rounded_rectangle(
            [x - half, top * s, x + half, bottom * s],
            radius=half,
            fill=WAVE_COLOR + (255,),
        )

    # Centre the whole glyph on the canvas, using its real bounds.
    bbox = img.getbbox()
    if bbox is None:
        return img
    glyph = img.crop(bbox)
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.alpha_composite(
        glyph,
        ((size - glyph.width) // 2, (size - glyph.height) // 2),
    )
    return out


def tile(glyph):
    """Rounded-square tile with the glyph composited on top."""
    size = glyph.width
    factor = size // SIZE
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    img.paste(gradient(size, TOP, BOTTOM), (0, 0), rounded_mask(size, RADIUS * factor))
    # Hairline outline so the dark tile still reads on a dark taskbar.
    ImageDraw.Draw(img).rounded_rectangle(
        [0, 0, size - 1, size - 1],
        radius=RADIUS * factor,
        outline=(255, 255, 255, 26),
        width=max(1, 3 * factor),
    )
    img.alpha_composite(glyph)
    return img


def save_png(img, path, px):
    path.parent.mkdir(parents=True, exist_ok=True)
    if img.size != (px, px):
        img = img.resize((px, px), Image.LANCZOS)
    img.save(path)


def main():
    big = SIZE * SS
    glyph_big = draw_glyph(big)
    tile_big = tile(glyph_big)

    # ---- Windows ---------------------------------------------------------
    ico = tile_big.resize((512, 512), Image.LANCZOS)
    save_png(tile_big, WIN_ICONS / "icon.png", 512)
    save_png(tile_big, WIN_ICONS / "128x128.png", 128)
    save_png(tile_big, WIN_ICONS / "128x128@2x.png", 256)
    save_png(tile_big, WIN_ICONS / "32x32.png", 32)
    save_png(tile_big, WIN_ICONS / "tray.png", 64)
    save_png(tile_big, WIN_UI / "icon.png", 128)
    # Glyph only (transparent background): the title bar sits on the dark grey UI, where the
    # dark tile would disappear.
    save_png(glyph_big, WIN_UI / "icon-glyph.png", 128)
    ico.save(
        WIN_ICONS / "icon.ico",
        format="ICO",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )

    # ---- Android adaptive icon ------------------------------------------
    # Foreground: only the glyph, transparent background, inside the 60/108 dp safe area.
    glyph_small = glyph_big.resize((512, 512), Image.LANCZOS)
    for name, density in DENSITIES.items():
        canvas_px = round(108 * density)
        glyph_px = round(60 * density)
        canvas = Image.new("RGBA", (canvas_px, canvas_px), (0, 0, 0, 0))
        g = glyph_small.resize((glyph_px, glyph_px), Image.LANCZOS)
        canvas.alpha_composite(g, ((canvas_px - glyph_px) // 2, (canvas_px - glyph_px) // 2))
        canvas.save(ANDROID_RES / f"drawable-{name}" / "ic_launcher_foreground.png")

    # Legacy square icon (48 dp) for launchers that ignore adaptive icons.
    for name, density in DENSITIES.items():
        px = round(48 * density)
        save_png(tile_big, ANDROID_RES / f"mipmap-{name}" / "ic_launcher.png", px)

    print("wrote Windows icons, sidebar logo and Android launcher assets")


if __name__ == "__main__":
    main()
