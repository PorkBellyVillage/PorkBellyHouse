# -*- mode: python ; coding: utf-8 -*-


from pathlib import Path
import sys
from PyInstaller.utils.win32.versioninfo import (
    FixedFileInfo, StringFileInfo, StringStruct, StringTable,
    VarFileInfo, VarStruct, VSVersionInfo,
)

root = Path(SPECPATH)
onefile = "--onefile" in sys.argv[1:]
sys.path.insert(0, str(root))
from package_release import PRODUCT, VERSION, EXE_NAME, UI_FILES, verify_hid

dll = verify_hid(root.parents[1] / "build/libhidapi-0.dll")
numeric = tuple(map(int, VERSION.split("."))) + (0,)
strings = {
    "CompanyName": PRODUCT["repository"].split("/")[0],
    "ProductName": PRODUCT["product"],
    "FileDescription": "PorkBellyHouse 日志记录器",
    "InternalName": "DoormanLossMonitor",
    "OriginalFilename": EXE_NAME,
    "ProductVersion": VERSION,
    "FileVersion": ".".join(map(str, numeric)),
}
resource = VSVersionInfo(
    ffi=FixedFileInfo(filevers=numeric, prodvers=numeric),
    kids=[
        StringFileInfo([StringTable("080404B0", [StringStruct(k, v) for k, v in strings.items()])]),
        VarFileInfo([VarStruct("Translation", [0x0804, 1200])]),
    ],
)

a = Analysis(
    ['doorman_loss_monitor.py'],
    pathex=[str(root)],
    binaries=[(str(dll), ".")],
    datas=[(str(root / "ui" / f), "ui") for f in UI_FILES],
    hiddenimports=["multi_receiver_coop"],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=['hid'],
    noarchive=False,
    optimize=0,
)
pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    *([a.binaries, a.datas] if onefile else []),
    exclude_binaries=not onefile,
    name=Path(EXE_NAME).stem,
    version=resource,
    icon=str(root / 'ui/icon.ico'),
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=False,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
)

if not onefile:
    coll = COLLECT(exe, a.binaries, a.datas, strip=False, upx=False, name="PorkBelly-LogRecorder")
