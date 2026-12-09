"""Exercise the real loopback client independently of the user's running VR driver."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import time

def usb_sessions(frame):
    return {r["serial"]: (r["generation"], len(r["slots"]))
            for r in frame["receivers"] if r["ready"]}

def exercise(reader, expect_receivers):
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen(1)
        server.settimeout(5)
        env = dict(os.environ, LH_TELEMETRY_PORT=str(server.getsockname()[1]))
        with subprocess.Popen([reader], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env) as proc:
            def poll():
                proc.stdin.write(b"snapshot\n")
                proc.stdin.flush()
                return json.loads(proc.stdout.readline())
            try:
                assert poll()["driver"] == "offline"
                with server.accept()[0] as peer:
                    peer.sendall(b'{"type":"hello","version":"test"}\n')
                    def send_state(at):
                        line = json.dumps({"type":"state","t":at,"devices":[],"receivers":[]})
                        peer.sendall((line+"\n").encode())
                    def wait(state):
                        until = time.monotonic()+4
                        while time.monotonic()<until:
                            sample = poll()
                            if sample["driver"] == state:
                                return sample
                            time.sleep(.05)
                        raise AssertionError("missing telemetry state " + state)
                    send_state(time.monotonic())
                    observed = wait("live")
                    if expect_receivers is not None:
                        deadline = time.monotonic() + 8
                        while len(usb_sessions(observed)) != expect_receivers:
                            if time.monotonic() >= deadline:
                                raise AssertionError("Expected USB receivers did not become ready")
                            time.sleep(.1)
                            send_state(time.monotonic())
                            observed = wait("live")
                    send_state(time.monotonic()-8)
                    stale = wait("stale")
                final = wait("offline")
                before = usb_sessions(observed)
                for transition in (stale, final):
                    after = usb_sessions(transition)
                    assert all(after.get(serial) == identity for serial, identity in before.items())
                    if expect_receivers is not None:
                        assert len(after) == expect_receivers
                print("Telemetry live -> stale -> disconnected. USB receiver counts:",
                      len(usb_sessions(observed)), len(usb_sessions(final)))
            finally:
                proc.stdin.close()

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reader", type=Path)
    parser.add_argument("--expect-receivers", type=int)
    args = parser.parse_args()
    exercise(args.reader.resolve(), args.expect_receivers)
