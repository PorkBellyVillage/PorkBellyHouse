# -*- mode: python ; coding: utf-8 -*-


from pathlib import Path

root = Path(SPECPATH)
dll = next((p for p in (root / "libhidapi-0.dll", root.parents[1] / "build/libhidapi-0.dll")
            if p.is_file()), None)

a = Analysis(
    ['doorman_loss_monitor.py'],
    pathex=[str(root), 'work/rf-deps'],
    binaries=[(str(dll), ".")] if dll else [],
    datas=[(str(root / "ui"), "ui")],
    hiddenimports=["multi_receiver_coop"],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[],
    noarchive=False,
    optimize=0,
)
pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.datas,
    [],
    name='DoormanLossMonitor',
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=True,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=False,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
)
