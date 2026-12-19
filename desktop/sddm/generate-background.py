#!/usr/bin/env python3
"""Generuje grafikę motywu SDDM Fern: tło 1920x1080 i logo.

Uruchomienie (z dowolnego katalogu):

    python3 desktop/sddm/generate-background.py

Wynik:
    desktop/sddm/fern/background.png  -- 1920x1080, zielony gradient,
                                        delikatne akcenty geometryczne i paproć,
                                        bez tekstu,
    desktop/sddm/fern/logo.png        -- logo FernLinux-logo.png przeskalowane
                                        z zachowaniem proporcji.

Wymaga Pillow (PIL). Tło rysujemy w podwójnej rozdzielczości i zmniejszamy
(supersampling), bo Pillow nie antyaliasuje kształtów.
"""

from __future__ import annotations

import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

# --- ścieżki ---------------------------------------------------------------
HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
THEME_DIR = HERE / "fern"
LOGO_SRC = REPO / "branding" / "FernLinux-logo.png"

# --- parametry -------------------------------------------------------------
W, H = 1920, 1080
SS = 2  # supersampling (rysujemy 2x, potem zmniejszamy)

# Paleta Fern (zielenie z logo / tapety).
DEEP = (7, 20, 11)  # prawie czarny las
MID = (20, 66, 36)  # średnia zieleń
LOW = (10, 38, 21)  # dolna część tła
GLOW = (38, 108, 58)  # poświata za kartą logowania
ACCENT = (96, 190, 96)  # akcent geometryczny
FERN = (128, 214, 128)  # paproć

LANCZOS = getattr(Image, "Resampling", Image).LANCZOS
BICUBIC = getattr(Image, "Resampling", Image).BICUBIC


def lerp(a, b, t):
    """Liniowa interpolacja koloru."""
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))


def smoothstep(t):
    """Wygładzone 0..1 (zero pierwszej pochodnej na końcach)."""
    t = max(0.0, min(1.0, t))
    return t * t * (3.0 - 2.0 * t)


def clamp255(v):
    return max(0, min(255, round(v)))


# --- tło -------------------------------------------------------------------
def make_background() -> Image.Image:
    """Gradient z poświatą i winietą; liczymy w małej rozdzielczości i skalujemy."""
    sw, sh = 96, 54
    small = Image.new("RGB", (sw, sh))
    pix = small.load()

    for y in range(sh):
        ty = y / (sh - 1)
        # góra -> środek jaśniejszy -> dół ciemniejszy
        if ty < 0.55:
            base = lerp(DEEP, MID, smoothstep(ty / 0.55))
        else:
            base = lerp(MID, LOW, smoothstep((ty - 0.55) / 0.45))

        for x in range(sw):
            tx = x / (sw - 1)
            # miękka poświata za kartą logowania (środek, lekko w górę)
            dx = (tx - 0.5) * 1.35
            dy = (ty - 0.45) * 1.0
            glow = math.exp(-(dx * dx + dy * dy) * 3.5)

            # winieta: brzegi ciemniejsze
            d = math.hypot((tx - 0.5) * 1.1, (ty - 0.5))
            vig = 1.0 - 0.45 * smoothstep((d - 0.30) / 0.75)

            r = (base[0] + GLOW[0] * glow * 0.55) * vig
            g = (base[1] + GLOW[1] * glow * 0.55) * vig
            b = (base[2] + GLOW[2] * glow * 0.55) * vig
            pix[x, y] = (clamp255(r), clamp255(g), clamp255(b))

    return small.resize((W, H), BICUBIC)


def draw_geometric_accent(img: Image.Image) -> None:
    """Cienkie okręgi i linie w prawym dolnym rogu (bardzo subtelne)."""
    layer = Image.new("RGBA", (W * SS, H * SS), (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)

    cx, cy = 1580 * SS, 900 * SS
    for radius, alpha, width in ((430, 16, 2), (540, 10, 2), (650, 6, 2)):
        r = radius * SS
        d.ellipse(
            [cx - r, cy - r, cx + r, cy + r],
            outline=ACCENT + (alpha,),
            width=width * SS,
        )

    # kilka krótkich ukośnych linii
    for i, (x0, y0, length) in enumerate(((1180, 1040, 260), (1230, 1080, 180))):
        d.line(
            [(x0 + i * 40) * SS, y0 * SS, (x0 + length) * SS, (y0 - length) * SS],
            fill=ACCENT + (10 - i * 4,),
            width=2 * SS,
        )

    layer = layer.resize((W, H), LANCZOS)
    img.paste(layer, (0, 0), layer)


# --- paproć ----------------------------------------------------------------
def qbez(p0, p1, p2, t):
    """Punkt krzywej Béziera (kwadratowej)."""
    u = 1.0 - t
    return (
        u * u * p0[0] + 2 * u * t * p1[0] + t * t * p2[0],
        u * u * p0[1] + 2 * u * t * p1[1] + t * t * p2[1],
    )


def qbez_dir(p0, p1, p2, t):
    """Znormalizowany wektor styczny krzywej w punkcie t."""
    u = 1.0 - t
    dx = 2 * u * (p1[0] - p0[0]) + 2 * t * (p2[0] - p1[0])
    dy = 2 * u * (p1[1] - p0[1]) + 2 * t * (p2[1] - p1[1])
    length = math.hypot(dx, dy) or 1.0
    return dx / length, dy / length


def draw_leaflet(d, base, direction, length, color, alpha):
    """Listek paproci: zwężony łuk rysowany jako wielokąt."""
    perp = (-direction[1], direction[0])
    left, right = [], []
    steps = 10
    for i in range(steps + 1):
        s = i / steps
        # lekki łuk w bok, żeby listek nie był prosty
        bend = length * 0.14 * math.sin(math.pi * s)
        cx = base[0] + direction[0] * length * s + perp[0] * bend
        cy = base[1] + direction[1] * length * s + perp[1] * bend
        half = length * 0.09 * (1.0 - s) ** 0.8 + 1.0
        left.append((cx + perp[0] * half, cy + perp[1] * half))
        right.append((cx - perp[0] * half, cy - perp[1] * half))
    d.polygon(left + right[::-1], fill=color + (alpha,))


def draw_frond(layer, base, tip, curl, leaflets=26, max_len=300,
               color=FERN, max_alpha=40):
    """Rysuje jeden liść paproci: łodygę i parzyste listki."""
    d = ImageDraw.Draw(layer)
    ctrl = (
        (base[0] + tip[0]) / 2 + curl[0],
        (base[1] + tip[1]) / 2 + curl[1],
    )

    # łodyga
    prev = qbez(base, ctrl, tip, 0.0)
    for i in range(1, 101):
        cur = qbez(base, ctrl, tip, i / 100)
        d.line([prev, cur], fill=color + (max_alpha,), width=3 * SS)
        prev = cur

    # listki naprzemiennie po obu stronach łodygi
    for i in range(leaflets):
        t = 0.05 + 0.9 * i / (leaflets - 1)
        p = qbez(base, ctrl, tip, t)
        dx, dy = qbez_dir(base, ctrl, tip, t)
        nrm = (-dy, dx)
        side = 1.0 if i % 2 == 0 else -1.0
        length = max_len * (1.0 - t) ** 0.75 * min(1.0, 0.25 + t * 4.0)
        if length < 4:
            continue
        vx = nrm[0] * side * 0.92 + dx * 0.45
        vy = nrm[1] * side * 0.92 + dy * 0.45
        norm = math.hypot(vx, vy) or 1.0
        alpha = max(6, round(max_alpha * (1.0 - 0.55 * t)))
        draw_leaflet(d, p, (vx / norm, vy / norm), length, color, alpha)


def draw_fern(img: Image.Image) -> None:
    """Dwie paprocie (duża po prawej, mała po lewej) o niskiej przejrzystości."""
    layer = Image.new("RGBA", (W * SS, H * SS), (0, 0, 0, 0))

    # duża paproć po prawej stronie
    draw_frond(
        layer,
        base=(1500 * SS, 1180 * SS),
        tip=(1850 * SS, 250 * SS),
        curl=(-240 * SS, -60 * SS),
        leaflets=30,
        max_len=290 * SS,
        max_alpha=36,
    )
    # mniejsza paproć po lewej, odwrócona
    draw_frond(
        layer,
        base=(330 * SS, -80 * SS),
        tip=(120 * SS, 760 * SS),
        curl=(220 * SS, 80 * SS),
        leaflets=22,
        max_len=180 * SS,
        max_alpha=26,
    )

    layer = layer.filter(ImageFilter.GaussianBlur(1.6 * SS))
    layer = layer.resize((W, H), LANCZOS)
    img.paste(layer, (0, 0), layer)


# --- logo ------------------------------------------------------------------
def make_logo(height: int = 200) -> Image.Image:
    """Logo FernLinux przeskalowane z zachowaniem proporcji."""
    logo = Image.open(LOGO_SRC).convert("RGBA")
    width = round(logo.width * height / logo.height)
    return logo.resize((width, height), LANCZOS)


def main() -> None:
    THEME_DIR.mkdir(parents=True, exist_ok=True)

    background = make_background()
    draw_geometric_accent(background)
    draw_fern(background)
    background.save(THEME_DIR / "background.png", optimize=True)

    logo = make_logo()
    logo.save(THEME_DIR / "logo.png", optimize=True)

    print(f"tło:  {THEME_DIR / 'background.png'} ({background.width}x{background.height})")
    print(f"logo: {THEME_DIR / 'logo.png'} ({logo.width}x{logo.height})")


if __name__ == "__main__":
    main()
