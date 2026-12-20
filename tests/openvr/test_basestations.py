"""Check helper startup and driver disconnect without a Bluetooth adapter."""
import json
import os
import subprocess
import sys
import time


def check_disconnect(helper, library, idle):
    env = dict(os.environ, OPENHOUSE_LIGHTHOUSE_BLE=library, LH_TEST_BLE_NO_ADAPTER="1")
    with subprocess.Popen([helper], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        try:
            if idle:
                time.sleep(0.5)
                assert child.poll() is None, "Helper exited before disconnect"
            child.stdin.close()
            # Bound the output with the pipe. A loop flooding status messages must
            # fail the test without accumulating unbounded output in the runner.
            returncode = child.wait(timeout=5)
            assert returncode == 0, returncode
            states = [json.loads(line) for line in child.stdout]
        finally:
            if child.poll() is None:
                child.kill()
    statuses = [s for s in states if s.get("type") == "status"]
    assert 1 <= len(statuses) <= 4, len(statuses)
    assert all(s["library"] is True and s["adapter"] is False for s in statuses), statuses


if __name__ == "__main__":
    check_disconnect(sys.argv[1], sys.argv[2], idle=False)
    check_disconnect(sys.argv[1], sys.argv[2], idle=True)
