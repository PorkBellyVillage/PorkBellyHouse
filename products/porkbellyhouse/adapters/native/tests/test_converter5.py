"""Exercise the actual console protocol, backup and readback with an isolated fake USB device."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

exe = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    vr = root / "temporary SteamVR"
    console = vr / "tools/lighthouse/bin" / ("win64/lighthouse_console.exe" if os.name == "nt" else "linux64/lighthouse_console")
    console.parent.mkdir(parents=True)
    shutil.copy2(exe, console)
    source = root / "isolated-device.json"
    initial = '{"device_class":"controller","device_serial_number":"LHR-STAGE5-TEST","calibration":0.01234567890123456789}'
    source.write_text(initial, encoding="utf-8")
    env=dict(os.environ,APPDATA=temp,XDG_CONFIG_HOME=temp,PBH_TEST_CONFIG=str(source))
    def run(role,stale=False):
        e=env.copy()
        if stale: e["PBH_TEST_STALE_READBACK"]="1"
        return subprocess.run([exe,vr,role],env=e,capture_output=True,timeout=12)
    first=run("tracker")
    assert first.returncode==0,first.stderr
    assert json.loads(source.read_text())["device_class"] in ("generic_tracker","tracker")
    assert "0.01234567890123456789" in source.read_text()
    backups=list((root/"lh/device-configs").glob("*.original.json"))
    assert len(backups)==1 and backups[0].read_text()==initial
    wrong=run("controller",True)
    assert wrong.returncode==1 and b"still reads" in wrong.stderr,wrong.stderr
    assert run("controller").returncode==0 and source.read_text()==initial
