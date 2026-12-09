"""An isolated driver receives one targeted radio update and reports the verified version."""
import json
import os
from pathlib import Path
import select
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zipfile

HOST = "OHDG-FAKE001"
DEVICE = "LHR-TEST-RADIO"
OLD = 0x6A000020
commands = []
stop = threading.Event()
done = threading.Event()
errors = []


def serve_client(sock):
    stream = sock.makefile("rb")
    def send(message):
        sock.sendall((json.dumps(message) + "\n").encode())
    try:
        send({"type":"hello","host":"test-driver"})
        while not stop.is_set():
            send({"type":"state","t":time.monotonic(),"receivers":[{"serial":HOST+"/0","slot":0,
                "linked":True,"paired":True,"connected":DEVICE,"radio":OLD+int(done.is_set()),
                "radioOld":not done.is_set(),"update":"done" if done.is_set() else "none"}]})
            if select.select([sock],[],[],.06)[0]:
                data=stream.readline()
                if not data:
                    return
                command=json.loads(data)
                commands.append(command)
                assert command["cmd"]=="updateRadio" and command["receiver"]==HOST+"/0",command
                send({"type":"reply","id":command["id"],"ok":True})
                done.set()
    except (OSError,ValueError):
        pass
    except Exception as error:
        errors.append(error)
    finally:
        stream.close()
        sock.close()


with socket.socket() as server, tempfile.TemporaryDirectory() as temporary:
    root=Path(temporary)
    reader=root/Path(sys.argv[1]).name
    shutil.copy2(sys.argv[1],reader)
    packages=root/"payload"/"firmwares"
    (packages/"dongle").mkdir(parents=True)
    with zipfile.ZipFile(packages/"dongle"/"nekovr_sync.zip","w") as archive:
        archive.writestr("board.json",'{"firmware":"0x0041"}')
    (packages/"radio").mkdir()
    radio=bytearray(0x1080)
    struct.pack_into("<II",radio,0,0x20008000,0x1009)
    struct.pack_into("<I",radio,0x1c,len(radio))
    struct.pack_into("<I",radio,0x24,OLD+1)
    (packages/"radio"/"doorman-radio-wm3.fw").write_bytes(radio)
    server.bind(("127.0.0.1",0))
    server.listen(4)
    server.settimeout(.1)
    def accept():
        while not stop.is_set():
            try: sock,_=server.accept()
            except socket.timeout: continue
            threading.Thread(target=serve_client,args=(sock,),daemon=True).start()
    listener=threading.Thread(target=accept)
    listener.start()
    env=dict(os.environ,LH_TELEMETRY_PORT=str(server.getsockname()[1]),OPENHOUSE_DONGLE_FAKE_RECEIVER="1")
    child=subprocess.Popen([reader],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,encoding="utf-8",env=env)
    def poll(request="snapshot"):
        child.stdin.write((request if isinstance(request,str) else json.dumps(request))+"\n")
        child.stdin.flush()
        return json.loads(child.stdout.readline())["workspace"]["firmware"]
    def until(check):
        deadline=time.monotonic()+12
        while time.monotonic()<deadline:
            value=check(poll())
            if value: return value
            time.sleep(.04)
        raise AssertionError("timed out waiting for isolated firmware state")
    try:
        target=until(lambda s: next((row for row in s["targets"] if row.get("serial")==DEVICE and row["firmware"]==OLD),None))
        poll({"kind":"workspace","action":"fw.radio","id":1,"args":{"key":target["key"],"generation":target["generation"]}})
        job=until(lambda s: next((j for j in s["jobs"] if j["phase"] in ("done","failed")),None))
        assert job["phase"]=="done",job
        assert len(commands)==1 and not errors,(commands,errors)
        # Two paired slots share a fake pair ID. Full target keys must still select exactly one slot.
        assert target["key"]==HOST+"/slot/0/"+target["pair"]
        done.clear()
        def replay_targets(s):
            entries=[t for t in s["targets"] if t["key"] in (HOST,target["key"])]
            return entries if not s["busy"] and len(entries)==2 and any(
                t["kind"]=="radio" and t["firmware"]==OLD and t["latest"]==OLD+1 for t in entries) else None
        selected=until(replay_targets)
        mixed=poll({"kind":"workspace","action":"fw.batch","id":2,"args":{"targets":selected}})
        assert any(j["action"]=="bank" and j["key"]==HOST for j in mixed["jobs"])
        def waiting_host(s):
            if s["busy"] or not any(j["phase"]=="done" and j["id"]!=job["id"] and j["key"]==target["key"] for j in s["jobs"]):
                return None
            return next((j for j in s["jobs"] if j["key"]==HOST and j["phase"]=="waiting"),None)
        pending=until(waiting_host)
        assert "runtime" in pending["detail"] and len(commands)==2,(pending,commands)
        cancelled=poll({"kind":"workspace","action":"fw.cancel-pending","id":3,"args":{}})
        assert cancelled["pending"]==0 and any(j["id"]==pending["id"] and j["phase"]=="cancelled" for j in cancelled["jobs"])
    finally:
        child.stdin.close()
        stop.set()
        listener.join(2)
        try: child.wait(timeout=10)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
            raise
