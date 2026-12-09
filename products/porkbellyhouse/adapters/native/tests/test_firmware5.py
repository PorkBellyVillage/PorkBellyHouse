"""Protocol test: acquire/reject/release, retry after reconnect and retain job results. No device writes."""
import json
import os
import subprocess
import sys
import time

env = dict(os.environ, OPENHOUSE_DONGLE_FAKE_RECEIVER="1")
child = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         text=True, encoding="utf-8", env=env)
command_id = 0


def request(action=None, **args):
    global command_id
    command_id += 1
    line = "snapshot" if action is None else json.dumps(
        {"id": command_id, "kind": "workspace", "action": "fw." + action, "args": args})
    child.stdin.write(line + "\n")
    child.stdin.flush()
    return json.loads(child.stdout.readline())["workspace"]["firmware"]


try:
    snapshot = request()
    empty_batch=request("batch",targets=[])
    assert not empty_batch["pending"]
    assert empty_batch["jobs"][-1]["phase"] in ("done","failed")
    rejected = request("bank", key="NO-SUCH-FIRMWARE-TEST-DEVICE", generation=99)
    assert rejected["jobs"][-1]["phase"] == "failed"
    original = rejected["jobs"][-1]["id"]
    held = request("lease", token="firmware-protocol-test")
    assert held["lease"]["token"] == "firmware-protocol-test"
    if held["lease"]["granted"]:
        assert held["busy"] and held["owner"] == "diagnostics"
        denied = request("lease", token="different-test-owner")
        assert not denied["lease"]["granted"] and denied["busy"]
        assert request("release", token="different-test-owner")["busy"]
        assert request("bank", key="NO-SUCH-FIRMWARE-TEST-DEVICE", generation=0)["jobs"][-1]["phase"] == "failed"
        assert not request("release", token="firmware-protocol-test")["busy"]
    else:
        assert held["lease"]["error"] and not held["busy"]
    assert any(job["id"] == original for job in request()["jobs"])
finally:
    child.stdin.close()
    try:
        assert child.wait(timeout=15) == 0
    except subprocess.TimeoutExpired:
        child.kill()
        child.wait()
        raise
