"""Regression tests for generating and reopening the local gateway configuration."""

from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import os
import stat
import subprocess
import sys
import tempfile
import threading
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "secureweb.py"


@unittest.skipUnless(os.name == "posix", "the gateway setup targets POSIX hosts")
class SecureWebSetupTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name) / "My manager's $config"

    def init(self, target="10.10.30.0/24", *options):
        return subprocess.run(
            [sys.executable, SCRIPT, "init", "--directory", self.directory,
             "--allow-target", target, *options], text=True, capture_output=True,
        )

    def doctor(self):
        return subprocess.run([sys.executable, SCRIPT, "doctor", "--directory", self.directory],
                              text=True, capture_output=True, timeout=10)

    def gateway_fixture(self):
        # Independent loopback listeners detect sending the control bearer to the traffic port.
        calls = []
        state = {"credential": "", "traffic_status": 200, "routes": b'[{"domain":"site.example.test"}]',
                 "health_status": 200, "anonymous_status": 401}

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_GET(self):
                auth = self.headers.get("Authorization", "")
                calls.append((self.server.server_port, self.path, bool(auth)))
                if self.server is traffic:
                    status, body = (state["traffic_status"], b"ok") if self.path == "/healthz" and not auth else (404, b"")
                elif not auth:
                    status, body = state["anonymous_status"], b""
                elif auth != "Bearer " + state["credential"]:
                    status, body = 401, auth.encode()  # Doctor must never echo response bodies.
                elif self.path == "/api/health":
                    status, body = state["health_status"], b'{"status":"ok"}'
                elif self.path == "/api/routes":
                    status, body = 200, state["routes"]
                else:
                    status, body = 404, b""
                self.send_response(status)
                self.end_headers()
                self.wfile.write(body)

        traffic, control = (ThreadingHTTPServer(("127.0.0.1", 0), Handler) for _ in range(2))
        for server in (traffic, control):
            threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True).start()
            self.addCleanup(server.server_close)
            self.addCleanup(server.shutdown)
        self.assertEqual(self.init("10.10.30.0/24", "--gateway-port", str(traffic.server_port),
                                   "--control-port", str(control.server_port)).returncode, 0)
        state["credential"] = (self.directory / "control.token").read_text().strip()
        return state, calls, traffic.server_port, control.server_port

    def test_doctor_checks_the_two_listeners_without_writing_or_disclosing_secrets(self):
        state, calls, traffic, control = self.gateway_fixture()
        # Operators can rotate the generated credential to another valid gateway bearer.
        state["credential"] = "rotated." + "a-_~+/=" * 6
        (self.directory / "control.token").write_text(state["credential"])
        with (self.directory / "gateway.env").open("a") as f:
            f.write("TRUST_PROXY_HEADERS=1\n")
        before = {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in self.directory.iterdir()}
        result = self.doctor()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Registered routes: 1", result.stdout)
        self.assertNotIn("site.example.test", result.stdout)
        self.assertNotIn(state["credential"], result.stdout + result.stderr)
        self.assertEqual(calls, [(traffic, "/healthz", False), (control, "/api/health", False),
                                 (control, "/api/health", True), (control, "/api/routes", True)])
        self.assertEqual(before, {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in self.directory.iterdir()})

    def test_doctor_distinguishes_control_authentication_storage_and_protocol_errors(self):
        state, calls, _, _ = self.gateway_fixture()
        state["anonymous_status"] = 200
        result = self.doctor()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("expected 401", result.stderr)
        self.assertFalse(any(auth for _, _, auth in calls))
        state["anonymous_status"] = 401
        token = state["credential"]
        state["credential"] = "changed"
        result = self.doctor()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("control.token", result.stderr)
        self.assertNotIn(token, result.stdout + result.stderr)
        state["credential"], state["health_status"] = token, 503
        result = self.doctor()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("route database", result.stderr)
        state["health_status"], state["routes"] = 200, token.encode()
        result = self.doctor()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid JSON from /api/routes", result.stderr)
        self.assertNotIn(token, result.stdout + result.stderr)

    def test_doctor_checks_control_when_only_the_traffic_listener_fails(self):
        state, _, traffic, _ = self.gateway_fixture()
        state["traffic_status"] = 404
        result = self.doctor()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"{traffic}/healthz", result.stderr)
        self.assertIn("Registered routes: 1", result.stdout)

    def test_doctor_checks_paths_and_permissions_before_any_request(self):
        _, calls, _, _ = self.gateway_fixture()
        manager = self.directory / "hostable.env"
        original = manager.read_text()
        marker = self.directory.parent / "should-not-exist"
        manager.write_text(original + f"touch {marker}\n")
        result = self.doctor()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid or repeated assignment", result.stderr)
        self.assertFalse(marker.exists())
        manager.write_text(original.replace("http://127.0.0.1", "http://external.example"))
        result = self.doctor()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("SECUREWEB_GATEWAY_URL", result.stderr)
        manager.write_text(original)
        manager.chmod(0o644)
        self.assertNotEqual(self.doctor().returncode, 0)
        manager.chmod(0o600)
        route_file = self.directory / "routes.sqlite"
        route_file.symlink_to(self.directory / "control.token")
        self.assertNotEqual(self.doctor().returncode, 0)
        route_file.unlink()
        token = self.directory / "control.token"
        token.unlink()
        token.symlink_to(manager)
        self.assertNotEqual(self.doctor().returncode, 0)
        self.assertEqual(calls, [])

    def test_doctor_never_initializes_a_missing_directory(self):
        self.assertNotEqual(self.doctor().returncode, 0)
        self.assertFalse(self.directory.exists())

    def test_generated_pair_is_private_shell_compatible_and_repeatable(self):
        first = self.init()
        self.assertEqual(first.returncode, 0, first.stderr)
        token = (self.directory / "control.token").read_text().strip()
        self.assertRegex(token, r"^[a-f0-9]{64}$")
        paths = ["gateway.env", "hostable.env", "control.token"]
        for name in paths:
            self.assertEqual(stat.S_IMODE((self.directory / name).stat().st_mode), 0o600)
        self.assertNotIn(token, first.stdout + first.stderr)
        self.assertEqual((self.directory / ".gitignore").read_text(), "*\n")
        args = ["sh", "-eu", "-c", '. "$1/gateway.env"; . "$1/hostable.env"; '
                'test "$SECUREWEB_HOSTABLE_TOKEN_FILE" = "$1/control.token"; '
                'test "$SECUREWEB_GATEWAY_TOKEN_FILE" = "$SECUREWEB_HOSTABLE_TOKEN_FILE"; '
                'test "$SECUREWEB_GATEWAY_URL" = "http://$SECUREWEB_HOSTABLE_BIND"', "check", self.directory]
        subprocess.run(args, check=True)
        state = self.directory / "routes.sqlite"
        state.write_bytes(b"existing state")
        self.assertEqual(self.init().returncode, 0)
        self.assertEqual((self.directory / "control.token").read_text().strip(), token)
        self.assertEqual(state.read_bytes(), b"existing state")

    def test_concurrent_initialization_keeps_one_pair(self):
        with ThreadPoolExecutor(max_workers=4) as pool:
            results = list(pool.map(lambda _: self.init(), range(4)))
        for result in results:
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.init().returncode, 0)

    def test_refuses_to_replace_user_settings_and_lost_credentials(self):
        self.assertEqual(self.init().returncode, 0)
        contents = {path.name: path.read_bytes() for path in self.directory.iterdir()}
        result = self.init("10.10.31.0/24")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(contents, {path.name: path.read_bytes() for path in self.directory.iterdir()})
        (self.directory / "control.token").unlink()
        self.assertNotEqual(self.init().returncode, 0)
        self.assertFalse((self.directory / "control.token").exists())

    def test_refuses_unsafe_directory_and_symlinked_token(self):
        self.directory.mkdir(mode=0o755)
        os.chmod(self.directory, 0o755)
        self.assertNotEqual(self.init().returncode, 0)
        self.assertFalse((self.directory / "control.token").exists())
        self.directory.chmod(0o700)
        other = self.directory.parent / "other"
        other.write_text("keep")
        (self.directory / "control.token").symlink_to(other)
        self.assertNotEqual(self.init().returncode, 0)
        self.assertEqual(other.read_text(), "keep")

    def test_existing_unrelated_files_and_linked_database_are_preserved(self):
        self.directory.mkdir(mode=0o700)
        unrelated = self.directory / "operator-settings"
        unrelated.write_text("keep")
        self.assertNotEqual(self.init().returncode, 0)
        self.assertEqual(list(self.directory.iterdir()), [unrelated])
        unrelated.rename(self.directory.parent / "outside")
        self.assertEqual(self.init().returncode, 0)
        (self.directory / "routes.sqlite").symlink_to(self.directory.parent / "outside")
        self.assertNotEqual(self.init().returncode, 0)
        self.assertEqual((self.directory.parent / "outside").read_text(), "keep")

    def test_rejects_invalid_network_and_colliding_ports_before_writing(self):
        for target in ("0.0.0.0/0", "10.128.0.1/24", "127.0.0.1/32", "fe80::/10", "not-a-network"):
            self.assertNotEqual(self.init(target).returncode, 0)
        self.assertNotEqual(self.init("10.128.0.0/24", "--control-port", "4180").returncode, 0)
        self.assertFalse(self.directory.exists())


if __name__ == "__main__":
    unittest.main()
