import argparse
import csv
import ctypes
from dataclasses import dataclass
from datetime import datetime
import json
import os
from pathlib import Path
import socket
import struct
import sys
from threading import Event, Lock, Thread
import time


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
    if lib.hid_init() != 0:
        raise OSError("libhidapi-0.dll 的 hid_init() 初始化失败")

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


_hid_backend = None
_hid_backend_lock = Lock()


def _get_hid_backend():
    global _hid_backend
    with _hid_backend_lock:
        if _hid_backend is None:
            _hid_backend = _load_hid_backend()
        return _hid_backend


# ---- Constants & Helpers ----
INTERVAL = 5.0
TELEMETRY_PORT = int(os.environ.get("LH_TELEMETRY_PORT", "36840") or "36840")
SERIES_COLORS = (
    "#38bdf8", "#a78bfa", "#34d399", "#fb923c",
    "#f472b6", "#facc15", "#2dd4bf", "#f87171",
)
TRACK_SEVERITY = {
    "lost": 3,
    "coasting": 2,
    "acquiring": 1,
    "tracking": 0,
    "disconnected": -1,
    "uninitialized": -2,
}
TRACK_LABELS = {
    "tracking": "追踪中",
    "coasting": "惯性推算",
    "lost": "丢追",
    "acquiring": "获取中",
    "disconnected": "已断开",
    "uninitialized": "未初始化",
}


def ui_html_path():
    meipass = getattr(sys, "_MEIPASS", None)
    if meipass:
        cand = Path(meipass) / "ui" / "index.html"
        if cand.is_file():
            return cand
    return Path(__file__).resolve().parent / "ui" / "index.html"


def ui_icon_path():
    meipass = getattr(sys, "_MEIPASS", None)
    if meipass:
        cand = Path(meipass) / "ui" / "icon.ico"
        if cand.is_file():
            return cand
    return Path(__file__).resolve().parent / "ui" / "icon.ico"


def history_dir():
    base = os.environ.get("LOCALAPPDATA") or str(Path.home())
    d = Path(base) / "PorkBellyHouse" / "LogRecorder" / "history"
    d.mkdir(parents=True, exist_ok=True)
    return d


def settings_file():
    base = os.environ.get("LOCALAPPDATA") or str(Path.home())
    d = Path(base) / "PorkBellyHouse" / "LogRecorder"
    d.mkdir(parents=True, exist_ok=True)
    return d / "settings.json"


def format_duration(seconds):
    s = max(0, int(round(seconds)))
    if s < 60:
        return f"{s} 秒"
    m, rem = divmod(s, 60)
    if m < 60:
        return f"{m} 分 {rem:02d} 秒"
    h, m = divmod(m, 60)
    return f"{h} 时 {m:02d} 分"


def key_to_str(key):
    return json.dumps(list(key), ensure_ascii=False)


def str_to_key(raw):
    arr = json.loads(raw)
    return tuple(int(x) if i == 1 else str(x) for i, x in enumerate(arr))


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


@dataclass(frozen=True)
class TrackingSample:
    round: int
    timestamp: datetime
    state: str
    lost_events: int = 0
    bases_seen: int = 0
    track_pct: float = 100.0


def compare_counts(before, after):
    polls = (after[0] - before[0]) & 0xffffffff
    lost = sum((after[i] - before[i]) & 0xffffffff for i in (2, 3))
    if polls == 0 or polls > 100_000 or lost > polls:
        return None
    return polls, lost


def summarize(samples):
    valid = [s for s in samples if s]
    if not valid:
        return None
    mean = 100.0 * sum(s.lost for s in valid) / sum(s.polls for s in valid)
    high = max(valid, key=lambda s: s.loss)
    low = min(valid, key=lambda s: s.loss)
    latest = max(valid, key=lambda s: s.round)
    return mean, high, low, latest


# ---- OpenHouse / PorkBellyHouse Local Telemetry Reader ----
class TelemetryReader:
    """Reads live device battery %, charging & tracking state from local TCP telemetry."""
    def __init__(self, stop_event, port=TELEMETRY_PORT):
        self._stop = stop_event
        self._port = port
        self._lock = Lock()
        self._devices = {}
        self._prev_state = {}
        self._track_acc = {}
        self._connected = False
        self._thread = Thread(target=self._run, daemon=True)
        self._thread.start()

    def is_connected(self):
        with self._lock:
            return self._connected

    def snapshot_and_reset_tracking(self):
        with self._lock:
            devs = {k: dict(v) for k, v in self._devices.items()}
            acc = {k: dict(v) for k, v in self._track_acc.items()}
            self._track_acc.clear()
            return self._connected, devs, acc

    def reset_tracking_accumulator(self):
        with self._lock:
            self._track_acc.clear()
            self._prev_state.clear()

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
            bat_int = max(0, min(100, int(round(bat)))) if isinstance(bat, (int, float)) else None
            role = d.get("role") or ""
            model = d.get("model") or ""
            hand = d.get("hand") or ""
            state = str(d.get("state") or "uninitialized").lower()
            bases_seen = int(d.get("basesSeen") or 0)
            connected = bool(d.get("connected", False))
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
                "connected": connected,
                "state": state,
                "bases_seen": bases_seen,
            }
        with self._lock:
            self._devices = devs
            for serial, info in devs.items():
                st = info["state"]
                prev = self._prev_state.get(serial)
                self._prev_state[serial] = st
                acc = self._track_acc.get(serial)
                if acc is None:
                    acc = {
                        "frames": 0,
                        "tracking": 0,
                        "lost_events": 0,
                        "worst_state": st,
                        "bases_seen": info["bases_seen"],
                    }
                    self._track_acc[serial] = acc
                acc["frames"] += 1
                if st == "tracking":
                    acc["tracking"] += 1
                if st == "lost" and prev is not None and prev != "lost":
                    acc["lost_events"] += 1
                if TRACK_SEVERITY.get(st, -2) > TRACK_SEVERITY.get(acc["worst_state"], -2):
                    acc["worst_state"] = st
                acc["bases_seen"] = info["bases_seen"]


# ---- Doorman USB HID Collector ----
class Receiver:
    def __init__(self, info, hid_backend):
        self.handle = hid_backend.device()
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


# ---- Backend Controller & JS Bridge ----
class MonitorBridge:
    def __init__(self):
        self._lock = Lock()
        self._app_stop = Event()
        self._rec_stop = None
        self._rec_thread = None
        self._telemetry = TelemetryReader(self._app_stop)
        self._window = None

        self.recording = False
        self.interval_sec = INTERVAL
        self.render_window_min = 15  # 15 | 30 | 60 | 0 (permanent/all)
        self.theme = "obsidian"
        self.accent = "cobalt"
        self._load_settings()
        self.data_interval_sec = self.interval_sec
        self.labels = {}
        self.series = {}
        self.timeline = {}
        self.bat_meta = {}
        self.bat_series = {}
        self.track_meta = {}
        self.track_series = {}
        self.first = None
        self.last = None
        self.tot_errors = 0
        self.receiver_count = 0
        self.last_saved = None
        self.status_text = f"就绪 · {int(self.interval_sec)} 秒采样 · 点击“开始记录”监测丢包、电量与追踪状态"

    def _load_settings(self):
        try:
            p = settings_file()
            if p.is_file():
                data = json.loads(p.read_text(encoding="utf-8"))
                itv = float(data.get("interval_sec", INTERVAL))
                if itv in (1.0, 2.0, 5.0):
                    self.interval_sec = itv
                rw = int(data.get("render_window_min", 15))
                if rw in (0, 15, 30, 60):
                    self.render_window_min = rw
                th = str(data.get("theme", "obsidian"))
                if th in ("obsidian", "charcoal", "crystal", "alabaster"):
                    self.theme = th
                ac = str(data.get("accent", "cobalt"))
                if ac in ("cobalt", "iris", "amber", "mono"):
                    self.accent = ac
        except Exception:
            pass

    def _save_settings_locked(self):
        try:
            payload = {
                "interval_sec": self.interval_sec,
                "render_window_min": self.render_window_min,
                "theme": self.theme,
                "accent": self.accent,
            }
            settings_file().write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
        except Exception:
            pass

    def shutdown(self):
        self._app_stop.set()
        if self._rec_stop:
            self._rec_stop.set()

    def set_interval(self, sec):
        with self._lock:
            if not self.recording:
                val = float(sec)
                if val in (1.0, 2.0, 5.0):
                    self.interval_sec = val
                    self._save_settings_locked()
                if not self.timeline:
                    self.status_text = f"就绪 · {int(self.interval_sec)} 秒采样 · 点击“开始记录”监测丢包、电量与追踪状态"
        return self.get_state()

    def set_render_window(self, minutes):
        with self._lock:
            try:
                val = int(minutes)
            except (TypeError, ValueError):
                val = 15
            if val not in (0, 15, 30, 60):
                val = 15
            self.render_window_min = val
            self._save_settings_locked()
        return self.get_state()

    def set_ui_prefs(self, theme=None, accent=None):
        with self._lock:
            if theme in ("obsidian", "charcoal", "crystal", "alabaster"):
                self.theme = theme
            if accent in ("cobalt", "iris", "amber", "mono"):
                self.accent = accent
            self._save_settings_locked()
            return {"theme": self.theme, "accent": self.accent}

    def start(self):
        with self._lock:
            if self.recording:
                return self._build_state_locked()
            self.data_interval_sec = self.interval_sec
            self.labels.clear()
            self.series.clear()
            self.timeline.clear()
            self.bat_meta.clear()
            self.bat_series.clear()
            self.track_meta.clear()
            self.track_series.clear()
            self.first = self.last = None
            self.tot_errors = 0
            self.receiver_count = 0
            self.last_saved = None
            self._telemetry.reset_tracking_accumulator()
            self.recording = True
            self._rec_stop = Event()
            self.status_text = f"正在读取初始计数 · 首个有效区间约 {int(self.interval_sec)} 秒后显示"
            interval = self.interval_sec
            stop_ev = self._rec_stop
            self._rec_thread = Thread(target=self._collect_loop, args=(stop_ev, interval), daemon=True)
            self._rec_thread.start()
        return self.get_state()

    def stop(self):
        stop_ev = None
        t = None
        with self._lock:
            if self.recording:
                stop_ev = self._rec_stop
                t = self._rec_thread
                self.status_text = "正在停止并保存本地记录…"
        if stop_ev:
            stop_ev.set()
        if t and t.is_alive():
            t.join(timeout=3.0)
        return self.get_state()

    def clear(self):
        with self._lock:
            if self.recording:
                return self._build_state_locked()
            self.data_interval_sec = self.interval_sec
            self.labels.clear()
            self.series.clear()
            self.timeline.clear()
            self.bat_meta.clear()
            self.bat_series.clear()
            self.track_meta.clear()
            self.track_series.clear()
            self.first = self.last = None
            self.tot_errors = 0
            self.receiver_count = 0
            self.last_saved = None
            self.status_text = f"已清空 · {int(self.interval_sec)} 秒采样"
            return self._build_state_locked()

    def _collect_loop(self, stop_ev, interval_sec):
        receivers = {}
        previous = {}
        previous_receivers = {}
        error_text = None
        index = 0
        try:
            try:
                hid_backend = _get_hid_backend()
            except Exception as exc:
                error_text = f"无法初始化 USB HID 后端：{exc}"
                return
            start_t = time.monotonic()
            while not stop_ev.is_set():
                errors = 0
                entries = {}
                labels = {}
                stamp = datetime.now().astimezone()
                enumeration = {
                    d["serial_number"]: d for d in hid_backend.enumerate(0x6767, 0x0727)
                    if d.get("interface_number") == 0
                    and d.get("serial_number")
                    and (d.get("product_string") or "").startswith("Doorman Dongle")
                }
                for serial in receivers.keys() - enumeration.keys():
                    receivers.pop(serial)[0].close()
                current = {}
                for serial, info in enumeration.items():
                    if stop_ev.is_set():
                        break
                    rkey = (serial,)
                    labels[rkey] = f"接收器 · {serial[-8:]}"
                    try:
                        if serial not in receivers:
                            receiver = Receiver(info, hid_backend)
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
                            entries[rkey] = Sample(index, stamp, total_polls, total_lost)
                    if not faults:
                        current[rkey] = set(stats)
                previous_receivers = {k[0]: v for k, v in current.items() if len(k) == 1}
                previous = {k: v for k, v in current.items() if len(k) != 1}

                tel_ok, tel_devs, track_acc = self._telemetry.snapshot_and_reset_tracking()
                bat_entries, bat_meta = {}, {}
                track_entries, track_meta = {}, {}
                for ser, info in tel_devs.items():
                    bat_val = info.get("battery")
                    if isinstance(bat_val, int) and (info["connected"] or bat_val > 0):
                        bat_meta[ser] = info
                        bat_entries[ser] = BatterySample(index, stamp, bat_val, info["charging"])
                    if info["connected"] or info["state"] not in ("disconnected", "uninitialized") or ser in track_acc:
                        track_meta[ser] = info
                        acc = track_acc.get(ser)
                        if acc and acc["frames"] > 0:
                            t_state = acc["worst_state"]
                            t_pct = round(100.0 * acc["tracking"] / acc["frames"], 1)
                            t_lost_ev = int(acc["lost_events"])
                            t_bases = int(acc["bases_seen"])
                        else:
                            t_state = info["state"]
                            t_pct = 100.0 if t_state == "tracking" else 0.0
                            t_lost_ev = 0
                            t_bases = int(info.get("bases_seen", 0))
                        track_entries[ser] = TrackingSample(index, stamp, t_state, t_lost_ev, t_bases, t_pct)

                if not stop_ev.is_set():
                    with self._lock:
                        self.first = self.first or stamp
                        self.last = stamp
                        self.receiver_count = len(enumeration)
                        self.timeline[index] = stamp
                        self.labels.update(labels)
                        for k, pt in entries.items():
                            self.series.setdefault(k, {})[index] = pt
                        self.tot_errors += errors
                        self.bat_meta.update(bat_meta)
                        for ser, pt in bat_entries.items():
                            self.bat_series.setdefault(ser, {})[index] = pt
                        self.track_meta.update(track_meta)
                        for ser, pt in track_entries.items():
                            self.track_series.setdefault(ser, {})[index] = pt
                        err_txt = f" · USB 异常 {self.tot_errors} 次" if self.tot_errors else ""
                        tel_txt = f" · 遥测已连 ({len(self.track_meta)} 设备)" if tel_ok else " · 未连 SteamVR 遥测"
                        self.status_text = (
                            f"记录中 ({int(interval_sec)}s) · {len(enumeration)} 接收器 · 第 {len(self.timeline)} 轮{tel_txt}{err_txt}"
                        )
                index += 1
                next_tick = start_t + index * interval_sec
                if next_tick <= time.monotonic():
                    index = int((time.monotonic() - start_t) // interval_sec) + 1
                    previous = {}
                    previous_receivers = {}
                    next_tick = start_t + index * interval_sec
                stop_ev.wait(max(0, next_tick - time.monotonic()))
        except Exception as exc:
            error_text = f"采集异常：{exc}"
        finally:
            for receiver, _ in receivers.values():
                try:
                    receiver.close()
                except Exception:
                    pass
            with self._lock:
                self.recording = False
                has_data = bool(self.series or self.bat_series or self.track_series)
                saved = self._save_history_locked() if has_data else None
                self.last_saved = saved
                span = f"{self.first:%H:%M:%S} – {self.last:%H:%M:%S}" if self.last else "无样本"
                note = " · 已自动存入历史记录" if saved else ""
                self.status_text = error_text or f"已停止 · {span} · 共 {len(self.timeline)} 轮{note}"

    def _receiver_keys_locked(self):
        keys = sorted(self.labels, key=lambda k: (k[0], 0 if len(k) == 1 else 1, k[1] if len(k) > 1 else -1))
        return [k for k in keys if len(k) == 1]

    def _save_history_locked(self):
        if not self.timeline or (not self.series and not self.bat_series and not self.track_series):
            return None
        try:
            started = self.first or min(self.timeline.values())
            ended = self.last or max(self.timeline.values())
            duration = max(0.0, (ended - started).total_seconds())
            rkeys = self._receiver_keys_locked()
            recv_pts = [p for rk in rkeys for p in self.series.get(rk, {}).values()]
            if not recv_pts:
                recv_pts = [p for d in self.series.values() for p in d.values()]
            st = summarize(recv_pts)
            avg_loss = round(st[0], 3) if st else None
            peak_loss = round(st[1].loss, 3) if st else None

            trk_pts = [p for d in self.track_series.values() for p in d.values()]
            avg_track_pct = round(sum(p.track_pct for p in trk_pts) / len(trk_pts), 2) if trk_pts else None
            total_lost_events = sum(p.lost_events for p in trk_pts) if trk_pts else 0

            payload = {
                "version": 2,
                "started_at": started.isoformat(timespec="seconds"),
                "ended_at": ended.isoformat(timespec="seconds"),
                "duration_sec": round(duration, 1),
                "interval_sec": self.data_interval_sec,
                "rounds": len(self.timeline),
                "usb_errors": self.tot_errors,
                "receiver_count": len(rkeys) or self.receiver_count,
                "avg_loss": avg_loss,
                "peak_loss": peak_loss,
                "battery_devices": len(self.bat_meta),
                "track_devices": len(self.track_meta),
                "avg_track_pct": avg_track_pct,
                "total_lost_events": total_lost_events,
                "timeline": {str(r): t.isoformat(timespec="seconds") for r, t in sorted(self.timeline.items())},
                "labels": {key_to_str(k): v for k, v in self.labels.items()},
                "series": {
                    key_to_str(k): [
                        [p.round, p.timestamp.isoformat(timespec="seconds"), p.polls, p.lost, p.rssi_dongle, p.rssi_tracker]
                        for _, p in sorted(d.items())
                    ]
                    for k, d in self.series.items()
                },
                "bat_meta": self.bat_meta,
                "bat_series": {
                    ser: [
                        [p.round, p.timestamp.isoformat(timespec="seconds"), p.battery, bool(p.charging)]
                        for _, p in sorted(d.items())
                    ]
                    for ser, d in self.bat_series.items()
                },
                "track_meta": self.track_meta,
                "track_series": {
                    ser: [
                        [p.round, p.timestamp.isoformat(timespec="seconds"), p.state,
                         int(p.lost_events), int(p.bases_seen), float(p.track_pct)]
                        for _, p in sorted(d.items())
                    ]
                    for ser, d in self.track_series.items()
                },
            }
            fname = f"session_{started:%Y%m%d_%H%M%S}.json"
            (history_dir() / fname).write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
            return fname
        except Exception:
            return None

    def get_state(self):
        with self._lock:
            return self._build_state_locked()

    def _build_state_locked(self):
        keys = sorted(self.labels, key=lambda k: (k[0], 0 if len(k) == 1 else 1, k[1] if len(k) > 1 else -1))
        rkeys = [k for k in keys if len(k) == 1]
        rmap = {rk: SERIES_COLORS[i % len(SERIES_COLORS)] for i, rk in enumerate(rkeys)}

        # Compute rolling chart cutoff round when recording with a finite render window (15/30/60 min).
        # Full data is always retained in memory and saved completely on stop.
        cutoff_round = None
        if self.recording and self.render_window_min > 0 and self.timeline:
            latest_ts = max(self.timeline.values())
            cutoff_sec = self.render_window_min * 60.0
            in_win = [r for r, t in self.timeline.items() if (latest_ts - t).total_seconds() <= cutoff_sec]
            if in_win:
                cutoff_round = min(in_win)

        def in_window(rnd):
            return cutoff_round is None or rnd >= cutoff_round

        loss_picker = []
        if rkeys:
            loss_picker.append({"key": "__ALL__", "label": "★ 全部接收器对比（按接收器分色）"})
        for k in keys:
            loss_picker.append({"key": key_to_str(k), "label": self.labels[k]})

        loss_rows = []
        loss_series_map = {}
        loss_receiver_series = []
        for k in keys:
            kstr = key_to_str(k)
            pts_dict = self.series.get(k, {})
            pts_sorted = [p for _, p in sorted(pts_dict.items())]
            st = summarize(pts_sorted)
            col = rmap.get((k[0],), SERIES_COLORS[0])
            if st:
                mean, high, low, latest = st
                rssi_str = f"{latest.rssi_dongle} / {latest.rssi_tracker}" if (latest.rssi_dongle or latest.rssi_tracker) else "—"
                loss_rows.append({
                    "key": kstr, "label": self.labels[k], "is_receiver": len(k) == 1,
                    "live": latest.loss, "live_time": latest.timestamp.strftime("%H:%M:%S"),
                    "live_lost": latest.lost, "live_polls": latest.polls,
                    "mean": mean, "total_lost": sum(p.lost for p in pts_sorted), "total_polls": sum(p.polls for p in pts_sorted),
                    "high": high.loss, "high_time": high.timestamp.strftime("%H:%M:%S"),
                    "low": low.loss, "low_time": low.timestamp.strftime("%H:%M:%S"),
                    "rssi": rssi_str, "count": len(pts_sorted),
                })
                ser_obj = {
                    "key": kstr, "label": self.labels[k], "color": col, "mean": mean,
                    "pts": [{"r": p.round, "loss": round(p.loss, 3), "lost": p.lost, "polls": p.polls,
                             "rd": p.rssi_dongle, "rt": p.rssi_tracker}
                            for p in pts_sorted if in_window(p.round)]
                }
                if ser_obj["pts"]:
                    loss_series_map[kstr] = ser_obj
                    if len(k) == 1:
                        loss_receiver_series.append(ser_obj)
            else:
                loss_rows.append({
                    "key": kstr, "label": self.labels[k], "is_receiver": len(k) == 1,
                    "live": None, "mean": None, "high": None, "low": None, "rssi": "—", "count": 0,
                })

        all_recv_pts = [p for rk in rkeys for p in self.series.get(rk, {}).values()]
        all_st = summarize(all_recv_pts)
        loss_all_kpi = None
        if all_st:
            loss_all_kpi = {
                "receivers": len(rkeys), "mean": all_st[0], "points": len(all_recv_pts),
                "high": all_st[1].loss, "high_time": all_st[1].timestamp.strftime("%H:%M:%S"),
                "low": all_st[2].loss, "low_time": all_st[2].timestamp.strftime("%H:%M:%S"),
            }

        # Battery summary
        bat_keys = sorted(self.bat_meta.keys())
        bat_rows = []
        bat_series_out = []
        cur_bats = []
        min_item = None
        max_drop = None
        for idx, ser in enumerate(bat_keys):
            meta = self.bat_meta[ser]
            pts = sorted(self.bat_series.get(ser, {}).values(), key=lambda p: p.round)
            col = SERIES_COLORS[idx % len(SERIES_COLORS)]
            if pts:
                start_b, cur_b, chg = pts[0].battery, pts[-1].battery, pts[-1].charging
                delta = cur_b - start_b
                cur_bats.append(cur_b)
                if min_item is None or cur_b < min_item[0]:
                    min_item = (cur_b, meta["name"])
                if max_drop is None or delta < max_drop[0]:
                    max_drop = (delta, meta["name"])
                bat_rows.append({
                    "serial": ser, "name": meta["name"], "model": meta["model"],
                    "cur": cur_b, "start": start_b,
                    "delta_str": f"{delta:+d}%" if delta else "0%",
                    "charging": chg,
                    "state_str": "充电中 ⚡" if chg else ("电量低" if cur_b < 20 else "放电中"),
                    "count": len(pts),
                })
                chart_pts = [{"r": p.round, "bat": p.battery, "chg": p.charging}
                             for p in pts if in_window(p.round)]
                if chart_pts:
                    bat_series_out.append({
                        "serial": ser, "label": meta["name"], "color": col, "pts": chart_pts,
                    })

        bat_kpi = None
        if cur_bats:
            bat_kpi = {
                "count": len(bat_rows), "avg": sum(cur_bats) / len(cur_bats),
                "min_val": min_item[0], "min_name": min_item[1],
                "max_drop": max_drop[0], "drop_name": max_drop[1],
            }

        # Tracking summary
        trk_keys = sorted(self.track_meta.keys())
        trk_rows = []
        trk_series_out = []
        all_rates = []
        total_lost_ev = 0
        issue_devs = 0
        live_tracking = 0
        for ser in trk_keys:
            meta = self.track_meta[ser]
            pts = sorted(self.track_series.get(ser, {}).values(), key=lambda p: p.round)
            if pts:
                avg_r = sum(p.track_pct for p in pts) / len(pts)
                lost_ev = sum(p.lost_events for p in pts)
                lost_slots = sum(1 for p in pts if p.state == "lost")
                coast_slots = sum(1 for p in pts if p.state == "coasting")
                cur = pts[-1]
                all_rates.append(avg_r)
                total_lost_ev += lost_ev
                if lost_ev > 0 or lost_slots > 0 or coast_slots > 0:
                    issue_devs += 1
                if cur.state == "tracking":
                    live_tracking += 1
                trk_rows.append({
                    "serial": ser, "name": meta["name"], "cur_state": cur.state,
                    "avg_rate": round(avg_r, 1), "lost_ev": lost_ev,
                    "lost_dur": format_duration(lost_slots * self.data_interval_sec) if lost_slots else "0 秒",
                    "coast_cnt": coast_slots, "bases": cur.bases_seen, "count": len(pts),
                })
                chart_pts = [{"r": p.round, "st": p.state, "ev": p.lost_events,
                              "bs": p.bases_seen, "pct": p.track_pct}
                             for p in pts if in_window(p.round)]
                if chart_pts:
                    trk_series_out.append({
                        "serial": ser, "label": meta["name"], "avg_rate": avg_r, "pts": chart_pts,
                    })

        trk_kpi = None
        if all_rates:
            trk_kpi = {
                "count": len(trk_rows), "avg_rate": sum(all_rates) / len(all_rates),
                "total_lost": total_lost_ev, "issue_devs": issue_devs, "live_tracking": live_tracking,
            }

        return {
            "recording": self.recording,
            "interval_sec": self.interval_sec,
            "data_interval_sec": self.data_interval_sec,
            "render_window_min": self.render_window_min,
            "theme": self.theme,
            "accent": self.accent,
            "status_text": self.status_text,
            "telemetry_connected": self._telemetry.is_connected(),
            "has_data": bool(self.series or self.bat_series or self.track_series),
            "last_saved": self.last_saved,
            "timeline": [[r, t.strftime("%H:%M:%S")] for r, t in sorted(self.timeline.items()) if in_window(r)],
            "loss_picker": loss_picker,
            "loss_rows": loss_rows,
            "loss_series_map": loss_series_map,
            "loss_receiver_series": loss_receiver_series,
            "loss_all_kpi": loss_all_kpi,
            "bat_rows": bat_rows,
            "bat_series": bat_series_out,
            "bat_kpi": bat_kpi,
            "trk_rows": trk_rows,
            "trk_series": trk_series_out,
            "trk_kpi": trk_kpi,
        }

    def list_history(self):
        hdir = history_dir()
        files = sorted(hdir.glob("session_*.json"), key=lambda p: p.stat().st_mtime, reverse=True)
        items = []
        for path in files:
            try:
                data = json.loads(path.read_text(encoding="utf-8"))
            except Exception:
                continue
            try:
                s_dt = datetime.fromisoformat(data.get("started_at", ""))
                e_dt = datetime.fromisoformat(data.get("ended_at", ""))
                tstr = f"{s_dt:%Y-%m-%d %H:%M:%S} – {e_dt:%H:%M:%S}"
            except Exception:
                tstr = path.stem
            rcvs = int(data.get("receiver_count", 0))
            devs = max(int(data.get("track_devices", 0)), int(data.get("battery_devices", 0)))
            avg_t = data.get("avg_track_pct")
            items.append({
                "file": path.name,
                "time": tstr,
                "duration": format_duration(data.get("duration_sec", 0)),
                "interval": f"{int(round(data.get('interval_sec', 5)))}s",
                "avg_loss": data.get("avg_loss"),
                "peak_loss": data.get("peak_loss"),
                "avg_track": avg_t,
                "lost_events": data.get("total_lost_events") if avg_t is not None else None,
                "devices": f"{rcvs} 收 / {devs} 设",
            })
        return {"dir": str(hdir), "items": items}

    def load_history(self, fname):
        with self._lock:
            if self.recording:
                return {"error": "请先停止当前记录，再加载历史记录"}
        path = history_dir() / Path(fname).name
        if not path.is_file():
            return {"error": "历史文件不存在"}
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except Exception as exc:
            return {"error": f"读取失败：{exc}"}

        try:
            history_interval = float(data.get("interval_sec"))
        except (TypeError, ValueError, OverflowError):
            history_interval = 0.0
        with self._lock:
            if self.recording:
                return {"error": "请先停止当前记录，再加载历史记录"}
            self.data_interval_sec = history_interval if 0 < history_interval < float("inf") else self.interval_sec
            self.labels = {str_to_key(k): v for k, v in (data.get("labels") or {}).items()}
            self.timeline = {int(r): datetime.fromisoformat(ts) for r, ts in (data.get("timeline") or {}).items()}
            self.series = {}
            for k_str, rows in (data.get("series") or {}).items():
                key = str_to_key(k_str)
                self.series[key] = {
                    int(it[0]): Sample(int(it[0]), datetime.fromisoformat(it[1]),
                                       int(it[2]), int(it[3]), int(it[4]), int(it[5]))
                    for it in rows
                }
            self.bat_meta = dict(data.get("bat_meta") or {})
            self.bat_series = {}
            for ser, rows in (data.get("bat_series") or {}).items():
                self.bat_series[ser] = {
                    int(it[0]): BatterySample(int(it[0]), datetime.fromisoformat(it[1]),
                                              int(it[2]), bool(it[3]))
                    for it in rows
                }
            self.track_meta = dict(data.get("track_meta") or {})
            self.track_series = {}
            for ser, rows in (data.get("track_series") or {}).items():
                self.track_series[ser] = {
                    int(it[0]): TrackingSample(int(it[0]), datetime.fromisoformat(it[1]),
                                               str(it[2]), int(it[3]), int(it[4]), float(it[5]))
                    for it in rows
                }
            self.first = min(self.timeline.values()) if self.timeline else None
            self.last = max(self.timeline.values()) if self.timeline else None
            self.tot_errors = int(data.get("usb_errors", 0))
            self.receiver_count = int(data.get("receiver_count", 0))
            self.last_saved = None
            span = f"{self.first:%Y-%m-%d %H:%M:%S} – {self.last:%H:%M:%S}" if self.first and self.last else fname
            self.status_text = f"正在查看历史记录 · {span}（共 {len(self.timeline)} 轮）"
            return self._build_state_locked()

    def delete_history(self, fname):
        path = history_dir() / Path(fname).name
        try:
            path.unlink(missing_ok=True)
            return {"ok": True}
        except OSError as exc:
            return {"ok": False, "error": str(exc)}

    def open_history_folder(self):
        try:
            if sys.platform == "win32":
                os.startfile(str(history_dir()))
            return {"ok": True}
        except OSError as exc:
            return {"ok": False, "error": str(exc)}

    def export_csv(self, tab="loss"):
        if not self._window:
            return {"error": "窗口未就绪"}
        import webview  # type: ignore

        with self._lock:
            stamp = self.first or datetime.now()
            if tab == "tracking" and self.track_series:
                default_name = f"PorkBelly-Tracking-{stamp:%Y%m%d-%H%M%S}.csv"
                mode = "tracking"
            elif tab == "battery" and self.bat_series:
                default_name = f"PorkBelly-Battery-{stamp:%Y%m%d-%H%M%S}.csv"
                mode = "battery"
            else:
                default_name = f"PorkBelly-Loss-{stamp:%Y%m%d-%H%M%S}.csv"
                mode = "loss"

        res = self._window.create_file_dialog(
            webview.FileDialog.SAVE, save_filename=default_name, file_types=("CSV (*.csv)",)
        )
        if not res:
            return {"cancelled": True}
        out_path = res if isinstance(res, str) else res[0]
        try:
            with self._lock, open(out_path, "w", encoding="utf-8-sig", newline="") as stream:
                writer = csv.writer(stream)
                if mode == "tracking":
                    writer.writerow(["设备名称", "序列号", "轮次", "时间", "状态", "区间追踪率(%)", "丢追次数", "可见基站"])
                    for ser in sorted(self.track_meta):
                        meta = self.track_meta[ser]
                        for idx, s in sorted(self.track_series.get(ser, {}).items()):
                            writer.writerow([
                                meta["name"], ser, idx, s.timestamp.isoformat(timespec="seconds"),
                                TRACK_LABELS.get(s.state, s.state), f"{s.track_pct:.1f}", s.lost_events, s.bases_seen
                            ])
                elif mode == "battery":
                    writer.writerow(["设备名称", "序列号", "型号", "轮次", "时间", "电量(%)", "充电中"])
                    for ser in sorted(self.bat_meta):
                        meta = self.bat_meta[ser]
                        for idx, s in sorted(self.bat_series.get(ser, {}).items()):
                            writer.writerow([
                                meta["name"], ser, meta["model"], idx,
                                s.timestamp.isoformat(timespec="seconds"), s.battery, "是" if s.charging else "否"
                            ])
                else:
                    writer.writerow(["设备", "接收器序列号", "轮次", "时间", "轮询数", "丢失数", "丢包率(%)", "极值"])
                    for key in sorted(self.labels, key=lambda k: (k[0], 0 if len(k) == 1 else 1, k[1] if len(k) > 1 else -1)):
                        pts = self.series.get(key, {})
                        st = summarize(pts.values())
                        if not st:
                            continue
                        _, high, low, _ = st
                        for idx, s in sorted(pts.items()):
                            tags = [lbl for pt, lbl in ((high, "最高"), (low, "最低")) if idx == pt.round]
                            writer.writerow([
                                self.labels[key], key[0], idx, s.timestamp.isoformat(timespec="seconds"),
                                s.polls, s.lost, f"{s.loss:.4f}", " / ".join(tags)
                            ])
            return {"saved": Path(out_path).name}
        except OSError as exc:
            return {"error": str(exc)}


def enable_hidpi():
    if sys.platform != "win32":
        return
    try:
        # DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = -4
        ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
        return
    except Exception:
        pass
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(2)
    except Exception:
        try:
            ctypes.windll.user32.SetProcessDPIAware()
        except Exception:
            pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--smoke-test", type=Path)
    args = parser.parse_args()

    bridge = MonitorBridge()
    if args.smoke_test:
        bridge.start()
        time.sleep(6.5)
        st = bridge.stop()
        args.smoke_test.write_text(json.dumps({
            "rounds": len(st["timeline"]),
            "receivers": len(st["loss_receiver_series"]),
            "battery_devices": len(st["bat_rows"]),
            "tracking_devices": len(st["trk_rows"]),
        }, ensure_ascii=False), encoding="utf-8")
        bridge.shutdown()
        return

    enable_hidpi()
    import webview  # type: ignore

    title = "PorkBellyHouse 日志记录器"
    html_file = ui_html_path()
    win = webview.create_window(
        title,
        url=html_file.as_uri(),
        width=1260,
        height=850,
        min_size=(960, 680),
        background_color="#080a0f",
    )
    bridge._window = win
    win.expose(
        bridge.get_state,
        bridge.start,
        bridge.stop,
        bridge.clear,
        bridge.set_interval,
        bridge.set_render_window,
        bridge.set_ui_prefs,
        bridge.list_history,
        bridge.load_history,
        bridge.delete_history,
        bridge.open_history_folder,
        bridge.export_csv,
    )
    ico = ui_icon_path()
    try:
        webview.start(gui="edgechromium", icon=str(ico) if ico.is_file() else None)
    finally:
        bridge.shutdown()


if __name__ == "__main__":
    main()
