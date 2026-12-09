"""Exercise stage 5 routing with one isolated loopback driver. No hardware commands."""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import time


def exercise(reader):
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen(1)
        server.settimeout(4)
        environment = dict(os.environ, LH_TELEMETRY_PORT=str(server.getsockname()[1]))
        with subprocess.Popen([reader], env=environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
            def poll(request=None):
                line = json.dumps(request) if request else "snapshot"
                process.stdin.write((line + "\n").encode())
                process.stdin.flush()
                return json.loads(process.stdout.readline())["workspace"]

            def wait(predicate):
                deadline = time.monotonic() + 4
                while time.monotonic() < deadline:
                    current = poll()
                    if predicate(current):
                        return current
                    time.sleep(.025)
                raise AssertionError("Reader did not reach expected state")

            def command(number, action, **args):
                return poll(dict(id=number, kind="workspace", action=action, args=args))

            try:
                assert not poll()["spatial"]["fresh"]
                with server.accept()[0] as peer:
                    peer.settimeout(4)
                    with peer.makefile("rb") as stream:
                        def send(**data):
                            peer.sendall((json.dumps(data) + "\n").encode())

                        send(type="hello", host="isolated-test")
                        serial = "TEST-TRACKER"
                        send(type="state", t=time.monotonic(), devices=[dict(serial=serial, role="tracker", connected=True,
                             valid=True, p=[0.6, 1.4, -1.3])], room={"id":"TEST-ROOM","epoch":7})
                        send(type="log", t=time.monotonic(), level="WARN", serial=serial, text="loopback diagnostic")
                        snapshot = wait(lambda w: w["spatial"]["fresh"] and w["diagnostics"]["events"])
                        generation = snapshot["spatial"]["generation"]
                        assert snapshot["spatial"]["devices"][0]["p"] == [0.6, 1.4, -1.3]
                        assert snapshot["diagnostics"]["events"][-1]["text"] == "loopback diagnostic"

                        command(1, "spatial", cmd="identify", serial=serial, generation=generation)
                        command(2, "diag.report")
                        identify, report = (json.loads(stream.readline()) for _ in range(2))
                        assert identify["cmd"] == "identify" and identify["serial"] == serial
                        assert report["cmd"] == "saveReport"
                        # Replies can arrive out of order. Neither client's reply consumes the other's.
                        send(type="reply", id=report["id"], ok=False, error="Test disk full")
                        send(type="reply", id=identify["id"], ok=True)
                        answer = wait(lambda w: w["spatial_results"] and w["diagnostics"]["replies"])
                        assert answer["spatial_results"][-1] == {"id": 1, "ok": True, "error": ""}
                        assert answer["diagnostics"]["replies"][-1] == {"id": 2, "ok": False, "error": "Test disk full"}
                        stale = command(3, "spatial", cmd="identify", serial=serial, generation=generation+1)
                        assert stale["spatial_results"][-1]["id"] == 3 and not stale["spatial_results"][-1]["ok"]
                        command(4, "spatial", cmd="identify", serial=serial, generation=generation)
                        assert json.loads(stream.readline())["cmd"] == "identify"

                final = wait(lambda w: not w["spatial"]["fresh"] and w["spatial_results"][-1]["id"] == 4)
                assert not final["spatial_results"][-1]["ok"] and not final["spatial"]["devices"]
                assert sum(r["text"] == "loopback diagnostic" for r in final["diagnostics"]["events"]) == 1
            finally:
                process.stdin.close()


if __name__ == "__main__":
    exercise(Path(sys.argv[1]).resolve())
