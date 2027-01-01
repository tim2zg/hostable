"""Exercise a packaged manager against disposable firewall appliances on this runner only."""
import base64
import ipaddress
import json
import os
import secrets
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import contextmanager
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BINARY = Path(sys.argv[1]).resolve()
HELPER = ROOT / 'scripts/connect-opnsense.py'
KEY, SECRET = secrets.token_urlsafe(24), secrets.token_urlsafe(48) + '=='
AUTH = "Basic " + base64.b64encode(f"{KEY}:{SECRET}".encode()).decode()
NEW_KEY, NEW_SECRET = secrets.token_urlsafe(24), secrets.token_urlsafe(48) + "+/="
NEW_AUTH = "Basic " + base64.b64encode(f"{NEW_KEY}:{NEW_SECRET}".encode()).decode()
PRIVATE_VALUES = (KEY, SECRET, AUTH, NEW_KEY, NEW_SECRET, NEW_AUTH)
state = dict(busy=False, progress="done", installs=0, available="update", target="26.1.1",
             denied=False, missing=False, checks=0, redirected=False)
NETWORK = {
    "interfaces/overview/interfaces_info/1": [{
        "description": "LAN", "device": "vtnet0", "status": "up", "addr4": "192.0.2.1/24",
        "ipv6": [{"ipaddr": "2001:db8::1/64"}], "vlan_tag": 42, "macaddr": "00:00:5e:00:53:01",
        "statistics": {"bytes received": "1024", "bytes transmitted": 0, "hidden": SECRET},
        "config": {"password": SECRET}, "private": SECRET,
    }],
    "diagnostics/interface/search_arp": [{
        "ip": "192.0.2.5", "hostname": "printer", "mac": "00:00:5e:00:53:05", "intf": "vtnet0",
        "intf_description": "LAN", "manufacturer": "Fixture", "expires": 119, "private": SECRET,
    }],
    "firewall/filter/search_rule": [{
        "enabled": "1", "log": "0", "interface": "LAN", "action": "block", "protocol": "TCP",
        "source_net": "trusted_clients", "source_not": "1", "destination_net": "any",
        "destination_port": "443", "direction": "in", "alias_meta_source_net": SECRET,
    }],
    "firewall/alias/search_item": [{
        "name": "trusted_clients", "type": "URL", "description": "Test list",
        "content": f"https://example.invalid/?token={SECRET}", "enabled": "0",
    }],
    "core/service/search": [{"name": "dns", "id": "dns/1", "locked": 0, "running": 1, "hidden": SECRET}],
}


class Appliance(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def respond(self, code, body):
        content = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        self.wfile.write(content)

    def serve(self):
        path = self.path.removeprefix('/api/')
        if path == 'invalid':
            state['followed'] = True
            return self.respond(404, {})
        if self.headers.get('Authorization') != state.get('auth', AUTH) or state['denied']:
            return self.respond(403, {"error": SECRET})
        if state.get('redirect_all') or (path == 'core/firmware/status' and state['redirected']):
            self.send_response(302)
            self.send_header('Location', '/api/invalid')
            self.end_headers()
            return
        if state.get('bad_shape'):
            return self.respond(200, {"unrelated": SECRET})
        if path == 'core/firmware/running' and state.get('running_denied'):
            return self.respond(403, {"error": SECRET})
        if path == 'diagnostics/system/system_resources' and state['missing']:
            return self.respond(403, {"error": SECRET})
        if path in NETWORK and self.command == 'GET':
            state.setdefault('network_calls', []).append(path)
            if state.get('denied_view') == path:
                return self.respond(403, {"error": SECRET})
            rows = NETWORK[path] * state.get('copies', 1)
            return self.respond(200, {"rows": rows, "total": len(rows), "hidden": SECRET})
        if self.command == 'POST':
            if path == 'core/firmware/status':
                state['checks'] += 1
            elif path == 'core/firmware/update':
                state['installs'] += 1
                state['busy'] = True
                return self.respond(200, {"status":"ok", "msg_uuid":"fixture"})
            else:
                state['unexpected_write'] = True
                return self.respond(404, {})
        package = {"name":"opnsense", "reason":"upgrade", "old":"26.1", "new":state["target"]}
        results = {
            'core/firmware/status': {
                "product":{"product_version":"26.1", "product_check":{"private":SECRET}},
                "status":state["available"], "product_target":"opnsense",
                "all_packages":{"opnsense":package}, "status_reboot":"1",
                "download_size":"17 MiB", "status_msg":SECRET},
            'core/firmware/upgradestatus':{"status":state['progress'], "log":SECRET},
            'core/firmware/running':{"status":"busy" if state['busy'] else "ready"},
            'diagnostics/system/system_information':{"name":"edge.test", "extra":SECRET},
            'diagnostics/system/system_time':{"uptime":"7 days","loadavg":"0.1, 0.2, 0.3"},
            'diagnostics/system/system_resources':{"memory":{"used":1024,"total":"4096"}},
            'routes/gateway/status':{"items":[{"name":"WAN","address":"192.0.2.1",
                "status_translated":"Online","delay":"8 ms","loss":"0%","extra":SECRET}]},
        }
        self.respond(200, results[path]) if path in results else self.respond(404, {})

    do_GET = do_POST = serve


def request(path, expected=200, payload=None, auth=True, *, message=None):
    conn = HTTPConnection("127.0.0.1", 3100, timeout=15)
    headers = {"Content-Type":"application/json"}
    if auth:
        headers["Authorization"] = "Bearer " + Path("admin-token").read_text().strip()
    conn.request("GET" if payload is None else "POST", "/api/" + path,
                 None if payload is None else json.dumps(payload), headers)
    res = conn.getresponse()
    if path.startswith("opnsense/network/") and res.status == 200:
        assert res.getheader("Cache-Control") == "no-store"
    body = res.read().decode()
    conn.close()
    assert not any(value in body for value in PRIVATE_VALUES), "Unexpected credential exposure"
    assert res.status == expected, (path, res.status, expected)
    if message is not None:
        assert message in body, (path, "missing diagnostic", message)
    return json.loads(body) if expected == 200 else None


@contextmanager
def manager(http_origin=""):
    with open("service.log", "ab") as log:
        p = subprocess.Popen([str(BINARY), "start"], stdout=log, stderr=log,
            env=dict(os.environ, HOSTABLE_DATA_DIR=os.getcwd(), PORT='3100', HOSTABLE_BIND='127.0.0.1',
                     HOSTABLE_OPNSENSE_HTTP_ORIGIN=http_origin,
                     DATABASE_URL=f"sqlite://{os.getcwd()}/test.db?mode=rwc", PROXMOX_NODE="fixture"))
        try:
            for _ in range(80):
                try:
                    request("health")
                    break
                except OSError:
                    if p.poll() is not None:
                        raise RuntimeError("Manager exited before startup")
                    time.sleep(.2)
            else:
                raise RuntimeError("Startup timeout")
            yield
        finally:
            p.terminate()
            p.wait(timeout=10)


def configure(url, *flags, valid=True):
    cmd = [sys.executable, str(HELPER), "--url",url,"--credentials","key.txt","--data-dir",".",*flags]
    result = subprocess.run(cmd, capture_output=True)
    assert (result.returncode == 0) == valid
    assert SECRET.encode() not in result.stdout + result.stderr
    if valid:
        assert Path('opnsense.json').stat().st_mode & 0o777 == 0o600


def exercise(url):
    dash = "opnsense/dashboard"
    fw = "opnsense/firmware"
    check, install = fw + "/check", fw + "/install"
    configure("http://localhost", valid=False)
    configure("https://user@localhost", valid=False)
    configure(url)
    with manager():
        request(dash, 502, message="does not trust its certificate issuer")
    cert = ["--ca-cert","ca.pem"]
    configure(url, *cert, valid=False)
    configure(url, *cert, "--replace")
    with manager():
        request(dash, 401, auth=False)
        request(check, 401, {}, auth=False)
        request(install, 401, {"review":"fake","confirmation":"UPDATE"}, auth=False)
        data = request(dash)
        assert data['name'] == "edge.test" and data["gateways"][0]["state"]=="Online"
        assert data['used']=="1024" and not data["missing"]
        state["missing"] = True
        assert request(dash)["missing"] == ["memory"]
        state.update(missing=False, denied=True)
        request(dash, 502)
        state.update(denied=False, redirected=True)
        request(fw, 502)
        assert not state.get("followed")
        state["redirected"] = False
        assert request(check, payload={})["review"] is None
        request(install, 403, {"review":"fake","confirmation":"UPDATE"})
    print("PASS: TLS, configuration, authorization, partial telemetry, redaction, read-only policy")
    configure(url, *cert, "--replace", "--enable-updates")
    with manager():
        assert request(fw)["review"] is None
        state["busy"]=True
        request(check,409,{})
        state.update(busy=False,available="upgrade")
        assert request(check,payload={})["review"] is None
        state["available"]="error"
        request(check,502,{})
        state["available"]="update"
        plan=request(check,payload={})
        assert plan["details"]["target"]=="26.1.1" and plan["details"]["reboot"] is True
        assert plan["review"]
        request(install,400,{"review":plan["review"], "confirmation":"no"})
        state["target"]="26.1.2"
        request(install,409,{"review":plan["review"], "confirmation":"UPDATE"})
        assert state["installs"]==0
        review=request(check,payload={})["review"]
        approve={"review":review,"confirmation":"UPDATE"}
        assert request(install,payload=approve)["phase"]=="starting"
        request(install,409,approve)
        assert request(fw)["phase"]=="running"
        state["progress"]="reboot"
        assert request(fw)["phase"]=="reboot"
        state.update(progress="done",busy=False)
        time.sleep(6.1)
        assert request(fw)["phase"]=="finished"
        request(install,409,approve)
        assert state["installs"]==1 and not state.get("unexpected_write")
    assert SECRET not in Path("service.log").read_text()
    print("PASS: major upgrade exclusion, stale plan, single submission, busy, reboot and completion")


def exercise_network():
    prefix = "opnsense/network/"
    request(prefix + "interfaces", 401, auth=False)
    request(prefix + "unknown", 404)
    request(prefix + "rules", 405, payload={})
    assert not state.get('network_calls')
    nics = request(prefix + "interfaces")
    assert nics["total"] == 1 and not nics["truncated"] and nics["at"] > 0
    assert nics["items"] == [{
        "name": "LAN", "device": "vtnet0", "status": "up", "ipv4": "192.0.2.1/24",
        "ipv6": "2001:db8::1/64", "vlan": "42", "mac": "00:00:5e:00:53:01", "rx": 1024, "tx": 0,
    }]
    client = request(prefix + "clients")["items"][0]
    assert client["interface"] == "LAN" and client["vendor"] == "Fixture" and client["expires"] == "119 s"
    rule = request(prefix + "rules")["items"][0]
    assert rule["source"] == "! trusted_clients" and rule["destination_port"] == "443"
    assert rule["enabled"] is True and rule["log"] is False
    alias = request(prefix + "aliases")["items"][0]
    assert alias["enabled"] is False and "content" not in alias
    service = request(prefix + "services")["items"][0]
    assert service["locked"] is False and service["running"] is True
    assert state['network_calls'] == list(NETWORK)
    state['denied_view'] = "firewall/filter/search_rule"
    request(prefix + "rules", 502)
    state['copies'] = 501
    clients = request(prefix + "clients")
    assert clients["truncated"] and clients["total"] == 501 and len(clients["items"]) == 500
    state.update(denied_view=None, copies=0)
    assert request(prefix + "rules")["items"] == []
    state.update(copies=1, bad_shape=True)
    request(prefix + "clients", 502)
    state['bad_shape'] = False
    assert not state['unexpected_write'] and state['checks'] == state['installs'] == 0
    print("PASS: on-demand read-only network views, projection, limits and independent access checks")


def exercise_setup(url):
    save = "opnsense/connection"
    test = save + "/test"
    dashboard, firmware = "opnsense/dashboard", "opnsense/firmware"
    check, install = firmware + "/check", firmware + "/install"
    config = Path("opnsense.json")
    config.unlink(missing_ok=True)
    state.update(auth=AUTH, missing=False, denied=False, busy=False, redirected=False,
                 followed=False, available="update", installs=0, checks=0, unexpected_write=False)
    draft = dict(url=url, key=KEY, secret=SECRET, ca_pem=Path("ca.pem").read_text(), replace=False)
    with manager():
        assert not request(dashboard)["configured"]
        request("opnsense/network/interfaces", 409)
        for route in (test, save):
            request(route, 401, draft, auth=False)
        for bad in (
            {"url": url.replace("https:", "http:")}, {"url": url + "/api"},
            {"url": url + "?next=x"}, {"url": url.replace("//", "//user@")},
            {"url": "https://127.0.0.1"}, {"url": "https://[::1]"},
            {"url": "https://192.0.2.1"}, {"url": "https://[::ffff:127.0.0.1]"},
            {"ca_cert": "ca.pem"}, {"ca_pem": "not a certificate"},
            {"ca_pem": draft["ca_pem"] + Path("server.key").read_text()},
            {"key": "invalid:key"}, {"secret": ""},
        ):
            request(test, 400, draft | bad)
        request(save, 409, draft | {"replace": True})
        request(test, 502, {k: v for k, v in draft.items() if k != "ca_pem"},
                message="does not trust its certificate issuer")
        # A trusted issuer with the wrong SAN requires a different fix.
        with LocalServer((private_ip, 0), Appliance) as wrong_name:
            wrong_name.tls = mismatched_tls
            threading.Thread(target=wrong_name.serve_forever, daemon=True).start()
            try:
                request(test, 502, draft | {"url": f"https://{private_ip}:{wrong_name.server_port}"},
                        message="certificate does not match the URL")
            finally:
                wrong_name.shutdown()
        with socket.socket() as closed_port:
            closed_port.bind((private_ip, 0))  # reserved, deliberately not listening
            request(test, 502, draft | {"url": f"https://{private_ip}:{closed_port.getsockname()[1]}"},
                    message="refused the connection")
        request(save, 502, draft | {"secret": NEW_SECRET}, message="denied access")
        state["redirect_all"] = True
        request(test, 502, draft, message="returned a redirect")
        assert not state["followed"]
        state.update(redirect_all=False, bad_shape=True)
        request(save, 502, draft)
        state.update(bad_shape=False, missing=True)
        preview = request(test, payload=draft)
        assert preview["configured"] and preview["missing"] == ["memory"]
        assert not preview["allow_updates"]
        assert not config.exists() and not request(dashboard)["configured"]

        # The actual save rechecks the destination. A successful preview cannot authorize
        # a credential that was revoked in the meantime.
        state.update(missing=False, denied=True)
        request(save, 502, draft)
        assert not config.exists()
        state["denied"] = False
        connected = request(save, payload=draft)
        assert connected["configured"] and not connected["missing"] and not connected["allow_updates"]
        assert config.stat().st_mode & 0o777 == 0o600
        original = config.read_bytes()
        exercise_network()
        assert config.read_bytes() == original
        assert request(dashboard)["name"] == "edge.test"
        assert not request(firmware)["allow_updates"]
        request(install, 403, {"confirmation": "UPDATE", "review": "fake"})
        request(save, 409, draft)
        replace = draft | {"replace": True, "allow_updates": True}
        request(save, 400, {k: v for k, v in replace.items() if k != "secret"})
        request(save, 502, replace | {"secret": NEW_SECRET})
        state["redirected"] = True
        request(save, 502, replace)
        assert not state["followed"]
        state.update(redirected=False, running_denied=True)
        request(save, 502, replace)
        state.update(running_denied=False, busy=True)
        request(save, 409, replace)
        state["busy"] = False
        assert config.read_bytes() == original
        assert not request(firmware)["allow_updates"]
        assert request(save, payload=replace)["allow_updates"]
        assert state["checks"] == state["installs"] == 0 and not state["unexpected_write"]

        review = request(check, payload={})["review"]
        assert review
        state["auth"] = NEW_AUTH
        rotated = replace | {"key": NEW_KEY, "secret": NEW_SECRET}
        request(save, payload=rotated)
        assert request(firmware)["review"] is None
        request(install, 409, {"confirmation": "UPDATE", "review": review})
        assert config.stat().st_mode & 0o777 == 0o600
        assert state["checks"] == 1 and state["installs"] == 0

    # The new credentials and public CA must survive a fresh process.
    with manager():
        assert request(dashboard)["name"] == "edge.test"
        assert request(firmware)["allow_updates"]
        review = request(check, payload={})["review"]
        request(install, payload={"confirmation": "UPDATE", "review": review})
        request(save, 409, rotated | {"allow_updates": False})
        assert state["installs"] == 1 and not state["unexpected_write"]
    log = Path("service.log").read_text()
    assert not any(value in log for value in PRIVATE_VALUES)
    print("PASS: UI connection validation, private persistence, hot reload, rotation, restart and firmware guards")


def exercise_http(ip):
    save, test = "opnsense/connection", "opnsense/connection/test"
    dash, firmware = "opnsense/dashboard", "opnsense/firmware"
    config = Path("opnsense.json")
    config.unlink(missing_ok=True)
    pin = "http://" + ip
    draft = dict(url=pin, key=KEY, secret=SECRET, replace=False, allow_http=True)
    state.update(auth=AUTH, busy=False, installs=0, checks=0, unexpected_write=False, followed=False)
    with manager():
        assert request(dash)["http_origin"] is None
        for route in (save, test):
            request(route, 400, draft)
    with manager(pin):
        assert request(dash)["http_origin"] == pin
        request(test, 400, {k: v for k, v in draft.items() if k != "allow_http"})
        for bad in (
            {"allow_http": False}, {"allow_updates": True}, {"ca_pem": Path("ca.pem").read_text()},
            {"url": pin + "/"}, {"url": pin + ":80"}, {"url": pin + ":8080"},
            {"url": pin.replace("http:", "https:")}, {"url": "http://fw.lan"},
        ):
            request(save, 400, draft | bad)
        assert not config.exists()

    # The status and write guards must work even on runners without access to port 80.
    stored = dict(url=pin, key=KEY, secret=SECRET, allow_http=True, lan_only=True)
    config.write_text(json.dumps(stored))
    config.chmod(0o600)
    with manager(pin):
        status = request(firmware)
        assert status["allow_http"] and not status["allow_updates"] and status["review"] is None
        request(firmware + "/check", 403, {})
        request(firmware + "/install", 403, {"confirmation": "UPDATE", "review": "fake"})
    other = "http://172.22.3.8" if pin != "http://172.22.3.8" else "http://192.168.2.3"
    for changed in ("", other, pin + ":80"):
        with manager(changed):
            request(dash, 503)
            request(firmware + "/check", 503, {})
    config.unlink()
    print("PASS: HTTP requires operator pin and explicit consent, rejects CA and firmware changes")

    # Only use the runner's own address and never contact an existing service on this port.
    class PlainServer(ThreadingHTTPServer):
        def verify_request(self, request, client_address):
            return client_address[0] == self.server_address[0]

    try:
        server = PlainServer((ip, 80), Appliance)
    except OSError as error:
        print(f"SKIP: runner cannot bind HTTP fixture on port 80 ({error.errno})")
        return
    with server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            with manager(pin):
                state["redirect_all"] = True
                request(test, 502, draft, message="returned a redirect")
                assert not state["followed"]
                state["redirect_all"] = False
                assert request(test, payload=draft)["allow_http"] and not config.exists()
                data = request(save, payload=draft)
                assert data["allow_http"] and data["http_origin"] == pin and not data["allow_updates"]
                assert json.loads(config.read_text())["allow_http"] and config.stat().st_mode & 0o777 == 0o600
                request(save, 400, draft | {"allow_http": False, "replace": True})
            with manager(pin):
                assert request(dash)["name"] == "edge.test"
                assert request("opnsense/network/interfaces")["items"][0]["name"] == "LAN"
                request(firmware + "/check", 403, {})
                request(firmware + "/install", 403, {"confirmation": "UPDATE", "review": "fake"})
                assert state["checks"] == state["installs"] == 0 and not state["unexpected_write"]
        finally:
            server.shutdown()
    log = Path("service.log").read_text()
    assert not any(value in log for value in PRIVATE_VALUES)
    print("PASS: pinned HTTP telemetry, redaction, no redirects, private persistence and no writes")


def runner_ip():
    # UI connections must be private LAN addresses. Use only an interface assigned to
    # this runner (e.g. its Docker bridge), never an external OPNsense instance.
    networks = [ipaddress.ip_network(cidr) for cidr in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")]
    for address in subprocess.check_output(["hostname", "-I"], text=True).split():
        ip = ipaddress.ip_address(address)
        if any(ip in network for network in networks):
            return str(ip)
    raise RuntimeError("The OPNsense setup fixture needs an RFC1918 interface on this runner.")


class LocalServer(ThreadingHTTPServer):
    def verify_request(self, request, client_address):
        return client_address[0] == self.server_address[0]

    def process_request_thread(self, request, client_address):
        # Check the source address before accepting a TLS handshake. The untrusted-CA
        # test intentionally aborts its handshake before making an HTTP request.
        request.settimeout(10)
        try:
            stream = self.tls.wrap_socket(request, server_side=True)
        except (ssl.SSLError, ConnectionError, TimeoutError):
            request.close()
            return
        with stream:
            super().process_request_thread(stream, client_address)


with tempfile.TemporaryDirectory() as folder:
    os.chdir(folder)
    private_ip = runner_ip()
    Path("key.txt").write_text(f"key={KEY}\nsecret={SECRET}\n")
    subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1",
        "-keyout","ca.key","-out","ca.pem","-subj","/CN=Fixture CA",
        "-addext","basicConstraints=critical,CA:TRUE"], check=True, stderr=subprocess.DEVNULL)
    subprocess.run(["openssl","req","-newkey","rsa:2048","-nodes","-keyout","server.key",
        "-out","server.csr","-subj","/CN=localhost"],check=True,stderr=subprocess.DEVNULL)
    def tls_fixture(san):
        Path("extensions").write_text(f"subjectAltName={san}\nbasicConstraints=CA:FALSE\n")
        subprocess.run(["openssl","x509","-req","-in","server.csr","-CA","ca.pem","-CAkey","ca.key",
            "-CAcreateserial","-days","1","-out","server.crt","-extfile","extensions"],
            check=True,stderr=subprocess.DEVNULL)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain("server.crt","server.key")
        return context

    mismatched_tls = tls_fixture("DNS:another-firewall.example.test")
    ctx = tls_fixture(f"IP:127.0.0.1,IP:{private_ip}")
    for ip, run in [("127.0.0.1", exercise), (private_ip, exercise_setup)]:
        with LocalServer((ip, 0), Appliance) as server:
            server.tls = ctx
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                run(f"https://{ip}:{server.server_port}")
            finally:
                server.shutdown()
    exercise_http(private_ip)
