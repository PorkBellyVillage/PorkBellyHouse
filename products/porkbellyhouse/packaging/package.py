"""Assemble the workbench, offline driver and its platform tools into one portable release."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile

HERE = Path(__file__).resolve().parent
PROJECT = HERE.parent
CHANNEL = json.loads((HERE / "product.json").read_text())
PRODUCT = CHANNEL["product"]
CLI = ("lhtool", "lhcapture", "lhviz", "lhsession", "openhouse-basestations")
COMPAT = ("openhouse-overlay", "openhouse-updater", "openhouse-viewer", "doorman-dongle-manager")

def write_json(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()

def windows_crt(explicit):
    if explicit:
        return explicit
    locator = Path(os.environ["ProgramFiles(x86)"])/"Microsoft Visual Studio/Installer/vswhere.exe"
    paths = subprocess.check_output([locator, "-latest", "-products", "*", "-utf8", "-find",
        r"VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\vcruntime140.dll"], encoding="utf-8-sig").splitlines()
    if not paths:
        raise ValueError("Supply the x64 Visual C++ redistributable directory with --msvc-redist")
    return Path(paths[0]).parent

def assemble(args, root):
    platform = args.platform
    windows = platform == "windows-x64"
    ext = ".exe" if windows else ""
    payload = args.payload.resolve()
    driver = "driver_lighthouse." + ("dll" if windows else "so")
    version = tomllib.loads((PROJECT/"desktop/Cargo.toml").read_text())["package"]["version"]
    driver_version = (payload/"VERSION.txt").read_text().strip()
    header = (PROJECT.parents[1]/"include/lh/version.hpp").read_text(encoding="utf-8")
    base = re.search(r'^#define LH_VERSION_BASE "([^"]+)"', header, re.MULTILINE).group(1)
    if not re.fullmatch(re.escape(base) + r"(?:-[0-9a-f]{7,40}(?:-dirty)?)?", driver_version):
        raise ValueError(f"Driver payload version mismatch: {driver_version}")
    required = [driver, "VERSION.txt", "LICENSE.txt", "openhouse-installer"+ext,
                "apps/"+("lighthouse.dll" if windows else "liblighthouse.so")]
    required += ["apps/"+tool+ext for tool in (*CLI, *COMPAT)]
    for name in required:
        if not (payload/name).is_file():
            raise FileNotFoundError(payload/name)
    for folder in ["dongle", "radio", "basestation"]:
        if not any((payload/"firmwares"/folder).glob("*")):
            raise ValueError(f"No {folder} firmware in {payload}")
    if not windows and not (payload/"lh-libs").is_dir():
        raise ValueError("Missing Linux driver libraries")
    release = root/"versions"/version
    release.mkdir(parents=True)
    data = release/"payload"
    shutil.copytree(payload, data)
    if windows:
        crt = windows_crt(args.msvc_redist)
        for dll in ("msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"):
            shutil.copy2(crt/dll, release/dll)
        # The stable launcher, cached installer and BLE process can start independently.
        for folder in (root, data, data/"apps"):
            shutil.copy2(crt/"vcruntime140.dll", folder/"vcruntime140.dll")
    else:
        icons = data/"apps/icons"
        icons.mkdir(exist_ok=True)
        shutil.copy2(PROJECT/"ui/assets/brand.svg", icons/"porkbellyhouse.svg")
    launcher = args.binaries/("pbh-firmware-link"+ext)
    shutil.copy2(launcher, root/(PRODUCT+ext))
    shutil.copy2(args.binaries/("porkbellyhouse"+ext), release/(PRODUCT+ext))
    shutil.copy2(args.reader, release/("pbh-reader"+ext))
    for helper in ("pbh-firmware-link","pbh-tool-host"):
        shutil.copy2(args.binaries/(helper+ext),release/(helper+ext))
    # SteamVR and third-party scripts continue to resolve their original executable names.
    # Only the actual VR overlay is started as a separate user interface.
    (data/"apps"/("openhouse-overlay"+ext)).rename(data/"apps"/("pbh-vr-overlay"+ext))
    for name in [data/("openhouse-installer"+ext), *[data/"apps"/(tool+ext) for tool in COMPAT]]:
        shutil.copy2(launcher, name)
    for exe in [root/(PRODUCT+ext), *release.glob("*"+ext), *(data/"apps").iterdir(), data/("openhouse-installer"+ext)]:
        if exe.is_file() and (windows or "." not in exe.name): exe.chmod(0o755)
    (root/"active-version").write_text(version+"\n", encoding="ascii")
    # Keep upstream licensing/build records; the product manifest identifies the files actually shipped.
    files = {f.relative_to(release).as_posix():digest(f) for f in sorted(release.rglob("*")) if f.is_file()}
    provenance = {}
    if (payload/"BUILD.json").is_file():
        provenance=json.loads((payload/"BUILD.json").read_text())
    write_json(release/"release.json", {"product":PRODUCT,"version":version,"driver_version":driver_version,
        "platform":platform,"launcher_abi":CHANNEL["launcher_abi"],"repository":CHANNEL["repository"],
        "source_commit":subprocess.check_output(["git","-C",str(PROJECT),"rev-parse","HEAD"],text=True).strip(),
        "source_dirty":bool(subprocess.check_output(["git","-C",str(PROJECT),"status","--porcelain"],text=True).strip()),
        "native_commit":provenance.get("source_commit"),"driver_sha256":files["payload/"+driver],"files":files})
    return release

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--platform",required=True,choices=["windows-x64","linux-x64"])
    parser.add_argument("--msvc-redist", type=Path, help="directory containing the x64 redistributable CRT DLLs")
    for name in ("binaries","reader","payload","output"): parser.add_argument("--"+name,type=Path,required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.output) as tmp:
        tmp=Path(tmp)
        root=tmp/PRODUCT
        release=assemble(args,root)
        archives=[]
        update=tmp/f"{PRODUCT}-{args.platform}-update.tar.gz"
        with tarfile.open(update,"w:gz",compresslevel=5) as arch:
            for path in sorted(release.rglob("*")):
                if path.is_file(): arch.add(path,arcname=path.relative_to(release).as_posix(),recursive=False)
        archives.append(update)
        if args.platform=="windows-x64":
            portable=tmp/f"{PRODUCT}-{args.platform}.zip"
            with zipfile.ZipFile(portable,"w",zipfile.ZIP_DEFLATED,compresslevel=5) as arch:
                for path in sorted(root.rglob("*")):
                    if path.is_file(): arch.write(path,path.relative_to(tmp).as_posix())
        else:
            portable=tmp/f"{PRODUCT}-{args.platform}.tar.gz"
            with tarfile.open(portable,"w:gz",compresslevel=5) as arch: arch.add(root,arcname=PRODUCT)
        archives.append(portable)
        for file in archives:
            os.replace(file,args.output/file.name)
            print(file.name,digest(args.output/file.name))
if __name__=="__main__":
    main()

