"""Run the real manager against a disposable, loopback-only Proxmox simulator."""
import json
import os
import re
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import closing, contextmanager
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

BINARY = Path(sys.argv[1]).resolve()
HOST = "127.0.0.1"
PRIVATE = secrets.token_hex(20)
NODE = dict(type="node", node="lab", status="online")
ALLOWED = [dict(vmid=201, type="lxc", name="demo", node="lab"),
           dict(vmid=202, type="qemu", name="desktop", node="lab")]
GUESTS = {g["vmid"]: dict(g, status="stopped", template=0) for g in ALLOWED}
GUESTS[203] = dict(GUESTS[201], vmid=203, name="other")
writes, polls = [], []
tasks = {}
current_override = {}
fail_task = False
pve_denied = False


class Proxmox(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send_data(self, data, status=200):
        body = json.dumps({"data": data}).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = unquote(urlsplit(self.path).path).removeprefix("/api2/json/")
        if path == "cluster/resources":
            return self.send_data([NODE, *GUESTS.values()])
        if path == "nodes/lab/status":
            return self.send_data({"pveversion": "pve-manager/9.3.1/fixture"})
        if path == "nodes/lab/tasks":
            return self.send_data([dict(type="vzstart", id="201", user=PRIVATE, upid=PRIVATE,
                                        starttime=1750000000, endtime=1750000002, status="OK")])
        if path == "nodes/lab/apt/update":
            return self.send_data([dict(Package="test-package", OldVersion="1", Version="2",
                                        Description=PRIVATE)])
        if path in tasks:
            polls.append(path)
            return self.send_data(dict(status="stopped", exitstatus=tasks[path]))
        match = re.fullmatch(r"nodes/lab/(lxc|qemu)/(\d+)/(status/current|config)", path)
        if match and (row := GUESTS.get(int(match[2]))) and match[1] == row["type"]:
            data = dict(row, hostname=row["name"], digest="a" * 40)
            if match[3] == "status/current":
                data.update(current_override)
            return self.send_data(data)
        return self.send_data(None, 404)

    def do_POST(self):
        target = urlsplit(self.path)
        path = target.path.removeprefix("/api2/json/")
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        params = json.loads(body) if body.startswith("{") else parse_qs(body, keep_blank_values=True)
        writes.append((path, params, parse_qs(target.query, keep_blank_values=True)))
        match = re.fullmatch(r"nodes/lab/(lxc|qemu)/(\d+)/status/(start|shutdown)", path)
        if not match:
            return self.send_data(PRIVATE, 400)
        if pve_denied:
            return self.send_data(PRIVATE, 403)
        kind, vmid, action = match.groups()
        worker = ("vz" if kind == "lxc" else "qm") + action
        upid = f"UPID:lab:{len(writes):08X}:00000002:68000000:{worker}:{vmid}:lab@pve!hostable:"
        tasks[f"nodes/lab/tasks/{upid}/status"] = PRIVATE if fail_task else "OK"
        if not fail_task:
            GUESTS[int(vmid)]["status"] = "running" if action == "start" else "stopped"
        self.send_data(upid)

    do_PUT = do_DELETE = do_POST


def request(path, payload=None, *, expected=(200,), auth=True):
    headers = {"Content-Type": "application/json"}
    if auth:
        headers["Authorization"] = "Bearer " + Path("admin-token").read_text().strip()
    with closing(HTTPConnection(HOST, port, timeout=12)) as conn:
        conn.request("GET" if payload is None else "POST", "/api/" + path,
                     None if payload is None else json.dumps(payload), headers)
        response = conn.getresponse()
        body = response.read().decode()
    assert PRIVATE not in body, "Proxmox private details leaked"
    assert response.status in expected, (path, response.status, expected)
    return json.loads(body) if response.status == 200 else None


@contextmanager
def manager(api, scope):
    global port
    with socket.socket() as sock:
        sock.bind((HOST, 0))
        port = sock.getsockname()[1]
    env = dict(os.environ, HOSTABLE_DATA_DIR=os.getcwd(), HOSTABLE_CONFIG_FILE="empty.env",
               PORT=str(port), HOSTABLE_BIND=HOST, HOSTABLE_PVE_READ_ONLY="true",
               HOSTABLE_POWER_GUESTS=scope, PROXMOX_API_URL=api, PROXMOX_NODE="lab",
               PROXMOX_TOKEN_ID="lab@pve!hostable", PROXMOX_TOKEN_SECRET=PRIVATE,
               DATABASE_URL=f"sqlite://{os.getcwd()}/test.db?mode=rwc")
    with open("service.log", "ab") as log:
        process = subprocess.Popen([str(BINARY), "start"], env=env, stdout=log, stderr=log)
        try:
            for _ in range(100):
                try:
                    request("health", auth=False)
                    break
                except OSError:
                    if process.poll() is not None:
                        raise RuntimeError("Manager exited during startup")
                    time.sleep(.1)
            else:
                raise RuntimeError("Manager startup timed out")
            yield
        finally:
            process.terminate()
            process.wait(timeout=10)


def power(vmid, action):
    row = GUESTS[vmid]
    return dict(node=row["node"], type=row["type"], name=row["name"],
                action=action, confirmation=vmid)


def reject(path, body):
    before = len(writes)
    request(path, body, expected=range(400, 500))
    assert len(writes) == before, "Rejected request made a write"


def exercise(api):
    global fail_task, pve_denied
    path, draft = "guests/201/power", power(201, "start")
    with manager(api, ""):
        assert not any(row.get("canPower") for row in request("stats")["guests"])
        reject(path, draft)

    with manager(api, json.dumps(ALLOWED)):
        stats = request("stats")
        assert stats["readOnly"]
        assert {row["vmid"] for row in stats["guests"] if row.get("canPower")} == {201, 202}
        request("node/activity", auth=False, expected=(401,))
        activity = request("node/activity")
        assert activity["data"] == [dict(type="vzstart", vmid=201, starttime=1750000000,
                                         endtime=1750000002, status="OK")]
        assert "9.3.1" in activity["pveVersion"]
        assert activity["updates"] == [dict(name="test-package", current="1", version="2")]
        print("PASS: sanitized node activity and pending package versions")

        request(path, draft, auth=False, expected=(401,))
        reject("guests/203/power", power(203, "start"))
        for invalid in ({"confirmation": 202}, {"node": "other"}, {"name": "renamed"},
                        {"type": "qemu"}, {"action": "stop"}, {"action": "restart"},
                        {"forceStop": 1}, {"action": "shutdown"}):
            reject(path, draft | invalid)
        for change in ({"template": 1}, {"lock": "backup"}, {"name": "replacement"}):
            original = GUESTS[201]
            GUESTS[201] = original | change
            reject(path, power(201, "start"))
            GUESTS[201] = original
        # A valid cluster row does not override a more recent per-guest status.
        for change in ({"name": "replacement"}, {"vmid": 203}, {"status": "running"},
                       {"ha": {"managed": 1}}, {"lock": "migration"}, {"template": 1}):
            current_override.update(change)
            reject(path, draft)
            current_override.clear()
        NODE["status"] = "offline"
        reject(path, draft)
        NODE["status"] = "online"
        for prefix in ("lxc", "lxcs"):
            for action in ("start", "stop", "restart"):
                reject(f"{prefix}/201/{action}", {})
        assert not writes
        print("PASS: permission scope, identity, confirmation, guest state and legacy power routes")

        current_override["qmpstatus"] = "paused"
        reject("guests/202/power", power(202, "start"))
        current_override.clear()
        pve_denied = True
        request(path, draft, expected=range(400, 600))
        assert len(writes) == 1 and not polls, "Denied Proxmox write was retried"
        pve_denied = False
        for guest in ALLOWED:
            vmid, kind = guest["vmid"], guest["type"]
            path = f"guests/{vmid}/power"
            for action in ("start", "shutdown"):
                for fail_task in (True, False):
                    before, checked = len(writes), len(polls)
                    request(path, power(vmid, action),
                            expected=range(400, 600) if fail_task else (200,))
                    assert len(writes) == before + 1 and len(polls) > checked
                    route, body, query = writes[-1]
                    assert route == f"nodes/lab/{kind}/{vmid}/status/{action}"
                    assert not query
                    expected = {"forceStop": ["0"], "timeout": ["60"]} if action == "shutdown" else {}
                    assert body == expected, "Unexpected power request flags"
                reject(path, power(vmid, action))  # duplicate after successful transition
        print("PASS: guest starts, graceful shutdown, task failure redaction and duplicate rejection")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder, ThreadingHTTPServer((HOST, 0), Proxmox) as server:
        previous = os.getcwd()
        os.chdir(folder)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            Path("empty.env").touch()
            exercise(f"http://{HOST}:{server.server_port}/api2/json")
        finally:
            server.shutdown()
            os.chdir(previous)
