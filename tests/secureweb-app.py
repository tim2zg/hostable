"""Black-box a staged SecureWeb installation using loopback-only PVE and TLS fixtures."""
import json
import os
import secrets
import ssl
import subprocess
import tempfile
import threading
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from importlib import import_module
from pathlib import Path
from urllib.parse import urlsplit

# Reuse the exact power fixture, including recorded mutations, UPID polling and redaction.
pve = import_module("guest-power")
SOURCE = dict(vmid=311, node="lab", name="old-manager")
TARGET = dict(vmid=312, node="lab", name="staged-gateway")
SCOPE = [dict(g, type="lxc") for g in (SOURCE, TARGET)]
MARKER = "hostable-secureweb-" + secrets.token_hex(16)
MANIFEST = Path("secureweb-install.json")
APP = "secureweb/app"
INSTALL = APP + "/install"
PLAN = dict(vmid=TARGET["vmid"], source_vmid=SOURCE["vmid"], version="0.6.1")
CONFIG = dict(unprivileged=1, description=f"Prepared by operator\n{MARKER}\n")
HEALTH = []


class Hypervisor(pve.Proxmox):
    config_denied = False
    before_start = threading.Event()
    release_start = threading.Event()
    release_start.set()

    def do_POST(self):
        # Simulate an accepted but pending power request, with both guests still stopped.
        if self.path.endswith("/lxc/312/status/start") and not self.release_start.is_set():
            self.before_start.set()
            if not self.release_start.wait(8):
                return self.send_data(pve.PRIVATE, 503)
        super().do_POST()

    def send_data(self, data, status=200):
        if urlsplit(self.path).path.endswith("/lxc/312/config") and status == 200:
            if self.config_denied:
                return super().send_data(pve.PRIVATE, 403)
            data = dict(data, **CONFIG)
        super().send_data(data, status)


class Gateway(BaseHTTPRequestHandler):
    version = PLAN["version"]

    def log_message(self, *args):
        pass

    def do_GET(self):
        HEALTH.append((self.path, bool(self.headers.get("Authorization"))))
        self.send_response(200 if self.path == "/healthz" else 404)
        self.send_header("X-Gateway-Version", self.version)
        self.end_headers()
        self.wfile.write(pve.PRIVATE.encode())


def tls_fixture():
    def openssl(*args):
        subprocess.run(["openssl", *args], check=True, stderr=subprocess.DEVNULL)

    openssl("req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
            "-keyout", "ca.key", "-out", "ca.pem", "-subj", "/CN=Test issuer",
            "-addext", "basicConstraints=critical,CA:TRUE")
    openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", "server.key",
            "-out", "server.csr", "-subj", "/CN=localhost")
    Path("extensions").write_text("subjectAltName=IP:127.0.0.1\nbasicConstraints=CA:FALSE\n")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-CAcreateserial", "-days", "1", "-out", "server.crt", "-extfile", "extensions")
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain("server.crt", "server.key")
    return ctx


def submit():
    # guest-power.request parses only 200 responses. Here 202 means submitted, not healthy.
    headers = {"Content-Type": "application/json",
               "Authorization": "Bearer " + Path("admin-token").read_text().strip()}
    with closing(HTTPConnection(pve.HOST, pve.port, timeout=12)) as conn:
        conn.request("POST", "/api/" + INSTALL, json.dumps(PLAN), headers)
        response = conn.getresponse()
        body = response.read().decode()
    assert response.status == 202, response.status
    assert pve.PRIVATE not in body and MARKER not in body
    result = json.loads(body)
    assert result["status"] == "submitted" and result["vmid"] == TARGET["vmid"]


def exercise(api, origin):
    pve.GUESTS.clear()
    source, target = (dict(g, template=0, status="stopped") for g in SCOPE)
    pve.GUESTS.update({g["vmid"]: g for g in (source, target)})
    manifest = dict(source=SOURCE, target=TARGET, version=PLAN["version"],
                    marker=MARKER, origin=origin)
    scope = json.dumps(SCOPE)
    with pve.manager(api, scope):
        pve.request(APP, auth=False, expected=(401,))
        pve.request(INSTALL, PLAN, auth=False, expected=(401,))
        assert not pve.request(APP)["configured"]
        pve.request(INSTALL, PLAN, expected=(409,))
        MANIFEST.write_text(json.dumps(manifest | {"source": TARGET}))
        MANIFEST.chmod(0o600)
        pve.request(APP, expected=(503,))
        pve.request(INSTALL, PLAN, expected=(503,))
        MANIFEST.write_text(json.dumps(manifest))
        MANIFEST.chmod(0o644)
        pve.request(APP, expected=(503,))
        MANIFEST.chmod(0o600)
        assert not pve.writes and not HEALTH
        print("PASS: no unauthenticated install, missing or unsafe SecureWeb manifest")

    with pve.manager(api, json.dumps([SCOPE[0]])):
        assert not pve.request(APP)["can_install"]
        pve.reject(INSTALL, PLAN)

    with pve.manager(api, scope):
        state = pve.request(APP)
        assert state["configured"] and state["can_install"] and state["phase"] == "ready"
        assert MARKER not in json.dumps(state)
        assert state["source"]["vmid"] == 311 and state["target"]["vmid"] == 312
        assert not next(g for g in pve.request("stats")["guests"] if g["vmid"] == 312)["canPower"]
        pve.reject("guests/312/power", pve.power(312, "start"))
        for change in ({"vmid": 311}, {"source_vmid": 312}, {"version": "0.0.1"}, {"force": True}):
            pve.reject(INSTALL, PLAN | change)

        # The inventory and private staging marker must still match on submission.
        for row, changes in (
            (source, {"status": "running"}), (source, {"name": "other"}),
            (target, {"name": "replacement"}), (target, {"template": 1}),
            (target, {"lock": "backup"}), (pve.NODE, {"status": "offline"}),
            (CONFIG, {"unprivileged": 0}), (CONFIG, {"description": MARKER + "-other"}),
        ):
            previous = row.copy()
            row.update(changes)
            blocked = pve.request(APP)
            assert not blocked["can_install"] and blocked["phase"] == "blocked"
            pve.reject(INSTALL, PLAN)
            row.clear()
            row.update(previous)
        Hypervisor.config_denied = True
        pve.request(APP, expected=(503,))
        pve.request(INSTALL, PLAN, expected=(503,))
        Hypervisor.config_denied = False
        assert not pve.writes and not HEALTH
        print("PASS: source, target, identity, staging marker and power constraints")

        pve.pve_denied = True
        pve.request(INSTALL, PLAN, expected=(502,))
        pve.pve_denied = False
        assert len(pve.writes) == 1 and not pve.polls
        pve.fail_task = True
        pve.request(INSTALL, PLAN, expected=(502,))
        pve.fail_task = False
        assert len(pve.writes) == 2 and len(pve.polls) == 1
        Hypervisor.release_start.clear()
        with ThreadPoolExecutor(max_workers=1) as pool:
            pending = pool.submit(submit)
            try:
                assert Hypervisor.before_start.wait(5), "No target start received"
                assert pve.request(APP)["phase"] == "starting"
                pve.reject(INSTALL, PLAN)
                pve.reject("guests/311/power", pve.power(311, "start"))
            finally:
                Hypervisor.release_start.set()
            pending.result()
        assert pve.writes == [("nodes/lab/lxc/312/status/start", {}, {})] * 3
        assert len(pve.polls) == 2 and target["status"] == "running" and source["status"] == "stopped"
        pve.reject(INSTALL, PLAN)
        pve.reject("guests/311/power", pve.power(311, "start"))
        pve.reject("guests/312/power", pve.power(312, "start"))
        print("PASS: one scoped target start, redacted upstream failures and no duplicate tunnel")

        Gateway.version = "0.0.0"
        running = pve.request(APP)
        assert running["phase"] != "verified" and not running["can_install"]
        Gateway.version = PLAN["version"]
        verified = pve.request(APP)
        assert verified["phase"] == "verified" and not verified["can_install"]
        assert len(HEALTH) >= 2 and all(entry == ("/healthz", False) for entry in HEALTH)
        print("PASS: verified only after matching TLS gateway version, no credentials forwarded")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder, \
            ThreadingHTTPServer((pve.HOST, 0), Hypervisor) as hypervisor, \
            ThreadingHTTPServer((pve.HOST, 0), Gateway) as gateway:
        previous = os.getcwd()
        os.chdir(folder)
        try:
            Path("empty.env").touch()
            gateway.socket = tls_fixture().wrap_socket(gateway.socket, server_side=True)
            os.environ["HOSTABLE_SECUREWEB_APP_CA_CERT"] = str(Path("ca.pem").resolve())
            for server in (hypervisor, gateway):
                threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                exercise(f"http://{pve.HOST}:{hypervisor.server_port}/api2/json",
                         f"https://{pve.HOST}:{gateway.server_port}")
            finally:
                hypervisor.shutdown()
                gateway.shutdown()
        finally:
            os.chdir(previous)
