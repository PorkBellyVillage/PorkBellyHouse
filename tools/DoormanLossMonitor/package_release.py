"""Build the Windows recorder as a portable EXE or a directory ZIP."""
import argparse
import hashlib
import importlib.metadata
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
DESKTOP = REPO / "products/porkbellyhouse"
PRODUCT = json.loads((DESKTOP / "packaging/product.json").read_text(encoding="utf-8"))
VERSION = tomllib.loads((DESKTOP / "desktop/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
APP = "PorkBelly-LogRecorder"
EXE_NAME = "日志记录器.exe"
UI_FILES = ("icon.ico", "icon.png", "index.html")
# MSYS2 mingw-w64-ucrt-x86_64-hidapi 0.15.0-2, ucrt64/bin/libhidapi-0.dll
HID_SHA256 = "e86e78a58b2711ac476826e6e0846a1ad80313fcad30c3c4b00b2b4ca92c28ae"


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verify_hid(path):
    if digest(path) != HID_SHA256:
        raise ValueError(f"Unexpected HID library: {path}. See RELEASE.md")
    return path


def provenance():
    pins = {}
    for line in (HERE / "requirements-build.txt").read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        name, expected = line.split("==")
        if importlib.metadata.version(name) != expected:
            raise RuntimeError(f"Expected {line} in build environment")
        pins[name] = expected
    sources = [HERE / name for name in (
        "channel_optimizer.py", "doorman_loss_monitor.py", "multi_receiver_coop.py",
        "DoormanLossMonitor.spec", "package_release.py", "requirements-build.txt",
    )] + [HERE / "ui" / name for name in UI_FILES]
    sources.extend([DESKTOP / "desktop/Cargo.toml", DESKTOP / "packaging/product.json"])
    hashes = {p.relative_to(REPO).as_posix(): digest(p) for p in sources}

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=REPO).decode().strip()

    return dict(repository=PRODUCT["repository"], version=VERSION,
                commit=git("rev-parse", "HEAD"),
                modified_inputs=bool(git("status", "--porcelain", "--", *hashes)),
                inputs=hashes, python=platform.python_version(), dependencies=pins)


def sign(exe, thumbprint, timestamp):
    tool = shutil.which("signtool.exe")
    if not tool:
        raise RuntimeError("Run from a Windows SDK developer shell with SignTool")
    subprocess.run([tool, "sign", "/sha1", thumbprint, "/fd", "SHA256",
                    "/tr", timestamp, "/td", "SHA256", str(exe)], check=True)
    subprocess.run([tool, "verify", "/pa", "/tw", str(exe)], check=True)
    check = """
    $s = Get-AuthenticodeSignature -LiteralPath $env:PBH_TARGET
    if ($s.Status -ne 'Valid' -or !$s.TimeStamperCertificate -or
        $s.SignerCertificate.Thumbprint -ne $env:PBH_CERT) { exit 1 }
    """
    subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", check],
                   env=dict(os.environ, PBH_TARGET=str(exe), PBH_CERT=thumbprint), check=True)


def verify_assets(folder, onefile):
    if onefile:
        from PyInstaller.archive.readers import CArchiveReader
        archive = CArchiveReader(str(folder / EXE_NAME))
        read = archive.extract
    else:
        def read(name):
            return (folder / "_internal" / name).read_bytes()

    if hashlib.sha256(read("libhidapi-0.dll")).hexdigest() != HID_SHA256:
        raise RuntimeError("Packaged HID library mismatch")
    for name in UI_FILES:
        if read(str(Path("ui") / name)) != (HERE / "ui" / name).read_bytes():
            raise RuntimeError(f"UI asset mismatch: {name}")


def build(stage, args):
    info = provenance()
    if args.sign_thumbprint and info["modified_inputs"]:
        raise RuntimeError("Commit the release inputs before signing")
    subprocess.run([sys.executable, "-m", "PyInstaller", "--log-level", "WARN",
                    "--workpath", str(stage / "work"), "--distpath", str(stage / "out"),
                    "DoormanLossMonitor.spec", *(["--", "--onefile"] if args.onefile else [])],
                   cwd=HERE, check=True,
                   env=dict(os.environ, PYINSTALLER_CONFIG_DIR=str(stage / "cache")))
    folder = stage / "out" if args.onefile else stage / "out" / APP
    exe = folder / EXE_NAME
    if not exe.is_file() or provenance() != info:
        raise RuntimeError("Missing executable or build inputs changed")
    if args.onefile and set(folder.iterdir()) != {exe}:
        raise RuntimeError("Standalone build produced unexpected sidecar files")
    verify_assets(folder, args.onefile)
    if args.sign_thumbprint:
        sign(exe, args.sign_thumbprint, args.timestamp_url)
    info["format"] = "onefile" if args.onefile else "onedir"
    info["signing_thumbprint"] = args.sign_thumbprint
    info["files"] = {p.relative_to(folder).as_posix(): digest(p)
                     for p in sorted(folder.rglob("*")) if p.is_file()}
    metadata = json.dumps(info, indent=2, ensure_ascii=False) + "\n"
    output = HERE / "dist" / ("preview" if args.unsigned else "signed")
    output.mkdir(exist_ok=True, parents=True)
    if args.onefile:
        single = output / "single"
        single.mkdir(exist_ok=True)
        checksum = info["files"][EXE_NAME]
        exe.replace(single / EXE_NAME)
        (output / "single.BUILD.json").write_text(metadata, encoding="utf-8")
        (output / "single.sha256").write_text(f"{checksum}  single/{EXE_NAME}\n", encoding="utf-8")
        print(single / EXE_NAME, checksum)
        return
    (folder / "BUILD.json").write_text(metadata, encoding="utf-8")
    stem = APP + ("-unsigned" if args.unsigned else "")
    archive = stage / (stem + ".zip")
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for name in [*info["files"], "BUILD.json"]:
            z.write(folder / name, f"{APP}/{name}")
    with zipfile.ZipFile(archive) as z:
        for name, expected in info["files"].items():
            if hashlib.sha256(z.read(f"{APP}/{name}")).hexdigest() != expected:
                raise RuntimeError(f"Archive verification failed: {name}")
        if json.loads(z.read(f"{APP}/BUILD.json")) != info:
            raise RuntimeError("Bad manifest")
    checksum = digest(archive)
    archive.replace(output / archive.name)
    (output / "SHA256SUMS.txt").write_text(f"{checksum}  {archive.name}\n", encoding="utf-8")
    (output / "BUILD.json").write_text(metadata, encoding="utf-8")
    print(output / archive.name, checksum)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--onefile", action="store_true", help="Produce just the standalone EXE")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--unsigned", action="store_true", help="Create a local preview package")
    mode.add_argument("--sign-thumbprint", type=str.upper, help="Current user's code signing certificate")
    parser.add_argument("--timestamp-url")
    args = parser.parse_args()
    if args.unsigned:
        if args.timestamp_url:
            parser.error("--timestamp-url requires signing")
    elif not re.fullmatch(r"[0-9A-F]{40}", args.sign_thumbprint) or not re.fullmatch(
            r"https?://\S+", args.timestamp_url or ""):
        parser.error("Signing requires a certificate thumbprint and --timestamp-url")
    if sys.platform != "win32" or sys.version_info[:2] != (3, 12) or sys.maxsize <= 2**32:
        parser.error("Use 64-bit Windows Python 3.12")
    (HERE / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=HERE / "build") as tmp:
        build(Path(tmp), args)


if __name__ == "__main__":
    main()
