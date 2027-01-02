#!/usr/bin/python3
# Centrum sterowania (GTK4 + layer-shell) — monochrome + niebieski akcent
import os
import re
import sys
import glob
import signal
import threading
import subprocess

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
gi.require_version("Gtk4LayerShell", "1.0")
from gi.repository import Gtk, Gdk, GLib, GLibUnix, Pango, Gio, Gtk4LayerShell

APP_ID = "org.fernlinux.ControlCenter"
PIDFILE = os.path.join(os.environ["XDG_RUNTIME_DIR"], "fern-control-center.pid")

CSS = """
* {
    font-family: "Inter";
    color: #e8e8e8;
}
window.backdrop {
    background-color: rgba(0, 0, 0, 0.02);
}
window.cc {
    background-color: transparent;
}
.card {
    background-color: rgba(24, 24, 24, 0.95);
    border: 1px solid rgba(255, 255, 255, 0.11);
    border-radius: 16px;
    padding: 14px;
}
.title {
    font-size: 13px;
    font-weight: 600;
    color: #f5f5f5;
}
.muted {
    font-size: 11px;
    color: #8e8e93;
}
.error {
    font-size: 10px;
    color: #ef4444;
}
.icon {
    font-family: "JetBrainsMono Nerd Font";
}
.bat-icon {
    font-size: 15px;
    color: #b8b8b8;
}
button.tile {
    padding: 10px;
    min-height: 0;
    background: rgba(255, 255, 255, 0.055);
    border: 1px solid rgba(255, 255, 255, 0.075);
    border-radius: 12px;
    box-shadow: none;
    text-shadow: none;
}
button.tile:hover {
    background: rgba(255, 255, 255, 0.095);
    border-color: rgba(255, 255, 255, 0.16);
}
button.tile.on {
    background: rgba(59, 130, 246, 0.14);
    border-color: rgba(59, 130, 246, 0.55);
}
.tile-icon {
    font-size: 21px;
    color: #777777;
}
.tile-icon.on {
    color: #60a5fa;
}
.tile-name {
    font-size: 12px;
    font-weight: 600;
    color: #f0f0f0;
}
.tile-status {
    font-size: 10px;
    color: #8a8a8a;
}
.tile-status.on {
    color: #b8c7e0;
}
.slider-card {
    padding: 8px 11px;
    background: rgba(255, 255, 255, 0.055);
    border: 1px solid rgba(255, 255, 255, 0.075);
    border-radius: 12px;
}
.slider-icon {
    font-size: 18px;
    color: #a8a8a8;
}
button.icon-button {
    padding: 0;
    margin: 0;
    min-width: 24px;
    min-height: 24px;
    background: transparent;
    border: none;
    box-shadow: none;
}
button.icon-button:hover {
    background: rgba(255, 255, 255, 0.08);
    border-radius: 6px;
}
button.nav-button {
    padding: 2px 7px;
    margin: 0;
    min-height: 0;
    background: transparent;
    border: none;
    box-shadow: none;
}
button.nav-button:hover {
    background: rgba(255, 255, 255, 0.08);
    border-radius: 6px;
}
.nav-icon {
    font-size: 16px;
    color: #c8c8c8;
}
.value {
    font-size: 11px;
    color: #b0b0b0;
}
.value.muted {
    color: #666666;
}
switch {
    background-color: rgba(255, 255, 255, 0.14);
    border: none;
    border-radius: 12px;
    min-width: 38px;
    min-height: 22px;
    padding: 0;
    box-shadow: none;
}
switch:checked {
    background-color: #3b82f6;
}
switch slider {
    background-color: #f5f5f5;
    border: none;
    border-radius: 9px;
    min-width: 18px;
    min-height: 18px;
    margin: 2px;
    box-shadow: none;
}
button.list-row {
    padding: 8px 10px;
    min-height: 0;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid transparent;
    border-radius: 10px;
    box-shadow: none;
    text-shadow: none;
}
button.list-row:hover {
    background: rgba(255, 255, 255, 0.08);
    border-color: rgba(255, 255, 255, 0.10);
}
button.list-row.connected {
    background: rgba(59, 130, 246, 0.12);
    border-color: rgba(59, 130, 246, 0.45);
}
.row-icon {
    font-size: 16px;
    color: #9a9a9a;
}
.row-icon.on {
    color: #60a5fa;
}
.row-lock {
    font-size: 12px;
    color: #777777;
}
.row-check {
    font-size: 14px;
    color: #60a5fa;
}
.row-name {
    font-size: 12px;
    color: #f0f0f0;
}
.row-status {
    font-size: 10px;
    color: #8a8a8a;
}
.row-status.on {
    color: #b8c7e0;
}
entry.entry {
    background: rgba(255, 255, 255, 0.07);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 10px;
    color: #f5f5f5;
    padding: 8px 10px;
    min-height: 0;
    box-shadow: none;
}
entry.entry:focus {
    border-color: rgba(59, 130, 246, 0.75);
}
button.accent-button {
    background: #3b82f6;
    border: 1px solid #3b82f6;
    border-radius: 10px;
    color: #ffffff;
    font-weight: 600;
    font-size: 12px;
    padding: 8px 12px;
    min-height: 0;
    box-shadow: none;
}
button.accent-button:hover {
    background: #60a5fa;
    border-color: #60a5fa;
}
button.accent-button:disabled {
    background: #2a2a2a;
    border-color: #2a2a2a;
    color: #777777;
}
separator {
    background: rgba(255, 255, 255, 0.08);
    min-height: 1px;
}
scale.cc-scale {
    padding: 0;
    margin: 0;
}
scale.cc-scale trough {
    background-color: rgba(255, 255, 255, 0.15);
    border: none;
    min-height: 4px;
    border-radius: 2px;
}
scale.cc-scale highlight {
    background-color: #3b82f6;
    border: none;
    border-radius: 2px;
    margin: 0;
}
scale.cc-scale slider {
    background-color: #f5f5f5;
    background-image: none;
    border: none;
    box-shadow: none;
    min-width: 14px;
    min-height: 14px;
    border-radius: 7px;
    margin: -5px;
}
"""

BAT_ICONS = ["󰁺", "󰁻", "󰁼", "󰁽", "󰁾", "󰁿", "󰂀", "󰂁", "󰂂", "󰁹"]


def run(cmd, timeout=1.5):
    try:
        p = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                           text=True, timeout=timeout, env={**os.environ, "LC_ALL": "C.UTF-8"})
        return p.stdout.strip() if p.returncode == 0 else ""
    except Exception:
        return ""


def unescape_nm(value):
    return value.replace("\\:", ":").replace("\\\\", "\\")


def wifi_state():
    radio = run(["nmcli", "-t", "radio", "wifi"]).strip() == "enabled"
    ssid = ""
    if radio:
        out = run(["nmcli", "-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"])
        for line in out.splitlines():
            parts = re.split(r"(?<!\\):", line, maxsplit=3)
            if len(parts) == 4 and parts[1] == "wifi" and parts[2] == "connected":
                ssid = unescape_nm(parts[3])
                break
    return radio, ssid


def wifi_networks():
    out = run(["nmcli", "-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY",
               "device", "wifi", "list"], timeout=2.5)
    nets = {}
    for line in out.splitlines():
        parts = re.split(r"(?<!\\):", line, maxsplit=3)
        if len(parts) < 4:
            continue
        active = parts[0].strip() == "*"
        ssid = unescape_nm(parts[1])
        if not ssid:
            continue
        try:
            sig = int(parts[2])
        except ValueError:
            sig = 0
        security = parts[3].strip()
        secured = bool(security and security != "--")
        prev = nets.get(ssid)
        if (prev is None or (active and not prev["active"]) or
                (active == prev["active"] and sig > prev["signal"])):
            nets[ssid] = {
                "ssid": ssid, "signal": sig, "security": security,
                "secured": secured, "active": active,
            }
    return sorted(nets.values(),
                  key=lambda n: (not n["active"], -n["signal"], n["ssid"].lower()))


def wifi_signal_icon(signal):
    if signal >= 75:
        return "󰤨"
    if signal >= 50:
        return "󰤥"
    if signal >= 25:
        return "󰤢"
    return "󰤟"


def bluetooth_state():
    out = run(["bluetoothctl", "show"])
    m = re.search(r"^\s*Powered:\s*(yes|no)", out, re.M)
    return bool(m and m.group(1) == "yes")


def bluetooth_devices():
    connected = set(re.findall(
        r"Device ([0-9A-F:]{17})", run(["bluetoothctl", "devices", "Connected"])))
    out = run(["bluetoothctl", "devices", "Paired"])
    if not out.strip():
        out = run(["bluetoothctl", "devices"])
    devs = []
    seen = set()
    for line in out.splitlines():
        m = re.match(r"Device ([0-9A-F:]{17})\s+(.*)", line)
        if not m or m.group(1) in seen:
            continue
        seen.add(m.group(1))
        devs.append({
            "mac": m.group(1),
            "name": m.group(2).strip() or m.group(1),
            "connected": m.group(1) in connected,
        })
    return sorted(devs, key=lambda d: (not d["connected"], d["name"].lower()))


def volume_state():
    out = run(["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"])
    m = re.search(r"Volume:\s*([0-9.]+)", out)
    vol = int(round(float(m.group(1)) * 100)) if m else 0
    return max(0, min(100, vol)), "[MUTED]" in out


_DDC_MAX = 100


def _external_display_active():
    for path in sorted(glob.glob("/sys/class/drm/card*-*/enabled")):
        name = os.path.basename(os.path.dirname(path))
        conn = name.split("-", 1)[1] if "-" in name else name
        if conn.startswith(("eDP", "LVDS", "DSI")):
            continue
        try:
            with open(path) as f:
                if f.read().strip() == "enabled":
                    return True
        except OSError:
            pass
    return False


def brightness_state():
    global _DDC_MAX
    if _external_display_active():
        out = run(["ddcutil", "getvcp", "10"], timeout=3)
        m = re.search(r"current value\s*=\s*(\d+),\s*max value\s*=\s*(\d+)", out)
        if not m:
            return None
        cur, mx = int(m.group(1)), int(m.group(2))
        if mx <= 0:
            return None
        _DDC_MAX = mx
        return max(0, min(100, round(cur * 100 / mx)))
    out = run(["brightnessctl", "-m"])
    for line in out.splitlines():
        parts = line.split(",")
        if len(parts) >= 5:
            try:
                cur = int(parts[2])
                mx = int(parts[4])
                if mx > 0:
                    return max(0, min(100, round(cur * 100 / mx)))
            except ValueError:
                pass
    return None


def set_brightness(percent):
    percent = max(0, min(100, int(percent)))
    if _external_display_active():
        val = int(round(percent * _DDC_MAX / 100))
        run(["ddcutil", "setvcp", "10", str(val)], timeout=3)
    else:
        run(["brightnessctl", "set", f"{percent}%"])


def battery_state():
    for path in sorted(glob.glob("/sys/class/power_supply/BAT*")):
        try:
            with open(os.path.join(path, "capacity")) as f:
                cap = int(f.read().strip())
            with open(os.path.join(path, "status")) as f:
                status = f.read().strip()
            return cap, status
        except Exception:
            pass
    return None


class ControlCenter(Gtk.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.NON_UNIQUE)
        self._updating = False
        self._vol_timer = None
        self._vol_pending = None
        self._bright_timer = None
        self._bright_pending = None
        self._applying_brightness = False
        self._wifi_connecting = False
        self._wifi_list_sig = None
        self._bt_list_sig = None
        self._current_page = "main"
        self.pass_ssid = ""

    # ---------- helpers ----------
    def _make_icon(self, text, css_class):
        lbl = Gtk.Label(label=text)
        lbl.add_css_class("icon")
        lbl.add_css_class(css_class)
        lbl.set_halign(Gtk.Align.CENTER)
        lbl.set_valign(Gtk.Align.CENTER)
        return lbl

    def _make_tile(self, icon_text, name, callback, tip):
        btn = Gtk.Button()
        btn.add_css_class("tile")
        btn.set_hexpand(True)
        btn.set_cursor_from_name("pointer")
        btn.set_tooltip_text(tip)
        btn.connect("clicked", callback)

        row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        icon = self._make_icon(icon_text, "tile-icon")
        text = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
        text.set_valign(Gtk.Align.CENTER)
        text.set_hexpand(True)
        name_lbl = Gtk.Label(label=name, xalign=0)
        name_lbl.add_css_class("tile-name")
        status_lbl = Gtk.Label(label="—", xalign=0)
        status_lbl.add_css_class("tile-status")
        status_lbl.set_ellipsize(Pango.EllipsizeMode.END)
        status_lbl.set_max_width_chars(16)
        text.append(name_lbl)
        text.append(status_lbl)
        row.append(icon)
        row.append(text)
        btn.set_child(row)
        return btn, icon, status_lbl

    def _make_slider(self, icon_text, tip=None, icon_button_cb=None):
        card = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        card.add_css_class("slider-card")
        icon = self._make_icon(icon_text, "slider-icon")
        if icon_button_cb is not None:
            btn = Gtk.Button()
            btn.add_css_class("icon-button")
            btn.set_cursor_from_name("pointer")
            btn.set_tooltip_text(tip or "")
            btn.set_child(icon)
            btn.connect("clicked", icon_button_cb)
            card.append(btn)
        else:
            card.append(icon)
        scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
        scale.add_css_class("cc-scale")
        scale.set_draw_value(False)
        scale.set_hexpand(True)
        scale.set_valign(Gtk.Align.CENTER)
        scale.set_size_request(-1, 20)
        self._attach_scale_click(scale)
        val = Gtk.Label(label="0%")
        val.add_css_class("value")
        val.set_width_chars(4)
        val.set_xalign(1)
        card.append(scale)
        card.append(val)
        return card, icon, scale, val

    @staticmethod
    def _attach_scale_click(scale):
        click = Gtk.GestureClick()
        click.set_button(1)

        def on_pressed(gesture, n_press, x, y):
            width = scale.get_width()
            if width > 0:
                pct = max(0.0, min(100.0, x / width * 100.0))
                scale.set_value(round(pct))
            return False

        click.connect("pressed", on_pressed)
        scale.add_controller(click)

    def _make_sub_header(self, title, back_cb, switch_cb=None):
        header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        back = Gtk.Button()
        back.add_css_class("nav-button")
        back.set_cursor_from_name("pointer")
        back.set_tooltip_text("Wstecz")
        back_icon = self._make_icon("󰁍", "nav-icon")
        back.set_child(back_icon)
        back.connect("clicked", back_cb)
        lbl = Gtk.Label(label=title, xalign=0)
        lbl.add_css_class("title")
        lbl.set_hexpand(True)
        header.append(back)
        header.append(lbl)
        switch = None
        if switch_cb is not None:
            switch = Gtk.Switch()
            switch.set_valign(Gtk.Align.CENTER)
            switch.set_cursor_from_name("pointer")
            switch.connect("notify::active", switch_cb)
            header.append(switch)
        return header, switch

    def _make_scroll(self, box, max_height=250):
        scroll = Gtk.ScrolledWindow()
        scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        scroll.set_propagate_natural_height(True)
        scroll.set_max_content_height(max_height)
        scroll.set_child(box)
        return scroll

    @staticmethod
    def _clear_box(box):
        child = box.get_first_child()
        while child is not None:
            nxt = child.get_next_sibling()
            box.remove(child)
            child = nxt

    # ---------- pages ----------
    def _build_main_page(self):
        page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)

        header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=5)
        title = Gtk.Label(label="Centrum sterowania", xalign=0)
        title.add_css_class("title")
        title.set_hexpand(True)
        self.bat_icon = self._make_icon("󰁹", "bat-icon")
        self.bat_label = Gtk.Label(label="")
        self.bat_label.add_css_class("muted")
        header.append(title)
        header.append(self.bat_icon)
        header.append(self.bat_label)
        page.append(header)

        tiles = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        tiles.set_homogeneous(True)
        self.wifi_tile, self.wifi_tile_icon, self.wifi_status = self._make_tile(
            "󰖩", "Wi-Fi", lambda *_: self.show_page("wifi"), "Otwórz ustawienia Wi-Fi")
        self.bt_tile, self.bt_tile_icon, self.bt_status = self._make_tile(
            "󰂯", "Bluetooth", lambda *_: self.show_page("bluetooth"),
            "Otwórz ustawienia Bluetooth")
        tiles.append(self.wifi_tile)
        tiles.append(self.bt_tile)
        page.append(tiles)

        vol_card, self.vol_icon, self.vol_scale, self.vol_pct = self._make_slider(
            "󰕾", "Wycisz / przywróć dźwięk", self._toggle_mute)
        self.vol_scale.connect("value-changed", self._on_vol_changed)
        page.append(vol_card)

        bright_card, self.bright_icon, self.bright_scale, self.bright_pct = self._make_slider(
            "󰃟")
        self.bright_scale.connect("value-changed", self._on_bright_changed)
        page.append(bright_card)
        return page

    def _build_wifi_page(self):
        page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        header, self.wifi_switch = self._make_sub_header(
            "Wi-Fi", lambda *_: self.show_page("main"), self._on_wifi_switch)
        page.append(header)

        self.wifi_status_line = Gtk.Label(label="", xalign=0)
        self.wifi_status_line.add_css_class("muted")
        page.append(self.wifi_status_line)

        self.wifi_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        page.append(self._make_scroll(self.wifi_list_box, 250))

        self.wifi_error = Gtk.Label(label="", xalign=0)
        self.wifi_error.add_css_class("error")
        self.wifi_error.set_visible(False)
        page.append(self.wifi_error)
        return page

    def _build_password_page(self):
        page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        header, _ = self._make_sub_header(
            "Połącz z Wi-Fi", lambda *_: self.show_page("wifi"))
        page.append(header)

        self.pass_ssid_label = Gtk.Label(label="", xalign=0)
        self.pass_ssid_label.add_css_class("tile-name")
        self.pass_ssid_label.set_ellipsize(Pango.EllipsizeMode.END)
        page.append(self.pass_ssid_label)

        self.pass_entry = Gtk.Entry()
        self.pass_entry.add_css_class("entry")
        self.pass_entry.set_visibility(False)
        self.pass_entry.set_input_purpose(Gtk.InputPurpose.PASSWORD)
        self.pass_entry.set_placeholder_text("Hasło")
        self.pass_entry.connect("activate", self._submit_password)
        page.append(self.pass_entry)

        self.pass_error = Gtk.Label(label="", xalign=0)
        self.pass_error.add_css_class("error")
        self.pass_error.set_visible(False)
        page.append(self.pass_error)

        self.pass_connect_btn = Gtk.Button(label="Połącz")
        self.pass_connect_btn.add_css_class("accent-button")
        self.pass_connect_btn.set_cursor_from_name("pointer")
        self.pass_connect_btn.connect("clicked", self._submit_password)
        page.append(self.pass_connect_btn)
        return page

    def _build_bluetooth_page(self):
        page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        header, self.bt_switch = self._make_sub_header(
            "Bluetooth", lambda *_: self.show_page("main"), self._on_bt_switch)
        page.append(header)

        self.bt_status_line = Gtk.Label(label="", xalign=0)
        self.bt_status_line.add_css_class("muted")
        page.append(self.bt_status_line)

        self.bt_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        page.append(self._make_scroll(self.bt_list_box, 250))

        self.bt_error = Gtk.Label(label="", xalign=0)
        self.bt_error.add_css_class("error")
        self.bt_error.set_visible(False)
        page.append(self.bt_error)
        return page

    def _build_panel(self):
        self.stack = Gtk.Stack()
        self.stack.set_transition_type(Gtk.StackTransitionType.NONE)
        self.stack.set_hhomogeneous(False)
        self.stack.set_vhomogeneous(False)
        self.stack.add_named(self._build_main_page(), "main")
        self.stack.add_named(self._build_wifi_page(), "wifi")
        self.stack.add_named(self._build_password_page(), "pass")
        self.stack.add_named(self._build_bluetooth_page(), "bluetooth")

        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        card.add_css_class("card")
        card.set_size_request(340, -1)
        card.append(self.stack)

        self.panel = Gtk.Window()
        self.panel.set_decorated(False)
        self.panel.add_css_class("cc")
        self.panel.set_child(card)
        self.panel.connect("close-request", self._on_panel_close)
        Gtk4LayerShell.init_for_window(self.panel)
        Gtk4LayerShell.set_namespace(self.panel, "control-center")
        Gtk4LayerShell.set_layer(self.panel, Gtk4LayerShell.Layer.OVERLAY)
        Gtk4LayerShell.set_anchor(self.panel, Gtk4LayerShell.Edge.TOP, True)
        Gtk4LayerShell.set_anchor(self.panel, Gtk4LayerShell.Edge.RIGHT, True)
        Gtk4LayerShell.set_margin(self.panel, Gtk4LayerShell.Edge.TOP, 40)
        Gtk4LayerShell.set_margin(self.panel, Gtk4LayerShell.Edge.RIGHT, 12)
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
        Gtk4LayerShell.set_namespace(self.backdrop, "control-center-backdrop")
        Gtk4LayerShell.set_layer(self.backdrop, Gtk4LayerShell.Layer.TOP)
        for edge in (Gtk4LayerShell.Edge.TOP, Gtk4LayerShell.Edge.BOTTOM,
                     Gtk4LayerShell.Edge.LEFT, Gtk4LayerShell.Edge.RIGHT):
            Gtk4LayerShell.set_anchor(self.backdrop, edge, True)
        Gtk4LayerShell.set_exclusive_zone(self.backdrop, -1)
        Gtk4LayerShell.set_keyboard_mode(self.backdrop, Gtk4LayerShell.KeyboardMode.NONE)
        click = Gtk.GestureClick()
        click.connect("pressed", lambda *a: self.quit())
        self.backdrop.add_controller(click)
        self.add_window(self.backdrop)

    # ---------- navigation ----------
    def show_page(self, name):
        self._current_page = name
        self.stack.set_visible_child_name(name)
        self.wifi_error.set_visible(False)
        if name == "wifi":
            self.wifi_list_sig = None
        elif name == "bluetooth":
            self.bt_list_sig = None
        self.refresh()
        keyboard_mode = (Gtk4LayerShell.KeyboardMode.EXCLUSIVE if name == "pass"
                         else Gtk4LayerShell.KeyboardMode.NONE)
        Gtk4LayerShell.set_keyboard_mode(self.panel, keyboard_mode)
        if name == "pass":
            GLib.idle_add(self._focus_pass_entry)

    def _focus_pass_entry(self):
        if self._current_page == "pass":
            self.pass_entry.grab_focus()
        return False

    def _on_key(self, controller, keyval, keycode, state):
        if keyval == Gdk.KEY_Escape:
            if self._current_page == "pass":
                self.show_page("wifi")
            elif self._current_page in ("wifi", "bluetooth"):
                self.show_page("main")
            else:
                self.quit()
            return True
        return False

    def _on_panel_close(self, *args):
        self.quit()
        return False

    # ---------- async ----------
    def _run_async(self, cmd, timeout, callback, stdin=None):
        def worker():
            ok = False
            out = ""
            try:
                p = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, input=stdin,
                                   text=True, timeout=timeout, env={**os.environ, "LC_ALL": "C.UTF-8"})
                ok = p.returncode == 0
                out = p.stdout.strip()
            except Exception as exc:
                out = str(exc)
            GLib.idle_add(callback, ok, out)
        threading.Thread(target=worker, daemon=True).start()

    def _refresh_soon(self, delay):
        GLib.timeout_add(delay, self._refresh_once)

    def _wifi_radio_done(self, ok, out):
        self._refresh_soon(500)
        return False

    def _bt_radio_done(self, ok, out):
        self._refresh_soon(500)
        return False

    def _wifi_connect_done(self, ok, out):
        self._wifi_connecting = False
        if self.pass_connect_btn is not None:
            self.pass_connect_btn.set_sensitive(True)
        if ok:
            self.pass_error.set_visible(False)
            self.wifi_error.set_visible(False)
            self.show_page("wifi")
            self._refresh_soon(400)
        else:
            if self._current_page == "pass":
                self.pass_error.set_text("Nie udało się połączyć")
                self.pass_error.set_visible(True)
            else:
                self.wifi_error.set_text("Nie udało się połączyć")
                self.wifi_error.set_visible(True)
        return False

    def _bt_action_done(self, action_verb, ok, out):
        if not ok:
            self.bt_error.set_text(f"Nie udało się {action_verb}")
            self.bt_error.set_visible(True)
        self._refresh_soon(700)
        return False

    # ---------- actions ----------
    def _on_wifi_switch(self, switch, pspec):
        if self._updating:
            return
        on = switch.get_active()
        self._run_async(["nmcli", "radio", "wifi", "on" if on else "off"],
                        5, self._wifi_radio_done)

    def _on_bt_switch(self, switch, pspec):
        if self._updating:
            return
        on = switch.get_active()
        self._run_async(["bluetoothctl", "power", "on" if on else "off"],
                        5, self._bt_radio_done)

    def _toggle_mute(self, *_):
        run(["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
        self._refresh_soon(150)

    def _on_vol_changed(self, scale):
        if self._updating:
            return
        v = int(round(scale.get_value()))
        self.vol_pct.set_text(f"{v}%")
        self._vol_pending = v
        if self._vol_timer is None:
            self._vol_timer = GLib.timeout_add(110, self._apply_volume)

    def _apply_volume(self):
        self._vol_timer = None
        if self._vol_pending is not None:
            run(["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", f"{self._vol_pending}%"])
            self._vol_pending = None
        self._refresh_soon(160)
        return False

    def _on_bright_changed(self, scale):
        if self._updating:
            return
        v = int(round(scale.get_value()))
        self.bright_pct.set_text(f"{v}%")
        self._bright_pending = v
        if self._bright_timer is None:
            self._bright_timer = GLib.timeout_add(110, self._apply_brightness)

    def _apply_brightness(self):
        self._bright_timer = None
        if self._bright_pending is not None:
            self._applying_brightness = True
            set_brightness(self._bright_pending)
            self._bright_pending = None
            GLib.timeout_add(260, self._done_brightness)
        return False

    def _done_brightness(self):
        self._applying_brightness = False
        self.refresh()
        return False

    def _open_network(self, net):
        self.wifi_error.set_visible(False)
        if net["secured"]:
            self.pass_ssid = net["ssid"]
            self.pass_ssid_label.set_text(net["ssid"])
            self.pass_entry.set_text("")
            self.pass_error.set_visible(False)
            self.pass_connect_btn.set_sensitive(True)
            self.show_page("pass")
        else:
            self._start_wifi_connect(net["ssid"], None)

    def _start_wifi_connect(self, ssid, password):
        if self._wifi_connecting:
            return
        self._wifi_connecting = True
        cmd = ["nmcli", "-w", "20", "device", "wifi", "connect", ssid]
        if password:
            cmd.insert(1, "--ask")
        self._run_async(cmd, 25, self._wifi_connect_done, password + "\n" if password else None)

    def _submit_password(self, *_):
        if self._wifi_connecting:
            return
        pw = self.pass_entry.get_text()
        if not pw:
            self.pass_error.set_text("Wpisz hasło")
            self.pass_error.set_visible(True)
            return
        self.pass_error.set_visible(False)
        self.pass_connect_btn.set_sensitive(False)
        self.pass_entry.set_text("")
        self._start_wifi_connect(self.pass_ssid, pw)

    def _toggle_bt_device(self, dev):
        self.bt_error.set_visible(False)
        if dev["connected"]:
            cmd = ["bluetoothctl", "disconnect", dev["mac"]]
            verb = "rozłączyć"
        else:
            cmd = ["bluetoothctl", "connect", dev["mac"]]
            verb = "połączyć"
        self._run_async(cmd, 12, lambda ok, out: self._bt_action_done(verb, ok, out))

    # ---------- state refresh ----------
    def _poll(self):
        self.refresh()
        return True

    def _refresh_once(self):
        self.refresh()
        return False

    def _set_tile(self, tile, icon, status_lbl, active, status_text):
        if active:
            tile.add_css_class("on")
            icon.add_css_class("on")
            status_lbl.add_css_class("on")
        else:
            tile.remove_css_class("on")
            icon.remove_css_class("on")
            status_lbl.remove_css_class("on")
        status_lbl.set_text(status_text)

    def _make_wifi_row(self, net):
        btn = Gtk.Button()
        btn.add_css_class("list-row")
        if net["active"]:
            btn.add_css_class("connected")
        else:
            btn.set_cursor_from_name("pointer")
            btn.connect("clicked", lambda *_: self._open_network(net))
        row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        ic = self._make_icon(wifi_signal_icon(net["signal"]), "row-icon")
        if net["active"]:
            ic.add_css_class("on")
        name = Gtk.Label(label=net["ssid"], xalign=0)
        name.add_css_class("row-name")
        name.set_ellipsize(Pango.EllipsizeMode.END)
        name.set_hexpand(True)
        row.append(ic)
        row.append(name)
        if net["secured"]:
            row.append(self._make_icon("󰌾", "row-lock"))
        if net["active"]:
            row.append(self._make_icon("󰄬", "row-check"))
            btn.set_tooltip_text("Połączono")
        btn.set_child(row)
        return btn

    def _update_wifi_list(self, nets, wifi_on, ssid):
        self.wifi_status_line.set_text(
            "Wyłączone" if not wifi_on else
            (f"Połączono z {ssid}" if ssid else "Włączone, brak połączenia"))
        sig = (wifi_on, tuple((n["ssid"], n["active"], n["signal"], n["secured"])
                              for n in nets))
        if sig == self._wifi_list_sig:
            return
        self._wifi_list_sig = sig
        self._clear_box(self.wifi_list_box)
        if not wifi_on:
            lbl = Gtk.Label(label="Wi-Fi wyłączone", xalign=0)
            lbl.add_css_class("muted")
            self.wifi_list_box.append(lbl)
            return
        if not nets:
            lbl = Gtk.Label(label="Brak dostępnych sieci", xalign=0)
            lbl.add_css_class("muted")
            self.wifi_list_box.append(lbl)
            return
        for net in nets:
            self.wifi_list_box.append(self._make_wifi_row(net))

    def _make_bt_row(self, dev):
        btn = Gtk.Button()
        btn.add_css_class("list-row")
        if dev["connected"]:
            btn.add_css_class("connected")
        btn.set_cursor_from_name("pointer")
        btn.connect("clicked", lambda *_: self._toggle_bt_device(dev))
        row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        ic = self._make_icon("󰂱" if dev["connected"] else "󰂯", "row-icon")
        if dev["connected"]:
            ic.add_css_class("on")
        name = Gtk.Label(label=dev["name"], xalign=0)
        name.add_css_class("row-name")
        name.set_ellipsize(Pango.EllipsizeMode.END)
        name.set_hexpand(True)
        row.append(ic)
        row.append(name)
        if dev["connected"]:
            st = Gtk.Label(label="Połączono", xalign=1)
            st.add_css_class("row-status")
            st.add_css_class("on")
            row.append(st)
        btn.set_child(row)
        return btn

    def _update_bt_list(self, devs, bt_on):
        self.bt_status_line.set_text("Włączony" if bt_on else "Wyłączony")
        sig = (bt_on, tuple((d["mac"], d["name"], d["connected"]) for d in devs))
        if sig == self._bt_list_sig:
            return
        self._bt_list_sig = sig
        self._clear_box(self.bt_list_box)
        if not bt_on:
            lbl = Gtk.Label(label="Bluetooth wyłączony", xalign=0)
            lbl.add_css_class("muted")
            self.bt_list_box.append(lbl)
            return
        if not devs:
            lbl = Gtk.Label(label="Brak sparowanych urządzeń", xalign=0)
            lbl.add_css_class("muted")
            self.bt_list_box.append(lbl)
            return
        for dev in devs:
            self.bt_list_box.append(self._make_bt_row(dev))

    def refresh(self):
        # Wi-Fi
        wifi_on, ssid = wifi_state()
        if not wifi_on:
            wtext = "Wyłączone"
        elif ssid:
            wtext = ssid
        else:
            wtext = "Włączone"
        self._set_tile(self.wifi_tile, self.wifi_tile_icon, self.wifi_status, wifi_on, wtext)

        # Bluetooth
        bt_on = bluetooth_state()
        self._set_tile(self.bt_tile, self.bt_tile_icon, self.bt_status, bt_on,
                       "Włączony" if bt_on else "Wyłączony")

        # Volume
        vol, muted = volume_state()
        self._updating = True
        if self._vol_timer is None and abs(self.vol_scale.get_value() - vol) >= 0.5:
            self.vol_scale.set_value(vol)
        self._updating = False
        self.vol_pct.set_text(f"{vol}%")
        if muted:
            self.vol_icon.set_text("󰝟")
            self.vol_icon.add_css_class("muted")
            self.vol_pct.add_css_class("muted")
        else:
            icon = "󰕿" if vol < 34 else ("󰖀" if vol < 67 else "󰕾")
            self.vol_icon.set_text(icon)
            self.vol_icon.remove_css_class("muted")
            self.vol_pct.remove_css_class("muted")

        # Brightness
        bright = brightness_state()
        if not self._applying_brightness and self._bright_timer is None:
            if bright is None:
                self.bright_scale.set_sensitive(False)
                self.bright_pct.set_text("—")
            else:
                self.bright_scale.set_sensitive(True)
                self._updating = True
                if abs(self.bright_scale.get_value() - bright) >= 0.5:
                    self.bright_scale.set_value(bright)
                self._updating = False
                self.bright_pct.set_text(f"{bright}%")

        # Battery
        bat = battery_state()
        if bat:
            cap, status = bat
            idx = max(0, min(9, cap // 10))
            self.bat_icon.set_text(BAT_ICONS[idx])
            self.bat_label.set_text(f"{cap}%")
            self.bat_icon.set_tooltip_text(status)
        else:
            self.bat_label.set_text("")

        # Subpages
        page = self._current_page
        if page in ("wifi", "pass"):
            self._updating = True
            if self.wifi_switch.get_active() != wifi_on:
                self.wifi_switch.set_active(wifi_on)
            self._updating = False
            nets = wifi_networks() if wifi_on and page == "wifi" else []
            if page == "wifi":
                self._update_wifi_list(nets, wifi_on, ssid)

        if page == "bluetooth":
            self._updating = True
            if self.bt_switch.get_active() != bt_on:
                self.bt_switch.set_active(bt_on)
            self._updating = False
            devs = bluetooth_devices() if bt_on else []
            self._update_bt_list(devs, bt_on)

    def do_activate(self):
        if getattr(self, "panel", None) is not None:
            self.panel.present()
            return
        provider = Gtk.CssProvider()
        provider.load_from_data(CSS.encode("utf-8"))
        display = Gdk.Display.get_default()
        Gtk.StyleContext.add_provider_for_display(
            display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        self._build_backdrop()
        self._build_panel()
        self.backdrop.present()
        self.panel.present()
        self.refresh()
        GLib.timeout_add(2000, self._poll)


def main():
    with open(PIDFILE, "w") as f:
        f.write(str(os.getpid()))
    app = ControlCenter()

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
