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

if __package__:
    from .channel_optimizer import ChannelOptimizer, estimate_duration, MODES, OptDongle, settings_lock
else:  # Direct script and PyInstaller entry point
    from channel_optimizer import ChannelOptimizer, estimate_duration, MODES, OptDongle, settings_lock


# ---- HID backend: prefer python `hid`, fallback to bundled libhidapi-0.dll ----
def _load_hid_backend():
    frozen = getattr(sys, "frozen", False)
    if not frozen:
        try:
            import hid
            return hid
        except ImportError:
            pass
    base = Path(sys._MEIPASS if frozen else __file__).resolve()
    if not frozen:
        base = base.parent
    dll = base / "libhidapi-0.dll"
    if not frozen and not dll.is_file():
        dll = base.parents[1] / "build" / dll.name
    if not dll.is_file():
        raise FileNotFoundError(f"缺少 HID 依赖，请完整解压发布包：{dll}")
    lib = ctypes.CDLL(str(dll))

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


def _lh_config_dir():
    if os.name == "nt":
        base = os.environ.get("APPDATA") or str(Path.home() / "AppData" / "Roaming")
    else:
        base = os.environ.get("XDG_CONFIG_HOME") or str(Path.home() / ".config")
    return Path(base) / "lh"


def _load_lh_name_maps():
    """Load radio_id -> LHR serial/nickname from %APPDATA%\\lh\\dongle.json and trackerNames from settings.json."""
    cfg_dir = _lh_config_dir()
    id_to_lhr = {}
    lh_names = {}
    try:
        dp = cfg_dir / "dongle.json"
        if dp.is_file():
            doc = json.loads(dp.read_text(encoding="utf-8-sig"))
            for rid, info in (doc.get("devices") or {}).items():
                if not isinstance(info, dict):
                    continue
                lhr = str(info.get("serial") or "").strip()
                nick = str(info.get("nickname") or "").strip()
                if lhr:
                    id_to_lhr[str(rid).strip().lower()] = lhr
                if nick:
                    lh_names[str(rid).strip().lower()] = nick
                    if lhr:
                        lh_names[lhr] = nick
    except Exception:
        pass
    try:
        sp = cfg_dir / "settings.json"
        if sp.is_file():
            doc = json.loads(sp.read_text(encoding="utf-8-sig"))
            for ser, nm in (doc.get("trackerNames") or {}).items():
                if isinstance(nm, str) and nm.strip():
                    lh_names[str(ser).strip()] = nm.strip()
    except Exception:
        pass
    return id_to_lhr, lh_names


def _save_lh_tracker_name(lhr_serial, new_name):
    """Atomically update trackerNames[lhr_serial] in %APPDATA%\\lh\\settings.json if present."""
    if not lhr_serial:
        return False
    sp = _lh_config_dir() / "settings.json"
    if not sp.is_file():
        return False
    try:
        with settings_lock(sp):
            doc = json.loads(sp.read_text(encoding="utf-8-sig"))
            if not isinstance(doc, dict):
                return False
            names = doc.get("trackerNames")
            if not isinstance(names, dict):
                names = {}
            if new_name:
                names[lhr_serial] = new_name
                doc["trackerNames"] = names
            else:
                names.pop(lhr_serial, None)
                if names:
                    doc["trackerNames"] = names
                else:
                    doc.pop("trackerNames", None)
            tmp = sp.with_name(f"settings.json.pbh-{os.getpid()}.tmp")
            tmp.write_text(json.dumps(doc, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
            os.replace(tmp, sp)
            return True
    except Exception:
        return False


def _truncate_utf8(text, max_bytes=43):
    raw = text.encode("utf-8")
    if len(raw) <= max_bytes:
        return raw
    while len(raw) > max_bytes:
        text = text[:-1]
        raw = text.encode("utf-8")
    return raw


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
class LinkSample:
    round: int
    timestamp: datetime
    polls: int
    resp_ok: int
    direct_fail: int

    @property
    def lost(self):
        return max(0, self.polls - self.resp_ok)

    @property
    def loss(self):
        return 100.0 * self.lost / self.polls if self.polls else 0.0


@dataclass(frozen=True)
class Sample(LinkSample):
    rssi_dongle: int = 0
    rssi_tracker: int = 0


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


@dataclass(frozen=True)
class RepeaterSample(LinkSample):
    relayed: int
    taken: int = 0
    rssi_repeater: int = 0

    @property
    def share(self):
        return 100.0 * self.relayed / self.polls if self.polls else 0.0

    @property
    def direct_fail_pct(self):
        return 100.0 * self.direct_fail / self.polls if self.polls else 0.0

    @property
    def saved_pp(self):
        return max(0.0, self.direct_fail_pct - self.loss)

    @property
    def taken_share(self):
        return 100.0 * self.taken / self.resp_ok if self.resp_ok > 0 else 0.0


def summarize_repeater(samples):
    valid = [s for s in samples if s and s.polls > 0]
    if not valid:
        return None
    high = max(valid, key=lambda s: s.saved_pp)
    latest = max(valid, key=lambda s: s.round)
    total = RepeaterSample(
        latest.round, latest.timestamp, sum(s.polls for s in valid),
        sum(s.resp_ok for s in valid), sum(s.direct_fail for s in valid),
        sum(s.relayed for s in valid), sum(s.taken for s in valid),
    )
    return total, high, latest


def compare_counts(before, after):
    polls = (after[0] - before[0]) & 0xffffffff
    if polls == 0 or polls > 100_000:
        return None
    resp_ok = min(polls, (after[1] - before[1]) & 0xffffffff)
    direct_fail = min(polls, sum((after[i] - before[i]) & 0xffffffff for i in (2, 3)))
    return polls, resp_ok, direct_fail


def history_counts(row, offset):
    # Older rows only stored loss. Preserve it without inferring recoveries from relays.
    polls, lost = int(row[2]), int(row[3])
    ok = int(row[offset]) if len(row) > offset else polls - lost
    direct = int(row[offset + 1]) if len(row) > offset + 1 else lost
    return polls, ok, direct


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
        self._updated_at = None
        self._receivers = []
        self._dongles = []
        self._prev_state = {}
        self._track_acc = {}
        self._connected = False
        self._thread = Thread(target=self._run, daemon=True)
        self._thread.start()

    def is_connected(self):
        with self._lock:
            return self._connected

    def topology_snapshot(self):
        with self._lock:
            return (
                self._connected,
                {k: dict(v) for k, v in self._devices.items()},
                [dict(x) for x in self._receivers],
                [dict(x) for x in self._dongles],
                self._updated_at,
            )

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
            self._updated_at = datetime.now().strftime('%H:%M:%S')
            self._devices = devs
            raw_rx = obj.get("receivers")
            if isinstance(raw_rx, list):
                self._receivers = [r for r in raw_rx if isinstance(r, dict)]
            raw_dg = obj.get("dongles")
            if isinstance(raw_dg, list):
                self._dongles = [g for g in raw_dg if isinstance(g, dict)]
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
        if isinstance(selector, (bytes, bytearray)):
            payload = bytes(selector)
        else:
            payload = bytes([int(selector)])
        request = (bytes([0, command, self.sequence]) + payload).ljust(65, b"\0")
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

    def repeater_snapshot(self, count):
        """Read per-slot repeater recovery counters via HID 0x3E (silently returns {} if unsupported)."""
        out = {}
        try:
            p0 = self.read(0x3E, b"\x01\x00")
            pages = {0: p0}
            if count > 6:
                try:
                    pages[1] = self.read(0x3E, b"\x01\x04")
                except (OSError, TimeoutError, ValueError):
                    pass
            for slot in range(min(count, 10)):
                if slot < 6:
                    pg, off = pages.get(0), 1 + 9 * slot
                else:
                    pg, off = pages.get(1), 1 + 9 * (slot - 4)
                if not pg or off + 9 > len(pg):
                    continue
                relayed, taken = struct.unpack_from("<2I", pg, off)
                rssi_rep = int(pg[off + 8])
                out[slot] = (relayed, taken, rssi_rep)
        except (OSError, TimeoutError, ValueError, struct.error):
            return {}
        return out

    def topology_info(self, count, stats):
        """Read role (main/repeater), attached wireless repeaters, and online slots via USB HID."""
        role_val = 0
        rep_id = None
        net_base = ""
        mask = 0
        relaying = False
        repeaters = []
        following = False
        main_base = ""
        main_rssi = 0
        try:
            r = self.read(0x3F, b"\xff")
            if len(r) >= 10:
                role_val = int(r[11] if len(r) > 11 else r[0])
                rep_id = int(r[1])
                main_u32 = struct.unpack_from("<I", r, 2)[0]
                net_u32 = struct.unpack_from("<I", r, 6)[0]
                mask = int(r[10]) if len(r) > 10 else 0
                net_base = f"{net_u32:08X}" if net_u32 else ""
                main_base = f"{main_u32:08X}" if main_u32 else ""
                if role_val == 0:
                    try:
                        st0 = self.read(0x3E, b"\x00")
                        if len(st0) > 36:
                            relaying = (st0[36] == 1)
                        # Wireless repeaters detail (0x3E 0x02 0x00)
                        w_info = {}
                        try:
                            z = self.read(0x3E, b"\x02\x00")
                            boards = {0: "Pro Micro", 1: "Holyiot", 2: "PCA10059", 3: "Kuroshin"}
                            leds = {0: "looking for a main", 1: "standby", 2: "relaying", 3: "weak signal"}
                            for k in range(2):
                                e = z[1 + 20 * k:21 + 20 * k]
                                if len(e) < 20 or not struct.unpack_from("<I", e, 0)[0]:
                                    continue
                                w_info[k] = {
                                    "wireless": True,
                                    "serial": f"{struct.unpack_from('<I', e, 4)[0]:08X}",
                                    "board": boards.get(e[12], ""),
                                    "firmware": e[13] | (e[14] << 8),
                                    "hearsMainRssi": -int(e[15]) if e[15] else 0,
                                    "state": leds.get(e[16], ""),
                                    "heardRssi": -int(e[17]) if e[17] else 0,
                                }
                        except (OSError, TimeoutError, ValueError, struct.error):
                            pass
                        for k in range(2):
                            if not ((mask >> k) & 1) and k not in w_info:
                                continue
                            o = 1 + 16 * k
                            ms = struct.unpack_from("<I", st0, o + 12)[0] if len(st0) >= o + 16 else 0xFFFFFFFF
                            wi = w_info.get(k, {})
                            answering = ms < 5000
                            repeaters.append({
                                "id": k,
                                "online": answering,
                                "wireless": wi.get("wireless", False),
                                "serial": wi.get("serial", f"中继 #{k}"),
                                "board": wi.get("board", ""),
                                "state": wi.get("state", "relaying" if (answering and relaying) else ("standby" if answering else "offline")),
                                "hearsMainRssi": wi.get("hearsMainRssi", 0),
                                "heardRssi": wi.get("heardRssi", 0),
                                "lastAnswerSec": None if ms == 0xFFFFFFFF else round(ms / 1000.0, 1),
                            })
                    except (OSError, TimeoutError, ValueError, struct.error):
                        pass
                else:
                    try:
                        a1 = self.read(0x3D, b"\x00")
                        if len(a1) > 16:
                            following = bool(a1[1])
                            if len(a1) >= 21:
                                runtime_base = struct.unpack_from("<I", a1, 17)[0]
                                if runtime_base:
                                    main_base = f"{runtime_base:08X}"
                                    rep_id = int(a1[2])
                            main_rssi = -int(a1[16]) if a1[16] else 0
                    except (OSError, TimeoutError, ValueError):
                        pass
        except (OSError, TimeoutError, ValueError, struct.error):
            pass

        trackers = []
        for (slot, identity), counts in sorted(stats.items()):
            ms_since = int(counts[14]) if len(counts) > 14 else 999999
            online = ms_since < 5000
            rssi_d = -int(counts[10]) if len(counts) > 10 and counts[10] else 0
            rssi_t = -int(counts[11]) if len(counts) > 11 and counts[11] else 0
            hw_name = ""
            try:
                nr = self.read(0x35, bytes([slot]))
                if nr and nr[0] > 0:
                    nlen = min(int(nr[0]), 59, len(nr) - 1)
                    hw_name = nr[1:1 + nlen].decode("utf-8", errors="replace").strip()
            except (OSError, TimeoutError, ValueError):
                pass
            trackers.append({
                "slot": slot,
                "serial": identity.upper(),
                "radio_id": identity.upper(),
                "hw_name": hw_name,
                "name": f"{hw_name} ({identity[-8:].upper()})" if hw_name else f"槽位 S{slot} · {identity[-8:].upper()}",
                "online": online,
                "state": "wireless_online" if online else "disconnected",
                "battery": None,
                "charging": False,
                "rssi": f"{rssi_d} / {rssi_t}" if (rssi_d or rssi_t) else "—",
                "loss": None,
            })

        return {
            "role": "repeater" if role_val == 1 else "main",
            "online": True,
            "netBase": net_base,
            "mainBase": main_base,
            "repeaterId": rep_id if role_val == 1 else None,
            "relaying": relaying,
            "following": following,
            "mainRssi": main_rssi,
            "repeaters": repeaters,
            "trackers": trackers,
        }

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


def nonnegative(value):
    return value if isinstance(value, (int, float)) and value >= 0 else None


def topology_result(source, nodes, updated_at):
    # Keep the main's answering status authoritative. USB presence alone does
    # not mean the repeater has answered. Never mutate the cached HID snapshot.
    def serial_key(value):
        serial = (value or "").upper().removeprefix("OHDG-")
        return "" if serial.startswith("中继 #") or serial == "00000000" else serial

    def network_key(base, rep_id):
        base = (base or "").upper()
        if base and base != "00000000" and rep_id is not None:
            return base, int(rep_id)
        return None

    by_serial, by_network = {}, {}
    result = []
    for node in nodes:
        if node["role"] == "repeater":
            result.append(node)
            continue
        attached = [dict(rep) for rep in node.get("repeaters", [])]
        result.append({**node, "repeaters": attached})
        for rep in attached:
            serial = serial_key(rep.get("serial"))
            network = network_key(node.get("netBase"), rep.get("id"))
            if serial:
                by_serial[serial] = rep
            if network:
                by_network[network] = rep

    unique = []
    for node in result:
        if node["role"] == "repeater":
            match = by_serial.get(serial_key(node.get("serial")))
            if match is None:
                match = by_network.get(network_key(node.get("mainBase"), node.get("repeaterId")))
            if match is not None:
                match["usb_serial"] = node["serial"]
                match["usb_node"] = node
                continue
        unique.append(node)

    repeaters = [n for n in unique if n["role"] == "repeater"]
    repeaters.extend(rep for n in unique for rep in n.get("repeaters", []))
    return {
        "source": source, "nodes": unique, "updated_at": updated_at or datetime.now().strftime("%H:%M:%S"),
        "repeater_total": len(repeaters),
        "repeater_online": sum(bool(rep.get("online")) for rep in repeaters),
    }


# ---- Backend Controller & JS Bridge ----
class MonitorBridge:
    def __init__(self):
        self._lock = Lock()
        # Serialize HID handoffs separately so the collector can finish under _lock.
        self._hid_lock = Lock()
        self._optimizer = ChannelOptimizer(hid_backend=_get_hid_backend)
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
        self.custom_names = {}
        self._load_settings()
        self.data_interval_sec = self.interval_sec
        self.labels = {}
        self.series = {}
        self.rep_series = {}
        self.timeline = {}
        self._hid_topology = []
        self._hid_updated_at = None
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
                cn = data.get("custom_names")
                if isinstance(cn, dict):
                    self.custom_names = {str(k): str(v).strip() for k, v in cn.items() if str(v).strip()}
        except Exception:
            pass

    def _save_settings_locked(self):
        try:
            payload = {
                "interval_sec": self.interval_sec,
                "render_window_min": self.render_window_min,
                "theme": self.theme,
                "accent": self.accent,
                "custom_names": self.custom_names,
            }
            settings_file().write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
        except Exception:
            pass

    def _resolve_tracker_name(self, t_ser="", radio_id="", hw_name="", slot=-1, tel_name="", id_to_lhr=None, lh_names=None):
        id_to_lhr = id_to_lhr or {}
        lh_names = lh_names or {}
        rid_lo = (radio_id or "").strip().lower()
        t_ser_s = (t_ser or "").strip()
        lhr = t_ser_s if t_ser_s.upper().startswith("LHR-") else id_to_lhr.get(rid_lo, "")
        if not lhr and t_ser_s and len(t_ser_s) == 16:
            lhr = id_to_lhr.get(t_ser_s.lower(), "")
        short_id = (lhr or t_ser_s or radio_id or "")[-8:].upper()

        custom = ""
        for k in (lhr, t_ser_s, (radio_id or "").upper(), rid_lo):
            if k and self.custom_names.get(k):
                custom = self.custom_names[k]
                break
        if not custom and hw_name:
            custom = hw_name.strip()
        if not custom:
            for k in (lhr, t_ser_s, rid_lo):
                if k and lh_names.get(k):
                    custom = lh_names[k]
                    break
        if custom:
            disp = f"{custom} ({short_id})" if short_id else custom
            return disp, custom, lhr
        if tel_name:
            # Extract custom prefix if telemetry formatted as "左膝 (2C09D28C)"
            raw_tel = ""
            if " (" in tel_name and not tel_name.startswith(("追踪器", "手柄", "左手柄", "右手柄", "头显")):
                raw_tel = tel_name.split(" (", 1)[0].strip()
            return tel_name, raw_tel, lhr
        if lhr:
            return f"追踪器 · {lhr[-8:]}", "", lhr
        if t_ser_s:
            return f"追踪器 · {t_ser_s[-8:]}", "", lhr
        return f"槽位 S{slot if slot >= 0 else 0}", "", lhr

    def rename_tracker(self, serial="", new_name="", rx_serial="", slot=-1, radio_id=""):
        name_clean = str(new_name or "").strip()
        id_to_lhr, _ = _load_lh_name_maps()
        ser_s = str(serial or "").strip()
        rid_s = str(radio_id or "").strip()
        lhr = ser_s if ser_s.upper().startswith("LHR-") else id_to_lhr.get(rid_s.lower(), "")
        if not lhr and len(ser_s) == 16:
            lhr = id_to_lhr.get(ser_s.lower(), "")

        keys = [k for k in (lhr, ser_s, rid_s.upper()) if k]
        if not keys:
            return {"ok": False, "error": "缺少追踪器序列号"}

        with self._lock:
            for k in keys:
                if name_clean:
                    self.custom_names[k] = name_clean
                else:
                    self.custom_names.pop(k, None)
            self._save_settings_locked()
            # Update cached USB topology immediately
            for node in self._hid_topology:
                for trk in node.get("trackers") or []:
                    t_keys = {trk.get("serial") or "", trk.get("radio_id") or "", trk.get("lhr_serial") or ""}
                    if t_keys & set(keys):
                        trk["hw_name"] = name_clean

        synced_lh = _save_lh_tracker_name(lhr, name_clean) if lhr else False
        synced_dongle = False
        try:
            slot_i = int(slot)
        except (TypeError, ValueError):
            slot_i = -1
        if rx_serial and slot_i >= 0 and not self._optimizer.get_state().get("running"):
            with self._hid_lock:
                try:
                    hid_backend = _get_hid_backend()
                    for d in hid_backend.enumerate(0x6767, 0x0727):
                        if (d.get("interface_number") == 0
                                and d.get("serial_number") == rx_serial
                                and (d.get("product_string") or "").startswith("Doorman ")):
                            rec = Receiver(d, hid_backend)
                            try:
                                raw = _truncate_utf8(name_clean, 43)
                                rec.read(0x34, bytes([slot_i, len(raw)]) + raw)
                                synced_dongle = True
                            finally:
                                rec.close()
                            break
                except Exception:
                    pass
        return {"ok": True, "synced_lh": synced_lh, "synced_dongle": synced_dongle, "state": self.get_state()}

    def shutdown(self):
        self._app_stop.set()
        if self._rec_stop:
            self._rec_stop.set()
        with self._hid_lock:
            if self._optimizer.get_state().get("running"):
                self._optimizer.stop()

    def optimizer_state(self):
        return {**self._optimizer.get_state(), "modes": MODES}

    def optimizer_config(self, action):
        """Accept only paths selected in the native picker, never an arbitrary JS path."""
        opt = self._optimizer
        try:
            if opt.get_state()["running"]:
                raise RuntimeError("请先等待当前任务结束")
            if action in ("choose", "folder"):
                import webview
                folder = action == "folder"
                picked = self._window.create_file_dialog(
                    webview.FileDialog.FOLDER if folder else webview.FileDialog.OPEN,
                    directory=str(opt.config.parent if opt.config.parent.is_dir() else Path.home()),
                    allow_multiple=False,
                    file_types=() if folder else ("OpenHouse settings (*.json)",),
                )
                if not picked:
                    return {"ok": False, "cancelled": True}
                path = Path(picked if isinstance(picked, str) else picked[0])
                if folder:
                    if not path.is_dir():
                        raise ValueError("请选择有效的驱动配置目录")
                    path = path / "settings.json"
                elif not path.is_file():
                    raise FileNotFoundError("请选择已有的 settings.json。新建时请选择目录。")
                opt.select_config(path)
            elif action == "default":
                opt.select_config()
            elif action == "create":
                opt.prepare_config(create=True)
            else:
                raise ValueError("未知配置操作")
            return {"ok": True, "state": self.optimizer_state()}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def optimizer_list_receivers(self):
        try:
            with self._hid_lock:
                connected, _, slots, dongles, _ = self._telemetry.topology_snapshot()
                errors = []
                if connected and (dongles or any(slot.get("kind") == "openhouse" for slot in slots)):
                    nodes = {d["serial"]: d for d in dongles if d.get("serial")}
                    for slot in slots:
                        if slot.get("kind") == "openhouse" and slot.get("serial"):
                            serial = slot["serial"].removesuffix(f"/{slot.get('slot')}")
                            nodes.setdefault(serial, {"serial": serial})
                elif (state := self._optimizer.get_state())["running"]:
                    nodes = state["receivers"]
                elif self.recording:
                    with self._lock:
                        nodes = {d["serial"]: d for d in self._hid_topology}
                else:
                    nodes = {}
                    backend = _get_hid_backend()
                    for info in backend.enumerate(0x6767, 0x0727):
                        serial = info.get("serial_number")
                        if (not serial or info.get("interface_number") != 0
                                or not (info.get("product_string") or "").startswith("Doorman ")):
                            continue
                        try:
                            radio = OptDongle(info, backend)
                            try:
                                nodes[serial] = {"role": radio.role()}
                            finally:
                                radio.close()
                        except Exception as exc:
                            errors.append(f"{serial}: {exc}")
            receivers = [
                {"serial": serial, "name": d.get("name") or d.get("label") or f"接收器 · {serial[-8:]}",
                 "online": d.get("online", True), "role": 0}
                for serial, d in sorted(nodes.items()) if d.get("role") in (None, 0, "0", "main")
            ]
            return {"receivers": receivers, "error": "；".join(errors)}
        except Exception as exc:
            return {"receivers": [], "error": str(exc)}

    def optimizer_estimate(self, mode="standard", target_serial="all"):
        state = self._optimizer.get_state()
        config = dict(config_path=state["settings_path"], config_default=state["settings_default"],
                      config_missing=False, config_error="")
        try:
            config["config_missing"] = not self._optimizer.prepare_config(confirmed_path=config["config_path"])
        except Exception as exc:
            config["config_error"] = str(exc)
        count = 1
        if target_serial == "all":
            listing = self.optimizer_list_receivers()
            count = len(listing["receivers"])
            if listing["error"] or not count:
                return {
                    "error": listing["error"] or "未检测到主接收器",
                    "target_count": count,
                    **config,
                }
        return {
            **estimate_duration(mode, count),
            "target_serial": target_serial,
            "target_count": count,
            **config,
        }

    def _launch_optimizer(self, action, **kwargs):
        try:
            with self._hid_lock:
                if self.recording:
                    self.stop()
                    if self.recording:
                        raise RuntimeError("正在停止丢包记录，请稍后重试")
                if self._app_stop.is_set():
                    raise RuntimeError("应用正在关闭")
                action(**kwargs)
                return {"ok": True, "state": self._optimizer.get_state()}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def optimizer_start(self, mode="standard", target_serial="all", confirmed_path=None):
        return self._launch_optimizer(self._optimizer.start, mode=mode, target_serial=target_serial,
                                      confirmed_path=confirmed_path)

    def optimizer_stop(self):
        if not self._optimizer.stop():
            return {"ok": False, "error": "当前没有可停止的任务"}
        return {"ok": True, "state": self._optimizer.get_state()}

    def optimizer_rf_scan(self, target_serial="all", rounds=12):
        try:
            rounds = int(rounds)
        except (TypeError, ValueError, OverflowError) as exc:
            return {"ok": False, "error": str(exc)}
        return self._launch_optimizer(self._optimizer.run_rf_scan, target_serial=target_serial, rounds=rounds)

    def optimizer_restore(self):
        return self._launch_optimizer(self._optimizer.restore_previous)

    def optimizer_discard_recovery(self):
        try:
            self._optimizer.discard_recovery()
            return {"ok": True, "state": self._optimizer.get_state()}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def optimizer_export(self, fmt="json"):
        try:
            return {"ok": True, "path": self._optimizer.export_report(fmt=fmt)}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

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
        with self._hid_lock, self._lock:
            if self._optimizer.get_state().get("running"):
                self.status_text = "信道优化运行中，请先等待完成或停止优化"
                return self._build_state_locked()
            if self.recording:
                return self._build_state_locked()
            self.data_interval_sec = self.interval_sec
            self.labels.clear()
            self.series.clear()
            self.rep_series.clear()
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
            self.rep_series.clear()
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
        previous_rep = {}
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
                rep_entries = {}
                labels = {}
                stamp = datetime.now().astimezone()
                enumeration = {
                    d["serial_number"]: d for d in hid_backend.enumerate(0x6767, 0x0727)
                    if d.get("interface_number") == 0
                    and d.get("serial_number")
                    and (d.get("product_string") or "").startswith("Doorman ")
                }
                for serial in receivers.keys() - enumeration.keys():
                    receivers.pop(serial)[0].close()
                current = {}
                current_rep = {}
                hid_topo = []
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
                        rep_stats = receiver.repeater_snapshot(count)
                        tinfo = receiver.topology_info(count, stats)
                        tinfo["serial"] = serial
                        tinfo["label"] = f"接收器 · {serial[-8:]}" if tinfo["role"] == "main" else f"中继接收器 · {serial[-8:]}"
                        tinfo["board"] = info.get("product_string") or "Doorman"
                        hid_topo.append(tinfo)
                        errors += faults
                    except OSError:
                        errors += 1
                        continue
                    total_polls = total_ok = total_direct = 0
                    rep_total_polls = rep_total_ok = rep_total_direct = rep_total_rel = rep_total_tak = 0
                    for (slot, identity), counts in stats.items():
                        key = (serial, slot, identity)
                        labels[key] = f"槽位 S{slot} · {identity[-8:].upper()} · {serial[-8:]}"
                        current[key] = counts
                        if slot in rep_stats:
                            current_rep[key] = rep_stats[slot]
                        if key in previous:
                            delta = compare_counts(previous[key], counts)
                            if delta:
                                polls, resp_ok, direct_fail = delta
                                rssi_d = -int(counts[10]) if counts[10] else 0
                                rssi_t = -int(counts[11]) if counts[11] else 0
                                entries[key] = Sample(index, stamp, polls, resp_ok, direct_fail, rssi_d, rssi_t)
                                total_polls += polls
                                total_ok += resp_ok
                                total_direct += direct_fail
                                if key in previous_rep and key in current_rep:
                                    p_rel, p_tak, _ = previous_rep[key]
                                    c_rel, c_tak, c_rssi = current_rep[key]
                                    d_rel = (c_rel - p_rel) & 0xffffffff
                                    d_tak = (c_tak - p_tak) & 0xffffffff
                                    if d_rel <= 100_000 and d_tak <= 100_000:
                                        d_rel = min(d_rel, polls)
                                        d_tak = min(d_tak, resp_ok)
                                        rep_entries[key] = RepeaterSample(
                                            index, stamp, polls, resp_ok, direct_fail, d_rel, d_tak, -c_rssi if c_rssi else 0
                                        )
                                        rep_total_polls += polls
                                        rep_total_ok += resp_ok
                                        rep_total_direct += direct_fail
                                        rep_total_rel += d_rel
                                        rep_total_tak += d_tak
                    if total_polls and not faults and serial in previous_receivers:
                        if set(stats) == previous_receivers[serial]:
                            entries[rkey] = Sample(index, stamp, total_polls, total_ok, total_direct)
                            if rep_total_polls:
                                rep_entries[rkey] = RepeaterSample(
                                    index, stamp, rep_total_polls, rep_total_ok, rep_total_direct,
                                    rep_total_rel, rep_total_tak
                                )
                    if not faults:
                        current[rkey] = set(stats)
                previous_receivers = {k[0]: v for k, v in current.items() if len(k) == 1}
                previous = {k: v for k, v in current.items() if len(k) != 1}
                previous_rep = current_rep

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
                        self._hid_topology = hid_topo
                        self._hid_updated_at = datetime.now().strftime("%H:%M:%S")
                        self.timeline[index] = stamp
                        self.labels.update(labels)
                        for k, pt in entries.items():
                            self.series.setdefault(k, {})[index] = pt
                        for k, pt in rep_entries.items():
                            self.rep_series.setdefault(k, {})[index] = pt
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
                    previous_rep = {}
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
                has_data = bool(self.series or self.bat_series or self.track_series or self.rep_series)
                saved = self._save_history_locked() if has_data else None
                self.last_saved = saved
                span = f"{self.first:%H:%M:%S} – {self.last:%H:%M:%S}" if self.last else "无样本"
                note = " · 已自动存入历史记录" if saved else ""
                self.status_text = error_text or f"已停止 · {span} · 共 {len(self.timeline)} 轮{note}"

    def _receiver_keys_locked(self):
        keys = sorted(self.labels, key=lambda k: (k[0], 0 if len(k) == 1 else 1, k[1] if len(k) > 1 else -1))
        return [k for k in keys if len(k) == 1]

    def _save_history_locked(self):
        if not self.timeline or (not self.series and not self.bat_series and not self.track_series and not self.rep_series):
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

            rep_recv_pts = [p for rk in rkeys for p in self.rep_series.get(rk, {}).values()]
            if not rep_recv_pts:
                rep_recv_pts = [p for d in self.rep_series.values() for p in d.values()]
            rep_st = summarize_repeater(rep_recv_pts)
            avg_rep_share = round(rep_st[0].share, 3) if rep_st else None

            trk_pts = [p for d in self.track_series.values() for p in d.values()]
            avg_track_pct = round(sum(p.track_pct for p in trk_pts) / len(trk_pts), 2) if trk_pts else None
            total_lost_events = sum(p.lost_events for p in trk_pts) if trk_pts else 0

            payload = {
                "version": 3,
                "started_at": started.isoformat(timespec="seconds"),
                "ended_at": ended.isoformat(timespec="seconds"),
                "duration_sec": round(duration, 1),
                "interval_sec": self.data_interval_sec,
                "rounds": len(self.timeline),
                "usb_errors": self.tot_errors,
                "receiver_count": len(rkeys) or self.receiver_count,
                "avg_loss": avg_loss,
                "peak_loss": peak_loss,
                "avg_rep_share": avg_rep_share,
                "avg_rep_saved": round(rep_st[0].saved_pp, 3) if rep_st else None,
                "battery_devices": len(self.bat_meta),
                "track_devices": len(self.track_meta),
                "avg_track_pct": avg_track_pct,
                "total_lost_events": total_lost_events,
                "timeline": {str(r): t.isoformat(timespec="seconds") for r, t in sorted(self.timeline.items())},
                "labels": {key_to_str(k): v for k, v in self.labels.items()},
                "series": {
                    key_to_str(k): [
                        [p.round, p.timestamp.isoformat(timespec="seconds"), p.polls, p.lost, p.rssi_dongle, p.rssi_tracker,
                         p.resp_ok, p.direct_fail]
                        for _, p in sorted(d.items())
                    ]
                    for k, d in self.series.items()
                },
                "rep_series": {
                    key_to_str(k): [
                        [p.round, p.timestamp.isoformat(timespec="seconds"), p.polls, p.lost,
                         p.relayed, p.taken, p.rssi_repeater, p.resp_ok, p.direct_fail]
                        for _, p in sorted(d.items())
                    ]
                    for k, d in self.rep_series.items()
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

        # Repeater recovery summary (mirrors Packet Loss structure)
        rep_keys = [k for k in keys if k in self.rep_series]
        rep_rkeys = [k for k in rep_keys if len(k) == 1]
        rep_picker = []
        if rep_rkeys:
            rep_picker.append({"key": "__ALL__", "label": "★ 全部接收器中继补包对比（按接收器分色）"})
        for k in rep_keys:
            rep_picker.append({"key": key_to_str(k), "label": self.labels[k]})

        rep_rows = []
        rep_series_map = {}
        rep_receiver_series = []
        for k in rep_keys:
            kstr = key_to_str(k)
            pts_sorted = [p for _, p in sorted(self.rep_series.get(k, {}).items())]
            rst = summarize_repeater(pts_sorted)
            col = rmap.get((k[0],), SERIES_COLORS[0])
            total, high, latest = rst or (None, None, None)
            rep_rows.append({
                "key": kstr, "label": self.labels[k], "is_receiver": len(k) == 1,
                "direct_fail": total.direct_fail_pct if total else None,
                "loss_actual": total.loss if total else None,
                "saved_pp": total.saved_pp if total else None,
                "taken_share": total.taken_share if total else None,
                "share": total.share if total else None,
                "live_saved": latest.saved_pp if latest else None,
                "live_time": latest.timestamp.strftime("%H:%M:%S") if latest else None,
                "high_saved": high.saved_pp if high else None,
                "high_time": high.timestamp.strftime("%H:%M:%S") if high else None,
                "total_polls": total.polls if total else 0,
                "total_resp_ok": total.resp_ok if total else 0,
                "total_direct_fail": total.direct_fail if total else 0,
                "total_lost": total.lost if total else 0,
                "total_relayed": total.relayed if total else 0,
                "total_taken": total.taken if total else 0,
                "rssi": str(latest.rssi_repeater) if latest and latest.rssi_repeater else "—",
                "count": len(pts_sorted),
            })
            if not total:
                continue
            chart_pts = [
                {"r": p.round, "direct_fail": round(p.direct_fail_pct, 3),
                 "loss": round(p.loss, 3), "saved_pp": round(p.saved_pp, 3),
                 "taken_share": round(p.taken_share, 3), "share": round(p.share, 3),
                 "polls": p.polls, "resp_ok": p.resp_ok, "direct_fail_cnt": p.direct_fail,
                 "lost": p.lost, "relayed": p.relayed, "taken": p.taken, "rssi": p.rssi_repeater}
                for p in pts_sorted if p.polls > 0 and in_window(p.round)
            ]
            if chart_pts:
                ser_obj = {
                    "key": kstr, "label": self.labels[k], "color": col,
                    "saved_pp": total.saved_pp, "pts": chart_pts,
                }
                rep_series_map[kstr] = ser_obj
                if len(k) == 1:
                    rep_receiver_series.append(ser_obj)

        all_rep_pts = [p for rk in rep_rkeys for p in self.rep_series.get(rk, {}).values()]
        all_rep_st = summarize_repeater(all_rep_pts)
        rep_all_kpi = None
        if all_rep_st:
            total, high, _ = all_rep_st
            rep_all_kpi = {
                "receivers": len(rep_rkeys), "direct_fail": total.direct_fail_pct,
                "loss_actual": total.loss, "saved_pp": total.saved_pp, "taken_share": total.taken_share,
                "points": len(all_rep_pts), "total_polls": total.polls,
                "total_relayed": total.relayed, "total_taken": total.taken,
                "high_saved": high.saved_pp, "high_time": high.timestamp.strftime("%H:%M:%S"),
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
            "has_data": bool(self.series or self.bat_series or self.track_series or self.rep_series),
            "last_saved": self.last_saved,
            "timeline": [[r, t.strftime("%H:%M:%S")] for r, t in sorted(self.timeline.items()) if in_window(r)],
            "topology": self._build_topology_locked(),
            "loss_picker": loss_picker,
            "loss_rows": loss_rows,
            "loss_series_map": loss_series_map,
            "loss_receiver_series": loss_receiver_series,
            "loss_all_kpi": loss_all_kpi,
            "rep_picker": rep_picker,
            "rep_rows": rep_rows,
            "rep_series_map": rep_series_map,
            "rep_receiver_series": rep_receiver_series,
            "rep_all_kpi": rep_all_kpi,
            "bat_rows": bat_rows,
            "bat_series": bat_series_out,
            "bat_kpi": bat_kpi,
            "trk_rows": trk_rows,
            "trk_series": trk_series_out,
            "trk_kpi": trk_kpi,
        }

    def _build_topology_locked(self):
        id_to_lhr, lh_names = _load_lh_name_maps()
        tel_ok, devs, rx_list, dg_list, updated_at = self._telemetry.topology_snapshot()
        if tel_ok and (dg_list or rx_list):
            # Group receiver slots by receiver serial
            by_rx = {}
            for r in rx_list:
                ser = r.get("serial") or ""
                if not ser:
                    continue
                slot = int(r.get("slot", -1))
                if r.get("kind") == "openhouse" and slot >= 0:
                    ser = ser.removesuffix(f"/{slot}")
                by_rx.setdefault(ser, []).append(r)

            dg_map = {g.get("serial", ""): g for g in dg_list if g.get("serial")}
            all_serials = sorted(set(by_rx.keys()) | set(dg_map.keys()))
            nodes = []
            for ser in all_serials:
                g = dg_map.get(ser, {})
                role = g.get("role") or "main"
                slots = sorted(by_rx.get(ser, []), key=lambda x: int(x.get("slot", -1)))
                trackers = []
                for s in slots:
                    t_ser = s.get("connected") or ""
                    if not t_ser and not s.get("paired", False):
                        continue
                    d_info = devs.get(t_ser, {})
                    rssi = s.get("rssi")
                    rssi_str = f"{rssi[0]} / {rssi[1]}" if isinstance(rssi, list) and len(rssi) >= 2 and (rssi[0] or rssi[1]) else "—"
                    linked = bool(s.get("linked", False))
                    slot_i = int(s.get("slot", -1))
                    disp_name, custom_raw, lhr_ser = self._resolve_tracker_name(
                        t_ser=t_ser,
                        hw_name=str(s.get("name") or ""),
                        slot=slot_i,
                        tel_name=str(d_info.get("name") or ""),
                        id_to_lhr=id_to_lhr,
                        lh_names=lh_names,
                    )
                    trackers.append({
                        "slot": slot_i,
                        "serial": lhr_ser or t_ser,
                        "lhr_serial": lhr_ser,
                        "radio_id": "",
                        "custom_name": custom_raw,
                        "name": disp_name,
                        "online": linked,
                        "state": (d_info.get("state") or "wireless_online") if linked else "disconnected",
                        "battery": d_info.get("battery"),
                        "charging": bool(d_info.get("charging", False)),
                        "rssi": rssi_str,
                        "loss": nonnegative(s.get("loss")),
                    })

                reps = []
                for rep in (g.get("repeaters") or []):
                    ans = bool(rep.get("answering", False))
                    st = rep.get("state") or ("relaying" if (ans and g.get("relaying")) else ("standby" if ans else "offline"))
                    reps.append({
                        "id": int(rep.get("id", 0)),
                        "online": ans,
                        "wireless": bool(rep.get("wireless", False)),
                        "serial": rep.get("serial") or f"中继 #{rep.get('id', 0)}",
                        "board": rep.get("board") or "",
                        "state": st,
                        "hearsMainRssi": int(rep.get("hearsMainRssi") or 0),
                        "heardRssi": int(rep.get("heardRssi") or 0),
                        "lastAnswerSec": nonnegative(rep.get("lastAnswer")),
                    })

                nodes.append({
                    "serial": ser,
                    "label": f"接收器 · {ser[-8:]}" if role == "main" else f"中继接收器 · {ser[-8:]}",
                    "role": role,
                    "online": True,
                    "board": g.get("board") or (slots[0].get("kind") if slots else "Doorman"),
                    "netBase": g.get("netBase") or "",
                    "mainBase": g.get("mainBase") or "",
                    "mainSerial": g.get("main") or "",
                    "repeaterId": g.get("repeaterId"),
                    "relaying": bool(g.get("relaying", False)),
                    "following": bool(g.get("following", False)),
                    "mainRssi": int(g.get("mainRssi") or 0),
                    "state": g.get("state") or "",
                    "repeaters": reps,
                    "trackers": trackers,
                })
            return topology_result("telemetry", nodes, updated_at)

        usb_nodes = []
        for node in self._hid_topology:
            n_copy = dict(node)
            trks = []
            for t in (node.get("trackers") or []):
                t_copy = dict(t)
                disp_name, custom_raw, lhr_ser = self._resolve_tracker_name(
                    t_ser=t_copy.get("serial") or "",
                    radio_id=t_copy.get("radio_id") or t_copy.get("serial") or "",
                    hw_name=t_copy.get("hw_name") or "",
                    slot=int(t_copy.get("slot", -1)),
                    id_to_lhr=id_to_lhr,
                    lh_names=lh_names,
                )
                t_copy["name"] = disp_name
                t_copy["custom_name"] = custom_raw
                t_copy["lhr_serial"] = lhr_ser
                trks.append(t_copy)
            n_copy["trackers"] = trks
            usb_nodes.append(n_copy)
        return topology_result("usb", usb_nodes, self._hid_updated_at)

    def scan_topology(self):
        """Manually scan plugged USB Doorman receivers when SteamVR telemetry isn't connected."""
        with self._hid_lock:
            if self._optimizer.get_state().get("running"):
                return self.get_state()
            return self._scan_topology()

    def _scan_topology(self):
        with self._lock:
            if self.recording:
                return self._build_state_locked()
        try:
            hid_backend = _get_hid_backend()
        except Exception:
            return self.get_state()
        nodes = []
        enum = {
            d["serial_number"]: d for d in hid_backend.enumerate(0x6767, 0x0727)
            if d.get("interface_number") == 0
            and d.get("serial_number")
            and (d.get("product_string") or "").startswith("Doorman ")
        }
        for serial, info in sorted(enum.items()):
            rec = None
            try:
                rec = Receiver(info, hid_backend)
                app_info = rec.read(0x01)
                count = app_info[60] if len(app_info) > 60 else 0
                count = count if 1 <= count <= 16 else 8
                stats, _ = rec.snapshot(count)
                tinfo = rec.topology_info(count, stats)
                tinfo["serial"] = serial
                tinfo["label"] = f"接收器 · {serial[-8:]}" if tinfo["role"] == "main" else f"中继接收器 · {serial[-8:]}"
                tinfo["board"] = info.get("product_string") or "Doorman"
                nodes.append(tinfo)
            except Exception:
                continue
            finally:
                if rec:
                    try:
                        rec.close()
                    except Exception:
                        pass
        with self._lock:
            self._hid_topology = nodes
            self._hid_updated_at = datetime.now().strftime("%H:%M:%S")
            return self._build_state_locked()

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
                "avg_rep_saved": data.get("avg_rep_saved"),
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
                                       *history_counts(it, 6), int(it[4]) if len(it) > 4 else 0,
                                       int(it[5]) if len(it) > 5 else 0)
                    for it in rows
                }
            self.rep_series = {}
            for k_str, rows in (data.get("rep_series") or {}).items():
                key = str_to_key(k_str)
                self.rep_series[key] = {
                    int(it[0]): RepeaterSample(int(it[0]), datetime.fromisoformat(it[1]),
                                               *history_counts(it, 7), int(it[4]),
                                               int(it[5]) if len(it) > 5 else 0,
                                               int(it[6]) if len(it) > 6 else 0)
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
            if tab == "repeater" and self.rep_series:
                default_name = f"PorkBelly-Repeater-{stamp:%Y%m%d-%H%M%S}.csv"
                mode = "repeater"
            elif tab == "tracking" and self.track_series:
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
                if mode == "repeater":
                    writer.writerow(["设备", "接收器序列号", "轮次", "时间", "轮询数", "中继转发数", "采用数", "转发占比(%)", "直收失败率(%)", "实得丢包(%)", "中继信号(dBm)",
                                     "成功应答数", "直收失败数", "实得丢包数", "净挽回(百分点)", "采用占比(%)"])
                    for key in sorted(self.labels, key=lambda k: (k[0], 0 if len(k) == 1 else 1, k[1] if len(k) > 1 else -1)):
                        pts = self.rep_series.get(key, {})
                        for idx, s in sorted(pts.items()):
                            writer.writerow([
                                self.labels[key], key[0], idx, s.timestamp.isoformat(timespec="seconds"),
                                s.polls, s.relayed, s.taken, f"{s.share:.4f}",
                                f"{s.direct_fail_pct:.4f}", f"{s.loss:.4f}", s.rssi_repeater or "",
                                s.resp_ok, s.direct_fail, s.lost, f"{s.saved_pp:.4f}", f"{s.taken_share:.4f}"
                            ])
                elif mode == "tracking":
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
        bridge.scan_topology,
        bridge.rename_tracker,
        bridge.optimizer_state,
        bridge.optimizer_config,
        bridge.optimizer_list_receivers,
        bridge.optimizer_estimate,
        bridge.optimizer_start,
        bridge.optimizer_stop,
        bridge.optimizer_rf_scan,
        bridge.optimizer_restore,
        bridge.optimizer_discard_recovery,
        bridge.optimizer_export,
    )
    ico = ui_icon_path()
    try:
        webview.start(gui="edgechromium", icon=str(ico) if ico.is_file() else None)
    finally:
        bridge.shutdown()


if __name__ == "__main__":
    main()
