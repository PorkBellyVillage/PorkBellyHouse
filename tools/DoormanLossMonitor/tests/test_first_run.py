"""Offline first-run optimizer integration tests. Run with python -B -m unittest discover -s tests."""

import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1]), *sys.path]):
    import channel_optimizer as opt
    import doorman_loss_monitor as monitor


class FakeHid:
    """One target and one already configured peer, with deterministic packet counters."""

    def __init__(self):
        self.masks = {"A": 0xFFFF, "B": 31}
        self.writes = []
        self.on_trial = None
        self.scans = 0

    def enumerate(self, vid, pid):
        if (vid, pid) != (0x6767, 0x0727):
            raise AssertionError("unexpected device type")
        return [dict(serial_number=s, product_string="Doorman simulated", interface_number=0)
                for s in self.masks]


class FakeRadio:
    minimum = 5

    def __init__(self, info, backend):
        self.serial = info["serial_number"]
        self.backend = backend
        self.polls = self.ok = 0

    def close(self):
        pass

    def role(self):
        return 0

    identify = role

    def scan(self):
        self.backend.scans += 1
        return [95] * 81

    def apply(self, mask):
        self.backend.writes.append((self.serial, mask))
        self.backend.masks[self.serial] = mask
        if mask != 0xFFFF and self.backend.on_trial:
            callback, self.backend.on_trial = self.backend.on_trial, None
            callback()

    def snapshot(self):
        mask = self.backend.masks[self.serial]
        self.polls += 100
        self.ok += 90 if mask == 0xFFFF else 99
        slot = dict(online=True, polls=self.polls, ok=self.ok)
        return dict(home_mask=mask, active_mask=mask, online_count=1,
                    slots={self.serial + "/0": slot}, hop_loss=[0] * 16,
                    sync_lost=0, sync_mode=1 if self.serial == "A" else 2)


class FirstRunTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        roaming = root / "模拟配置"
        self.config = roaming / "lh" / "settings.json"
        self.hid = FakeHid()
        self.clock = 0.0
        self.enterContext(patch.dict(os.environ, {
            "APPDATA": str(roaming), "XDG_CONFIG_HOME": str(roaming),
            "LOCALAPPDATA": str(root / "local"), "HOME": str(root), "USERPROFILE": str(root),
        }))
        self.enterContext(patch.object(monitor, "TelemetryReader", autospec=True))
        self.enterContext(patch.object(monitor, "_get_hid_backend", return_value=self.hid))
        self.enterContext(patch.object(monitor, "OptDongle", FakeRadio))
        self.enterContext(patch.object(opt, "OptDongle", FakeRadio))
        self.enterContext(patch.object(opt, "time", SimpleNamespace(monotonic=lambda: self.clock)))
        self.bridge = monitor.MonitorBridge()
        self.addCleanup(self.bridge.shutdown)
        self.bridge._telemetry.topology_snapshot.return_value = (False, {}, [], [], None)
        self.worker = self.bridge._optimizer
        self.assertEqual(self.worker.config, self.config)

        # Exercise the real worker thread and cancellation checks, without waiting minutes.
        def wait(timeout=0):
            self.clock += max(timeout, 0)
            return self.worker._stop.is_set()

        self.enterContext(patch.object(self.worker._stop, "wait", side_effect=wait))

    def write_config(self, document):
        self.config.parent.mkdir(parents=True, exist_ok=True)
        self.config.write_text(json.dumps(document, ensure_ascii=False), encoding="utf-8")

    def read_config(self):
        return json.loads(self.config.read_text(encoding="utf-8-sig"))

    def start(self):
        return self.bridge.optimizer_start("quick", "A", str(self.config))

    def finish(self, response):
        self.assertTrue(response["ok"], response.get("error"))
        self.worker._thread.join(5)
        self.assertFalse(self.worker._thread.is_alive(), "optimizer did not finish")
        state = self.bridge.optimizer_state()
        self.assertFalse(state["running"])
        self.assertTrue(all(s == "A" for s, _ in self.hid.writes))
        self.assertEqual(self.hid.masks["B"], 31)
        return state

    def assert_saved(self, state):
        self.assertIsNone(state["last_error"])
        self.assertTrue(state["result"]["saved"], state["result"]["reason"])
        self.assertEqual(self.hid.scans, opt.MODES["quick"]["rounds"])
        self.assertNotEqual(self.hid.masks["A"], 0xFFFF)
        self.assertEqual(self.read_config()["doormanChannels"]["dongles"]["A"], {
            "mode": "whitelist", "channels": opt._channels(self.hid.masks["A"])})
        self.assertFalse(self.worker.recovery.exists())

    def assert_rolled_back(self, state):
        self.assertFalse(state["result"]["saved"])
        self.assertTrue(state["result"]["rolled_back"])
        self.assertEqual(self.hid.writes[-1], ("A", 0xFFFF))
        self.assertEqual(self.hid.masks, {"A": 0xFFFF, "B": 31})
        self.assertFalse(self.worker.recovery.exists())

    def test_first_run_estimate_then_optimize_and_restore(self):
        for target, count in [("A", 1), ("all", 2)]:
            estimate = self.bridge.optimizer_estimate("quick", target)
            self.assertTrue(estimate["config_missing"])
            self.assertFalse(estimate["config_error"])
            self.assertEqual(Path(estimate["config_path"]), self.config)
            self.assertEqual(estimate["target_count"], count)
            self.assertFalse(self.config.exists())
        seen = []
        self.hid.on_trial = lambda: seen.append(self.read_config())
        self.assert_saved(self.finish(self.start()))
        self.assertEqual(seen, [{}])
        self.assertFalse(self.bridge.optimizer_estimate("quick", "A")["config_missing"])
        result = self.bridge.optimizer_restore()
        self.assertTrue(result["ok"], result.get("error"))
        self.assertTrue(result["state"]["result"]["rolled_back"])
        self.assertEqual(self.hid.masks["A"], 0xFFFF)
        self.assertEqual(self.read_config(), {})

    def test_keep_other_entries_and_restore_original_rule(self):
        original = {"other": "保留", "doormanChannels": {
            "tuning": {"lockManual": True}, "dongles": {
                "A": {"mode": "blacklist", "blacklist": [2404]},
                "B": {"mode": "whitelist", "channels": list(opt.FREQ[:5])},
            }}}
        self.write_config(original)
        self.hid.on_trial = lambda: self.write_config({**original, "other": 42})
        self.assert_saved(self.finish(self.start()))
        saved = self.read_config()
        original["other"] = 42
        self.assertEqual(saved["other"], 42)
        self.assertEqual(saved["doormanChannels"]["dongles"]["B"],
                         original["doormanChannels"]["dongles"]["B"])
        self.assertTrue(self.bridge.optimizer_restore()["ok"])
        self.assertEqual(self.hid.masks["A"], 0xFFFF)
        self.assertEqual(self.read_config(), original)

    def test_malformed_existing_config_not_overwritten(self):
        self.config.parent.mkdir(parents=True, exist_ok=True)
        for body in (b'{"invalid":', b'[]', b'{"value":NaN}', b'{"doormanChannels":{"dongles":false}}'):
            with self.subTest(body=body):
                self.config.write_bytes(body)
                self.assertTrue(self.bridge.optimizer_estimate("quick", "A")["config_error"])
                self.assertFalse(self.start()["ok"])
                self.assertEqual(self.config.read_bytes(), body)
                self.assertFalse(self.hid.writes)

    def test_unwritable_config_directory(self):
        # Simulate permission failure even when CI is running as an administrator.
        with patch.object(Path, "mkdir", side_effect=PermissionError("read-only")):
            result = self.start()
        self.assertFalse(result["ok"])
        self.assertTrue(result["error"])
        self.assertFalse(self.config.exists())
        self.assertFalse(self.hid.writes)

    def test_existing_read_only_config(self):
        self.write_config({"other": 5})
        with patch.object(os, "access", return_value=False):
            self.assertTrue(self.bridge.optimizer_estimate("quick", "A")["config_error"])
            self.assertFalse(self.start()["ok"])
        self.assertFalse(self.hid.writes)
        self.assertEqual(self.read_config(), {"other": 5})

    def test_driver_creates_config_while_monitor_publishes_initial_file(self):
        # Let the driver publish its own document after our preview but before
        # the atomic create. The optimizer must merge its result into that copy.
        publish = "rename" if os.name == "nt" else "link"
        real_publish = getattr(os, publish)

        def driver_first(src, dst, *args, **kwargs):
            if Path(dst) == self.config and not self.config.exists():
                self.write_config({"driver": "created concurrently"})
            return real_publish(src, dst, *args, **kwargs)

        with patch.object(os, publish, side_effect=driver_first):
            self.assert_saved(self.finish(self.start()))
        self.assertEqual(self.read_config()["driver"], "created concurrently")
        self.assertFalse(list(self.config.parent.glob("*.tmp")))

    def test_stale_path_confirmation_cannot_create_a_file(self):
        other = self.config.parent.parent / "other" / "settings.json"
        response = self.bridge.optimizer_start("quick", "A", str(other))
        self.assertFalse(response["ok"])
        self.assertFalse(other.exists())
        self.assertFalse(self.config.exists())
        self.assertFalse(self.hid.writes)

    def test_interrupted_run_cannot_restore_into_another_config(self):
        self.worker.recovery.parent.mkdir(parents=True, exist_ok=True)
        backup = {"masks": {"A": 0xFFFF}, "entries": {},
                  "config_path": str(self.config.parent.parent / "different" / "settings.json")}
        self.worker.recovery.write_text(json.dumps(backup), encoding="utf-8")
        self.assertFalse(self.start()["ok"])
        self.assertFalse(self.bridge.optimizer_restore()["ok"])
        self.assertTrue(self.worker.recovery.exists())
        self.assertFalse(self.config.exists())
        self.assertFalse(self.hid.writes)

    def test_scan_does_not_initialize_settings_or_change_masks(self):
        state = self.finish(self.bridge.optimizer_rf_scan("A", 2))
        self.assertEqual(self.hid.scans, 2)
        self.assertEqual(len(state["spectrum"]["A"]["hops"]), 16)
        self.assertFalse(self.config.exists())
        self.assertFalse(self.hid.writes)

    def test_config_deleted_during_trial(self):
        self.write_config({"unrelated": 1})
        self.hid.on_trial = self.config.unlink
        state = self.finish(self.start())
        self.assertTrue(state["last_error"])
        self.assert_rolled_back(state)
        self.assertFalse(self.config.exists())

    def test_concurrent_channel_policy_change(self):
        self.write_config({})
        changed = {"doormanChannels": {"blacklist": [2404]}}
        self.hid.on_trial = lambda: self.write_config(changed)
        state = self.finish(self.start())
        self.assertTrue(state["last_error"])
        self.assert_rolled_back(state)
        self.assertEqual(self.read_config(), changed)

    def test_final_write_denied(self):
        original = {"other": 1}
        self.write_config(original)
        replace = os.replace

        def deny_config(src, dst):
            if Path(dst) == self.config:
                raise PermissionError("read-only")
            return replace(src, dst)

        with patch.object(os, "replace", side_effect=deny_config):
            state = self.finish(self.start())
        self.assertTrue(state["last_error"])
        self.assert_rolled_back(state)
        self.assertEqual(self.read_config(), original)
        self.assertFalse(list(self.config.parent.glob("*.tmp")))

    def test_cancellation_during_trial(self):
        self.hid.on_trial = self.bridge.optimizer_stop
        state = self.finish(self.start())
        self.assertIsNone(state["last_error"])
        self.assert_rolled_back(state)
        self.assertEqual(self.read_config(), {})

    def test_device_failure_during_trial(self):
        def unplug():
            raise OSError("USB unavailable")

        self.hid.on_trial = unplug
        state = self.finish(self.start())
        self.assertIn("USB unavailable", state["last_error"])
        self.assert_rolled_back(state)
        self.assertEqual(self.read_config(), {})

    def pick(self, action, selection):
        webview = SimpleNamespace(FileDialog=SimpleNamespace(OPEN=10, FOLDER=20))
        self.bridge._window = SimpleNamespace(
            create_file_dialog=lambda *args, **kwargs: (str(selection),) if selection else None)
        with patch.dict(sys.modules, {"webview": webview}):
            return self.bridge.optimizer_config(action)

    def test_choose_folder_persist_create_then_restore_default(self):
        folder = self.config.parents[1] / "自选 目录"
        folder.mkdir(parents=True)
        path = folder / "settings.json"
        result = self.pick("folder", folder)
        self.assertTrue(result["ok"], result)
        self.assertFalse(result["state"]["settings_default"])
        self.assertEqual(opt.ChannelOptimizer().config, path)
        self.assertFalse(path.exists())
        self.assertTrue(self.bridge.optimizer_config("create")["ok"])
        self.assertEqual(json.loads(path.read_bytes()), {})
        self.assertFalse(self.config.exists())
        self.assertTrue(self.bridge.optimizer_config("default")["state"]["settings_default"])
        self.assertEqual(opt.ChannelOptimizer().config, self.config)
        self.assertFalse(self.config.exists())
        self.assertTrue(path.exists())

    def test_choose_existing_file_and_cancel(self):
        path = self.config.parents[1] / "自选" / "settings.json"
        path.parent.mkdir(parents=True)
        path.write_text('{"trackerNames":{"LHR-1":"腰"}}', encoding="utf-8-sig")
        self.assertTrue(self.pick("choose", path)["ok"])
        self.assertTrue(self.pick("choose", None)["cancelled"])
        self.assertEqual(self.worker.config, path)
        est = self.bridge.optimizer_estimate("quick", "A")
        self.assertFalse(est["config_missing"] or est["config_default"])
        state = self.finish(self.bridge.optimizer_start("quick", "A", est["config_path"]))
        self.assertTrue(state["result"]["saved"])
        self.assertFalse(self.config.exists())
        self.assertEqual(opt._load(path)["trackerNames"]["LHR-1"], "腰")

    def test_reject_wrong_files_and_invalid_choices(self):
        self.write_config({})
        for path in (self.config.with_name("dongle.json"), self.worker.directory / "settings.json"):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"{}")
            self.assertFalse(self.pick("choose", path)["ok"])
        self.worker._choice.write_bytes(b"{")
        other = opt.ChannelOptimizer()
        with self.assertRaises(ValueError):
            other.prepare_config(create=True)
        other.select_config()
        self.assertTrue(other.prepare_config())

    def test_busy_device_cannot_change_target(self):
        results = []
        self.hid.on_trial = lambda: results.append(self.bridge.optimizer_config("default"))
        self.assert_saved(self.finish(self.start()))
        self.assertFalse(results[0]["ok"])

    def test_shared_settings_compatible_with_all_three_planners(self):
        policy = {"fourWaySplit": True, "wiredPair": ["A", "B"], "blacklist": [2404],
                  "tuning": {"cleanBaseline": True}}
        self.write_config({"doormanChannels": policy, "trackerNames": {"LHR-X": "腰部"}})
        with patch.object(FakeRadio, "minimum", 4):
            self.assert_saved(self.finish(self.start()))
        result = self.read_config()
        self.assertEqual(result["trackerNames"], {"LHR-X": "腰部"})
        for key, value in policy.items():
            self.assertEqual(result["doormanChannels"][key], value)
        channels = result["doormanChannels"]["dongles"]["A"]["channels"]
        self.assertGreaterEqual(len(set(channels)), 5)
        self.assertNotIn(2404, channels)
        self.assertTrue(set(channels) <= set(opt.FREQ))

    def test_missing_settings_after_success_does_not_restore_partial_file(self):
        self.assert_saved(self.finish(self.start()))
        self.config.unlink()
        before = self.hid.masks.copy()
        self.assertFalse(self.bridge.optimizer_restore()["ok"])
        self.assertEqual(before, self.hid.masks)
        self.assertFalse(self.config.exists())


if __name__ == "__main__":
    unittest.main()
