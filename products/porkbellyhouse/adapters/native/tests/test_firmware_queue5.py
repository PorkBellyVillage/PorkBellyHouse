"""Two synthetic receivers and a metadata-only package exercise queuing, cancellation and failure without writes."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

with tempfile.TemporaryDirectory() as tmp:
    root=Path(tmp)
    exe=root/Path(sys.argv[1]).name
    shutil.copy2(sys.argv[1],exe)
    folder=root/"payload/firmwares/dongle"
    folder.mkdir(parents=True)
    # No bank entries: even an accidental attempt to write must fail before touching a board.
    with zipfile.ZipFile(folder/"nekovr_sync.zip","w") as archive:
        archive.writestr("board.json",'{"firmware":"0x0041"}')
    env=dict(os.environ,OPENHOUSE_DONGLE_FAKE_RECEIVER="2",LH_TELEMETRY_PORT="0")
    proc=subprocess.Popen([exe],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,encoding="utf-8",env=env)
    serial=0
    def read(action=None,**args):
        global serial
        serial+=1
        data="snapshot" if not action else json.dumps({"id":serial,"kind":"workspace","action":"fw."+action,"args":args})
        proc.stdin.write(data+"\n");proc.stdin.flush()
        return json.loads(proc.stdout.readline())["workspace"]["firmware"]
    try:
        hosts=[t for t in read()["targets"] if t["key"] in ("OHDG-FAKE001","OHDG-FAKE002")]
        assert len(hosts)==2 and all(t["latest"]==65 for t in hosts),hosts
        # A stale confirmation does not write or silently add another receiver.
        wrong=[dict(hosts[0],generation=999)]
        assert read("batch",targets=wrong)["jobs"][-1]["phase"]=="failed"
        batch=read("batch",targets=hosts)
        if batch["jobs"][-1].get("detail")!="USB is in use.":
            assert batch["busy"] and batch["pending"]==1,batch["jobs"]
            first,second=batch["jobs"][-2:]
            assert {first["key"],second["key"]}=={h["key"] for h in hosts}
            cancelled=read("cancel-pending")
            assert cancelled["pending"]==0 and cancelled["jobs"][-1]["phase"]=="cancelled"
            end=time.monotonic()+18
            while time.monotonic()<end:
                state=read()
                if not state["busy"]:break
                time.sleep(.08)
            assert state["jobs"][-2]["phase"]=="failed"
            assert state["jobs"][-2]["detail"]=="No compatible firmware image is available."
        else:
            assert not batch["busy"] and not batch["pending"]
    finally:
        proc.stdin.close()
        try: proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            proc.kill();proc.wait();raise
