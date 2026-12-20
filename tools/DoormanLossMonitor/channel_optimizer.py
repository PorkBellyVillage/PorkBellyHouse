"""RAM-only Doorman channel trials. Loss and score units are percentage points.

start() and run_rf_scan() launch workers. run_rf_scan_only() runs synchronously.
A pending recovery takes precedence over undoing the last successful run.
"""
import copy
import csv
import json
import math
import os
import statistics
import struct
import tempfile
import threading
import time
from collections import defaultdict
from contextlib import ExitStack, contextmanager
from itertools import islice
from pathlib import Path

if __package__:
    from . import multi_receiver_coop as coop
else:
    import multi_receiver_coop as coop

PRODUCT_PREFIX = "Doorman "
AUTO = 0xFFFF
FREQ = tuple(range(2404, 2480, 5))
SETTLE = 5
GAP = .7
INTERVAL = 2


def _mode(label, baseline, rounds, candidates, seconds, attempts, validation, pattern):
    return dict(label=label, baseline=baseline, rounds=rounds, candidates=candidates,
                seconds=seconds, attempts=attempts, validation=validation, pattern=pattern)


MODES = {
    "quick": _mode("快速优化", 14, 12, 4, 18, 2, 20, "AB"),
    "standard": _mode("标准优化", 30, 20, 6, 30, 5, 30, "AB"),
    "deep": _mode("深度优化", 30, 28, 8, 30, 8, 60, "ABBA"),
}


def _scan_time(rounds, count):
    # Two synchronous HID requests per sweep, then a gap between rounds.
    return rounds * count * .2 + (rounds - 1) * GAP


def estimate_duration(mode, receiver_count):
    """Planning range for a healthy run, excluding USB retries and cancellation.

    Budget 200 ms per sweep, 90% of candidate time and 60% of local search.
    Lower bound assumes deduplication to one rejected trial, no validation.
    """
    m = MODES[mode]
    n = max(1, int(receiver_count))
    trial = SETTLE + m["seconds"]
    phases = dict(discovery=.2 * n, baseline=m["baseline"], scan=_scan_time(m["rounds"], n),
                  candidates=trial * m["candidates"], local=trial * m["attempts"],
                  validation=(SETTLE + m["validation"]) * len(m["pattern"]))
    total = sum(phases.values())
    low = phases["discovery"] + phases["baseline"] + phases["scan"] + SETTLE + 10
    typical = total - .4 * phases["local"] - .1 * phases["candidates"]
    return dict(mode=mode, mode_label=m["label"], receiver_count=n, min_sec=math.ceil(low),
                max_sec=math.ceil(total), est_sec=round(typical), phases=phases,
                label=f'{m["label"]} · 约 {typical / 60:.1f} 分钟')


def settings_path():
    if os.name == "nt":
        base = os.environ.get("APPDATA") or Path.home() / "AppData/Roaming"
    else:
        base = os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config"
    return Path(base) / "lh/settings.json"


def _load(path):
    def invalid_number(token):
        raise ValueError(f"Invalid JSON number: {token}")
    data = json.loads(path.read_text(encoding="utf-8-sig"), parse_constant=invalid_number)
    if not isinstance(data, dict):
        raise ValueError(f"Invalid JSON object in {path}")
    return data


def _atomic(path, obj, *, create_only=False, before_replace=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    # The driver also uses settings.json.tmp. Never share its staging file.
    out = tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent,
                                      prefix=path.name + ".", suffix=".tmp", delete=False)
    tmp = Path(out.name)
    try:
        with out:
            json.dump(obj, out, ensure_ascii=False, allow_nan=False, indent=2)
            out.write("\n")
            out.flush()
            os.fsync(out.fileno())
        if not create_only:
            if before_replace:
                before_replace()
            os.replace(tmp, path)
        elif os.name == "nt":
            os.rename(tmp, path)  # Windows rename fails if the driver got there first.
        else:
            os.link(tmp, path)
            tmp.unlink()
    except BaseException:
        tmp.unlink(missing_ok=True)
        raise


def _settings(path, require_exists=False):
    try:
        doc = _load(path)
    except FileNotFoundError:
        if require_exists:
            raise FileNotFoundError(f"配置文件已消失，已停止写入：{path}") from None
        doc = {}
    except ValueError as exc:
        raise ValueError(f"配置文件不是有效的 JSON 对象，原文件未修改：{path}（{exc}）") from exc
    policy = doc.get("doormanChannels", {})
    if not isinstance(policy, dict) or not isinstance(policy.get("dongles", {}), dict):
        raise ValueError(f"本地配置文件格式异常（{path}）：doormanChannels 结构无效")
    return doc, policy


@contextmanager
def settings_lock(path):
    """Use the same short-lived exclusive settings.json.lock as XJBHouse."""
    lock = str(path) + ".lock"
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        open_file = kernel.CreateFileW
        open_file.argtypes = (wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, wintypes.LPVOID,
                              wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE)
        open_file.restype = wintypes.HANDLE
        kernel.CloseHandle.argtypes = (wintypes.HANDLE,)
        for attempt in range(41):
            handle = open_file(lock, 0xC0000000, 0, None, 4, 0x80, None)  # OPEN_ALWAYS, no sharing
            if handle != wintypes.HANDLE(-1).value:
                break
            error = ctypes.get_last_error()
            if error != 32 or attempt == 40:
                raise OSError(f"无法锁定配置文件 {path}：{ctypes.WinError(error)}")
            time.sleep(.05)
        try:
            yield
        finally:
            kernel.CloseHandle(handle)
    else:
        import fcntl
        with open(lock, "a+b") as stream:
            fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
            yield


def check_settings_file(path, *, create=False):
    """A preview never writes. First use publishes a complete empty JSON object."""
    path = Path(path)
    if path.is_symlink() or path.is_dir():
        raise ValueError(f"请选择实际的 settings.json 文件：{path}")
    if not path.exists():
        if not create:
            return False
        try:
            _atomic(path, {}, create_only=True)
        except FileExistsError:
            pass  # Another writer created it. Validate their file, never replace it.
        except OSError as exc:
            raise OSError(f"无法创建配置文件：{path}（{exc}）") from exc
    _settings(path, require_exists=True)
    if not os.access(path, os.W_OK) or not os.access(path.parent, os.W_OK):
        raise PermissionError(f"配置文件或目录只读：{path}")
    if create:
        # The final save needs a writable directory as well as file access.
        try:
            with path.open("r+b"), tempfile.NamedTemporaryFile(dir=path.parent):
                pass
        except OSError as exc:
            raise PermissionError(f"配置文件或目录无法写入：{path}（{exc}）") from exc
    return True


def _channels(mask):
    return [f for i, f in enumerate(FREQ) if mask & (1 << i)]


def _mask(indices):
    return sum(1 << i for i in set(indices))


def _allowed(policy):
    blacklist = policy.get("blacklist")
    if not isinstance(blacklist, list):
        return AUTO
    return AUTO ^ _mask(FREQ.index(f) for f in blacklist if type(f) is int and f in FREQ)


def _save(path, targets, entries, expected=None, require_exists=False):
    if not require_exists:
        path.parent.mkdir(parents=True, exist_ok=True)
    with settings_lock(path):
        _merge_settings(path, targets, entries, expected, require_exists)


def _merge_settings(path, targets, entries, expected, require_exists):
    # Merge into the latest document, including on restore of a previous blacklist.
    try:
        doc, policy = _settings(path, require_exists=require_exists)
        original = copy.deepcopy(doc)
        if expected is not None and policy != expected:
            raise RuntimeError("优化期间本地配置文件被其他程序修改，已中止写入以防覆盖")
        rules = policy.get("dongles", {})
        for serial in targets:
            if serial in entries:
                rules[serial] = entries[serial]
            else:
                rules.pop(serial, None)
        if rules:
            policy["dongles"] = rules
        else:
            policy.pop("dongles", None)
        if policy:
            doc["doormanChannels"] = policy
        else:
            doc.pop("doormanChannels", None)
        if not doc and not path.exists() and not require_exists:
            return
        # Older drivers do not take the lock. Recheck just before replacing the file.
        def unchanged():
            if _settings(path, require_exists=require_exists)[0] != original:
                raise RuntimeError("保存期间配置文件已变化，已取消写入")

        _atomic(path, doc, before_replace=unchanged)
    except (OSError, ValueError, RuntimeError) as exc:
        if str(path) in str(exc):
            raise
        raise RuntimeError(f"写入本地配置文件失败（{path}）：{exc}") from exc


def _backend():
    if __package__:
        from .doorman_loss_monitor import _get_hid_backend
    else:
        from doorman_loss_monitor import _get_hid_backend
    return _get_hid_backend()


class OptDongle:
    def __init__(self, info, hid_backend, timeout=.5, scan_timeout=1.5):
        self.serial = info["serial_number"]
        self.timeout, self.scan_timeout = timeout, scan_timeout
        self.sequence = 0xC0
        self.handle = hid_backend.device()
        self.handle.open_path(info["path"])

    def close(self):
        self.handle.close()

    def read(self, cmd, payload=b"", size=1, timeout=None):
        self.sequence = 0x80 | ((self.sequence + 1) & 127)
        header = bytes([cmd, self.sequence])
        if self.handle.write((b"\0" + header + payload).ljust(65, b"\0")) <= 0:
            raise OSError(f"{self.serial}: HID write failed")
        end = time.monotonic() + (self.timeout if timeout is None else timeout)
        while time.monotonic() < end:
            reply = bytes(self.handle.read(64, 45))
            if len(reply) >= 3 and reply[:2] == header:
                if reply[2]:
                    raise OSError(reply[2], f"{self.serial}: 0x{cmd:02X} status {reply[2]}")
                if len(reply) < size + 3:
                    raise OSError(f"{self.serial}: short 0x{cmd:02X} reply")
                return reply[3:]
        raise TimeoutError(f"{self.serial}: 0x{cmd:02X} timeout")

    def role(self):
        try:
            r = self.read(0x3F, b"\xff")
        except OSError as exc:
            if exc.errno == 1:  # unknown command on pre-repeater firmware
                return 0
            raise
        return r[11] if len(r) > 11 else r[0]

    def identify(self):
        r = self.read(0x01, size=6)
        if r[:4] != b"OHDG":
            raise ValueError(f"{self.serial}: invalid Doorman signature")
        self.fw = struct.unpack_from("<H", r, 4)[0]
        self.count = r[60] if len(r) > 60 and 1 <= r[60] <= 16 else 8
        self.minimum = 4 if self.fw >= 0x3A else 5 if self.fw >= 0x30 else 8
        return self.role()

    def home(self):
        return struct.unpack_from("<H", self.read(0x36, b"\0\0", 2))[0]

    def apply(self, mask):
        if (type(mask) is not int or not 0 < mask <= AUTO
                or mask.bit_count() < self.minimum or self.role() != 0):
            raise ValueError(f"{self.serial}: invalid home mask or receiver role")
        if self.home() != mask:
            self.read(0x36, struct.pack("<H", mask), 2)
            if self.home() != mask:
                raise OSError(f"{self.serial}: home verification failed")

    def scan(self):
        return b"".join(self.read(0x22, bytes([i]), 60, self.scan_timeout)[:60]
                        for i in (0, 60))[:81]

    def snapshot(self):
        slots = {}
        for first in range(0, self.count, 6):
            length = min(6, self.count - first)
            page = self.read(0x25, bytes([first]), length * 10)
            for j in range(length):
                used, active, identity = struct.unpack_from("<BB8s", page, 10 * j)
                if not used:
                    continue
                slot = first + j
                v = struct.unpack_from("<15I", self.read(0x23, bytes([slot]), 60))
                key = f"{self.serial}/{slot}/{identity[::-1].hex().upper()}"
                slots[key] = dict(slot=slot, online=bool(active and v[14] < 5000),
                                  polls=v[0], ok=v[1], crc_err=v[2], timeouts=v[3],
                                  rssi=-v[10], tracker_rssi=-v[11], age_ms=v[14])
        r = self.read(0x27, size=34)
        sync = dict(sync_mode=None, rank=None, peers=None, sync_lost=None)
        if self.fw >= 0x35:
            s = self.read(0x44, b"\0", 21)
            sync.update(sync_mode=s[0], rank=s[1], peers=s[20],
                        sync_lost=struct.unpack_from("<I", s, 11)[0])
        return dict(fw=self.fw, min_channels=self.minimum, home_mask=self.home(),
                    active_mask=int.from_bytes(r[:2], "little"), hop_ch=list(r[2:18]),
                    hop_loss=list(r[18:34]), slots=slots, avg_loss=None,
                    online_count=sum(v["online"] for v in slots.values()), **sync)


def _rf_score(dbm):
    return min(100, max(0, (dbm + 95) * 100 / 45))


def _spectrum(sweeps, history):
    bins = []
    for i, values in enumerate(zip(*sweeps)):
        valid = [-v for v in values if v != 255]
        bins.append(dict(mhz=2400 + i, samples=len(valid), peak=max(valid, default=None),
                         avg=statistics.fmean(valid) if valid else None,
                         busy=100 * sum(v > -75 for v in valid) / len(valid) if valid else None))
    hops = []
    for i, freq in enumerate(FREQ):
        group = [b for b in bins[freq-2401:freq-2398] if b["samples"]]
        peak = max((b["peak"] for b in group), default=None)
        avg = statistics.fmean(b["avg"] for b in group) if group else None
        busy = max((b["busy"] for b in group), default=None)
        loss = statistics.fmean(history[i]) if history[i] else None
        parts = dict(PeakScore=_rf_score(peak) if group else None,
                     AvgScore=_rf_score(avg) if group else None, BusyScore=busy,
                     LossScore=min(100, loss * 5) if loss is not None else None)
        terms = [(v, w) for v, w in zip(parts.values(), (25, 15, 25, 35)) if v is not None]
        score = sum(v*w for v, w in terms) / sum(w for _, w in terms) if terms else 100
        grade = ("优秀", "良好", "一般", "较差", "拥堵")[min(4, int(score // 20))]
        hops.append(dict(channel=f"C{i}", mhz=freq, valid=bool(group), peak=peak, avg=avg,
                         busy=busy, loss=loss, score=round(score, 3), grade=grade, **parts))
    return dict(bins=bins, hops=hops)


class Planner:
    """Plans contain targets only. All other homes participate in overlap costs."""

    def __init__(self, original, minimum, allowed, spectrum, fixed, baseline, interference):
        self.original = original
        self.allowed = allowed
        self.spectrum = spectrum
        self.interference = interference
        self.minimum = minimum
        self.pool = [i for i in range(16) if allowed & (1 << i)]
        self.fixed = fixed
        self.baseline = baseline
        self.hops = {s: spectrum[s]["hops"] for s in original}
        self.order = {}
        for s in original:
            if len(self.pool) < minimum[s]:
                raise ValueError(f"{s}: too few channels after blacklist")
            self.order[s] = sorted(self.pool, key=lambda i: self.cost(s, i))
        self.seen = {tuple(sorted(original.items()))}

    def cost(self, serial, i):
        overlap = sum(bool(m & (1 << i)) for m in self.fixed.values())
        hop = self.hops[serial][i]
        return (hop["score"] if hop["valid"] else 101) + 12 * overlap

    def unique(self, plans):
        for name, plan in plans:
            key = tuple(sorted(plan.items()))
            if key not in self.seen:
                self.seen.add(key)
                yield name, plan

    def split(self, weighted=False):
        groups = {s: [] for s in self.original}
        remaining = set(self.pool)
        weights = {s: self.baseline["receivers"][s]["devices"] if weighted else 1
                   for s in groups}
        while remaining:
            needy = [s for s in groups if len(groups[s]) < self.minimum[s]]
            s = min(needy or groups, key=lambda s: len(groups[s]) / max(1, weights[s]))
            i = next(i for i in self.order[s] if i in remaining)
            groups[s].append(i)
            remaining.remove(i)
        return groups

    def fill(self, groups):
        plan = {}
        for s, group in groups.items():
            selected = set(group)
            for i in self.order[s]:
                if len(selected) >= self.minimum[s]:
                    break
                selected.add(i)
            plan[s] = _mask(selected)
        return plan

    def candidates(self):
        serials = list(self.original)
        n = len(serials)
        if n + len(self.fixed) >= 2:
            yield from coop.generate_coop_candidates(
                serials, self.fixed, self.minimum, self.allowed, self.spectrum,
                self.baseline, self.interference)
        if n == 1:
            s = serials[0]
            order = self.order[s]
            for size in (5, 6, 8):
                yield f"Top {size}", {s: _mask(order[:max(size, self.minimum[s])])}
            for threshold in (15, 35):
                clean = [i for i in order if self.hops[s][i]["valid"]
                         and self.hops[s][i]["busy"] < threshold]
                yield f"Busy < {threshold}%", self.fill({s: clean})
            for size in (10, 12, 16):
                yield f"Top {size}", {s: _mask(order[:size])}
            return
        groups = self.split()
        yield "A 分离", self.fill(groups)
        for name, seq in (("B 分频", serials), ("B 反向", serials[::-1])):
            yield name, self.fill({s: self.pool[j*len(self.pool)//n:(j+1)*len(self.pool)//n]
                                   for j, s in enumerate(seq)})
        shared = sorted(self.pool, key=lambda i: sum(h[i]["score"] for h in self.hops.values()))[:2]
        yield "C 共享", self.fill({s: group + shared for s, group in groups.items()})
        yield "D 负载", self.fill(self.split(True))
        worst = self.worst(self.baseline)
        plan = {s: [i for i in self.pool if mask & (1 << i)] for s, mask in self.original.items()}
        plan[worst] = self.order[worst][:max(6, self.minimum[worst])]
        yield "E 局部", self.fill(plan)
        yield "F 全部可用", dict.fromkeys(serials, _mask(self.pool))

    def worst(self, metrics):
        return max(self.original, key=lambda s: metrics["receivers"][s]["loss"])

    def neighbors(self, plan, metrics):
        s = self.worst(metrics)
        used = [i for i in self.order[s] if plan[s] & (1 << i)]
        free = [i for i in self.order[s] if i not in used]
        others = list(self.fixed.values()) + [m for k, m in plan.items() if k != s]
        def shared(i):
            return any(m & (1 << i) for m in others)
        overlap = [i for i in reversed(used) if shared(i)]
        exclusive = [i for i in free if not shared(i)]
        if overlap and exclusive:
            yield "减少重叠", {**plan, s: plan[s] ^ (1 << overlap[0]) ^ (1 << exclusive[0])}
        drops = used[::-1] if len(used) > self.minimum[s] else []
        for j in range(max(len(free), len(drops))):
            if j < len(free):
                i = free[j]
                added = plan[s] | (1 << i)
                yield "交换", {**plan, s: added ^ (1 << used[-1])}
                yield "共享干净频道" if shared(i) else "增加", {**plan, s: added}
            if j < len(drops):
                yield "减少", {**plan, s: plan[s] ^ (1 << drops[j])}


def _delta(old, new):
    polls = (new["polls"] - old["polls"]) & 0xffffffff
    ok = (new["ok"] - old["ok"]) & 0xffffffff
    if 0 < polls <= 100_000 and ok <= polls:
        return polls, polls - ok
    return 0, 0


def _aggregate(rows, elapsed):
    rows = list(rows)
    polls = sum(p for p, _ in rows)
    lost = sum(l for _, l in rows)
    return dict(polls=polls, lost=lost, poll_rate=polls / elapsed,
                loss=100 * lost / polls if polls else 100.0)


class Window:
    """Accumulate raw intervals across one or more disjoint A/B legs."""
    def __init__(self, cohort, interference):
        self.cohort = cohort
        self.interference = interference
        self.masks = {}
        self.active_masks = {}
        self.active_churn = 0
        self.sync_states = {}
        self.sync_counts = defaultdict(int)
        self.samples = defaultdict(list)
        self.elapsed = 0
        self.sync_lost = 0
        self.disconnected = False
        self.missing = defaultdict(int)
        self.sync_bad = 0
        self.sync_unstable = False
        self.intervals = 0

    def count_sync_loss(self, serial, previous, current):
        if previous is None or current is None:
            return 0
        count = (current - previous) & 0xffffffff
        count = count if count < 1000 else 1
        self.sync_counts[serial] += count
        self.sync_lost += count
        return count

    def add(self, prev, now, seconds, sync):
        self.elapsed += seconds
        self.intervals += 1
        unstable = False
        for s, rx in now.items():
            self.masks[s] = rx["home_mask"]
            self.active_masks[s] = rx["active_mask"]
            self.active_churn += rx["active_mask"] != prev[s]["active_mask"]
            self.sync_states[s] = dict(sync_mode=rx["sync_mode"], sync_lost=rx["sync_lost"])
            if rx["sync_lost"] is None:
                continue
            count = self.count_sync_loss(s, prev[s]["sync_lost"], rx["sync_lost"])
            unstable |= bool(count or (sync[s] and not rx["sync_mode"])
                             or rx["sync_mode"] != prev[s]["sync_mode"])
        self.sync_bad = self.sync_bad + 1 if unstable else 0
        self.sync_unstable |= unstable
        for key, s in self.cohort.items():
            old, new = prev[s]["slots"].get(key), now[s]["slots"].get(key)
            delta = (0, 0)
            if old and new and old["online"] and new["online"]:
                delta = _delta(old, new)
            if delta[0]:
                self.samples[key].append(delta)
                self.missing[key] = 0
            else:
                self.missing[key] += 1
                self.disconnected |= self.missing[key] >= 2

    def merge(self, other):
        for key, samples in other.samples.items():
            self.samples[key].extend(samples)
        self.elapsed += other.elapsed
        self.intervals += other.intervals
        self.disconnected |= other.disconnected
        self.sync_unstable |= other.sync_unstable
        self.sync_lost += other.sync_lost
        self.masks.update(other.masks)
        self.active_masks.update(other.active_masks)
        self.active_churn += other.active_churn
        self.sync_states.update(other.sync_states)
        for s, count in other.sync_counts.items():
            self.sync_counts[s] += count

    def metrics(self):
        devices = {k: _aggregate(self.samples[k], self.elapsed) for k in self.cohort}
        receivers = {}
        for s in self.masks:
            keys = [k for k in self.cohort if self.cohort[k] == s]
            rows = [(devices[k]["polls"], devices[k]["lost"]) for k in keys]
            receivers[s] = dict(devices=len(keys), active_mask=self.active_masks[s],
                                **self.sync_states[s], **_aggregate(rows, self.elapsed))
            if not keys:
                receivers[s]["loss"] = None  # Idle fixed receiver has no loss sample.
        total = _aggregate(((d["polls"], d["lost"]) for d in devices.values()), self.elapsed)
        losses = sorted(100*l/p for samples in self.samples.values() for p, l in samples)
        p95 = losses[math.ceil(.95 * len(losses)) - 1] if losses else 100
        std = statistics.pstdev(losses) if losses else 0
        worst_dev = max(d["loss"] for d in devices.values())
        worst_rx = max(r["loss"] for r in receivers.values() if r["devices"])
        enough = all(d["polls"] >= max(20, self.elapsed * 5)
                     and len(self.samples[k]) >= .8 * self.intervals for k, d in devices.items())
        # Firmware counters are cumulative. Only losses in this window affect scoring.
        states = {s: dict(state, sync_lost=self.sync_counts[s] if state["sync_lost"] is not None else None)
                  for s, state in self.sync_states.items()}
        conflict = coop.network_conflict_score(self.masks, self.active_masks, self.interference, states)
        sync = coop.sync_stability_score(states, self.sync_lost, self.sync_unstable, self.active_churn)
        metrics = dict(global_loss=total["loss"], polls=total["polls"], poll_rate=total["poll_rate"],
                       worst_dev=worst_dev, worst_rx=worst_rx, p95=p95, stddev=std,
                       devices=devices, receivers=receivers, seconds=self.elapsed,
                       sufficient_polls=enough, disconnected=self.disconnected,
                       sync_lost=self.sync_lost, sync_stable=not self.sync_unstable,
                       active_churn=self.active_churn, conflict_score=conflict, sync_score=sync)
        metrics["score"] = coop.compute_coop_score(metrics, conflict, sync)
        return metrics


def _invalid(m):
    if m["disconnected"]:
        return "持续掉线"
    if not m["sync_stable"]:
        return "同步不稳定"
    if not m["sufficient_polls"]:
        return "轮询样本不足"


def _reject(a, b):
    if _invalid(a) or _invalid(b):
        return _invalid(a) or _invalid(b)
    if a["score"] <= 0 or b["score"] > .9 * a["score"]:
        return "综合评分改善不足 10%"
    if b["global_loss"] > a["global_loss"] + .5:
        return "整体丢包率上升超过 0.5 个百分点"
    if b["worst_dev"] > a["worst_dev"] + 3:
        return "最差设备丢包率上升超过 3 个百分点"
    if any(b["devices"][k]["poll_rate"] < d["poll_rate"] * .7 for k, d in a["devices"].items()):
        return "轮询速率下降超过 30%"


def _improvement(a, b):
    return (a - b) * 100 / a if a else None


class _Stopped(Exception):
    pass


def _initial():
    return dict(running=False, phase="idle", phase_label="空闲", progress_pct=0,
                mode=None, target_serial="all", elapsed_sec=0, est_sec=0, receivers={},
                baseline_global_loss=None, current_global_loss=None, improvement_pct=None,
                spectrum={}, candidates_history=[], coop=None, result=None, last_error=None)


class ChannelOptimizer:
    def __init__(self, hid_backend=None, *, config_path=None, data_dir=None):
        self.backend = hid_backend or _backend
        self.config = Path(config_path) if config_path else settings_path()
        base = Path(os.environ.get("LOCALAPPDATA") or Path.home())
        self.directory = Path(data_dir) if data_dir else base / "PorkBellyHouse/LogRecorder"
        self.recovery = self.directory / "optimizer_recovery.json"
        self._default_config = self.config
        self._choice = self.directory / "optimizer_path.json"
        self._choice_error = ""
        if config_path is None and self._choice.exists():
            try:
                self.config = self._validate_path(Path(_load(self._choice)["path"]))
            except (KeyError, TypeError, ValueError, OSError) as exc:
                self._choice_error = f"保存的配置路径无效，请重新选择或恢复默认路径（{exc}）"
        self._previous = None
        self._state = _initial()
        self._lock = threading.RLock()
        self._stop = threading.Event()
        self._thread = None

    def _validate_path(self, path):
        if not path.is_absolute() or path.name.lower() != "settings.json" or path.is_symlink():
            raise ValueError("请选择驱动使用的 settings.json 或它所在的文件夹")
        path = path.resolve()
        if path == (self.directory / "settings.json").resolve():
            raise ValueError("这是日志记录器自身的设置，请选择驱动的 settings.json")
        return path

    def select_config(self, path=None):
        with self._lock:
            if self._state["running"]:
                raise RuntimeError("任务正在运行，暂时无法更改配置路径")
            new = self._default_config if path is None else self._validate_path(Path(path))
            if path is not None:
                check_settings_file(new)
            if new == self._default_config:
                self._choice.unlink(missing_ok=True)
            else:
                _atomic(self._choice, {"path": str(new)})
            if new != self.config:
                self._previous = None
            self.config = new
            self._choice_error = ""

    def prepare_config(self, *, create=False, confirmed_path=None):
        with self._lock:
            if self._choice_error:
                raise ValueError(self._choice_error)
            if confirmed_path is not None and Path(confirmed_path) != self.config:
                raise RuntimeError("配置路径已更改，请重新确认优化")
            if create and self._state["running"]:
                raise RuntimeError("请先等待当前任务结束")
            return check_settings_file(self.config, create=create)

    def get_state(self):
        with self._lock:
            state = copy.deepcopy(self._state)
            if state["running"]:
                state["elapsed_sec"] = round(time.monotonic() - self._started, 2)
            state["has_recovery"] = self.recovery.exists()
            state["settings_path"] = str(self.config)
            state["settings_default"] = self.config == self._default_config and not self._choice_error
            try:
                state["settings_exists"] = self.config.is_file()
            except OSError:
                # Keep the chooser reachable even if the remembered path is offline.
                state["settings_exists"] = False
            state["can_restore_previous"] = not state["running"] and (
                state["has_recovery"] or self._previous is not None)
            return state

    def _update(self, **values):
        with self._lock:
            self._state.update(values)

    def _phase(self, phase, label, progress):
        self._update(phase=phase, phase_label=label, progress_pct=round(progress, 1))

    def _wait(self, delay=0):
        if self._stop.wait(max(0, delay)):
            raise _Stopped("用户停止")

    def start(self, mode="standard", target_serial="all", confirmed_path=None):
        with self._lock:
            if mode not in MODES:
                raise ValueError("未知的优化模式")
            if self.recovery.exists():
                raise RuntimeError("请先恢复或丢弃上次中断的优化备份")
            self.prepare_config(create=True, confirmed_path=confirmed_path)
            return self._launch(mode, target_serial, MODES[mode]["rounds"], True)

    def run_rf_scan(self, target_serial="all", rounds=12):
        return self._launch("scan", target_serial, rounds, True)

    def run_rf_scan_only(self, target_serial="all", rounds=12):
        return self._launch("scan", target_serial, rounds, False)

    def stop(self):
        with self._lock:
            if self._state["running"] and self._state["mode"] != "restore" and not self.committed:
                self._stop.set()
                return True
            return False

    def restore_previous(self):
        return self._launch("restore", "all", 0, False)

    def discard_recovery(self):
        with self._lock:
            if self._state["running"]:
                raise RuntimeError("Optimizer busy")
            self.recovery.unlink(missing_ok=True)

    def _launch(self, mode, target, rounds, background):
        with self._lock:
            if self._state["running"]:
                raise RuntimeError("Optimizer busy")
            if mode in MODES and self.recovery.exists():
                raise RuntimeError("Restore or discard interrupted run first")
            if mode == "scan" and (type(rounds) is not int or rounds < 1):
                raise ValueError("rounds must be a positive integer")
            self._stop.clear()
            self.committed = False
            self._started = time.monotonic()
            self._state = _initial()
            self._update(running=True, mode=mode, target_serial=target)
            if background:
                self._thread = threading.Thread(target=self._worker, args=(mode, target, rounds, True),
                                                name="ChannelOptimizer", daemon=False)
                try:
                    self._thread.start()
                except Exception:
                    self._update(running=False)
                    raise
                return True
        return self._worker(mode, target, rounds)

    def _discover(self, stack, only=None):
        backend = self.backend() if callable(self.backend) else self.backend
        self.radios = {}
        for info in backend.enumerate(0x6767, 0x0727):
            self._wait()
            s = info.get("serial_number")
            if not s or info.get("interface_number") != 0 or (only and s not in only):
                continue
            if not (info.get("product_string") or "").startswith(PRODUCT_PREFIX):
                continue
            d = OptDongle(info, backend)
            stack.callback(d.close)
            if d.identify() == 0:
                if s in self.radios:
                    raise ValueError(f"Duplicate serial {s}")
                self.radios[s] = d
        if not self.radios or (only and set(only) - self.radios.keys()):
            raise RuntimeError("找不到目标主接收器")

    def _snapshot(self):
        return {s: d.snapshot() for s, d in self.radios.items()}

    def _worker(self, mode, target, rounds, background=False):
        self.backup = None
        self.summary = dict(saved=False, rolled_back=False, reason="")
        self.history = defaultdict(lambda: defaultdict(list))
        self.trials = []
        error = None
        with ExitStack() as stack:
            try:
                self._phase("discover", "检测接收器", 0)
                if mode == "restore":
                    self._restore(stack)
                else:
                    only = [target] if mode == "scan" and target != "all" else None
                    self._discover(stack, only)
                    self.targets = sorted(self.radios) if target == "all" else [target]
                    if not set(self.targets) <= self.radios.keys():
                        raise ValueError("目标不是主接收器")
                    self.initial = self._snapshot()
                    self._update(receivers=copy.deepcopy(self.initial))
                    if mode == "scan":
                        self._update(est_sec=_scan_time(rounds, len(self.targets)))
                        self._record_hops(self.initial)
                        self._scan(rounds, 0, 100)
                        self.summary["reason"] = "扫描完成"
                    else:
                        self._optimize(mode)
            except _Stopped as exc:
                self.summary["reason"] = str(exc)
            except Exception as exc:
                error = self.summary["reason"] = str(exc) or repr(exc)
            finally:
                if self.backup and not self.committed:
                    self._phase("rollback", "恢复原频道", 99)
                    try:
                        self._apply(self.backup["masks"], restoring=True)
                        self.summary["rolled_back"] = True
                    except Exception as exc:
                        error = f"{self.summary['reason']}；恢复失败 {exc}"
                if self.backup and (self.committed or self.summary["rolled_back"]):
                    try:
                        self.recovery.unlink(missing_ok=True)
                    except OSError as exc:
                        error = str(exc)
                if self.committed or self.summary["rolled_back"]:
                    # ABBA ends on A. Refresh active masks after the last RAM change.
                    try:
                        final = self._snapshot()
                        metrics = self.summary.get("after" if self.committed else "before", {})
                        for s, rx in final.items():
                            rx["avg_loss"] = metrics.get("receivers", {}).get(s, {}).get("loss")
                        self._update(receivers=final, current_global_loss=metrics.get("global_loss"))
                    except Exception as exc:
                        self.summary["refresh_warning"] = str(exc)
                try:
                    stack.close()
                except Exception as exc:
                    error = str(exc)
                with self._lock:
                    self._phase("error" if error else "done", "失败" if error else "完成", 100)
                    self._update(running=False, elapsed_sec=round(time.monotonic()-self._started, 2),
                                 last_error=error, result=self.summary)
                    return_value = self._state["spectrum"] if mode == "scan" else self.summary
        if error and not background:
            raise RuntimeError(error)
        return copy.deepcopy(return_value)

    def _restore(self, stack):
        backup = _load(self.recovery) if self.recovery.exists() else self._previous
        if not backup or not backup.get("masks"):
            raise ValueError("没有可恢复的配置")
        previous_path = Path(backup.get("config_path", self._default_config))
        if self._choice_error or self.config != previous_path:
            raise ValueError(f"备份对应其他配置文件，请先切换到：{previous_path}")
        if not check_settings_file(self.config):
            raise FileNotFoundError(f"原配置文件已消失，请检查配置路径：{self.config}")
        masks = backup["masks"]
        if (not isinstance(masks, dict) or not isinstance(backup["entries"], dict)
                or not backup["entries"].keys() <= masks.keys()):
            raise ValueError("Invalid recovery data")
        self._discover(stack, masks)
        for s, mask in masks.items():
            if type(mask) is not int or not 0 < mask <= AUTO or mask.bit_count() < self.radios[s].minimum:
                raise ValueError(f"{s}: invalid recovery mask")
        _, policy = _settings(self.config, require_exists=True)
        self._phase("restore", "恢复原配置", 50)
        self._apply(masks, restoring=True)
        _save(self.config, masks, backup["entries"], expected=policy, require_exists=True)
        self.recovery.unlink(missing_ok=True)
        self._previous = None
        self.summary.update(rolled_back=True, reason="已恢复原配置", masks=masks)

    def _apply(self, plan, restoring=False):
        failures = []
        for s, mask in plan.items():
            if not restoring:
                self._wait()
            try:
                self.radios[s].apply(mask)
                with self._lock:
                    if s in self._state["receivers"]:
                        self._state["receivers"][s]["home_mask"] = mask
            except Exception as exc:
                if not restoring:
                    raise
                failures.append(f"{s} {exc}")
        if failures:
            raise OSError(", ".join(failures))

    def _record_hops(self, snap):
        for s, rx in snap.items():
            if rx["online_count"]:
                for i, loss in enumerate(rx["hop_loss"]):
                    if rx["active_mask"] & (1 << i) and loss <= 100:
                        self.history[s][i].append(loss)

    def _scan(self, rounds, start, end):
        sweeps = defaultdict(list)
        self._phase("scan", "扫描频谱", start)
        for i in range(rounds):
            if i:
                self._wait(GAP)
            for s in self.targets:
                self._wait()
                sweeps[s].append(self.radios[s].scan())
            spectrum = {s: _spectrum(rows, self.history[s]) for s, rows in sweeps.items()}
            self._update(spectrum=spectrum, progress_pct=start + (end-start)*(i+1)/rounds)
        return spectrum

    def _measure(self, plan, duration, best=None, baseline=False):
        expected = {**self.fixed, **plan}
        window = Window(self.cohort, self.interference)
        prev = self._snapshot()
        # Count loss of synchronization during the settling period as well.
        for s, rx in prev.items():
            if window.count_sync_loss(s, self.last_sync[s], rx["sync_lost"]):
                window.sync_unstable = True
        start = last = time.monotonic()
        reason = None
        for tick in range(INTERVAL, duration + INTERVAL, INTERVAL):
            self._wait(start + min(tick, duration) - time.monotonic())
            now = self._snapshot()
            stamp = time.monotonic()
            for s, mask in expected.items():
                if prev[s]["home_mask"] != mask or now[s]["home_mask"] != mask:
                    raise RuntimeError(f"{s}: home mask changed during measurement")
            window.add(prev, now, stamp-last, self.sync)
            prev, last = now, stamp
            if baseline:
                self._record_hops(now)
            m = window.metrics()
            for s, rx in now.items():
                rx["avg_loss"] = m["receivers"].get(s, {}).get("loss")
            loss = m["global_loss"]
            self._update(receivers=now, current_global_loss=loss, coop=self._coop_state(m),
                         improvement_pct=None if baseline else _improvement(self.base_loss, loss))
            if best is not None and tick >= 10:
                if window.disconnected or window.sync_bad >= 2:
                    reason = "持续掉线或同步异常"
                elif loss > 20 or (loss > 2 * best and loss > best + 3):
                    reason = "整体丢包过高"
                elif m["worst_dev"] > 40:
                    reason = "单设备丢包过高"
                if reason:
                    break
        self.last_sync = {s: rx["sync_lost"] for s, rx in prev.items()}
        return window, reason, m

    def _coop_state(self, metrics):
        matrix = self.interference.to_dict()
        return dict(interference_matrix=matrix, conflict_score=metrics.get("conflict_score"),
                    sync_score=metrics.get("sync_score"), delta_log=matrix["observations"])

    def _observe(self, plan, metrics, name=None):
        masks = {**self.fixed, **plan}
        losses = {s: r["loss"] for s, r in metrics["receivers"].items() if r["loss"] is not None}
        if name is not None:
            self.interference.observe(self.prev_masks, masks, self.prev_losses, losses, name)
        self.prev_masks, self.prev_losses = masks, losses

    def _trial(self, name, plan, seconds, best=None):
        self._apply(plan)
        self._wait(SETTLE)
        window, reason, m = self._measure(plan, seconds, best)
        self._observe(plan, m, name)
        # Score the completed trial with the newly learned coupling.
        m = window.metrics()
        self.trials.append(dict(name=name, masks=plan, metrics=m, early_stop=reason))
        self._update(candidates_history=list(self.trials), coop=self._coop_state(m))
        return window, reason, m

    def _optimize(self, mode):
        m = MODES[mode]
        self.interference = coop.InterferenceMatrix(sorted(self.radios))
        self._update(est_sec=estimate_duration(mode, len(self.targets))["est_sec"],
                     coop=self._coop_state({}))
        self.cohort = {k: s for s, rx in self.initial.items()
                       for k, slot in rx["slots"].items() if slot["online"]}
        if set(self.targets) - set(self.cohort.values()):
            raise RuntimeError("目标接收器没有在线设备")
        self.sync = {s: rx["sync_mode"] for s, rx in self.initial.items()}
        self.last_sync = {s: rx["sync_lost"] for s, rx in self.initial.items()}
        self.fixed = {s: rx["home_mask"] for s, rx in self.initial.items() if s not in self.targets}
        original = {s: self.initial[s]["home_mask"] for s in self.targets}
        _, policy = _settings(self.config, require_exists=True)
        allowed = _allowed(policy)
        # XJBHouse ignores fourWaySplit and rejects whitelists shorter than five.
        # Keep the user's split setting, but save only portable whitelists.
        minimum = {s: max(5, self.radios[s].minimum) for s in original}
        for s, mask in original.items():
            if mask.bit_count() < self.radios[s].minimum or allowed.bit_count() < minimum[s]:
                raise ValueError(f"{s}: unsafe original mask or insufficient allowed channels")
        self._phase("backup", "备份原配置", 2)
        entries = {s: entry for s, entry in policy.get("dongles", {}).items() if s in original}
        backup = dict(masks=original, entries=entries, config_path=str(self.config))
        _atomic(self.recovery, backup)
        self.backup = backup
        self._phase("baseline", "测量基线", 4)
        _, _, baseline = self._measure(original, m["baseline"], baseline=True)
        self._observe(original, baseline)
        self.base_loss = baseline["global_loss"]
        self._update(baseline_global_loss=self.base_loss)
        self.summary.update(baseline=baseline, before=baseline, score_before=baseline["score"],
                            original_masks=original, fixed_masks=self.fixed)
        if _invalid(baseline):
            self.summary["reason"] = _invalid(baseline)
            return
        spectrum = self._scan(m["rounds"], 14, 24)
        if any(not any(h["valid"] for h in spec["hops"]) for spec in spectrum.values()):
            raise RuntimeError("未收到有效频谱样本")
        self._phase("plan", "生成候选方案", 25)
        planner = Planner(original, minimum, allowed, spectrum, self.fixed, baseline, self.interference)
        best, metrics = original, baseline
        plans = list(islice(planner.unique(planner.candidates()), m["candidates"]))
        for j, (name, plan) in enumerate(plans):
            self._phase("candidate", name, 26 + 34 * j / len(plans))
            _, stopped, trial = self._trial(name, plan, m["seconds"], metrics["global_loss"])
            if not stopped and not _invalid(trial) and trial["score"] < metrics["score"]:
                best, metrics = plan, trial

        misses = 0
        for j in range(m["attempts"]):
            if misses >= 3 or (metrics["global_loss"] < 2 and metrics["worst_dev"] < 5):
                break
            if any(mask & ~allowed or mask.bit_count() < minimum[s] for s, mask in best.items()):
                break
            move = next(planner.unique(planner.neighbors(best, metrics)), None)
            if move is None:
                break
            name, plan = move
            self._phase("local", name, 60 + 17 * j / m["attempts"])
            _, stopped, trial = self._trial(name, plan, m["seconds"], metrics["global_loss"])
            if not stopped and not _invalid(trial) and trial["score"] < metrics["score"]:
                best, metrics, misses = plan, trial, 0
            else:
                misses += 1
        self._wait()
        self.summary.update(after=metrics, score_after=metrics["score"], candidate_masks=best,
                            channel_changes={s: dict(before=_channels(original[s]), after=_channels(best[s]))
                                             for s in original})
        self._update(improvement_pct=_improvement(self.base_loss, metrics["global_loss"]))
        if best == original:
            self.summary["reason"] = "候选方案未优于基线"
            return

        legs = {key: Window(self.cohort, self.interference) for key in "AB"}
        failure = None
        for j, key in enumerate(m["pattern"]):
            self._phase("validate", f"验证 {key}", 77 + 21 * j / len(m["pattern"]))
            plan = original if key == "A" else best
            limit = metrics["global_loss"] if key == "B" else None
            leg, stopped, trial = self._trial(f"验证 {key}", plan, m["validation"], limit)
            failure = failure or stopped or _invalid(trial)
            legs[key].merge(leg)
            if failure and key == "B":
                break
        a, b = legs["A"].metrics(), legs["B"].metrics()
        self.summary.update(before=a, after=b, score_before=a["score"], score_after=b["score"])
        self._update(improvement_pct=_improvement(a["global_loss"], b["global_loss"]))
        reason = failure or _reject(a, b)
        if reason:
            self.summary["reason"] = reason
            return
        self._phase("save", "保存已验证方案", 99)
        self._apply(best)
        # Even 0xffff must be pinned: omitted entries are automatically split by DoormanHomes.
        rules = {s: dict(mode="whitelist", channels=_channels(mask))
                 for s, mask in best.items()}
        with self._lock:
            self._wait()
            _save(self.config, best, rules, expected=policy, require_exists=True)
            self.committed = True
            self._previous = backup
            self.summary.update(saved=True, reason="验证通过，已保存")

    def export_report(self, fmt="json", dest_dir=None):
        if fmt not in ("json", "csv"):
            raise ValueError("Expected json or csv")
        state = self.get_state()
        folder = Path(dest_dir) if dest_dir else self.directory / "reports"
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / f"optimizer_{time.time_ns()}.{fmt}"
        if fmt == "json":
            _atomic(path, state)
        else:
            with path.open("w", newline="", encoding="utf-8-sig") as out:
                writer = csv.writer(out)
                writer.writerow(["phase", "scope", "id", "polls", "lost", "loss_pct", "poll_rate", "score"])
                cooperative = state["coop"]
                if cooperative:
                    for key in ("conflict_score", "sync_score"):
                        writer.writerow(["coop", key, "", "", "", "", "", cooperative[key]])
                    for src, row in cooperative["interference_matrix"]["matrix"].items():
                        for dst, value in row.items():
                            if value is not None:
                                writer.writerow(["coop", "interference", f"{src}->{dst}", "", "", "", "", value])
                result = state["result"] or {}
                rows = [(key, result[key]) for key in ("before", "after") if key in result]
                rows.extend((t["name"], t["metrics"]) for t in state["candidates_history"])
                for label, m in rows:
                    writer.writerow([label, "global", "", m["polls"], "", m["global_loss"],
                                     m["poll_rate"], m["score"]])
                    for scope in ("receivers", "devices"):
                        for key, d in m[scope].items():
                            writer.writerow([label, scope, key, d["polls"], d["lost"],
                                             d["loss"], d["poll_rate"], ""])
                writer.writerow([])
                writer.writerow(["receiver", "mhz", "peak_dbm", "avg_dbm", "busy_pct", "channel", "score", "grade"])
                for serial, spec in state["spectrum"].items():
                    for item in spec["bins"] + spec["hops"]:
                        writer.writerow([serial] + [item.get(k) for k in
                                         ("mhz", "peak", "avg", "busy", "channel", "score", "grade")])
        return str(path)
