"""Smoke-test the assembled portable release using an isolated profile and SteamVR fixture."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import time
import zipfile

WINDOWS = os.name == "nt"
EXT = ".exe" if WINDOWS else ""


def extract(archive, dest):
    if zipfile.is_zipfile(archive):
        with zipfile.ZipFile(archive) as source:
            source.extractall(dest)
    else:
        with tarfile.open(archive, "r:gz") as source:
            source.extractall(dest, filter="data")


def verify_routes(runtime, inbox, env):
    inbox.mkdir(parents=True)
    apps = runtime / "payload/apps"
    installer = runtime / "payload" / ("openhouse-installer" + EXT)
    update = apps / ("openhouse-updater" + EXT)
    main = runtime.parents[1] / ("PorkBellyHouse" + EXT)
    with (inbox / "listener.lock").open("w+b") as owner:
        if WINDOWS:
            import msvcrt
            msvcrt.locking(owner.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(owner, fcntl.LOCK_EX | fcntl.LOCK_NB)
        for app, args, expected in [
            (main, [], "page/overview"),
            (installer, [], "page/maintenance"),
            (installer, ["--repair"], "page/repair"),
            (installer, ["--install"], "page/repair"),
            (installer, ["--uninstall"], "page/uninstall"),
            (installer, ["--update"], "page/settings"),
            (update, [], "queue/"),
            (update, ["--device", "LHR-17"], "queue/LHR-17"),
            (update, ["--auto", "--dongle", "OHDG-A1"], "auto/OHDG-A1"),
            (apps / ("doorman-dongle-manager" + EXT), [], "page/overview"),
            (apps / ("openhouse-viewer" + EXT), [], "page/log"),
            (apps / ("openhouse-overlay" + EXT), [], "page/overview"),
            (main, ["--url", "openhouse://update-dongles/?device=LHR-17"], "queue/LHR-17"),
        ]:
            subprocess.run([app, *args], env=env, check=True, timeout=15)
            deadline = time.monotonic() + 10
            while not list(inbox.glob("*.pending")) and time.monotonic() < deadline:
                time.sleep(0.03)
            messages = list(inbox.glob("*.pending"))
            assert len(messages) == 1 and messages[0].read_text() == expected, (app, args, expected)
            messages[0].unlink()
        invalid = subprocess.run([runtime / ("PorkBellyHouse" + EXT), "--url", "openhouse://other"],
                                 env=env, capture_output=True, timeout=10)
        assert invalid.returncode and not list(inbox.glob("*.pending"))


def verify_overlay(apps, temp, env):
    # A probe replaces only the VR child in this fixture. It never opens a headset.
    probe = temp / "SteamVR handoff"
    probe.mkdir()
    forwarder = probe / ("openhouse-overlay" + EXT)
    shutil.copy2(apps / forwarder.name, forwarder)
    source = probe / "probe.rs"
    source.write_text('fn main(){ assert_eq!(std::env::var("OPENHOUSE_NO_UPDATE_CHECK").unwrap(),"1");'
                      ' for arg in std::env::args().skip(1){println!("{}",arg);} }')
    subprocess.run(["rustc", source, "-o", probe / ("pbh-vr-overlay" + EXT)], check=True)
    for args in [["--overlay", "--driver", str(temp / "VR library")], ["--check", str(temp / "VR library")]]:
        result = subprocess.run([forwarder, *args], env=env, capture_output=True, check=True, timeout=10)
        assert result.stdout.decode().splitlines() == args


def verify_linux_install(runtime, temp, env):
    profile = Path(env["XDG_CONFIG_HOME"])
    vr = temp / "Steam library/steamapps/common/SteamVR"
    driver = vr / "drivers/lighthouse/bin/linux64/driver_lighthouse.so"
    driver.parent.mkdir(parents=True)
    original = b"SteamVR fixture driver"
    driver.write_bytes(original)
    (profile / "lh").mkdir(parents=True, exist_ok=True)
    (profile / "lh/installer.json").write_text(json.dumps({"steamvr": str(vr)}))
    # Do not let a fixture invoke polkit or a user service manager.
    commands = temp / "empty command path"
    commands.mkdir()
    child_env = dict(env, PATH=str(commands), OPENHOUSE_DONGLE_FAKE_RECEIVER="2")
    with subprocess.Popen([runtime / "pbh-reader"], cwd=temp, env=child_env,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as child:
        def read(line):
            child.stdin.write(line + "\n")
            child.stdin.flush()
            return json.loads(child.stdout.readline())["repair"]

        sequence = 0
        def run(action, removing=False):
            nonlocal sequence
            sequence += 1
            state = read(json.dumps(dict(id=sequence, kind="repair", action=action, path=str(vr), removing=removing)))
            deadline = time.monotonic() + 20
            while state["phase"] not in ("failed", "blocked", "ready", "complete") and time.monotonic() < deadline:
                time.sleep(.04)
                state = read("snapshot")
            assert state["path"] == str(vr) and state["phase"] == ("ready" if action == "check" else "complete"), state
            return state
        try:
            for intent in ["install", "update", "reinstall"]:
                assert run("check")["intent"] == intent
                run("install")
                assert driver.read_bytes() == (runtime / "payload/driver_lighthouse.so").read_bytes()
                assert Path(str(driver) + ".stock").read_bytes() == original
                if intent == "install":
                    driver.write_bytes(b"liblh session started;openhouse-version:0.9.0;")
            applications = profile / "applications"
            visible = [p for p in applications.glob("*.desktop") if "NoDisplay=true" not in p.read_text()]
            assert len(visible) == 1 and "Name=PorkBellyHouse" in visible[0].read_text()
            assert " --url %u" in (applications / "openhouse-url.desktop").read_text()
            config = vr.parents[2] / "config"
            assert json.loads((config / "vrappconfig/openhouse.overlay.vrappconfig").read_text())["autolaunch"]
            assert run("check", True)["intent"] == "uninstall"
            run("uninstall", True)
            assert driver.read_bytes() == original and not list(applications.glob("*.desktop"))
        finally:
            child.stdin.close()


def verify_windows_desktop(runtime, inbox, env):
    import ctypes
    from ctypes import wintypes

    user = ctypes.windll.user32
    callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user.EnumWindows.argtypes = [callback, wintypes.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    user.IsWindowVisible.argtypes = [wintypes.HWND]
    user.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    env = dict(env, OPENHOUSE_NO_UPDATE_CHECK="1", OPENHOUSE_DONGLE_FAKE_RECEIVER="2")
    link = "openhouse://update-dongles?device=LHR-FIXTURE"
    process = subprocess.Popen([runtime / "PorkBellyHouse.exe", "--url", link], env=env)
    windows = []

    @callback
    def find(hwnd, _):
        pid = wintypes.DWORD()
        user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value == process.pid and user.IsWindowVisible(hwnd):
            title = ctypes.create_unicode_buffer(256)
            user.GetWindowTextW(hwnd, title, len(title))
            if "PorkBellyHouse" in title.value:
                windows.append(hwnd)
        return True

    try:
        deadline = time.monotonic() + 20
        while not windows and time.monotonic() < deadline and process.poll() is None:
            user.EnumWindows(find, 0)
            time.sleep(.05)
        assert windows, "Cold URI launch did not create the workbench window"
        # Send through the product binary and retain the original desktop PID.
        # The existing window consumes the message on its periodic inbox tick.
        result = subprocess.run([runtime / "PorkBellyHouse.exe", "--overview"], env=env, timeout=6)
        assert result.returncode == 0
        deadline = time.monotonic() + 5
        while list(inbox.glob("*.pending")) and time.monotonic() < deadline:
            time.sleep(.05)
        assert process.poll() is None and not list(inbox.glob("*.pending"))
        user.PostMessageW(windows[0], 0x0010, 0, 0)
        assert process.wait(timeout=10) == 0
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=10)


def verify(archive, installer_test, linux_install, desktop_test):
    with tempfile.TemporaryDirectory(prefix="pbh-stage6-") as directory:
        temp = Path(directory)
        extract(archive, temp)
        root = temp / "PorkBellyHouse"
        version = (root / "active-version").read_text().strip()
        runtime = root / "versions" / version
        apps = runtime / "payload/apps"
        manifest = json.loads((runtime / "release.json").read_text(encoding="utf-8"))
        hashes = {}
        for file in runtime.rglob("*"):
            if file.is_file() and file != runtime / "release.json":
                with file.open("rb") as stream:
                    hashes[file.relative_to(runtime).as_posix()] = hashlib.file_digest(stream, "sha256").hexdigest()
        assert manifest["files"] == hashes and manifest["version"] == version
        profile = temp / "isolated profile"
        env = dict(os.environ, APPDATA=str(profile), LOCALAPPDATA=str(profile), XDG_CONFIG_HOME=str(profile),
                   XDG_DATA_HOME=str(profile), HOME=str(profile), LH_TELEMETRY_PORT="0")
        entry = root / ("PorkBellyHouse" + EXT)
        result = subprocess.run([entry, "--version"], env=env, cwd=temp, capture_output=True, check=True, timeout=15)
        assert version in result.stdout.decode()
        verify_routes(runtime, profile / "PorkBellyHouse/firmware-links", env)
        verify_overlay(apps, temp, env)
        result = subprocess.run([apps / ("lhtool" + EXT), "--help"], env=env, capture_output=True, timeout=10)
        assert b"lhtool capture" in result.stderr
        result = subprocess.run([apps / ("openhouse-basestations" + EXT)], input=b"", env=env,
                                capture_output=True, check=True, timeout=20)
        states = [json.loads(line) for line in result.stdout.splitlines() if line.startswith(b"{")]
        assert any(row.get("type") == "status" and row.get("library") is True for row in states), states
        if installer_test:
            # The installer test detaches its fixture payload to exercise offline repair.
            fake = temp / "fixture" / "versions" / version
            fake.mkdir(parents=True)
            shutil.copy2(entry, fake.parents[1] / entry.name)
            shutil.copy2(root / "active-version", fake.parents[1] / "active-version")
            shutil.copytree(runtime / "payload", fake / "payload")
            test = fake / installer_test.name
            shutil.copy2(installer_test, test)
            subprocess.run([test, runtime / "payload"], env=env, cwd=temp, check=True, timeout=60)
        if linux_install:
            assert not WINDOWS
            verify_linux_install(runtime, temp, env)
        if desktop_test:
            assert WINDOWS
            verify_windows_desktop(runtime, profile / "PorkBellyHouse/firmware-links", env)
        print(f"Verified {manifest['platform']} {version}: {len(hashes)} files, product launcher, CLI, URI, VR and BLE handoffs.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--installer-test", type=Path)
    parser.add_argument("--linux-install-test", action="store_true")
    parser.add_argument("--desktop-test", action="store_true", help="open and close the isolated Windows window")
    options = parser.parse_args()
    verify(options.archive.resolve(), options.installer_test, options.linux_install_test, options.desktop_test)

