#!/usr/bin/python3
# Panel "Teraz odtwarzane" (GTK4 + layer-shell)
# Okładka, sterowanie, głośność 0-153% oraz napisy (synchroniczne z "białą falą")
import hashlib
import json
import os
import re
import signal
import subprocess
import threading
import time
import urllib.parse

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
gi.require_version("GdkPixbuf", "2.0")
gi.require_version("Graphene", "1.0")
gi.require_version("Gtk4LayerShell", "1.0")
from gi.repository import (Gtk, Gdk, GdkPixbuf, GLib, GLibUnix, Gio, Graphene,
                           Pango, Gtk4LayerShell)

APP_ID = "org.fernlinux.MediaPanel"
RUNTIME = os.environ["XDG_RUNTIME_DIR"]
PIDFILE = os.path.join(RUNTIME, "fern-media-panel.pid")
CACHE = os.path.expanduser("~/.cache/media-panel")
ART_DIR = os.path.join(CACHE, "art")
LYRICS_DIR = os.path.join(CACHE, "lyrics")
ART_SIZE = 180
VOLUME_MAX = 153
POLL_MS = 1000
TICK_MS = 40

# kolory napisów
COL_DIM = (0x5c, 0x5c, 0x5c)     # jeszcze nie wyśpiewane
COL_SUNG = (0xe9, 0xe9, 0xe9)    # już wyśpiewane
COL_PEAK = (0xff, 0xff, 0xff)    # czoło fali
WAVE = 0.16                      # szerokość fali (ułamek długości wersu)

CSS = """
* {
    font-family: "Inter";
    color: #e8e8e8;
}
window.backdrop {
    background-color: rgba(0, 0, 0, 0.02);
}
window.mp {
    background-color: transparent;
}
.card {
    background-color: rgba(22, 22, 22, 0.96);
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-radius: 18px;
    padding: 16px;
}
.icon {
    font-family: "JetBrainsMono Nerd Font";
}
.m-title {
    font-size: 15px;
    font-weight: 600;
    color: #f5f5f5;
}
.m-title:hover {
    color: #60a5fa;
}
.m-artist {
    font-size: 12px;
    color: #9a9a9a;
}
.m-album {
    font-size: 11px;
    color: #6f6f6f;
}
button.ctrl {
    min-width: 42px;
    min-height: 42px;
    padding: 0;
    border-radius: 21px;
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.08);
    box-shadow: none;
    text-shadow: none;
}
button.ctrl:hover {
    background: rgba(255, 255, 255, 0.13);
}
button.ctrl:disabled {
    background: rgba(255, 255, 255, 0.03);
    border-color: rgba(255, 255, 255, 0.05);
}
button.ctrl-play {
    min-width: 48px;
    min-height: 48px;
    padding: 0;
    border-radius: 24px;
    background: #3b82f6;
    border: 1px solid #3b82f6;
    box-shadow: none;
    text-shadow: none;
}
button.ctrl-play:hover {
    background: #60a5fa;
    border-color: #60a5fa;
}
button.ctrl-play:disabled {
    background: #2a2a2a;
    border-color: #2a2a2a;
}
.ctrl-icon {
    font-size: 18px;
    color: #dcdcdc;
}
.ctrl-play-icon {
    font-size: 20px;
    color: #ffffff;
}
button.vol-icon {
    min-width: 26px;
    min-height: 26px;
    padding: 0;
    background: transparent;
    border: none;
    box-shadow: none;
}
button.vol-icon:hover {
    background: rgba(255, 255, 255, 0.09);
    border-radius: 7px;
}
.vol-glyph {
    font-size: 17px;
    color: #a8a8a8;
}
.vol-glyph.muted {
    color: #6a6a6a;
}
.m-vol-value {
    font-size: 11px;
    color: #b0b0b0;
}
.m-vol-value.muted {
    color: #666666;
}
scale.vol trough {
    background-color: rgba(255, 255, 255, 0.15);
    border: none;
    min-height: 4px;
    border-radius: 2px;
}
scale.vol highlight {
    background-color: #3b82f6;
    border: none;
    border-radius: 2px;
    margin: 0;
}
scale.vol slider {
    background-color: #f5f5f5;
    background-image: none;
    border: none;
    box-shadow: none;
    min-width: 14px;
    min-height: 14px;
    border-radius: 7px;
    margin: -5px;
}
.art-frame {
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 16px;
}
.art-placeholder {
    font-size: 52px;
    color: #4a4a4a;
}
.lyrics-head {
    font-size: 11px;
    font-weight: 600;
    color: #8a8a8a;
}
.lyrics-body {
    font-size: 12px;
    color: #cccccc;
}
.lyrics-body.none {
    color: #6a6a6a;
}
.ws-line {
    font-size: 12px;
    color: #5c5c5c;
}
.sep {
    background: rgba(255, 255, 255, 0.08);
    min-width: 1px;
}
"""


def run(cmd, timeout=2.0):
    try:
        p = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                           text=True, timeout=timeout)
        return p.stdout.strip() if p.returncode == 0 else ""
    except Exception:
        return ""


def md5(text):
    return hashlib.md5(text.encode("utf-8")).hexdigest()


def dbg(msg):
    if not os.environ.get("MP_DEBUG"):
        return
    print(msg, flush=True)


def esc(text):
    return (text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;"))


# ---------------------------------------------------------------- now playing
FMT = "{{status}}||{{artist}}||{{title}}||{{album}}||{{mpris:artUrl}}||{{mpris:length}}"


def now_playing():
    out = run(["playerctl", "metadata", "--format", FMT], timeout=3)
    if not out:
        return None
    parts = out.split("||")
    while len(parts) < 6:
        parts.append("")
    status, artist, title, album, art, length = parts[:6]
    try:
        duration = int(length) / 1e6
    except ValueError:
        duration = 0
    return {
        "status": status, "artist": artist, "title": title, "album": album,
        "art": art, "duration": duration,
        "url": run(["playerctl", "metadata", "xesam:url"], timeout=2),
    }


def player_position():
    out = run(["playerctl", "position"], timeout=2)
    try:
        return float(out)
    except ValueError:
        return None


# ------------------------------------------------------------------- volume
def volume_state():
    out = run(["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"])
    m = re.search(r"Volume:\s*([0-9.]+)", out)
    vol = int(round(float(m.group(1)) * 100)) if m else 0
    return max(0, min(VOLUME_MAX, vol)), "[MUTED]" in out


def set_volume(percent):
    percent = max(0, min(VOLUME_MAX, int(percent)))
    run(["wpctl", "set-volume", "-l", "1.53", "@DEFAULT_AUDIO_SINK@", f"{percent}%"])


# ---------------------------------------------------------------- lyrics I/O
LRC_RE = re.compile(r"\[(\d+):(\d+(?:[.,]\d+)?)\](.*)")
TAG_RE = re.compile(r"<\d+:\d+(?:[.,]\d+)?>")
OFFSET_RE = re.compile(r"^\[offset:\s*([+-]?\d+(?:\.\d+)?)\s*\]$", re.I)


def parse_synced(text):
    """LRC -> lista [start_seconds, tekst]"""
    lines = []
    offset = 0.0
    for raw in (text or "").splitlines():
        s = raw.strip()
        if not s:
            continue
        m = OFFSET_RE.match(s)
        if m:
            offset = float(m.group(1)) / 1000.0
            continue
        m = LRC_RE.match(s)
        if not m:
            continue
        start = int(m.group(1)) * 60 + float(m.group(2).replace(",", "."))
        content = TAG_RE.sub("", m.group(3)).strip()
        if not content:
            continue
        lines.append([start + offset, content])
    lines.sort(key=lambda x: x[0])
    return lines


def _clean(text):
    text = (text or "").replace("\r\n", "\n").replace("\r", "\n")
    text = re.sub(r"\n{3,}", "\n\n", text).strip()
    return text


def fetch_lyrics(artist, title, album, duration):
    """Zwraca {'synced': [[t, tekst], ...], 'plain': '...'}"""
    if not title:
        return {"synced": [], "plain": ""}

    def from_lrclib(data):
        synced = parse_synced(data.get("syncedLyrics"))
        plain = _clean(data.get("plainLyrics"))
        return {"synced": synced, "plain": plain}

    params = {"artist_name": artist or "", "track_name": title}
    if album:
        params["album_name"] = album
    if duration:
        params["duration"] = str(int(duration))
    out = run(["curl", "-sS", "-m", "10",
               "https://lrclib.net/api/get?" + urllib.parse.urlencode(params)], timeout=15)
    if out:
        try:
            result = from_lrclib(json.loads(out))
            if result["synced"] or result["plain"]:
                return result
        except Exception:
            pass

    query = " ".join(x for x in (artist, title) if x)
    out = run(["curl", "-sS", "-m", "10",
               "https://lrclib.net/api/search?" + urllib.parse.urlencode({"q": query})],
              timeout=15)
    if out:
        try:
            for item in json.loads(out):
                result = from_lrclib(item)
                if result["synced"] or result["plain"]:
                    return result
        except Exception:
            pass

    if artist and title:
        url = ("https://api.lyrics.ovh/v1/" + urllib.parse.quote(artist)
               + "/" + urllib.parse.quote(title))
        out = run(["curl", "-sS", "-m", "10", url], timeout=15)
        if out:
            try:
                plain = _clean(json.loads(out).get("lyrics"))
                if plain:
                    return {"synced": [], "plain": plain}
            except Exception:
                pass
    return {"synced": [], "plain": ""}


def lyrics_cache_path(key):
    return os.path.join(LYRICS_DIR, key + ".json")


def load_cached_lyrics(key):
    path = lyrics_cache_path(key)
    if not os.path.exists(path):
        return None
    try:
        with open(path) as f:
            raw = f.read()
    except OSError:
        return None
    try:
        data = json.loads(raw)
        if isinstance(data, dict):
            return {"synced": data.get("synced") or [],
                    "plain": data.get("plain") or ""}
    except Exception:
        # stary format: czysty tekst
        plain = _clean(raw)
        if plain:
            return {"synced": [], "plain": plain}
    return None


def save_lyrics(key, data):
    try:
        os.makedirs(LYRICS_DIR, exist_ok=True)
        with open(lyrics_cache_path(key), "w") as f:
            json.dump(data, f, ensure_ascii=False)
    except OSError:
        pass


# ---------------------------------------------------------------------- art
def art_cache_path(url):
    return os.path.join(ART_DIR, md5(url) + ".png")


def prepare_art(url):
    if not url:
        return ""
    path = art_cache_path(url)
    if os.path.exists(path):
        return path
    try:
        os.makedirs(ART_DIR, exist_ok=True)
    except OSError:
        return ""
    tmp = path + ".tmp"
    if url.startswith("file://"):
        src = urllib.parse.unquote(url[7:])
    elif url.startswith("http://") or url.startswith("https://"):
        run(["curl", "-fsSL", "--proto", "=http,https", "--max-filesize", "10485760", "-m", "15", "-o", tmp, url], timeout=20)
        src = tmp
    else:
        return ""
    if not os.path.exists(src) or os.path.getsize(src) < 64:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        return ""
    try:
        from PIL import Image, ImageDraw
        im = Image.open(src).convert("RGB")
        w, h = im.size
        side = min(w, h)
        im = im.crop(((w - side) // 2, (h - side) // 2,
                      (w - side) // 2 + side, (h - side) // 2 + side))
        im = im.resize((ART_SIZE, ART_SIZE), Image.LANCZOS)
        mask = Image.new("L", (ART_SIZE, ART_SIZE), 0)
        ImageDraw.Draw(mask).rounded_rectangle(
            (0, 0, ART_SIZE - 1, ART_SIZE - 1), radius=16, fill=255)
        out = Image.new("RGBA", (ART_SIZE, ART_SIZE), (0, 0, 0, 0))
        out.paste(im, (0, 0), mask)
        out.save(path, "PNG")
    except Exception:
        return ""
    finally:
        if src == tmp:
            try:
                os.unlink(tmp)
            except OSError:
                pass
    return path


# ------------------------------------------------------------ kolor fali
def _lerp(a, b, t):
    return tuple(int(round(a[i] + (b[i] - a[i]) * t)) for i in range(3))


def _hex(rgb):
    return "#%02x%02x%02x" % rgb


def wave_markup(text, frac):
    """Znaczniki Pango z białą falą w miejscu 'frac' (0..1) wersu."""
    n = len(text)
    if n == 0:
        return ""
    colors = []
    for i in range(n):
        x = (i + 0.5) / n
        if x <= frac - WAVE:
            col = COL_SUNG
        elif x >= frac:
            col = COL_DIM
        else:
            t = (frac - x) / WAVE
            col = _lerp(COL_DIM, COL_PEAK, t)
        # kwantyzacja, żeby scalic sąsiednie znaki w jeden <span>
        colors.append(tuple(v & 0xF8 for v in col))
    parts = []
    start = 0
    cur = colors[0]
    for i in range(1, n + 1):
        if i == n or colors[i] != cur:
            chunk = esc(text[start:i])
            parts.append(f'<span foreground="{_hex(cur)}">{chunk}</span>')
            if i < n:
                start = i
                cur = colors[i]
    return "".join(parts)


class MediaPanel(Gtk.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.NON_UNIQUE)
        self._updating = False
        self._vol_timer = None
        self._vol_pending = None
        self._track_key = None
        self._lyrics_key = None
        self._art_key = None
        self._data = {}
        self._synced = []
        self._line_labels = []
        self._active_line = -1
        self._last_frac = -1.0
        self._ticker = None
        self._pos_base = None
        self._pos_time = 0.0
        self._playing = False

    # ------------------------------------------------------------- builders
    def _icon_label(self, text, css_class):
        lbl = Gtk.Label(label=text)
        lbl.add_css_class("icon")
        lbl.add_css_class(css_class)
        lbl.set_halign(Gtk.Align.CENTER)
        lbl.set_valign(Gtk.Align.CENTER)
        return lbl

    def _build_art(self):
        self.art_stack = Gtk.Stack()
        self.art_stack.set_size_request(ART_SIZE, ART_SIZE)
        page = Gtk.Box()
        page.set_size_request(ART_SIZE, ART_SIZE)
        page.append(self._icon_label("󰝚", "art-placeholder"))
        self.art_stack.add_named(page, "placeholder")

        self.art_picture = Gtk.Picture()
        self.art_picture.set_size_request(ART_SIZE, ART_SIZE)
        self.art_picture.set_can_shrink(False)
        self.art_stack.add_named(self.art_picture, "art")
        self.art_stack.set_visible_child_name("placeholder")

        frame = Gtk.Box()
        frame.add_css_class("art-frame")
        frame.set_size_request(ART_SIZE + 2, ART_SIZE + 2)
        frame.set_valign(Gtk.Align.START)
        frame.append(self.art_stack)

        click = Gtk.GestureClick()
        click.connect("pressed", self._open_track)
        frame.add_controller(click)
        frame.set_tooltip_text("Otwórz utwór w przeglądarce")
        return frame

    def _build_controls(self):
        box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
        box.set_halign(Gtk.Align.CENTER)

        self.btn_prev = Gtk.Button()
        self.btn_prev.add_css_class("ctrl")
        self.btn_prev.set_child(self._icon_label("󰒮", "ctrl-icon"))
        self.btn_prev.set_tooltip_text("Poprzedni utwór")
        self.btn_prev.connect("clicked", lambda *_: self._action("previous"))
        box.append(self.btn_prev)

        self.btn_play = Gtk.Button()
        self.btn_play.add_css_class("ctrl-play")
        self.play_icon = self._icon_label("󰐊", "ctrl-play-icon")
        self.btn_play.set_child(self.play_icon)
        self.btn_play.set_tooltip_text("Pauza / odtwarzaj")
        self.btn_play.connect("clicked", lambda *_: self._action("play-pause"))
        box.append(self.btn_play)

        self.btn_next = Gtk.Button()
        self.btn_next.add_css_class("ctrl")
        self.btn_next.set_child(self._icon_label("󰒭", "ctrl-icon"))
        self.btn_next.set_tooltip_text("Następny utwór")
        self.btn_next.connect("clicked", lambda *_: self._action("next"))
        box.append(self.btn_next)
        return box

    def _build_volume(self):
        box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)

        self.vol_btn = Gtk.Button()
        self.vol_btn.add_css_class("vol-icon")
        self.vol_icon = self._icon_label("󰕾", "vol-glyph")
        self.vol_btn.set_child(self.vol_icon)
        self.vol_btn.set_tooltip_text("Wycisz / przywróć dźwięk")
        self.vol_btn.connect("clicked", self._toggle_mute)
        box.append(self.vol_btn)

        self.vol_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 0, VOLUME_MAX, 1)
        self.vol_scale.add_css_class("vol")
        self.vol_scale.set_draw_value(False)
        self.vol_scale.set_hexpand(True)
        self.vol_scale.set_valign(Gtk.Align.CENTER)
        self.vol_scale.set_size_request(-1, 22)
        click = Gtk.GestureClick()
        click.set_button(1)
        click.connect("pressed", self._on_scale_click)
        self.vol_scale.add_controller(click)
        self.vol_scale.connect("value-changed", self._on_vol_changed)
        box.append(self.vol_scale)

        self.vol_label = Gtk.Label(label="0%")
        self.vol_label.add_css_class("m-vol-value")
        self.vol_label.set_width_chars(5)
        self.vol_label.set_xalign(1)
        box.append(self.vol_label)
        return box

    def _build_info(self):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        box.set_size_request(330, -1)
        box.set_valign(Gtk.Align.START)

        self.title_lbl = Gtk.Label(label="—", xalign=0)
        self.title_lbl.add_css_class("m-title")
        self.title_lbl.set_ellipsize(Pango.EllipsizeMode.END)
        self.title_lbl.set_max_width_chars(30)
        self.title_lbl.set_tooltip_text("Otwórz utwór w przeglądarce")
        tclick = Gtk.GestureClick()
        tclick.connect("pressed", self._open_track)
        self.title_lbl.add_controller(tclick)
        box.append(self.title_lbl)

        self.artist_lbl = Gtk.Label(label="", xalign=0)
        self.artist_lbl.add_css_class("m-artist")
        self.artist_lbl.set_ellipsize(Pango.EllipsizeMode.END)
        self.artist_lbl.set_max_width_chars(34)
        box.append(self.artist_lbl)

        self.album_lbl = Gtk.Label(label="", xalign=0)
        self.album_lbl.add_css_class("m-album")
        self.album_lbl.set_ellipsize(Pango.EllipsizeMode.END)
        self.album_lbl.set_max_width_chars(36)
        box.append(self.album_lbl)

        spacer = Gtk.Box()
        spacer.set_size_request(-1, 8)
        box.append(spacer)
        box.append(self._build_controls())

        spacer2 = Gtk.Box()
        spacer2.set_size_request(-1, 8)
        box.append(spacer2)
        box.append(self._build_volume())
        return box

    def _build_lyrics(self):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        box.set_size_request(252, -1)

        head = Gtk.Label(label="TEKST", xalign=0)
        head.add_css_class("lyrics-head")
        box.append(head)

        self.lyrics_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        self.lyrics_box.set_valign(Gtk.Align.START)

        self.lyrics_scroll = Gtk.ScrolledWindow()
        self.lyrics_scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.lyrics_scroll.set_size_request(252, 232)
        self.lyrics_scroll.set_valign(Gtk.Align.START)
        self.lyrics_scroll.set_child(self.lyrics_box)
        box.append(self.lyrics_scroll)
        return box

    def _build_panel(self):
        row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=16)
        row.append(self._build_art())

        sep = Gtk.Box()
        sep.add_css_class("sep")
        sep.set_size_request(1, -1)
        row.append(sep)
        row.append(self._build_info())

        sep2 = Gtk.Box()
        sep2.add_css_class("sep")
        sep2.set_size_request(1, -1)
        row.append(sep2)
        row.append(self._build_lyrics())

        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        card.add_css_class("card")
        card.append(row)

        self.panel = Gtk.Window()
        self.panel.set_decorated(False)
        self.panel.add_css_class("mp")
        self.panel.set_child(card)
        self.panel.connect("close-request", self._on_panel_close)
        Gtk4LayerShell.init_for_window(self.panel)
        Gtk4LayerShell.set_namespace(self.panel, "media-panel")
        Gtk4LayerShell.set_layer(self.panel, Gtk4LayerShell.Layer.OVERLAY)
        Gtk4LayerShell.set_anchor(self.panel, Gtk4LayerShell.Edge.TOP, True)
        Gtk4LayerShell.set_margin(self.panel, Gtk4LayerShell.Edge.TOP, 40)
        Gtk4LayerShell.set_exclusive_zone(self.panel, -1)
        Gtk4LayerShell.set_keyboard_mode(self.panel, Gtk4LayerShell.KeyboardMode.NONE)

        key = Gtk.EventControllerKey()
        key.connect("key-pressed", self._on_key)
        self.panel.add_controller(key)
        self.add_window(self.panel)

    def _build_backdrop(self):
        self.backdrop = Gtk.Window()
        self.backdrop.set_decorated(False)
        self.backdrop.add_css_class("backdrop")
        self.backdrop.set_child(Gtk.Box())
        Gtk4LayerShell.init_for_window(self.backdrop)
        Gtk4LayerShell.set_namespace(self.backdrop, "media-panel-backdrop")
        Gtk4LayerShell.set_layer(self.backdrop, Gtk4LayerShell.Layer.TOP)
        for edge in (Gtk4LayerShell.Edge.TOP, Gtk4LayerShell.Edge.BOTTOM,
                     Gtk4LayerShell.Edge.LEFT, Gtk4LayerShell.Edge.RIGHT):
            Gtk4LayerShell.set_anchor(self.backdrop, edge, True)
        Gtk4LayerShell.set_exclusive_zone(self.backdrop, -1)
        Gtk4LayerShell.set_keyboard_mode(self.backdrop, Gtk4LayerShell.KeyboardMode.ON_DEMAND)
        click = Gtk.GestureClick()
        click.connect("pressed", lambda *a: self.quit())
        self.backdrop.add_controller(click)
        self.add_window(self.backdrop)

    # -------------------------------------------------------------- actions
    def _action(self, action):
        dbg(f"akcja: {action}")
        run(["playerctl", action], timeout=4)
        GLib.timeout_add(300, self._refresh_once)
        GLib.timeout_add(900, self._refresh_once)

    def _toggle_mute(self, *_):
        dbg("akcja: mute")
        run(["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
        GLib.timeout_add(150, self._refresh_once)

    def _on_scale_click(self, gesture, n_press, x, y):
        width = self.vol_scale.get_width()
        if width > 0:
            pct = max(0.0, min(float(VOLUME_MAX), x / width * VOLUME_MAX))
            self.vol_scale.set_value(round(pct))
        return False

    def _on_vol_changed(self, scale):
        if self._updating:
            return
        value = int(round(scale.get_value()))
        self.vol_label.set_text(f"{value}%")
        self._vol_pending = value
        if self._vol_timer is None:
            self._vol_timer = GLib.timeout_add(120, self._apply_volume)

    def _apply_volume(self):
        self._vol_timer = None
        if self._vol_pending is not None:
            set_volume(self._vol_pending)
            self._vol_pending = None
        GLib.timeout_add(150, self._refresh_once)
        return False

    def _open_track(self, *_):
        url = (self._data or {}).get("url") or ""
        if url.startswith("http://") or url.startswith("https://"):
            subprocess.Popen(["xdg-open", url], stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, start_new_session=True)

    def _on_key(self, controller, keyval, keycode, state):
        if keyval == Gdk.KEY_Escape:
            self.quit()
            return True
        return False

    def _on_panel_close(self, *args):
        self.quit()
        return False

    # ------------------------------------------------------------ napisy (UI)
    @staticmethod
    def _clear_box(box):
        child = box.get_first_child()
        while child is not None:
            nxt = child.get_next_sibling()
            box.remove(child)
            child = nxt

    def _plain_label(self, text, extra_class):
        lbl = Gtk.Label(label=text, xalign=0)
        lbl.add_css_class("lyrics-body")
        if extra_class:
            lbl.add_css_class(extra_class)
        lbl.set_wrap(True)
        lbl.set_wrap_mode(Pango.WrapMode.WORD_CHAR)
        lbl.set_valign(Gtk.Align.START)
        lbl.set_xalign(0)
        return lbl

    def _set_lyrics(self, data):
        """data: None (szukam), {'synced': [...], 'plain': '...'} """
        self._stop_ticker()
        self._clear_box(self.lyrics_box)
        self._line_labels = []
        self._synced = []
        self._active_line = -1
        self._last_frac = -1.0

        if data is None:
            dbg("lyrics: szukam")
            self.lyrics_box.append(self._plain_label("Szukam tekstu…", "none"))
            return
        synced = data.get("synced") or []
        plain = _clean(data.get("plain"))
        dbg(f"lyrics: synced={len(synced)} plain={len(plain)}")
        if synced:
            self._synced = synced
            for _, text in synced:
                lbl = Gtk.Label(xalign=0)
                lbl.set_wrap(True)
                lbl.set_wrap_mode(Pango.WrapMode.WORD_CHAR)
                lbl.set_valign(Gtk.Align.START)
                lbl.add_css_class("ws-line")
                lbl.set_markup(f'<span foreground="{_hex(COL_DIM)}">{esc(text)}</span>')
                self.lyrics_box.append(lbl)
                self._line_labels.append(lbl)
            self._start_ticker()
        elif plain:
            self.lyrics_box.append(self._plain_label(plain, None))
        else:
            self.lyrics_box.append(self._plain_label("Brak Tekstu", "none"))
        self.lyrics_scroll.get_vadjustment().set_value(0)

    def _start_ticker(self):
        if self._ticker is None:
            self._ticker = GLib.timeout_add(TICK_MS, self._tick)

    def _stop_ticker(self):
        if self._ticker is not None:
            GLib.source_remove(self._ticker)
            self._ticker = None

    def _position(self):
        if self._pos_base is None:
            return None
        pos = self._pos_base
        if self._playing:
            pos += time.monotonic() - self._pos_time
        return pos

    def _render_line(self, idx, frac):
        text = self._synced[idx][1]
        try:
            self._line_labels[idx].set_markup(wave_markup(text, frac))
        except Exception:
            pass

    def _render_done(self, idx):
        text = self._synced[idx][1]
        try:
            self._line_labels[idx].set_markup(
                f'<span foreground="{_hex(COL_SUNG)}">{esc(text)}</span>')
        except Exception:
            pass

    def _render_all_dim(self):
        for i, (_, text) in enumerate(self._synced):
            try:
                self._line_labels[i].set_markup(
                    f'<span foreground="{_hex(COL_DIM)}">{esc(text)}</span>')
            except Exception:
                pass

    def _scroll_to_line(self, idx):
        try:
            ok, point = self._line_labels[idx].compute_point(
                self.lyrics_box, Graphene.Point().init(0.0, 0.0))
            if not ok:
                return
            adj = self.lyrics_scroll.get_vadjustment()
            upper = adj.get_upper() - adj.get_page_size()
            adj.set_value(max(0.0, min(point.y - 58.0, max(0.0, upper))))
        except Exception:
            pass

    def _tick(self):
        if not self._synced:
            self._ticker = None
            return False
        pos = self._position()
        if pos is None:
            return True
        lines = self._synced
        idx = -1
        for i, (start, _) in enumerate(lines):
            if pos >= start:
                idx = i
            else:
                break
        if idx < 0:
            if self._active_line != -1:
                self._active_line = -1
                self._last_frac = -1.0
                self._render_all_dim()
                self._scroll_to_line(0)
            return True

        if idx != self._active_line:
            if self._active_line >= 0:
                self._render_done(self._active_line)
            self._active_line = idx
            self._last_frac = -1.0
            self._scroll_to_line(idx)

        if idx + 1 < len(lines):
            end = lines[idx + 1][0]
        else:
            end = lines[idx][0] + 4.0
        start = lines[idx][0]
        span = max(0.35, end - start)
        frac = (pos - start) / span
        frac = max(0.0, min(1.0, frac))
        if abs(frac - self._last_frac) >= 0.004 or self._last_frac < 0:
            self._last_frac = frac
            self._render_line(idx, frac)
        return True

    # ------------------------------------------------------------ napisy/art
    def _start_lyrics(self, key, artist, title, album, duration):
        self._lyrics_key = key
        cached = load_cached_lyrics(key)
        if cached is not None:
            self._set_lyrics(cached)
            return
        self._set_lyrics(None)
        self._clear_box(self.lyrics_box)
        load = Gtk.Button(label="Pobierz tekst")
        load.add_css_class("ctrl")
        load.set_tooltip_text("Wyszukaj utwór w LRCLIB i lyrics.ovh")
        self.lyrics_box.append(load)

        def worker():
            data = fetch_lyrics(artist, title, album, duration)
            save_lyrics(key, data)
            GLib.idle_add(self._lyrics_done, key, data)

        def request(_button):
            self._set_lyrics(None)
            threading.Thread(target=worker, daemon=True).start()

        load.connect("clicked", request)

    def _lyrics_done(self, key, data):
        if key == self._lyrics_key:
            self._set_lyrics(data)
        return False

    def _start_art(self, key, url):
        self._art_key = key
        path = art_cache_path(url) if url else ""
        if path and os.path.exists(path):
            self._art_done(key, path)
            return
        self.art_stack.set_visible_child_name("placeholder")

        def worker():
            GLib.idle_add(self._art_done, key, prepare_art(url))

        threading.Thread(target=worker, daemon=True).start()

    def _art_done(self, key, path):
        if key != self._art_key:
            return False
        if path and os.path.exists(path):
            try:
                self.art_picture.set_filename(path)
                self.art_stack.set_visible_child_name("art")
                return False
            except Exception:
                pass
        self.art_stack.set_visible_child_name("placeholder")
        return False

    # ------------------------------------------------------------- refresh
    def _refresh_once(self):
        self.refresh()
        return False

    def refresh(self):
        data = now_playing()
        self._data = data or {}
        has_player = data is not None

        if not has_player:
            key = "none"
            title, artist, album = "Nic nie jest odtwarzane", "", ""
            status = ""
        else:
            title = data["title"] or "—"
            artist = data["artist"]
            album = data["album"]
            status = data["status"]
            key = f"{artist}|{title}|{album}|{data['duration']:.0f}"

        if key != self._track_key:
            self._track_key = key
            self._pos_base = None
            self._active_line = -1
            self.title_lbl.set_text(title)
            self.artist_lbl.set_text(artist)
            self.album_lbl.set_text(album)
            if has_player:
                self._start_art(key, data["art"])
                self._start_lyrics(key, artist, title, album, data["duration"])
            else:
                self._art_key = "none"
                self.art_stack.set_visible_child_name("placeholder")
                self._lyrics_key = "none"
                self._set_lyrics({"synced": [], "plain": ""})

        self._playing = status == "Playing"
        playing = self._playing
        self.play_icon.set_text("󰏤" if playing else "󰐊")
        for btn in (self.btn_prev, self.btn_play, self.btn_next):
            btn.set_sensitive(has_player)

        # pozycja odtwarzania (dla fali w napisach)
        if has_player and self._synced:
            pos = player_position()
            if pos is not None:
                self._pos_base = pos
                self._pos_time = time.monotonic()
        elif not has_player:
            self._pos_base = None

        vol, muted = volume_state()
        self._updating = True
        if self._vol_timer is None and abs(self.vol_scale.get_value() - vol) >= 0.5:
            self.vol_scale.set_value(vol)
        self._updating = False
        self.vol_label.set_text(f"{vol}%")
        if muted:
            self.vol_icon.set_text("󰝟")
            self.vol_icon.add_css_class("muted")
            self.vol_label.add_css_class("muted")
        else:
            icon = "󰕿" if vol < 34 else ("󰖀" if vol < 67 else "󰕾")
            self.vol_icon.set_text(icon)
            self.vol_icon.remove_css_class("muted")
            self.vol_label.remove_css_class("muted")

    def _poll(self):
        self.refresh()
        return True

    def do_activate(self):
        if getattr(self, "panel", None) is not None:
            self.panel.present()
            return
        provider = Gtk.CssProvider()
        provider.load_from_data(CSS.encode("utf-8"))
        Gtk.StyleContext.add_provider_for_display(
            Gdk.Display.get_default(), provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        self._build_backdrop()
        self._build_panel()
        self.backdrop.present()
        self.panel.present()
        self.refresh()
        GLib.timeout_add(POLL_MS, self._poll)


def main():
    try:
        with open(PIDFILE, "w") as f:
            f.write(str(os.getpid()))
    except OSError:
        pass
    app = MediaPanel()

    def quit_signal():
        app.quit()
        return GLib.SOURCE_REMOVE

    GLibUnix.signal_add(GLib.PRIORITY_DEFAULT, signal.SIGTERM, quit_signal)
    GLibUnix.signal_add(GLib.PRIORITY_DEFAULT, signal.SIGINT, quit_signal)
    try:
        app.run(None)
    finally:
        try:
            with open(PIDFILE) as f:
                if f.read().strip() == str(os.getpid()):
                    os.unlink(PIDFILE)
        except OSError:
            pass


if __name__ == "__main__":
    main()
