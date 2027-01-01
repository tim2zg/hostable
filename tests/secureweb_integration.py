"""Exercise both Linux binaries together in an isolated Docker Compose network.

From the Hostable checkout, run python3 tests/secureweb_integration.py --help.
"""
import argparse
import http.client
import json
import os
from pathlib import Path
import shlex
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Echo(BaseHTTPRequestHandler):
    def do_GET(self):
        body = json.dumps({"host": self.headers.get("Host"), "path": self.path}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def request(port, path, headers=None):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
    try:
        conn.request("GET", path, headers=headers or {})
        response = conn.getresponse()
        return response.status, response.read()
    finally:
        conn.close()


def read_env(path):
    return dict(item.split("=", 1) for item in shlex.split(path.read_text()))


class GatewayIntegration(unittest.TestCase):
    def start_gateway(self):
        self.gateway = subprocess.Popen(
            ["/opt/secure-gateway"], env=self.gateway_env, cwd=self.directory,
        )
        self.addCleanup(self.stop_gateway)
        for _ in range(120):
            if self.gateway.poll() is not None:
                self.fail(f"SecureWeb exited during startup ({self.gateway.returncode})")
            try:
                status, _ = request(4181, "/api/health", self.control_auth)
                if status == 200:
                    return
            except OSError:
                pass
            time.sleep(0.1)
        self.fail("SecureWeb control API did not become ready")

    def stop_gateway(self):
        if self.gateway.poll() is None:
            self.gateway.terminate()
            try:
                self.gateway.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.gateway.kill()
                self.gateway.wait()

    def test_route_lifecycle(self):
        import test_api  # Reuse Hostable's real manager and disposable Proxmox fixture.

        temp = tempfile.TemporaryDirectory(prefix="gateway-")
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        upstream_ip = socket.gethostbyname("upstream")
        subprocess.run([sys.executable, "/scripts/secureweb.py", "init", "--directory",
                        str(self.directory), "--allow-target", upstream_ip + "/32"], check=True)
        token = (self.directory / "control.token").read_text().strip()
        self.control_auth = {"Authorization": "Bearer " + token}
        self.gateway_env = {
            **os.environ,
            **read_env(self.directory / "gateway.env"),
            "DATABASE_URL": "postgres://unused@127.0.0.1:1/unused",
        }
        self.start_gateway()
        doctor = [sys.executable, "/scripts/secureweb.py", "doctor", "--directory", str(self.directory)]
        subprocess.run(doctor, check=True)
        self.assertEqual(request(4181, "/api/routes")[0], 401)
        self.assertEqual(request(4181, "/api/health", {"Authorization": "Bearer wrong"})[0], 401)
        self.assertEqual(request(4180, "/api/routes", {"Host": "unmapped.test"})[0], 404)

        self.addCleanup(test_api.API.doClassCleanups)
        test_api.API.setUpClass()
        manager = test_api.API()
        manager.restart_server({**manager.env, **read_env(self.directory / "hostable.env")})
        self.assertEqual(manager.request("/secureweb/routes", auth=False)[0], 401)
        initial_status = manager.request("/secureweb/status")[1]
        self.assertTrue(initial_status["connected"], initial_status)
        domain = "service.example.test"
        route = {
            "domain": domain, "target_ip": upstream_ip, "target_port": 8000,
            "vmid": 101, "service_name": "test upstream", "mode": "https",
        }
        forbidden = {**route, "target_ip": "192.0.2.1"}
        self.assertEqual(manager.request("/secureweb/routes", "POST", forbidden)[0], 403)
        self.assertEqual(manager.request("/secureweb/routes")[1], [])
        create = {"X-Hostable-Create-Only": "true"}
        status, result = manager.request("/secureweb/routes", "POST", route, extra_headers=create)
        self.assertEqual(status, 200, result)
        replacement = {**route, "target_port": 8001}
        self.assertEqual(manager.request("/secureweb/routes", "POST", replacement, extra_headers=create)[0], 409)
        path = "/nested/a%20b?name=two%20words&part=2"

        def check_forwarding():
            self.assertEqual([r["domain"] for r in manager.request("/secureweb/routes")[1]], [domain])
            self.assertEqual(manager.request("/secureweb/status")[1]["active_routes"], 1)
            status, body = request(4180, path, {"Host": domain, "X-Forwarded-Host": "proxy.test"})
            self.assertEqual(status, 200, body)
            self.assertEqual(json.loads(body), {"host": domain, "path": path})

        check_forwarding()
        self.stop_gateway()
        self.assertNotEqual(subprocess.run(doctor).returncode, 0)
        offline = manager.request("/secureweb/status")[1]
        self.assertFalse(offline["connected"])
        self.assertEqual(offline["active_routes"], 0)
        self.assertEqual(offline["routes_source"], "cached")
        self.assertEqual([r["domain"] for r in offline["routes"]], [domain])
        self.start_gateway()
        subprocess.run(doctor, check=True)
        check_forwarding()
        status, result = manager.request("/secureweb/routes/" + domain, "DELETE")
        self.assertEqual(status, 200, result)
        self.assertEqual(manager.request("/secureweb/routes")[1], [])
        self.assertEqual(request(4180, path, {"Host": domain})[0], 404)


def run_compose():
    tests = Path(__file__).resolve().parent
    root = tests.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--hostable-bin", type=Path, help="built Linux Hostable manager",
                        default=os.getenv("HOSTABLE_TEST_BINARY", root / "backend/target/debug/backend"))
    parser.add_argument("--gateway-bin", type=Path, help="built Linux SecureWeb gateway",
                        default=os.getenv("SECUREWEB_TEST_GATEWAY_BINARY", root.parent / "secureWeb/target/debug/secure-gateway"))
    args = parser.parse_args()
    env = os.environ.copy()
    for key, path in [("HOSTABLE_TEST_BINARY", args.hostable_bin), ("SECUREWEB_TEST_GATEWAY_BINARY", args.gateway_bin)]:
        if not path.is_file():
            parser.error(f"Binary not found at {path}. Build it first or supply its path with --hostable-bin or --gateway-bin.")
        env[key] = str(path.resolve())
    compose = ["docker", "compose", "-p", f"hostable-gateway-{uuid.uuid4().hex}", "-f", str(tests / "secureweb.compose.yml")]
    try:
        return subprocess.run(compose + ["run", "--rm", "--no-TTY", "check"], env=env).returncode
    finally:
        subprocess.run(compose + ["down"], env=env, check=True)


if __name__ == "__main__":
    if sys.argv[1:] == ["serve"]:
        with ThreadingHTTPServer(("0.0.0.0", 8000), Echo) as server:
            server.serve_forever()
    elif sys.argv[1:] == ["check"]:
        unittest.main(argv=[sys.argv[0], "-v"])
    else:
        sys.exit(run_compose())
