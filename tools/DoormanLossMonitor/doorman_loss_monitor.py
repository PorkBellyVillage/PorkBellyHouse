import argparse
import csv
import ctypes
from dataclasses import dataclass
from datetime import datetime
import json
import os
from pathlib import Path
from queue import Empty, Queue
import socket
import struct
import sys
from threading import Event, Lock, Thread
import time
import tkinter as tk
from tkinter import filedialog, messagebox, ttk


# ---- HID backend: prefer python `hid`, fallback to bundled libhidapi-0.dll ----
def _load_hid_backend():
    try:
        import hid as _hid  # type: ignore
        return _hid
    except ImportError:
        pass

    base_dir = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parent))
    candidates = [
        base_dir / "libhidapi-0.dll",
        Path(__file__).resolve().parent / "libhidapi-0.dll",
        Path(__file__).resolve().parents[2] / "build" / "libhidapi-0.dll",
        Path(r"d:\Programs\openhouse\build\libhidapi-0.dll"),
        Path("libhidapi-0.dll"),
    ]
    lib = None
    for cand in candidates:
        if cand.is_file():
            try:
                lib = ctypes.CDLL(str(cand))
                break
            except OSError:
                continue
    if lib is None:
        lib = ctypes.CDLL("libhidapi-0.dll")

    class _HidDeviceInfo(ctypes.Structure):
        pass

    _HidDeviceInfo._fields_ = [
        ("path", ctypes.c_char_p),
        ("vendor_id", ctypes.c_ushort),
        ("product_id", ctypes.c_ushort),
        ("serial_number", ctypes.c_wchar_p),
        ("release_number", ctypes.c_ushort),
        ("manufacturer_string", ctypes.c_wchar_p),
        ("product_string", ctypes.c_wchar_p),
        ("usage_page", ctypes.c_ushort),
        ("usage", ctypes.c_ushort),
        ("interface_number", ctypes.c_int),
        ("next", ctypes.POINTER(_HidDeviceInfo)),
    ]

    lib.hid_init.restype = ctypes.c_int
    lib.hid_enumerate.argtypes = [ctypes.c_ushort, ctypes.c_ushort]
    lib.hid_enumerate.restype = ctypes.POINTER(_HidDeviceInfo)
    lib.hid_free_enumeration.argtypes = [ctypes.POINTER(_HidDeviceInfo)]
    lib.hid_open_path.argtypes = [ctypes.c_char_p]
    lib.hid_open_path.restype = ctypes.c_void_p
    lib.hid_write.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_size_t]
    lib.hid_write.restype = ctypes.c_int
    lib.hid_read_timeout.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_size_t, ctypes.c_int]
    lib.hid_read_timeout.restype = ctypes.c_int
    lib.hid_close.argtypes = [ctypes.c_void_p]
    lib.hid_init()

    class _CompatDevice:
        def __init__(self):
            self._h = None

        def open_path(self, path):
            raw = path if isinstance(path, bytes) else str(path).encode("utf-8")
            self._h = lib.hid_open_path(raw)
            if not self._h:
                raise OSError("无法打开 USB HID 设备")

        def close(self):
            if self._h:
                lib.hid_close(self._h)
                self._h = None

        def write(self, data):
            if not self._h:
                return -1
            raw = bytes(data)
            return lib.hid_write(self._h, raw, len(raw))

        def read(self, length, timeout_ms=0):
            if not self._h:
                return []
            buf = ctypes.create_string_buffer(length)
            n = lib.hid_read_timeout(self._h, buf, length, int(timeout_ms))
            if n <= 0:
                return []
            return list(buf.raw[:n])

    class _CompatHid:
        device = _CompatDevice

        @staticmethod
        def enumerate(vid=0, pid=0):
            head = lib.hid_enumerate(vid, pid)
            out = []
            cur = head
            while cur:
                d = cur.contents
                out.append({
                    "path": d.path,
                    "vendor_id": d.vendor_id,
                    "product_id": d.product_id,
                    "serial_number": d.serial_number or "",
                    "release_number": d.release_number,
                    "manufacturer_string": d.manufacturer_string or "",
                    "product_string": d.product_string or "",
                    "usage_page": d.usage_page,
                    "usage": d.usage,
                    "interface_number": d.interface_number,
                })
                cur = d.next
            if head:
                lib.hid_free_enumeration(head)
            return out

    return _CompatHid


hid = _load_hid_backend()


# ---- Theme Palette (Obsidian Telemetry Dark + Subtle Rounded Corners) ----
INTERVAL = 5.0
INTERVAL_OPTIONS = (1.0, 2.0, 5.0)
TELEMETRY_PORT = int(os.environ.get("LH_TELEMETRY_PORT", "36840") or "36840")

BG = "#0B0F17"
SURFACE = "#121826"
SURFACE_ALT = "#161E30"
SURFACE_HOVER = "#1C263B"
PLOT_BG = "#0D1320"
BORDER = "#1F2A3E"
BORDER_LIGHT = "#2B3A55"

INK = "#F1F5F9"
SUBTLE = "#94A3B8"
MUTED = "#64748B"

ACCENT = "#38BDF8"
ACCENT_FILL = "#16334F"
PRIMARY = "#2563EB"
PRIMARY_HOVER = "#3B82F6"
DANGER = "#E11D48"
DANGER_SOFT = "#3B1522"
GREEN = "#10B981"
AMBER = "#F59E0B"
RED = "#F43F5E"

SERIES_COLORS = (
    "#38BDF8",  # Sky blue
    "#A78BFA",  # Violet
    "#34D399",  # Emerald
    "#FB923C",  # Orange
    "#F472B6",  # Pink
    "#FACC15",  # Yellow
    "#2DD4BF",  # Teal
    "#F87171",  # Coral
)

FONT_FAMILY = "Microsoft YaHei UI"
ALL_RECEIVERS_KEY = ("__ALL_RECEIVERS__",)
ALL_BATTERY_KEY = "__ALL_BATTERY__"


def enable_windows_polish(root):
    if sys.platform != "win32":
        return
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(1)
    except Exception:
        pass
    try:
        root.update_idletasks()
        hwnd = ctypes.windll.user32.GetParent(root.winfo_id())
        val = ctypes.c_int(1)
        for attr in (20, 19):
            ctypes.windll.dwmapi.DwmSetWindowAttribute(
                hwnd, attr, ctypes.byref(val), ctypes.sizeof(val)
            )
    except Exception:
        pass


def draw_rounded_rect(canvas, x1, y1, x2, y2, r=8, **kwargs):
    """Draw a smooth rounded rectangle with moderate radius r."""
    r = max(0, min(r, (x2 - x1) / 2, (y2 - y1) / 2))
    pts = [
        x1 + r, y1,
        x2 - r, y1,
        x2, y1,
        x2, y1 + r,
        x2, y2 - r,
        x2, y2,
        x2 - r, y2,
        x1 + r, y2,
        x1, y2,
        x1, y2 - r,
        x1, y1 + r,
        x1, y1,
    ]
    return canvas.create_polygon(pts, smooth=True, splinesteps=16, **kwargs)


def loss_color(pct):
    if pct is None:
        return SUBTLE
    if pct < 3.0:
        return GREEN
    if pct < 10.0:
        return AMBER
    return RED


def loss_badge(pct):
    if pct is None:
        return "等待数据", SUBTLE
    if pct < 3.0:
        return "优秀", GREEN
    if pct < 8.0:
        return "偏高", AMBER
    return "高丢包", RED


def battery_color(pct):
    if pct is None:
        return SUBTLE
    if pct >= 50:
        return GREEN
    if pct >= 20:
        return AMBER
    return RED


# ---- Data Models ----
@dataclass(frozen=True)
class Sample:
    round: int
    timestamp: datetime
    polls: int
    lost: int
    rssi_dongle: int = 0
    rssi_tracker: int = 0

    @property
    def loss(self):
        return 100.0 * self.lost / self.polls


@dataclass(frozen=True)
class BatterySample:
    round: int
    timestamp: datetime
    battery: int
    charging: bool = False


def compare_counts(before, after):
    polls = (after[0] - before[0]) & 0xffffffff
    lost = sum((after[i] - before[i]) & 0xffffffff for i in (2, 3))
    if polls == 0 or polls > 100_000 or lost > polls:
        return None
    return polls, lost


def summarize(samples):
    valid = [sample for sample in samples if sample]
    if not valid:
        return None
    mean = 100.0 * sum(s.lost for s in valid) / sum(s.polls for s in valid)
    high = max(valid, key=lambda s: s.loss)
    low = min(valid, key=lambda s: s.loss)
    latest = max(valid, key=lambda s: s.round)
    return mean, high, low, latest


# ---- OpenHouse Local Telemetry Reader (for Tracker Battery & Names) ----
class TelemetryBatteryReader:
    """Reads live device battery % & charging state from OpenHouse driver's local TCP telemetry."""
    def __init__(self, stop_event, port=TELEMETRY_PORT):
        self._stop = stop_event
        self._port = port
        self._lock = Lock()
        self._devices = {}  # serial -> {"name", "role", "model", "battery", "charging", "connected"}
        self._connected = False
        self._thread = Thread(target=self._run, daemon=True)
        self._thread.start()

    def snapshot(self):
        with self._lock:
            return self._connected, {k: dict(v) for k, v in self._devices.items()}

    def _run(self):
        if self._port <= 0:
            return
        while not self._stop.is_set():
            sock = None
            try:
                sock = socket.create_connection(("127.0.0.1", self._port), timeout=1.5)
                sock.settimeout(1.0)
                with self._lock:
                    self._connected = True
                buf = bytearray()
                while not self._stop.is_set():
                    try:
                        chunk = sock.recv(65536)
                        if not chunk:
                            break
                        buf.extend(chunk)
                        while b"\n" in buf:
                            idx = buf.index(b"\n")
                            line = bytes(buf[:idx])
                            del buf[:idx + 1]
                            self._handle_line(line)
                    except socket.timeout:
                        continue
            except OSError:
                pass
            finally:
                with self._lock:
                    self._connected = False
                if sock:
                    try:
                        sock.close()
                    except OSError:
                        pass
            self._stop.wait(1.5)

    def _handle_line(self, raw):
        try:
            obj = json.loads(raw.decode("utf-8", errors="ignore"))
        except Exception:
            return
        if not isinstance(obj, dict) or obj.get("type") != "state":
            return
        settings = obj.get("settings") or {}
        names_map = settings.get("trackerNames") or {}
        devs = {}
        for d in obj.get("devices") or []:
            if not isinstance(d, dict):
                continue
            serial = d.get("serial") or ""
            if not serial:
                continue
            bat = d.get("battery")
            if not isinstance(bat, (int, float)):
                continue
            bat_int = max(0, min(100, int(round(bat))))
            role = d.get("role") or ""
            model = d.get("model") or ""
            hand = d.get("hand") or ""
            custom = names_map.get(serial) or ""
            if custom:
                disp = f"{custom} ({serial[-8:]})"
            else:
                if role == "controller":
                    kind = "左手柄" if hand == "left_hand" else "右手柄" if hand == "right_hand" else "手柄"
                elif role == "hmd":
                    kind = "头显"
                else:
                    kind = "追踪器"
                disp = f"{kind} · {serial[-8:]}"
            devs[serial] = {
                "serial": serial,
                "name": disp,
                "role": role,
                "model": model or role,
                "battery": bat_int,
                "charging": bool(d.get("charging", False)),
                "connected": bool(d.get("connected", False)),
            }
        with self._lock:
            self._devices = devs


# ---- Doorman USB HID Collector ----
class Receiver:
    def __init__(self, info):
        self.handle = hid.device()
        self.handle.open_path(info["path"])
        self.sequence = 0x80

    def close(self):
        self.handle.close()

    def read(self, command, selector=0):
        self.sequence = 0x80 | ((self.sequence + 1) & 0x7f)
        request = bytes([0, command, self.sequence, selector]).ljust(65, b"\0")
        if self.handle.write(request) <= 0:
            raise OSError("USB 写入请求失败")
        deadline = time.monotonic() + 0.45
        while time.monotonic() < deadline:
            reply = self.handle.read(64, 45)
            if len(reply) >= 3 and reply[:2] == [command, self.sequence]:
                if reply[2]:
                    raise OSError(f"USB 指令 0x{command:02X} 状态 {reply[2]}")
                return bytes(reply[3:])
        raise TimeoutError(f"USB 指令 0x{command:02X} 无应答")

    def snapshot(self, count):
        stats = {}
        errors = 0
        for first in range(0, count, 6):
            try:
                page = self.read(0x25, first)
                for slot in range(first, min(first + 6, count)):
                    offset = 10 * (slot - first)
                    if not page[offset]:
                        continue
                    identity = page[offset + 2:offset + 10][::-1].hex()
                    try:
                        stats[(slot, identity)] = struct.unpack_from("<15I", self.read(0x23, slot))
                    except (OSError, ValueError, struct.error):
                        errors += 1
            except (OSError, ValueError, IndexError):
                errors += 1
        return stats, errors


def collect(stop, events, interval_sec, battery_reader):
    receivers = {}
    previous = {}
    previous_receivers = {}
    start = time.monotonic()
    index = 0
    try:
        while not stop.is_set():
            errors = 0
            entries = {}
            labels = {}
            stamp = datetime.now().astimezone()
            enumeration = {
                d["serial_number"]: d for d in hid.enumerate(0x6767, 0x0727)
                if d.get("interface_number") == 0
                and d.get("serial_number")
                and (d.get("product_string") or "").startswith("Doorman Dongle")
            }
            for serial in receivers.keys() - enumeration.keys():
                receivers.pop(serial)[0].close()
            current = {}
            for serial, info in enumeration.items():
                if stop.is_set():
                    break
                receiver_key = (serial,)
                labels[receiver_key] = f"接收器 · {serial[-8:]}"
                try:
                    if serial not in receivers:
                        receiver = Receiver(info)
                        try:
                            app_info = receiver.read(0x01)
                            count = app_info[60] if len(app_info) > 60 else 0
                            receivers[serial] = (receiver, count if 1 <= count <= 16 else 8)
                        except Exception:
                            receiver.close()
                            raise
                    receiver, count = receivers[serial]
                    stats, faults = receiver.snapshot(count)
                    errors += faults
                except OSError:
                    errors += 1
                    continue
                total_polls, total_lost = 0, 0
                for (slot, identity), counts in stats.items():
                    key = (serial, slot, identity)
                    labels[key] = f"槽位 S{slot} · {identity[-8:].upper()} · {serial[-8:]}"
                    current[key] = counts
                    if key in previous:
                        delta = compare_counts(previous[key], counts)
                        if delta:
                            polls, lost = delta
                            rssi_d = -int(counts[10]) if counts[10] else 0
                            rssi_t = -int(counts[11]) if counts[11] else 0
                            entries[key] = Sample(index, stamp, polls, lost, rssi_d, rssi_t)
                            total_polls += polls
                            total_lost += lost
                if total_polls and not faults and serial in previous_receivers:
                    if set(stats) == previous_receivers[serial]:
                        entries[receiver_key] = Sample(index, stamp, total_polls, total_lost)
                if not faults:
                    current[receiver_key] = set(stats)
            previous_receivers = {key[0]: value for key, value in current.items() if len(key) == 1}
            previous = {key: value for key, value in current.items() if len(key) != 1}

            # Read live tracker battery snapshot from OpenHouse telemetry
            tel_ok, tel_devs = battery_reader.snapshot()
            bat_entries = {}
            bat_meta = {}
            for ser, info in tel_devs.items():
                if info["connected"] or info["battery"] > 0:
                    bat_meta[ser] = info
                    bat_entries[ser] = BatterySample(index, stamp, info["battery"], info["charging"])

            if not stop.is_set():
                events.put(("sample", index, stamp, labels, entries, errors, len(enumeration),
                            tel_ok, bat_meta, bat_entries))
            index += 1
            next_tick = start + index * interval_sec
            if next_tick <= time.monotonic():
                index = int((time.monotonic() - start) // interval_sec) + 1
                previous = {}
                previous_receivers = {}
                next_tick = start + index * interval_sec
            stop.wait(max(0, next_tick - time.monotonic()))
    except Exception as exc:
        events.put(("error", str(exc)))
    finally:
        for receiver, _ in receivers.values():
            receiver.close()
        events.put(("done",))


# ---- Rounded Custom Widgets ----
class RoundedButton(tk.Canvas):
    """Smooth rounded button (r=7px) with hover, active, and disabled states."""
    def __init__(self, parent, text, command, bg=SURFACE_ALT, hover_bg=SURFACE_HOVER,
                 fg=INK, disabled_bg="#151C2B", disabled_fg=MUTED,
                 border=BORDER_LIGHT, radius=7, padx=14, pady=6, font_size=10, bold=False,
                 parent_bg=BG):
        self._text = text
        self._cmd = command
        self._bg = bg
        self._hover_bg = hover_bg
        self._fg = fg
        self._disabled_bg = disabled_bg
        self._disabled_fg = disabled_fg
        self._border = border
        self._radius = radius
        self._enabled = True
        self._hovered = False
        self._font = (FONT_FAMILY, font_size, "bold" if bold else "normal")

        # Measure text cleanly
        tmp = tk.Label(parent, text=text, font=self._font)
        w = tmp.winfo_reqwidth() + padx * 2
        h = tmp.winfo_reqheight() + pady * 2
        tmp.destroy()

        super().__init__(parent, width=w, height=h, bg=parent_bg, highlightthickness=0, cursor="hand2")
        self.bind("<Enter>", self._on_enter)
        self.bind("<Leave>", self._on_leave)
        self.bind("<Button-1>", self._on_click)
        self._redraw()

    def set_enabled(self, enabled):
        self._enabled = bool(enabled)
        self.configure(cursor="hand2" if self._enabled else "arrow")
        self._redraw()

    def set_style(self, bg, hover_bg, fg, border):
        self._bg = bg
        self._hover_bg = hover_bg
        self._fg = fg
        self._border = border
        self._redraw()

    def _on_enter(self, _):
        if self._enabled:
            self._hovered = True
            self._redraw()

    def _on_leave(self, _):
        self._hovered = False
        self._redraw()

    def _on_click(self, _):
        if self._enabled and self._cmd:
            self._cmd()

    def _redraw(self):
        self.delete("all")
        w = int(self["width"])
        h = int(self["height"])
        fill = (self._hover_bg if self._hovered else self._bg) if self._enabled else self._disabled_bg
        fg = self._fg if self._enabled else self._disabled_fg
        outline = self._border if self._enabled else BORDER
        draw_rounded_rect(self, 1, 1, w - 1, h - 1, r=self._radius, fill=fill, outline=outline, width=1)
        self.create_text(w / 2, h / 2, text=self._text, fill=fg, font=self._font)


class RoundedCard(tk.Canvas):
    """Smooth rounded container card (r=10px) hosting an inner Frame."""
    def __init__(self, parent, bg=SURFACE, border=BORDER, radius=10, parent_bg=BG,
                 top_accent=None, pad=2):
        super().__init__(parent, bg=parent_bg, highlightthickness=0)
        self._card_bg = bg
        self._border = border
        self._radius = radius
        self._top_accent = top_accent
        self._pad = pad
        self.body = tk.Frame(self, bg=bg)
        self._win_id = self.create_window(0, 0, anchor="nw", window=self.body)
        self.bind("<Configure>", self._on_configure)

    def set_accent(self, color):
        self._top_accent = color
        self._draw_bg(self.winfo_width(), self.winfo_height())

    def _on_configure(self, event):
        w, h = event.width, event.height
        if w < 10 or h < 10:
            return
        self._draw_bg(w, h)
        inset = max(4, self._pad + 3)
        top_inset = inset + (3 if self._top_accent else 0)
        self.coords(self._win_id, inset, top_inset)
        self.itemconfigure(self._win_id, width=max(1, w - inset * 2), height=max(1, h - top_inset - inset))

    def _draw_bg(self, w, h):
        self.delete("card_bg")
        draw_rounded_rect(self, 1, 1, w - 1, h - 1, r=self._radius,
                          fill=self._card_bg, outline=self._border, width=1, tags="card_bg")
        if self._top_accent:
            r = self._radius
            self.create_line(r + 4, 2, w - r - 4, 2, fill=self._top_accent, width=3,
                             capstyle="round", tags="card_bg")
        self.tag_lower("card_bg")


class MetricCard(RoundedCard):
    """Rounded KPI card with subtle top accent line."""
    def __init__(self, parent, title, accent=ACCENT):
        super().__init__(parent, bg=SURFACE, border=BORDER, radius=10, parent_bg=BG, top_accent=accent)
        self.configure(height=104)
        inner = tk.Frame(self.body, bg=SURFACE, padx=12, pady=8)
        inner.pack(fill="both", expand=True)

        top_row = tk.Frame(inner, bg=SURFACE)
        top_row.pack(fill="x")
        tk.Label(top_row, text=title, bg=SURFACE, fg=SUBTLE,
                 font=(FONT_FAMILY, 9)).pack(side="left")
        self.badge_lbl = tk.Label(top_row, text="", bg=SURFACE, fg=MUTED,
                                  font=(FONT_FAMILY, 8, "bold"))
        self.badge_lbl.pack(side="right")

        self.value_lbl = tk.Label(inner, text="—", bg=SURFACE, fg=INK,
                                  font=(FONT_FAMILY, 21, "bold"), anchor="w")
        self.value_lbl.pack(fill="x", pady=(4, 2))

        self.sub_lbl = tk.Label(inner, text="等待采样", bg=SURFACE, fg=MUTED,
                                font=(FONT_FAMILY, 9), anchor="w")
        self.sub_lbl.pack(fill="x")

    def update_card(self, value, sub, color=INK, badge="", badge_color=MUTED, bar_color=None):
        self.value_lbl.configure(text=value, fg=color)
        self.sub_lbl.configure(text=sub)
        self.badge_lbl.configure(text=badge, fg=badge_color)
        if bar_color:
            self.set_accent(bar_color)


class TimelineScrubber(tk.Canvas):
    """Premiere Pro-style interactive timeline zoom & pan scrubber with minimap."""
    def __init__(self, parent, on_change, bg=SURFACE):
        super().__init__(parent, height=36, bg=bg, highlightthickness=0, cursor="hand2")
        self._on_change = on_change
        self.view_start = 0.0  # 0.0 .. 1.0
        self.view_end = 1.0    # 0.0 .. 1.0
        self._drag_mode = None  # "left" | "right" | "move"
        self._drag_x0 = 0.0
        self._drag_s0 = 0.0
        self._drag_e0 = 1.0
        self._minimap_series = []  # list of (color, [(norm_x, norm_y), ...])

        self.bind("<Configure>", lambda _: self.redraw())
        self.bind("<ButtonPress-1>", self._on_press)
        self.bind("<B1-Motion>", self._on_drag)
        self.bind("<ButtonRelease-1>", self._on_release)
        self.bind("<Motion>", self._on_hover)
        self.bind("<Double-Button-1>", lambda _: self.reset_view())

    def set_minimap(self, series_list):
        self._minimap_series = series_list
        self.redraw()

    def set_window(self, start, end, notify=True):
        min_span = 0.04
        start = max(0.0, min(1.0 - min_span, start))
        end = max(start + min_span, min(1.0, end))
        self.view_start, self.view_end = start, end
        self.redraw()
        if notify and self._on_change:
            self._on_change()

    def reset_view(self):
        self.set_window(0.0, 1.0, notify=True)

    def zoom_at(self, norm_anchor, factor):
        span = self.view_end - self.view_start
        new_span = max(0.04, min(1.0, span * factor))
        anchor_val = self.view_start + norm_anchor * span
        ns = anchor_val - norm_anchor * new_span
        ne = ns + new_span
        if ns < 0.0:
            ne -= ns
            ns = 0.0
        if ne > 1.0:
            ns -= (ne - 1.0)
            ne = 1.0
        self.set_window(max(0.0, ns), min(1.0, ne), notify=True)

    def pan_by(self, norm_delta):
        span = self.view_end - self.view_start
        ns = max(0.0, min(1.0 - span, self.view_start + norm_delta))
        self.set_window(ns, ns + span, notify=True)

    def _track_bounds(self):
        w = max(100, self.winfo_width())
        h = max(28, self.winfo_height())
        return 12, 4, w - 12, h - 4

    def _on_hover(self, event):
        x1, _, x2, _ = self._track_bounds()
        tw = max(1, x2 - x1)
        sx = x1 + self.view_start * tw
        ex = x1 + self.view_end * tw
        if abs(event.x - sx) <= 9 or abs(event.x - ex) <= 9:
            self.configure(cursor="sb_h_double_arrow")
        elif sx <= event.x <= ex:
            self.configure(cursor="fleur")
        else:
            self.configure(cursor="hand2")

    def _on_press(self, event):
        x1, _, x2, _ = self._track_bounds()
        tw = max(1, x2 - x1)
        sx = x1 + self.view_start * tw
        ex = x1 + self.view_end * tw
        self._drag_x0 = event.x
        self._drag_s0 = self.view_start
        self._drag_e0 = self.view_end
        if abs(event.x - sx) <= 9:
            self._drag_mode = "left"
        elif abs(event.x - ex) <= 9:
            self._drag_mode = "right"
        elif sx <= event.x <= ex:
            self._drag_mode = "move"
        else:
            # Click outside: jump window center there
            click_n = (event.x - x1) / tw
            span = self.view_end - self.view_start
            ns = max(0.0, min(1.0 - span, click_n - span / 2))
            self.set_window(ns, ns + span, notify=True)
            self._drag_mode = "move"
            self._drag_s0 = self.view_start
            self._drag_e0 = self.view_end

    def _on_drag(self, event):
        if not self._drag_mode:
            return
        x1, _, x2, _ = self._track_bounds()
        tw = max(1, x2 - x1)
        dx = (event.x - self._drag_x0) / tw
        min_span = 0.04
        if self._drag_mode == "left":
            ns = max(0.0, min(self._drag_e0 - min_span, self._drag_s0 + dx))
            self.set_window(ns, self._drag_e0, notify=True)
        elif self._drag_mode == "right":
            ne = min(1.0, max(self._drag_s0 + min_span, self._drag_e0 + dx))
            self.set_window(self._drag_s0, ne, notify=True)
        elif self._drag_mode == "move":
            span = self._drag_e0 - self._drag_s0
            ns = max(0.0, min(1.0 - span, self._drag_s0 + dx))
            self.set_window(ns, ns + span, notify=True)

    def _on_release(self, _):
        self._drag_mode = None

    def redraw(self):
        self.delete("all")
        x1, y1, x2, y2 = self._track_bounds()
        tw = max(1, x2 - x1)
        th = max(1, y2 - y1)

        # Rounded track background
        draw_rounded_rect(self, x1, y1, x2, y2, r=7, fill=PLOT_BG, outline=BORDER, width=1)

        # Minimap curves
        for color, pts in self._minimap_series:
            if len(pts) >= 2:
                flat = []
                for nx, ny in pts:
                    flat.extend([x1 + 4 + nx * (tw - 8), y2 - 4 - ny * (th - 8)])
                self.create_line(*flat, fill=color, width=1.2)

        # Dim outside selected range
        sx = x1 + self.view_start * tw
        ex = x1 + self.view_end * tw
        if sx > x1 + 2:
            draw_rounded_rect(self, x1 + 1, y1 + 1, sx, y2 - 1, r=5, fill="#070A10", outline="", stipple="gray50")
        if ex < x2 - 2:
            draw_rounded_rect(self, ex, y1 + 1, x2 - 1, y2 - 1, r=5, fill="#070A10", outline="", stipple="gray50")

        # Active selection window (PR-style)
        draw_rounded_rect(self, sx, y1 + 1, ex, y2 - 1, r=6, fill="#1E3A5F", outline=ACCENT, width=1.5, stipple="gray25")
        draw_rounded_rect(self, sx, y1 + 1, ex, y2 - 1, r=6, fill="", outline=ACCENT, width=1.5)

        # Left & Right rounded pill handles (like Premiere Pro)
        for hx in (sx, ex):
            draw_rounded_rect(self, hx - 4, y1 + 4, hx + 4, y2 - 4, r=3, fill=ACCENT, outline="#0B0F17", width=1)


# ---- Main Application ----
class App:
    def __init__(self, root):
        self.root = root
        self.events = Queue()
        self.stop_event = None
        self.app_stop = Event()
        self.battery_reader = TelemetryBatteryReader(self.app_stop)
        self.recording = False
        self.interval_sec = INTERVAL
        self.active_tab = "loss"  # "loss" | "battery"

        # Loss data
        self.labels = {}
        self.series = {}
        self.timeline = {}
        self.keys = []
        self.tot_errors = 0
        self.receiver_count = 0
        self.first = self.last = None

        # Battery data
        self.telemetry_connected = False
        self.bat_meta = {}    # serial -> dict
        self.bat_series = {}  # serial -> {round: BatterySample}
        self.bat_keys = []

        # Interactive chart states
        self.loss_hover_x = None
        self._loss_meta = None
        self._loss_pan_x0 = None
        self.bat_hover_x = None
        self._bat_meta = None
        self._bat_pan_x0 = None
        self._pulse_phase = False

        root.title("Doorman 丢包与电量监控")
        root.geometry("1220x860")
        root.minsize(940, 680)
        root.configure(bg=BG)
        root.protocol("WM_DELETE_WINDOW", self.close)
        enable_windows_polish(root)

        self._setup_ttk_styles()
        self._build_ui()
        self.pump()

    def _setup_ttk_styles(self):
        style = ttk.Style(self.root)
        style.theme_use("clam")
        style.configure("Dark.TCombobox",
                        fieldbackground=SURFACE_ALT,
                        background=SURFACE_ALT,
                        foreground=INK,
                        arrowcolor=SUBTLE,
                        bordercolor=BORDER_LIGHT,
                        lightcolor=SURFACE_ALT,
                        darkcolor=SURFACE_ALT,
                        padding=(10, 6))
        style.map("Dark.TCombobox",
                  fieldbackground=[("readonly", SURFACE_ALT)],
                  foreground=[("readonly", INK)],
                  selectbackground=[("readonly", SURFACE_ALT)],
                  selectforeground=[("readonly", INK)])
        self.root.option_add("*TCombobox*Listbox.background", SURFACE)
        self.root.option_add("*TCombobox*Listbox.foreground", INK)
        self.root.option_add("*TCombobox*Listbox.selectBackground", PRIMARY)
        self.root.option_add("*TCombobox*Listbox.selectForeground", "#FFFFFF")
        self.root.option_add("*TCombobox*Listbox.font", (FONT_FAMILY, 10))

        style.configure("Dark.Treeview",
                        background=SURFACE,
                        fieldbackground=SURFACE,
                        foreground=INK,
                        bordercolor=BORDER,
                        lightcolor=SURFACE,
                        darkcolor=SURFACE,
                        rowheight=31,
                        font=(FONT_FAMILY, 9))
        style.configure("Dark.Treeview.Heading",
                        background=SURFACE_ALT,
                        foreground=SUBTLE,
                        bordercolor=BORDER,
                        relief="flat",
                        padding=(8, 7),
                        font=(FONT_FAMILY, 9, "bold"))
        style.map("Dark.Treeview.Heading",
                  background=[("active", SURFACE_HOVER)],
                  foreground=[("active", INK)])
        style.map("Dark.Treeview",
                  background=[("selected", "#1E3A5F")],
                  foreground=[("selected", "#FFFFFF")])

        style.configure("Dark.Vertical.TScrollbar",
                        background=SURFACE_HOVER,
                        troughcolor=SURFACE,
                        bordercolor=SURFACE,
                        arrowcolor=SUBTLE,
                        relief="flat")
        style.map("Dark.Vertical.TScrollbar",
                  background=[("active", BORDER_LIGHT)])

    def _build_ui(self):
        self.root.columnconfigure(0, weight=1)
        self.root.rowconfigure(1, weight=1)

        # ---- 1. Top Header Bar ----
        header = tk.Frame(self.root, bg=BG, padx=22, pady=14)
        header.grid(row=0, column=0, sticky="ew")
        header.columnconfigure(1, weight=1)

        # Left: status dot + title
        left_hdr = tk.Frame(header, bg=BG)
        left_hdr.grid(row=0, column=0, sticky="w")

        title_row = tk.Frame(left_hdr, bg=BG)
        title_row.pack(anchor="w")
        self.dot_canvas = tk.Canvas(title_row, width=14, height=14, bg=BG, highlightthickness=0)
        self.dot_canvas.pack(side="left", padx=(0, 8), pady=2)
        self.dot_id = self.dot_canvas.create_oval(2, 2, 12, 12, fill=MUTED, outline="")

        tk.Label(title_row, text="Doorman 监控中心", bg=BG, fg=INK,
                 font=(FONT_FAMILY, 17, "bold")).pack(side="left")

        self.status_var = tk.StringVar(value=f"就绪 · {int(self.interval_sec)} 秒采样 · 点击“开始记录”监测丢包与电量")
        tk.Label(left_hdr, textvariable=self.status_var, bg=BG, fg=SUBTLE,
                 font=(FONT_FAMILY, 9)).pack(anchor="w", pady=(3, 0))

        # Center: Rounded Page Switcher (Page 1: 丢包监控 | Page 2: 追踪器电量)
        tab_wrap = tk.Frame(header, bg=BG)
        tab_wrap.grid(row=0, column=1, padx=16)
        self.tab_loss_btn = RoundedButton(
            tab_wrap, text="丢包监控", command=lambda: self.switch_tab("loss"),
            bg=PRIMARY, hover_bg=PRIMARY_HOVER, fg="#FFFFFF", border=PRIMARY,
            radius=8, padx=16, pady=6, font_size=10, bold=True, parent_bg=BG
        )
        self.tab_loss_btn.pack(side="left", padx=4)
        self.tab_bat_btn = RoundedButton(
            tab_wrap, text="追踪器电量", command=lambda: self.switch_tab("battery"),
            bg=SURFACE_ALT, hover_bg=SURFACE_HOVER, fg=SUBTLE, border=BORDER_LIGHT,
            radius=8, padx=16, pady=6, font_size=10, bold=True, parent_bg=BG
        )
        self.tab_bat_btn.pack(side="left", padx=4)

        # Right: interval pills + action buttons
        controls = tk.Frame(header, bg=BG)
        controls.grid(row=0, column=2, sticky="e")

        self.interval_btns = {}
        for sec in INTERVAL_OPTIONS:
            btn = RoundedButton(
                controls, text=f"{int(sec)}s", command=lambda s=sec: self.set_interval(s),
                bg=SURFACE_ALT, hover_bg=SURFACE_HOVER, fg=SUBTLE, border=BORDER,
                radius=7, padx=9, pady=6, font_size=9, bold=True, parent_bg=BG
            )
            btn.pack(side="left", padx=2)
            self.interval_btns[sec] = btn
        self._refresh_interval_pills()

        tk.Frame(controls, width=8, bg=BG).pack(side="left")

        self.start_button = RoundedButton(
            controls, text="▶ 开始记录", command=self.start,
            bg=PRIMARY, hover_bg=PRIMARY_HOVER, fg="#FFFFFF", border=PRIMARY,
            radius=8, padx=16, pady=7, font_size=10, bold=True, parent_bg=BG
        )
        self.start_button.pack(side="left", padx=3)

        self.stop_button = RoundedButton(
            controls, text="■ 停止", command=self.stop,
            bg=DANGER_SOFT, hover_bg=DANGER, fg="#FDA4AF", border="#5B1F33",
            radius=8, padx=13, pady=7, font_size=10, bold=True, parent_bg=BG
        )
        self.stop_button.set_enabled(False)
        self.stop_button.pack(side="left", padx=3)

        self.save_button = RoundedButton(
            controls, text="导出 CSV", command=self.export,
            bg=SURFACE_ALT, hover_bg=SURFACE_HOVER, fg=INK, border=BORDER_LIGHT,
            radius=8, padx=13, pady=7, font_size=10, parent_bg=BG
        )
        self.save_button.set_enabled(False)
        self.save_button.pack(side="left", padx=3)

        self.clear_button = RoundedButton(
            controls, text="清空", command=self.clear_data,
            bg=SURFACE_ALT, hover_bg=SURFACE_HOVER, fg=SUBTLE, border=BORDER,
            radius=8, padx=11, pady=7, font_size=10, parent_bg=BG
        )
        self.clear_button.set_enabled(False)
        self.clear_button.pack(side="left", padx=(3, 0))

        # ---- 2. Page Container ----
        self.page_container = tk.Frame(self.root, bg=BG)
        self.page_container.grid(row=1, column=0, sticky="nsew")
        self.page_container.columnconfigure(0, weight=1)
        self.page_container.rowconfigure(0, weight=1)

        self.loss_page = tk.Frame(self.page_container, bg=BG)
        self.bat_page = tk.Frame(self.page_container, bg=BG)
        self._build_loss_page(self.loss_page)
        self._build_battery_page(self.bat_page)
        self.loss_page.grid(row=0, column=0, sticky="nsew")

    def _build_loss_page(self, page):
        page.columnconfigure(0, weight=1)
        page.rowconfigure(1, weight=3)
        page.rowconfigure(2, weight=2)

        # KPI Row
        kpi_row = tk.Frame(page, bg=BG, padx=22)
        kpi_row.grid(row=0, column=0, sticky="ew", pady=(0, 12))
        for col in range(4):
            kpi_row.columnconfigure(col, weight=1, uniform="kpi_loss")

        self.card_live = MetricCard(kpi_row, "当前实时丢包", accent=ACCENT)
        self.card_live.grid(row=0, column=0, sticky="nsew", padx=(0, 8))
        self.card_mean = MetricCard(kpi_row, "累计平均丢包", accent=PRIMARY)
        self.card_mean.grid(row=0, column=1, sticky="nsew", padx=5)
        self.card_high = MetricCard(kpi_row, "最高峰值丢包", accent=RED)
        self.card_high.grid(row=0, column=2, sticky="nsew", padx=5)
        self.card_low = MetricCard(kpi_row, "最低丢包 / 信号", accent=GREEN)
        self.card_low.grid(row=0, column=3, sticky="nsew", padx=(8, 0))

        # Rounded Chart Card
        chart_card = RoundedCard(page, bg=SURFACE, border=BORDER, radius=10, parent_bg=BG)
        chart_card.grid(row=1, column=0, sticky="nsew", padx=22, pady=(0, 12))
        chart_card.body.columnconfigure(0, weight=1)
        chart_card.body.rowconfigure(1, weight=1)

        hdr = tk.Frame(chart_card.body, bg=SURFACE, padx=12, pady=8)
        hdr.grid(row=0, column=0, sticky="ew")
        hdr.columnconfigure(1, weight=1)

        tk.Label(hdr, text="丢包趋势曲线", bg=SURFACE, fg=INK,
                 font=(FONT_FAMILY, 11, "bold")).grid(row=0, column=0, sticky="w", padx=(0, 12))

        self.picker = ttk.Combobox(hdr, state="readonly", style="Dark.TCombobox",
                                   font=(FONT_FAMILY, 10))
        self.picker.grid(row=0, column=1, sticky="ew", padx=(0, 12))
        self.picker.bind("<<ComboboxSelected>>", lambda _: self._on_pick_changed())

        self.loss_zoom_reset = RoundedButton(
            hdr, text="全览 100%", command=lambda: self.loss_scrubber.reset_view(),
            bg=SURFACE_ALT, hover_bg=SURFACE_HOVER, fg=SUBTLE, border=BORDER_LIGHT,
            radius=7, padx=10, pady=4, font_size=9, parent_bg=SURFACE
        )
        self.loss_zoom_reset.grid(row=0, column=2, sticky="e")

        self.canvas = tk.Canvas(chart_card.body, bg=SURFACE, highlightthickness=0, height=240)
        self.canvas.grid(row=1, column=0, sticky="nsew", padx=6, pady=(0, 4))
        self.canvas.bind("<Configure>", lambda _: self.draw())
        self.canvas.bind("<Motion>", self._on_loss_motion)
        self.canvas.bind("<Leave>", self._on_loss_leave)
        self.canvas.bind("<MouseWheel>", self._on_loss_wheel)
        self.canvas.bind("<ButtonPress-1>", self._on_loss_pan_start)
        self.canvas.bind("<B1-Motion>", self._on_loss_pan_drag)
        self.canvas.bind("<Double-Button-1>", lambda _: self.loss_scrubber.reset_view())

        # PR-style timeline zoom scrubber
        self.loss_scrubber = TimelineScrubber(chart_card.body, on_change=self.draw, bg=SURFACE)
        self.loss_scrubber.grid(row=2, column=0, sticky="ew", padx=6, pady=(0, 6))

        # Rounded Table Card
        table_card = RoundedCard(page, bg=SURFACE, border=BORDER, radius=10, parent_bg=BG)
        table_card.grid(row=2, column=0, sticky="nsew", padx=22, pady=(0, 16))
        table_card.body.columnconfigure(0, weight=1)
        table_card.body.rowconfigure(1, weight=1)

        thdr = tk.Frame(table_card.body, bg=SURFACE, padx=12, pady=8)
        thdr.grid(row=0, column=0, sticky="ew")
        tk.Label(thdr, text="接收器与设备汇总", bg=SURFACE, fg=INK,
                 font=(FONT_FAMILY, 11, "bold")).pack(side="left")
        tk.Label(thdr, text="滚轮缩放时间轴 · 拖下方蓝条局部放大 · 结束自动切至多接收器分色对比",
                 bg=SURFACE, fg=MUTED, font=(FONT_FAMILY, 9)).pack(side="right")

        tbody = tk.Frame(table_card.body, bg=SURFACE)
        tbody.grid(row=1, column=0, sticky="nsew", padx=8, pady=(0, 8))
        tbody.columnconfigure(0, weight=1)
        tbody.rowconfigure(0, weight=1)

        columns = ("device", "live", "mean", "high", "high_time", "low", "low_time", "rssi", "count")
        headings = ("设备 / 接收器", "实时", "平均", "最高", "最高时间", "最低", "最低时间", "信号(dBm)", "样本")
        widths = (280, 74, 74, 74, 90, 74, 90, 102, 58)

        self.table = ttk.Treeview(tbody, columns=columns, show="headings",
                                  height=6, selectmode="browse", style="Dark.Treeview")
        for col, title, width in zip(columns, headings, widths):
            self.table.heading(col, text=title)
            self.table.column(col, width=width, minwidth=50, stretch=(col == "device"),
                              anchor="w" if col == "device" else "center")

        self.table.tag_configure("receiver", background="#162238", foreground="#E2E8F0",
                                 font=(FONT_FAMILY, 9, "bold"))
        self.table.tag_configure("good", background=SURFACE, foreground="#A7F3D0")
        self.table.tag_configure("good_alt", background=SURFACE_ALT, foreground="#A7F3D0")
        self.table.tag_configure("warn", background=SURFACE, foreground="#FDE68A")
        self.table.tag_configure("warn_alt", background=SURFACE_ALT, foreground="#FDE68A")
        self.table.tag_configure("bad", background=SURFACE, foreground="#FDA4AF")
        self.table.tag_configure("bad_alt", background=SURFACE_ALT, foreground="#FDA4AF")
        self.table.tag_configure("idle", background=SURFACE, foreground=SUBTLE)

        self.table.grid(row=0, column=0, sticky="nsew")
        sb = ttk.Scrollbar(tbody, command=self.table.yview, style="Dark.Vertical.TScrollbar")
        sb.grid(row=0, column=1, sticky="ns", padx=(4, 0))
        self.table.configure(yscrollcommand=sb.set)
        self.table.bind("<<TreeviewSelect>>", self.select_row)

    def _build_battery_page(self, page):
        page.columnconfigure(0, weight=1)
        page.rowconfigure(1, weight=3)
        page.rowconfigure(2, weight=2)

        # Battery KPI Row
        kpi_row = tk.Frame(page, bg=BG, padx=22)
        kpi_row.grid(row=0, column=0, sticky="ew", pady=(0, 12))
        for col in range(4):
            kpi_row.columnconfigure(col, weight=1, uniform="kpi_bat")

        self.bat_card_count = MetricCard(kpi_row, "已监测设备", accent=ACCENT)
        self.bat_card_count.grid(row=0, column=0, sticky="nsew", padx=(0, 8))
        self.bat_card_avg = MetricCard(kpi_row, "平均剩余电量", accent=GREEN)
        self.bat_card_avg.grid(row=0, column=1, sticky="nsew", padx=5)
        self.bat_card_min = MetricCard(kpi_row, "最低电量设备", accent=AMBER)
        self.bat_card_min.grid(row=0, column=2, sticky="nsew", padx=5)
        self.bat_card_drop = MetricCard(kpi_row, "最大电量变化", accent=RED)
        self.bat_card_drop.grid(row=0, column=3, sticky="nsew", padx=(8, 0))

        # Rounded Battery Chart Card
        chart_card = RoundedCard(page, bg=SURFACE, border=BORDER, radius=10, parent_bg=BG)
        chart_card.grid(row=1, column=0, sticky="nsew", padx=22, pady=(0, 12))
        chart_card.body.columnconfigure(0, weight=1)
        chart_card.body.rowconfigure(1, weight=1)

        hdr = tk.Frame(chart_card.body, bg=SURFACE, padx=12, pady=8)
        hdr.grid(row=0, column=0, sticky="ew")
        hdr.columnconfigure(1, weight=1)

        tk.Label(hdr, text="追踪器电量曲线", bg=SURFACE, fg=INK,
                 font=(FONT_FAMILY, 11, "bold")).grid(row=0, column=0, sticky="w", padx=(0, 12))

        self.bat_picker = ttk.Combobox(hdr, state="readonly", style="Dark.TCombobox",
                                       font=(FONT_FAMILY, 10))
        self.bat_picker.grid(row=0, column=1, sticky="ew", padx=(0, 12))
        self.bat_picker.bind("<<ComboboxSelected>>", lambda _: self.draw_battery())

        self.bat_zoom_reset = RoundedButton(
            hdr, text="全览 100%", command=lambda: self.bat_scrubber.reset_view(),
            bg=SURFACE_ALT, hover_bg=SURFACE_HOVER, fg=SUBTLE, border=BORDER_LIGHT,
            radius=7, padx=10, pady=4, font_size=9, parent_bg=SURFACE
        )
        self.bat_zoom_reset.grid(row=0, column=2, sticky="e")

        self.bat_canvas = tk.Canvas(chart_card.body, bg=SURFACE, highlightthickness=0, height=240)
        self.bat_canvas.grid(row=1, column=0, sticky="nsew", padx=6, pady=(0, 4))
        self.bat_canvas.bind("<Configure>", lambda _: self.draw_battery())
        self.bat_canvas.bind("<Motion>", self._on_bat_motion)
        self.bat_canvas.bind("<Leave>", self._on_bat_leave)
        self.bat_canvas.bind("<MouseWheel>", self._on_bat_wheel)
        self.bat_canvas.bind("<ButtonPress-1>", self._on_bat_pan_start)
        self.bat_canvas.bind("<B1-Motion>", self._on_bat_pan_drag)
        self.bat_canvas.bind("<Double-Button-1>", lambda _: self.bat_scrubber.reset_view())

        self.bat_scrubber = TimelineScrubber(chart_card.body, on_change=self.draw_battery, bg=SURFACE)
        self.bat_scrubber.grid(row=2, column=0, sticky="ew", padx=6, pady=(0, 6))

        # Rounded Battery Table Card
        table_card = RoundedCard(page, bg=SURFACE, border=BORDER, radius=10, parent_bg=BG)
        table_card.grid(row=2, column=0, sticky="nsew", padx=22, pady=(0, 16))
        table_card.body.columnconfigure(0, weight=1)
        table_card.body.rowconfigure(1, weight=1)

        thdr = tk.Frame(table_card.body, bg=SURFACE, padx=12, pady=8)
        thdr.grid(row=0, column=0, sticky="ew")
        tk.Label(thdr, text="设备电量汇总", bg=SURFACE, fg=INK,
                 font=(FONT_FAMILY, 11, "bold")).pack(side="left")
        self.tel_status_lbl = tk.Label(thdr, text="通过 OpenHouse 本地遥测 (127.0.0.1:36840) 读取电量",
                                       bg=SURFACE, fg=MUTED, font=(FONT_FAMILY, 9))
        self.tel_status_lbl.pack(side="right")

        tbody = tk.Frame(table_card.body, bg=SURFACE)
        tbody.grid(row=1, column=0, sticky="nsew", padx=8, pady=(0, 8))
        tbody.columnconfigure(0, weight=1)
        tbody.rowconfigure(0, weight=1)

        cols = ("name", "model", "cur", "start", "delta", "charging", "count")
        heads = ("设备名称", "型号", "当前电量", "起始电量", "变化", "状态", "样本")
        widths = (250, 190, 90, 90, 90, 100, 64)
        self.bat_table = ttk.Treeview(tbody, columns=cols, show="headings",
                                      height=6, selectmode="browse", style="Dark.Treeview")
        for col, title, width in zip(cols, heads, widths):
            self.bat_table.heading(col, text=title)
            self.bat_table.column(col, width=width, minwidth=54, stretch=(col == "name"),
                                  anchor="w" if col in ("name", "model") else "center")

        self.bat_table.tag_configure("bat_high", background=SURFACE, foreground="#A7F3D0")
        self.bat_table.tag_configure("bat_mid", background=SURFACE_ALT, foreground="#FDE68A")
        self.bat_table.tag_configure("bat_low", background=SURFACE, foreground="#FDA4AF")
        self.bat_table.tag_configure("bat_chg", background="#132538", foreground="#7DD3FC")

        self.bat_table.grid(row=0, column=0, sticky="nsew")
        sb = ttk.Scrollbar(tbody, command=self.bat_table.yview, style="Dark.Vertical.TScrollbar")
        sb.grid(row=0, column=1, sticky="ns", padx=(4, 0))
        self.bat_table.configure(yscrollcommand=sb.set)
        self.bat_table.bind("<<TreeviewSelect>>", self._select_bat_row)

    def switch_tab(self, tab):
        if tab == self.active_tab:
            return
        self.active_tab = tab
        if tab == "loss":
            self.bat_page.grid_forget()
            self.loss_page.grid(row=0, column=0, sticky="nsew")
            self.tab_loss_btn.set_style(PRIMARY, PRIMARY_HOVER, "#FFFFFF", PRIMARY)
            self.tab_bat_btn.set_style(SURFACE_ALT, SURFACE_HOVER, SUBTLE, BORDER_LIGHT)
            self.draw()
        else:
            self.loss_page.grid_forget()
            self.bat_page.grid(row=0, column=0, sticky="nsew")
            self.tab_bat_btn.set_style(PRIMARY, PRIMARY_HOVER, "#FFFFFF", PRIMARY)
            self.tab_loss_btn.set_style(SURFACE_ALT, SURFACE_HOVER, SUBTLE, BORDER_LIGHT)
            self.draw_battery()

    def _refresh_interval_pills(self):
        for sec, btn in self.interval_btns.items():
            active = abs(sec - self.interval_sec) < 0.01
            if active:
                btn.set_style(PRIMARY, PRIMARY_HOVER, "#FFFFFF", PRIMARY)
            else:
                btn.set_style(SURFACE_ALT, SURFACE_HOVER, SUBTLE, BORDER)
            btn.set_enabled(not self.recording)

    def set_interval(self, sec):
        if self.recording:
            return
        self.interval_sec = float(sec)
        self._refresh_interval_pills()
        if not self.timeline:
            self.status_var.set(f"就绪 · {int(self.interval_sec)} 秒采样 · 点击“开始记录”监测丢包与电量")

    def start(self):
        if self.recording:
            return
        self.labels.clear()
        self.series.clear()
        self.timeline.clear()
        self.keys.clear()
        self.bat_meta.clear()
        self.bat_series.clear()
        self.bat_keys.clear()
        self.first = self.last = None
        self.tot_errors = 0
        self.receiver_count = 0
        self.loss_hover_x = None
        self.bat_hover_x = None
        self.loss_scrubber.reset_view()
        self.bat_scrubber.reset_view()
        self.recording = True
        self.stop_event = Event()
        self.start_button.set_enabled(False)
        self.stop_button.set_enabled(True)
        self.save_button.set_enabled(False)
        self.clear_button.set_enabled(False)
        self._refresh_interval_pills()
        self.status_var.set(f"正在读取初始计数 · 首个有效区间约 {int(self.interval_sec)} 秒后显示")
        self.refresh()
        Thread(target=collect, args=(self.stop_event, self.events, self.interval_sec, self.battery_reader),
               daemon=True).start()

    def stop(self):
        if self.recording:
            self.stop_event.set()
            self.stop_button.set_enabled(False)
            self.status_var.set("正在停止采样…")

    def clear_data(self):
        if self.recording:
            return
        self.labels.clear()
        self.series.clear()
        self.timeline.clear()
        self.keys.clear()
        self.bat_meta.clear()
        self.bat_series.clear()
        self.bat_keys.clear()
        self.first = self.last = None
        self.tot_errors = 0
        self.loss_hover_x = None
        self.bat_hover_x = None
        self.loss_scrubber.reset_view()
        self.bat_scrubber.reset_view()
        self.save_button.set_enabled(False)
        self.clear_button.set_enabled(False)
        self.status_var.set(f"已清空 · {int(self.interval_sec)} 秒采样")
        self.refresh()

    def close(self):
        self.app_stop.set()
        if self.stop_event:
            self.stop_event.set()
        self.root.destroy()

    def pump(self):
        if self.recording:
            self._pulse_phase = not self._pulse_phase
            self.dot_canvas.itemconfig(self.dot_id, fill=GREEN if self._pulse_phase else "#065F46")
        else:
            self.dot_canvas.itemconfig(self.dot_id, fill=MUTED)
        try:
            while True:
                event = self.events.get_nowait()
                if event[0] == "sample":
                    _, index, stamp, labels, entries, errors, count, tel_ok, bat_meta, bat_entries = event
                    self.first = self.first or stamp
                    self.last = stamp
                    self.receiver_count = count
                    self.timeline[index] = stamp
                    self.labels.update(labels)
                    for key, point in entries.items():
                        self.series.setdefault(key, {})[index] = point
                    self.tot_errors += errors
                    self.telemetry_connected = tel_ok
                    self.bat_meta.update(bat_meta)
                    for ser, bpt in bat_entries.items():
                        self.bat_series.setdefault(ser, {})[index] = bpt
                    err_txt = f" · USB 异常 {self.tot_errors} 次" if self.tot_errors else ""
                    tel_txt = f" · 电量已连 ({len(self.bat_meta)} 设备)" if tel_ok else " · 未连 SteamVR 电量"
                    self.status_var.set(
                        f"记录中 ({int(self.interval_sec)}s) · {count} 接收器 · 第 {len(self.timeline)} 轮{tel_txt}{err_txt}"
                    )
                    self.refresh()
                elif event[0] == "error":
                    messagebox.showerror("采集失败", event[1], parent=self.root)
                else:
                    self.recording = False
                    self.start_button.set_enabled(True)
                    self.stop_button.set_enabled(False)
                    has_data = bool(self.series or self.bat_series)
                    self.save_button.set_enabled(has_data)
                    self.clear_button.set_enabled(has_data or bool(self.timeline))
                    self._refresh_interval_pills()
                    interval = f"{self.first:%H:%M:%S} – {self.last:%H:%M:%S}" if self.last else "无样本"
                    self.status_var.set(
                        f"已停止 · {interval} · 共 {len(self.timeline)} 轮 · 已自动切换为多接收器分色对比"
                    )
                    # Auto-switch chart to multi-receiver color comparison on finish!
                    if self._receiver_keys() and self.picker["values"]:
                        self.picker.current(0)  # ALL_RECEIVERS_KEY is index 0
                        self.loss_scrubber.reset_view()
                        self._update_kpis()
                        self.draw()
        except Empty:
            pass
        self.root.after(180, self.pump)

    def _receiver_keys(self):
        return [k for k in self.keys if len(k) == 1 and k != ALL_RECEIVERS_KEY]

    def _receiver_color_map(self):
        rkeys = self._receiver_keys()
        return {rk: SERIES_COLORS[i % len(SERIES_COLORS)] for i, rk in enumerate(rkeys)}

    def _picker_keys(self):
        rkeys = self._receiver_keys()
        if len(rkeys) >= 1:
            return [ALL_RECEIVERS_KEY] + self.keys
        return list(self.keys)

    def _on_pick_changed(self):
        pkeys = self._picker_keys()
        idx = self.picker.current()
        if 0 <= idx < len(pkeys):
            key = pkeys[idx]
            if key in self.keys:
                row = str(self.keys.index(key))
                if self.table.exists(row) and self.table.selection() != (row,):
                    self.table.selection_set(row)
                    self.table.see(row)
        self._update_kpis()
        self.draw()

    def _selected_loss_key(self):
        pkeys = self._picker_keys()
        idx = self.picker.current()
        if 0 <= idx < len(pkeys):
            return pkeys[idx]
        return None

    def _update_kpis(self):
        key = self._selected_loss_key()
        if key == ALL_RECEIVERS_KEY:
            all_pts = []
            for rk in self._receiver_keys():
                all_pts.extend(self.series.get(rk, {}).values())
            stats = summarize(all_pts)
            if not stats:
                self.card_live.update_card("—", "等待接收器样本", INK, "", MUTED, ACCENT)
                self.card_mean.update_card("—", "累计 0 样本", INK, "", MUTED, PRIMARY)
                self.card_high.update_card("—", "暂无峰值", INK, "", MUTED, RED)
                self.card_low.update_card("—", "暂无对比数据", INK, "", MUTED, GREEN)
                return
            mean, high, low, latest = stats
            rkeys = self._receiver_keys()
            self.card_live.update_card(
                f"{len(rkeys)} 台接收器",
                "多接收器分色对比模式",
                ACCENT, "总览", ACCENT, ACCENT
            )
            mcol = loss_color(mean)
            self.card_mean.update_card(
                f"{mean:.2f}%",
                f"全部接收器综合均值 · {len(all_pts)} 点",
                mcol, *loss_badge(mean), mcol
            )
            self.card_high.update_card(
                f"{high.loss:.2f}%",
                f"最高峰发生于 {high.timestamp:%H:%M:%S}",
                RED if high.loss >= 3.0 else INK, "峰值", RED, RED
            )
            self.card_low.update_card(
                f"{low.loss:.2f}%",
                f"最低谷发生于 {low.timestamp:%H:%M:%S}",
                GREEN, "最低", GREEN, GREEN
            )
            return

        points = self.series.get(key, {}) if key else {}
        stats = summarize(points.values())
        if not stats:
            self.card_live.update_card("—", "等待首个有效区间", INK, "", MUTED, ACCENT)
            self.card_mean.update_card("—", "累计 0 样本", INK, "", MUTED, PRIMARY)
            self.card_high.update_card("—", "暂无峰值", INK, "", MUTED, RED)
            self.card_low.update_card("—", "暂无信号读数", INK, "", MUTED, GREEN)
            return
        mean, high, low, latest = stats
        lcol = loss_color(latest.loss)
        btxt, bcol = loss_badge(latest.loss)
        self.card_live.update_card(
            f"{latest.loss:.2f}%",
            f"最近 {latest.timestamp:%H:%M:%S} · 丢 {latest.lost}/{latest.polls} 包",
            lcol, btxt, bcol, lcol
        )
        tp = sum(p.polls for p in points.values())
        tl = sum(p.lost for p in points.values())
        mcol = loss_color(mean)
        self.card_mean.update_card(
            f"{mean:.2f}%",
            f"{len(points)} 样本 · 累计丢 {tl}/{tp} 包",
            mcol, "", MUTED, mcol
        )
        self.card_high.update_card(
            f"{high.loss:.2f}%",
            f"发生于 {high.timestamp:%H:%M:%S}（第 {high.round} 轮）",
            RED if high.loss >= 3.0 else INK, "峰值", RED, RED
        )
        rssi_txt = (f"信号 {latest.rssi_dongle} / {latest.rssi_tracker} dBm"
                    if latest.rssi_dongle or latest.rssi_tracker
                    else f"发生于 {low.timestamp:%H:%M:%S}")
        self.card_low.update_card(f"{low.loss:.2f}%", rssi_txt, GREEN, "最低", GREEN, GREEN)

    def refresh(self):
        # Update Loss keys & picker
        prev_key = self._selected_loss_key()
        self.keys = sorted(self.labels, key=lambda k: (k[0], 0 if len(k) == 1 else 1, k[1] if len(k) > 1 else -1))
        pkeys = self._picker_keys()
        pvals = [
            "★ 全部接收器对比（按接收器分色）" if k == ALL_RECEIVERS_KEY else self.labels[k]
            for k in pkeys
        ]
        self.picker["values"] = pvals
        if pkeys:
            if prev_key in pkeys:
                self.picker.current(pkeys.index(prev_key))
            else:
                # While recording, default to first receiver; after stop, ALL_RECEIVERS_KEY
                self.picker.current(1 if (self.recording and len(pkeys) > 1) else 0)
        else:
            self.picker.set("")

        existing = set(self.table.get_children())
        for index, key in enumerate(self.keys):
            points = list(self.series.get(key, {}).values())
            stats = summarize(points)
            values = [self.labels[key], "—", "—", "—", "—", "—", "—", "—", len(points)]
            tag = "receiver" if len(key) == 1 else "idle"
            if stats:
                mean, high, low, latest = stats
                rssi_str = (f"{latest.rssi_dongle} / {latest.rssi_tracker}"
                            if latest.rssi_dongle or latest.rssi_tracker else "—")
                values[1:8] = [
                    f"{latest.loss:.2f}%",
                    f"{mean:.2f}%",
                    f"{high.loss:.2f}%",
                    high.timestamp.strftime("%H:%M:%S"),
                    f"{low.loss:.2f}%",
                    low.timestamp.strftime("%H:%M:%S"),
                    rssi_str,
                ]
                if len(key) > 1:
                    alt = "_alt" if index % 2 else ""
                    tag = f"good{alt}" if mean < 3.0 else f"warn{alt}" if mean < 10.0 else f"bad{alt}"
            row = str(index)
            if row in existing:
                self.table.item(row, values=values, tags=(tag,))
                existing.remove(row)
            else:
                self.table.insert("", "end", iid=row, values=values, tags=(tag,))
        for row in existing:
            self.table.delete(row)

        self._update_kpis()
        self._refresh_battery_ui()
        if self.active_tab == "loss":
            self.draw()
        else:
            self.draw_battery()

    def select_row(self, _):
        rows = self.table.selection()
        if rows:
            idx = int(rows[0])
            if 0 <= idx < len(self.keys):
                key = self.keys[idx]
                pkeys = self._picker_keys()
                if key in pkeys:
                    self.picker.current(pkeys.index(key))
                    self._update_kpis()
                    self.draw()

    # ---- Loss Chart Interaction (PR Zoom + Pan + Hover) ----
    def _on_loss_motion(self, event):
        if self._loss_meta:
            self.loss_hover_x = event.x
            self.draw()

    def _on_loss_leave(self, _):
        if self.loss_hover_x is not None:
            self.loss_hover_x = None
            self.draw()

    def _on_loss_wheel(self, event):
        if not self._loss_meta:
            return
        left, _, right, _, _, _ = self._loss_meta
        if right <= left:
            return
        norm = max(0.0, min(1.0, (event.x - left) / (right - left)))
        factor = 0.8 if event.delta > 0 else 1.25
        self.loss_scrubber.zoom_at(norm, factor)

    def _on_loss_pan_start(self, event):
        self._loss_pan_x0 = event.x

    def _on_loss_pan_drag(self, event):
        if self._loss_pan_x0 is None or not self._loss_meta:
            return
        left, _, right, _, _, _ = self._loss_meta
        pw = max(1, right - left)
        dx = event.x - self._loss_pan_x0
        self._loss_pan_x0 = event.x
        span = self.loss_scrubber.view_end - self.loss_scrubber.view_start
        self.loss_scrubber.pan_by(-dx / pw * span)

    def draw(self):
        c = self.canvas
        c.delete("all")
        self._loss_meta = None
        width, height = c.winfo_width(), c.winfo_height()
        if width < 220 or height < 140:
            return

        sel_key = self._selected_loss_key()
        if not self.timeline or not sel_key:
            draw_rounded_rect(c, 12, 8, width - 12, height - 8, r=8, fill=PLOT_BG, outline=BORDER, dash=(4, 4))
            msg = "正在采样，等待首个有效区间…" if self.recording else "点击右上角“开始记录”以监测实时丢包曲线"
            c.create_text(width / 2, height / 2, text=msg, fill=MUTED, font=(FONT_FAMILY, 11))
            self.loss_scrubber.set_minimap([])
            return

        # Collect series list to plot: [(label, color, {round: Sample})]
        plot_series = []
        if sel_key == ALL_RECEIVERS_KEY:
            cmap = self._receiver_color_map()
            for rk in self._receiver_keys():
                pts = self.series.get(rk, {})
                if pts:
                    plot_series.append((self.labels[rk], cmap[rk], pts))
        else:
            pts = self.series.get(sel_key, {})
            if pts:
                cmap = self._receiver_color_map()
                col = cmap.get((sel_key[0],), ACCENT)
                plot_series.append((self.labels[sel_key], col, pts))

        if not plot_series:
            draw_rounded_rect(c, 12, 8, width - 12, height - 8, r=8, fill=PLOT_BG, outline=BORDER, dash=(4, 4))
            c.create_text(width / 2, height / 2, text="等待有效丢包样本…", fill=MUTED, font=(FONT_FAMILY, 11))
            self.loss_scrubber.set_minimap([])
            return

        full_start, full_end = min(self.timeline), max(self.timeline)
        full_span = max(1, full_end - full_start)
        v_start = full_start + self.loss_scrubber.view_start * full_span
        v_end = full_start + self.loss_scrubber.view_end * full_span
        v_span = max(0.2, v_end - v_start)

        all_pts = [p for _, _, d in plot_series for p in d.values()]
        max_loss = max(p.loss for p in all_pts)
        ceiling = min(100, max(5, 5 * (int(max_loss / 5) + 1)))

        # Update PR minimap
        minimap = []
        for _, col, d in plot_series:
            mpts = [((r - full_start) / full_span, min(1.0, p.loss / ceiling)) for r, p in sorted(d.items())]
            minimap.append((col, mpts))
        self.loss_scrubber.set_minimap(minimap)

        left, top, right, bottom = 58, 30, width - 20, height - 30

        def pos(rnd, loss):
            x = left + (right - left) * (rnd - v_start) / v_span
            y = bottom - (bottom - top) * min(loss / ceiling, 1.0)
            return x, y

        # Rounded plot backdrop
        draw_rounded_rect(c, left, top, right, bottom, r=8, fill=PLOT_BG, outline=BORDER, width=1)

        # Top color legend bar (especially clear in multi-receiver mode!)
        lx_cur = left + 4
        for lbl, col, d in plot_series:
            st = summarize(d.values())
            avg_txt = f" {st[0]:.2f}%" if st else ""
            c.create_oval(lx_cur, 11, lx_cur + 9, 20, fill=col, outline="")
            txt = f"{lbl}{avg_txt}"
            tid = c.create_text(lx_cur + 14, 15, anchor="w", text=txt, fill=INK, font=(FONT_FAMILY, 9, "bold"))
            bbox = c.bbox(tid)
            lx_cur = (bbox[2] if bbox else lx_cur + 100) + 18

        # Horizontal gridlines
        for step in range(5):
            y = top + (bottom - top) * step / 4
            val = ceiling * (4 - step) / 4
            c.create_line(left + 4, y, right - 4, y, fill="#1B2538", dash=(3, 4) if step not in (0, 4) else ())
            c.create_text(left - 8, y, anchor="e", text=f"{val:g}%", fill=MUTED, font=(FONT_FAMILY, 9))

        # X axis time ticks inside visible zoomed window
        vis_rounds = [r for r in sorted(self.timeline) if v_start - 0.5 <= r <= v_end + 0.5]
        if vis_rounds:
            step_n = max(1, len(vis_rounds) // 5)
            ticks = sorted(set(vis_rounds[::step_n] + [vis_rounds[-1]]))
            for tick in ticks:
                tx = pos(tick, 0)[0]
                if left <= tx <= right:
                    stamp = self.timeline.get(tick)
                    if stamp:
                        c.create_line(tx, bottom, tx, bottom + 4, fill=BORDER_LIGHT)
                        c.create_text(tx, bottom + 15, text=f"{stamp:%H:%M:%S}", fill=MUTED, font=(FONT_FAMILY, 9))

        # Draw each series
        single_mode = len(plot_series) == 1
        for lbl, col, d in plot_series:
            sorted_pts = [(r, p) for r, p in sorted(d.items()) if v_start - 1 <= r <= v_end + 1]
            segments = []
            cur_seg = []
            for rnd, pt in sorted_pts:
                if cur_seg and rnd != cur_seg[-1][0] + 1:
                    segments.append(cur_seg)
                    cur_seg = []
                cur_seg.append((rnd, pt))
            if cur_seg:
                segments.append(cur_seg)

            for seg in segments:
                coords = []
                for r, p in seg:
                    x, y = pos(r, p.loss)
                    x = max(left + 1, min(right - 1, x))
                    coords.append((x, y))
                if len(coords) >= 2:
                    if single_mode:
                        poly = [(coords[0][0], bottom - 1)] + coords + [(coords[-1][0], bottom - 1)]
                        c.create_polygon(*[v for xy in poly for v in xy], fill=ACCENT_FILL, outline="", stipple="gray50")
                    c.create_line(*[v for xy in coords for v in xy], fill=col, width=2.4,
                                  capstyle="round", joinstyle="round")
                elif coords:
                    x, y = coords[0]
                    c.create_oval(x - 3, y - 3, x + 3, y + 3, fill=col, outline=SURFACE, width=1)

            if single_mode:
                st = summarize(d.values())
                if st:
                    mean, high, low, _ = st
                    my = pos(v_start, mean)[1]
                    c.create_line(left + 4, my, right - 4, my, fill="#334155", dash=(5, 5), width=1)
                    c.create_text(right - 8, my - 9, anchor="e", text=f"均值 {mean:.2f}%", fill=SUBTLE, font=(FONT_FAMILY, 8))
                    if v_start <= high.round <= v_end:
                        hx, hy = pos(high.round, high.loss)
                        c.create_oval(hx - 6, hy - 6, hx + 6, hy + 6, fill="", outline=RED, width=1.5)
                        c.create_oval(hx - 3.5, hy - 3.5, hx + 3.5, hy + 3.5, fill=RED, outline=SURFACE, width=1)
                    if v_start <= low.round <= v_end:
                        lx, ly = pos(low.round, low.loss)
                        c.create_polygon(lx, ly - 5, lx + 5, ly, lx, ly + 5, lx - 5, ly,
                                         fill=GREEN, outline=SURFACE, width=1)

        self._loss_meta = (left, top, right, bottom, plot_series, pos)

        # Hover crosshair + multi-series rounded tooltip
        if self.loss_hover_x is not None and left <= self.loss_hover_x <= right and vis_rounds:
            nearest_r = min(vis_rounds, key=lambda r: abs(pos(r, 0)[0] - self.loss_hover_x))
            nx = pos(nearest_r, 0)[0]
            c.create_line(nx, top + 2, nx, bottom - 2, fill="#475569", dash=(3, 3), width=1)
            stamp = self.timeline.get(nearest_r)
            tip_lines = [(INK, f"时间 {stamp:%H:%M:%S}  (第 {nearest_r} 轮)" if stamp else f"第 {nearest_r} 轮")]
            for lbl, col, d in plot_series:
                pt = d.get(nearest_r)
                if pt:
                    ny = pos(nearest_r, pt.loss)[1]
                    c.create_oval(nx - 4.5, ny - 4.5, nx + 4.5, ny + 4.5, fill=col, outline="#FFFFFF", width=1.5)
                    extra = f" · {pt.rssi_dongle}/{pt.rssi_tracker}dBm" if (pt.rssi_dongle or pt.rssi_tracker) else ""
                    tip_lines.append((col, f"● {lbl}: {pt.loss:.2f}% ({pt.lost}/{pt.polls}){extra}"))

            tw = 275 if not single_mode else 235
            th = 19 * len(tip_lines) + 14
            tx = nx + 14 if nx + 14 + tw < right else max(left + 6, nx - 14 - tw)
            ty = top + 10
            draw_rounded_rect(c, tx, ty, tx + tw, ty + th, r=8, fill="#0B1120", outline=BORDER_LIGHT, width=1)
            for idx_l, (lcol, ltxt) in enumerate(tip_lines):
                c.create_text(tx + 10, ty + 8 + idx_l * 19, anchor="nw", text=ltxt, fill=lcol,
                              font=(FONT_FAMILY, 9, "bold" if idx_l == 0 else "normal"))

    # ---- Page 2: Battery UI & Chart ----
    def _refresh_battery_ui(self):
        if self.telemetry_connected:
            self.tel_status_lbl.configure(
                text=f"● 已连接 OpenHouse 本地遥测 (127.0.0.1:{TELEMETRY_PORT})", fg=GREEN
            )
        else:
            self.tel_status_lbl.configure(
                text=f"○ 未检测到运行中的 OpenHouse/SteamVR（端口 {TELEMETRY_PORT}）", fg=MUTED
            )

        prev_sel = self.bat_picker.get()
        self.bat_keys = sorted(self.bat_meta.keys())
        pvals = ["★ 全部设备电量对比"] + [self.bat_meta[s]["name"] for s in self.bat_keys] if self.bat_keys else []
        self.bat_picker["values"] = pvals
        if pvals:
            if prev_sel in pvals:
                self.bat_picker.set(prev_sel)
            else:
                self.bat_picker.current(0)
        else:
            self.bat_picker.set("")

        # Update Battery KPIs + Table
        existing = set(self.bat_table.get_children())
        cur_bats = []
        min_item = None
        max_drop = None
        for idx, ser in enumerate(self.bat_keys):
            meta = self.bat_meta[ser]
            pts = sorted(self.bat_series.get(ser, {}).values(), key=lambda p: p.round)
            if pts:
                start_b = pts[0].battery
                cur_b = pts[-1].battery
                chg = pts[-1].charging
                delta = cur_b - start_b
                cur_bats.append(cur_b)
                if min_item is None or cur_b < min_item[0]:
                    min_item = (cur_b, meta["name"])
                if max_drop is None or delta < max_drop[0]:
                    max_drop = (delta, meta["name"])
                delta_str = f"{delta:+d}%" if delta != 0 else "0%"
                st_str = "充电中 ⚡" if chg else ("电量低" if cur_b < 20 else "放电中")
                tag = "bat_chg" if chg else ("bat_high" if cur_b >= 50 else "bat_mid" if cur_b >= 20 else "bat_low")
                vals = [meta["name"], meta["model"], f"{cur_b}%", f"{start_b}%", delta_str, st_str, len(pts)]
            else:
                tag = "bat_high"
                vals = [meta["name"], meta["model"], f"{meta['battery']}%", "—", "—",
                        "充电中 ⚡" if meta["charging"] else "在线", 0]
            row = str(idx)
            if row in existing:
                self.bat_table.item(row, values=vals, tags=(tag,))
                existing.remove(row)
            else:
                self.bat_table.insert("", "end", iid=row, values=vals, tags=(tag,))
        for row in existing:
            self.bat_table.delete(row)

        if cur_bats:
            avg_b = sum(cur_bats) / len(cur_bats)
            self.bat_card_count.update_card(
                f"{len(self.bat_keys)} 台",
                "OpenHouse 遥测实时同步", ACCENT, "在线", GREEN, ACCENT
            )
            acol = battery_color(avg_b)
            self.bat_card_avg.update_card(f"{avg_b:.0f}%", "全部已记录设备均值", acol, "", MUTED, acol)
            mcol = battery_color(min_item[0])
            self.bat_card_min.update_card(f"{min_item[0]}%", min_item[1], mcol, "最低", mcol, mcol)
            dval, dname = max_drop
            dcol = RED if dval <= -10 else AMBER if dval < 0 else GREEN
            self.bat_card_drop.update_card(f"{dval:+d}%", dname, dcol, "变化", dcol, dcol)
        else:
            self.bat_card_count.update_card("0 台", "需开启 SteamVR / OpenHouse", SUBTLE, "", MUTED, ACCENT)
            self.bat_card_avg.update_card("—", "等待电量样本", INK, "", MUTED, GREEN)
            self.bat_card_min.update_card("—", "暂无设备", INK, "", MUTED, AMBER)
            self.bat_card_drop.update_card("—", "暂无变化", INK, "", MUTED, RED)

    def _select_bat_row(self, _):
        rows = self.bat_table.selection()
        if rows:
            idx = int(rows[0])
            if 0 <= idx < len(self.bat_keys):
                self.bat_picker.current(idx + 1)
                self.draw_battery()

    def _on_bat_motion(self, event):
        if self._bat_meta:
            self.bat_hover_x = event.x
            self.draw_battery()

    def _on_bat_leave(self, _):
        if self.bat_hover_x is not None:
            self.bat_hover_x = None
            self.draw_battery()

    def _on_bat_wheel(self, event):
        if not self._bat_meta:
            return
        left, _, right, _, _, _ = self._bat_meta
        if right <= left:
            return
        norm = max(0.0, min(1.0, (event.x - left) / (right - left)))
        factor = 0.8 if event.delta > 0 else 1.25
        self.bat_scrubber.zoom_at(norm, factor)

    def _on_bat_pan_start(self, event):
        self._bat_pan_x0 = event.x

    def _on_bat_pan_drag(self, event):
        if self._bat_pan_x0 is None or not self._bat_meta:
            return
        left, _, right, _, _, _ = self._bat_meta
        pw = max(1, right - left)
        dx = event.x - self._bat_pan_x0
        self._bat_pan_x0 = event.x
        span = self.bat_scrubber.view_end - self.bat_scrubber.view_start
        self.bat_scrubber.pan_by(-dx / pw * span)

    def draw_battery(self):
        c = self.bat_canvas
        c.delete("all")
        self._bat_meta = None
        width, height = c.winfo_width(), c.winfo_height()
        if width < 220 or height < 140:
            return

        if not self.timeline or not self.bat_keys:
            draw_rounded_rect(c, 12, 8, width - 12, height - 8, r=8, fill=PLOT_BG, outline=BORDER, dash=(4, 4))
            msg = ("正在等待 SteamVR / OpenHouse 电量数据…" if self.recording
                   else "启动 SteamVR 后点击“开始记录”，将自动同步记录所有追踪器与手柄电量")
            c.create_text(width / 2, height / 2, text=msg, fill=MUTED, font=(FONT_FAMILY, 11))
            self.bat_scrubber.set_minimap([])
            return

        pidx = self.bat_picker.current()
        plot_series = []
        if pidx <= 0:
            for i, ser in enumerate(self.bat_keys):
                d = self.bat_series.get(ser, {})
                if d:
                    plot_series.append((self.bat_meta[ser]["name"], SERIES_COLORS[i % len(SERIES_COLORS)], d))
        else:
            ser = self.bat_keys[pidx - 1]
            d = self.bat_series.get(ser, {})
            if d:
                plot_series.append((self.bat_meta[ser]["name"], SERIES_COLORS[(pidx - 1) % len(SERIES_COLORS)], d))

        if not plot_series:
            draw_rounded_rect(c, 12, 8, width - 12, height - 8, r=8, fill=PLOT_BG, outline=BORDER, dash=(4, 4))
            c.create_text(width / 2, height / 2, text="暂无电量曲线数据", fill=MUTED, font=(FONT_FAMILY, 11))
            self.bat_scrubber.set_minimap([])
            return

        full_start, full_end = min(self.timeline), max(self.timeline)
        full_span = max(1, full_end - full_start)
        v_start = full_start + self.bat_scrubber.view_start * full_span
        v_end = full_start + self.bat_scrubber.view_end * full_span
        v_span = max(0.2, v_end - v_start)

        minimap = []
        for _, col, d in plot_series:
            mpts = [((r - full_start) / full_span, p.battery / 100.0) for r, p in sorted(d.items())]
            minimap.append((col, mpts))
        self.bat_scrubber.set_minimap(minimap)

        left, top, right, bottom = 58, 30, width - 20, height - 30

        def pos(rnd, bat):
            x = left + (right - left) * (rnd - v_start) / v_span
            y = bottom - (bottom - top) * max(0.0, min(1.0, bat / 100.0))
            return x, y

        draw_rounded_rect(c, left, top, right, bottom, r=8, fill=PLOT_BG, outline=BORDER, width=1)

        # Top legend
        lx_cur = left + 4
        for lbl, col, d in plot_series[:6]:
            last_pt = d[max(d)]
            c.create_oval(lx_cur, 11, lx_cur + 9, 20, fill=col, outline="")
            tid = c.create_text(lx_cur + 14, 15, anchor="w", text=f"{lbl} {last_pt.battery}%",
                                fill=INK, font=(FONT_FAMILY, 9, "bold"))
            bbox = c.bbox(tid)
            lx_cur = (bbox[2] if bbox else lx_cur + 100) + 14

        for step in range(5):
            y = top + (bottom - top) * step / 4
            val = 100 - step * 25
            c.create_line(left + 4, y, right - 4, y, fill="#1B2538", dash=(3, 4) if step not in (0, 4) else ())
            c.create_text(left - 8, y, anchor="e", text=f"{val}%", fill=MUTED, font=(FONT_FAMILY, 9))

        # Low battery 20% warning line
        y20 = pos(v_start, 20)[1]
        c.create_line(left + 4, y20, right - 4, y20, fill="#5B1F33", dash=(4, 4), width=1)

        vis_rounds = [r for r in sorted(self.timeline) if v_start - 0.5 <= r <= v_end + 0.5]
        if vis_rounds:
            step_n = max(1, len(vis_rounds) // 5)
            ticks = sorted(set(vis_rounds[::step_n] + [vis_rounds[-1]]))
            for tick in ticks:
                tx = pos(tick, 0)[0]
                if left <= tx <= right:
                    stamp = self.timeline.get(tick)
                    if stamp:
                        c.create_line(tx, bottom, tx, bottom + 4, fill=BORDER_LIGHT)
                        c.create_text(tx, bottom + 15, text=f"{stamp:%H:%M:%S}", fill=MUTED, font=(FONT_FAMILY, 9))

        for lbl, col, d in plot_series:
            pts = [(r, p) for r, p in sorted(d.items()) if v_start - 1 <= r <= v_end + 1]
            coords = [(max(left + 1, min(right - 1, pos(r, p.battery)[0])), pos(r, p.battery)[1]) for r, p in pts]
            if len(coords) >= 2:
                c.create_line(*[v for xy in coords for v in xy], fill=col, width=2.4,
                              capstyle="round", joinstyle="round")
            elif coords:
                x, y = coords[0]
                c.create_oval(x - 3, y - 3, x + 3, y + 3, fill=col, outline=SURFACE, width=1)

        self._bat_meta = (left, top, right, bottom, plot_series, pos)

        if self.bat_hover_x is not None and left <= self.bat_hover_x <= right and vis_rounds:
            nearest_r = min(vis_rounds, key=lambda r: abs(pos(r, 0)[0] - self.bat_hover_x))
            nx = pos(nearest_r, 0)[0]
            c.create_line(nx, top + 2, nx, bottom - 2, fill="#475569", dash=(3, 3), width=1)
            stamp = self.timeline.get(nearest_r)
            tip_lines = [(INK, f"时间 {stamp:%H:%M:%S}  (第 {nearest_r} 轮)" if stamp else f"第 {nearest_r} 轮")]
            for lbl, col, d in plot_series:
                pt = d.get(nearest_r)
                if pt:
                    ny = pos(nearest_r, pt.battery)[1]
                    c.create_oval(nx - 4.5, ny - 4.5, nx + 4.5, ny + 4.5, fill=col, outline="#FFFFFF", width=1.5)
                    chg = " ⚡" if pt.charging else ""
                    tip_lines.append((col, f"● {lbl}: {pt.battery}%{chg}"))
            tw = 240
            th = 19 * len(tip_lines) + 14
            tx = nx + 14 if nx + 14 + tw < right else max(left + 6, nx - 14 - tw)
            ty = top + 10
            draw_rounded_rect(c, tx, ty, tx + tw, ty + th, r=8, fill="#0B1120", outline=BORDER_LIGHT, width=1)
            for idx_l, (lcol, ltxt) in enumerate(tip_lines):
                c.create_text(tx + 10, ty + 8 + idx_l * 19, anchor="nw", text=ltxt, fill=lcol,
                              font=(FONT_FAMILY, 9, "bold" if idx_l == 0 else "normal"))

    def export(self):
        if self.active_tab == "battery" and self.bat_series:
            path = filedialog.asksaveasfilename(
                parent=self.root, defaultextension=".csv",
                initialfile=f"Doorman-Battery-{self.first:%Y%m%d-%H%M%S}.csv",
                filetypes=[("CSV", "*.csv")]
            )
            if not path:
                return
            try:
                with open(path, "w", encoding="utf-8-sig", newline="") as stream:
                    writer = csv.writer(stream)
                    writer.writerow(["设备名称", "序列号", "型号", "轮次", "时间", "电量(%)", "充电中"])
                    for ser in self.bat_keys:
                        meta = self.bat_meta[ser]
                        for index, sample in sorted(self.bat_series.get(ser, {}).items()):
                            writer.writerow([
                                meta["name"], ser, meta["model"], index,
                                sample.timestamp.isoformat(timespec="seconds"),
                                sample.battery, "是" if sample.charging else "否"
                            ])
            except OSError as exc:
                messagebox.showerror("导出失败", str(exc), parent=self.root)
            return

        path = filedialog.asksaveasfilename(
            parent=self.root, defaultextension=".csv",
            initialfile=f"Doorman-{self.first:%Y%m%d-%H%M%S}.csv",
            filetypes=[("CSV", "*.csv")]
        )
        if not path:
            return
        try:
            with open(path, "w", encoding="utf-8-sig", newline="") as stream:
                writer = csv.writer(stream)
                writer.writerow(["设备", "接收器序列号", "轮次", "时间", "轮询数", "丢失数", "丢包率(%)", "极值"])
                for key in self.keys:
                    points = self.series.get(key, {})
                    stats = summarize(points.values())
                    if not stats:
                        continue
                    _, high, low, _ = stats
                    for index, sample in sorted(points.items()):
                        tags = [lbl for pt, lbl in ((high, "最高"), (low, "最低")) if index == pt.round]
                        writer.writerow([
                            self.labels[key], key[0], index,
                            sample.timestamp.isoformat(timespec="seconds"),
                            sample.polls, sample.lost, f"{sample.loss:.4f}", " / ".join(tags)
                        ])
        except OSError as exc:
            messagebox.showerror("导出失败", str(exc), parent=self.root)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--smoke-test", type=Path)
    args = parser.parse_args()
    if args.smoke_test:
        root = tk.Tk()
        root.attributes("-alpha", 0.0)
        app = App(root)
        root.after(20, app.start)
        root.after(12_000, app.stop)

        def verify():
            if app.recording:
                root.after(200, verify)
                return
            result = {
                "rounds": len(app.timeline),
                "receivers": [k[0] for k in app.keys if len(k) == 1],
                "series": {app.labels[k]: len(v) for k, v in app.series.items()},
                "usb_errors": app.tot_errors,
                "chart_items": len(app.canvas.find_all()),
                "table_rows": len(app.table.get_children()),
                "battery_devices": len(app.bat_keys),
            }
            args.smoke_test.write_text(json.dumps(result, ensure_ascii=False), encoding="utf-8")
            app.close()

        root.after(12_100, verify)
        root.mainloop()
        return
    root = tk.Tk()
    App(root)
    root.mainloop()


if __name__ == "__main__":
    main()
