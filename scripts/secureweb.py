#!/usr/bin/env python3
"""Configure a colocated Hostable and SecureWeb gateway, or try the local demo."""

import argparse
from contextlib import ExitStack, contextmanager
import http.client
from http.server import ThreadingHTTPServer
import ipaddress
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
LOOPBACK = "127.0.0.1"
DEMO_IP = "192.0.2.10"


def network(value):
    try:
        subnet = ipaddress.ip_network(value)
    except ValueError as error:
        raise argparse.ArgumentTypeError(str(error)) from error
    if (subnet.prefixlen == 0 or subnet.is_loopback or subnet.is_link_local or subnet.is_multicast
            or subnet.is_unspecified or (subnet.version == 4 and subnet.is_reserved)):
        raise argparse.ArgumentTypeError("choose a unicast subnet used by your application guests")
    return str(subnet)


def port(value):
    try:
        parsed = int(value)
    except ValueError as error:
        raise argparse.ArgumentTypeError("enter a port from 1 to 65535") from error
    if not 1 <= parsed <= 65535:
        raise argparse.ArgumentTypeError("enter a port from 1 to 65535")
    return parsed


def configuration(directory, targets, gateway_port, control_port):
    import fcntl  # Private POSIX permissions and directory locks are required.

    if gateway_port == control_port:
        raise ValueError("the public gateway and control API need different ports")
    directory = directory.expanduser().absolute()
    if any(ord(char) < 32 for char in str(directory)):
        raise ValueError("control characters are unsupported in the configuration path")
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    info = directory.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.geteuid() or info.st_mode & 0o077:
        raise ValueError(f"{directory} must be an owner-only directory (mode 0700)")

    token_path = directory / "control.token"
    gateway = {
        "HTTP_BIND": LOOPBACK,
        "HTTP_PORT": str(gateway_port),
        "SECUREWEB_HOSTABLE_BIND": f"{LOOPBACK}:{control_port}",
        "SECUREWEB_HOSTABLE_ALLOWED_TARGETS": ",".join(sorted(set(targets))),
        "SECUREWEB_HOSTABLE_TOKEN_FILE": str(token_path),
        "SECUREWEB_HOSTABLE_ROUTES_FILE": str(directory / "routes.sqlite"),
    }
    manager = {
        "SECUREWEB_GATEWAY_URL": f"http://{LOOPBACK}:{control_port}",
        "SECUREWEB_GATEWAY_TOKEN_FILE": str(token_path),
    }
    files = {
        directory / filename: "".join(f"{key}={shlex.quote(value)}\n" for key, value in values.items())
        for filename, values in (("gateway.env", gateway), ("hostable.env", manager))
    }
    # Serialize interrupted or concurrent setup without touching the live SQLite database.
    directory_fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        fcntl.flock(directory_fd, fcntl.LOCK_EX)
        ignore_path = directory / ".gitignore"
        store = directory / "routes.sqlite"
        generated_paths = {token_path, ignore_path, *files}
        sqlite_paths = {store, *(directory / ("routes.sqlite" + suffix) for suffix in ("-journal", "-shm", "-wal"))}
        for path in directory.iterdir():
            if path not in generated_paths | sqlite_paths:
                raise ValueError(f"choose a dedicated configuration directory; it already contains {path.name}")
            if path in sqlite_paths:
                info = path.lstat()
                if not stat.S_ISREG(info.st_mode) or info.st_uid != os.geteuid():
                    raise ValueError(f"{path} must be a regular file owned by the current user")
        existing = {}
        for path in generated_paths:
            try:
                info = path.lstat()
            except FileNotFoundError:
                continue
            if (not stat.S_ISREG(info.st_mode) or info.st_mode & 0o077 or
                    info.st_uid != os.geteuid() or info.st_size > 65536):
                raise ValueError(f"{path} must be an owner-only regular file")
            existing[path] = path.read_text()
        if token_path in existing:
            if not re.fullmatch(r"[0-9a-f]{64}\n?", existing[token_path]):
                raise ValueError(f"{token_path} does not contain the expected generated token")
        elif any(path != ignore_path for path in existing) or any(path.exists() for path in sqlite_paths):
            raise ValueError("control.token is missing from an existing configuration")
        for path, contents in files.items():
            if path in existing and existing[path] != contents:
                raise ValueError(f"{path} already contains different settings; review that file")
        if ignore_path in existing and existing[ignore_path] != "*\n":
            raise ValueError(f"{ignore_path} already contains different rules")
        if token_path not in existing:
            files = {token_path: secrets.token_hex(32) + "\n", **files}
        files = {ignore_path: "*\n", **files}
        for path, contents in files.items():
            if path not in existing:
                # Publish only complete files, never replace an existing file.
                with tempfile.NamedTemporaryFile(mode="w", dir=directory) as staged:
                    staged.write(contents)
                    staged.flush()
                    os.fsync(staged.fileno())
                    os.link(staged.name, path)
        os.fsync(directory_fd)
    finally:
        os.close(directory_fd)
    return gateway, manager


def init(args):
    directory = args.directory.expanduser().absolute()
    gateway, _ = configuration(directory, args.allow_target, args.gateway_port, args.control_port)
    print("With both binaries installed on PATH, run each service in its own shell:")
    for filename, command in (("gateway.env", "secure-gateway"), ("hostable.env", "hostable start")):
        source = shlex.quote(str(directory / filename))
        print(f"  (set -a; . {source}; set +a; exec {command})")
    print(f"Forward public HTTPS to {gateway['HTTP_BIND']}:{gateway['HTTP_PORT']}.")
    print("Open SecureWeb Gateway in the Hostable dashboard to check the connection.")


def build_binary(provided, project, name):
    if provided:
        binary = provided.expanduser().resolve()
        if not binary.is_file() or not os.access(binary, os.X_OK):
            raise ValueError(f"missing executable: {binary}")
        return binary
    if not (project / "Cargo.toml").is_file():
        raise ValueError(f"missing Cargo.toml in {project}; specify the checkout or binary")
    if name == "backend":
        frontend = ROOT / "frontend"
        subprocess.run(["npm", "ci", "--no-audit", "--no-fund"], cwd=frontend, check=True)
        subprocess.run(["npm", "run", "build"], cwd=frontend, check=True)
    output = subprocess.check_output(["cargo", "build", "--locked", "--package", name, "--bin", name,
                                      "--message-format=json-render-diagnostics"], cwd=project)
    for line in output.splitlines():
        artifact = json.loads(line)
        if artifact.get("executable") and artifact["target"]["name"] == name:
            return Path(artifact["executable"])
    raise RuntimeError(f"cargo did not report a {name} executable")


@contextmanager
def service(command, directory, environment):
    with tempfile.TemporaryFile(dir=directory) as log:
        process = subprocess.Popen(command, cwd=directory, env=environment, stdout=log, stderr=log)
        try:
            yield process
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def request(local_port, path, method="GET", token=None, payload=None):
    headers = {}
    if token:
        headers["Authorization"] = "Bearer " + token
    if payload is not None:
        headers["Content-Type"] = "application/json"
    conn = http.client.HTTPConnection(LOOPBACK, local_port, timeout=3)
    try:
        conn.request(method, path, json.dumps(payload) if payload is not None else None, headers)
        response = conn.getresponse()
        if not 200 <= response.status < 300:
            raise RuntimeError(f"{method} {path} returned HTTP {response.status}")
        return response.read()
    finally:
        conn.close()


def wait_ready(process, local_port, path, token=None):
    deadline = time.monotonic() + 20
    while process.poll() is None and time.monotonic() < deadline:
        try:
            request(local_port, path, token=token)
            return
        except (OSError, http.client.HTTPException):
            time.sleep(0.1)
    code = process.poll()
    problem = f"service exited with code {code}" if code is not None else "service did not become ready in 20s"
    raise RuntimeError(f"{problem} on {LOOPBACK}:{local_port} ({path}); use matching builds with Hostable integration")


def available_ports(count):
    with ExitStack() as stack:
        sockets = [stack.enter_context(socket.socket()) for _ in range(count)]
        for sock in sockets:
            sock.bind((LOOPBACK, 0))
        return [sock.getsockname()[1] for sock in sockets]


def demo(args):
    manager = build_binary(args.hostable_bin, ROOT / "backend", "backend")
    gateway = build_binary(args.gateway_bin, args.secureweb.resolve(), "secure-gateway")
    sys.path.insert(0, str(ROOT / "tests"))
    from test_api import Proxmox

    with ExitStack() as stack:
        directory = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="hostable-secureweb-")))
        fixture = ThreadingHTTPServer((LOOPBACK, 0), Proxmox)
        stack.callback(fixture.server_close)
        threading.Thread(target=fixture.serve_forever, daemon=True).start()
        stack.callback(fixture.shutdown)
        public_port, control_port, manager_port = available_ports(3)
        gateway_env, manager_env = configuration(directory, [DEMO_IP + "/32"], public_port, control_port)
        envfile = directory / ".env"
        envfile.touch(mode=0o600)
        env = {key: os.environ[key] for key in ("PATH", "LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "LANG") if key in os.environ}
        env.update(HOME=str(directory), TMPDIR=str(directory), NO_PROXY=LOOPBACK + ",localhost")
        gateway_env.update(env, DATABASE_URL="postgres://unused@127.0.0.1:1/unused")
        gateway_proc = stack.enter_context(service([gateway], directory, gateway_env))
        wait_ready(gateway_proc, public_port, "/healthz")
        control_token = (directory / "control.token").read_text().strip()
        wait_ready(gateway_proc, control_port, "/api/health", control_token)
        manager_env.update(env, HOSTABLE_CONFIG_FILE=str(envfile), HOSTABLE_BIND=LOOPBACK,
                           PORT=str(manager_port), HOSTABLE_DATA_DIR=str(directory / "data"),
                           DATABASE_URL="sqlite://metadata.db?mode=rwc", PROXMOX_NODE="alpha",
                           PROXMOX_API_URL=f"http://{LOOPBACK}:{fixture.server_port}/api2/json")
        manager_proc = stack.enter_context(service([manager, "start"], directory, manager_env))
        wait_ready(manager_proc, manager_port, "/api/health")
        admin_path = directory / "data" / "admin-token"
        admin = admin_path.read_text().strip()
        status = json.loads(request(manager_port, "/api/secureweb/status", token=admin))
        if status.get("connected") is not True:
            raise RuntimeError("Hostable could not authenticate to SecureWeb; check both binary versions")
        route = {"domain": "demo.example.test", "target_ip": DEMO_IP, "target_port": 80,
                 "service_name": "Demo", "vmid": 101, "mode": "https"}
        path = "/api/secureweb/routes"
        request(manager_port, path, "POST", admin, route)
        for rows in (request(manager_port, path, token=admin),
                     request(control_port, "/api/routes", token=control_token)):
            if not any(row.get("domain") == route["domain"] and row.get("target_ip") == DEMO_IP
                       for row in json.loads(rows)):
                raise RuntimeError("registered route did not reach the gateway")
        request(manager_port, path + "/" + route["domain"], "DELETE", admin)
        if json.loads(request(control_port, "/api/routes", token=control_token)):
            raise RuntimeError("deleted route is still registered on the gateway")
        print("Hostable connected to SecureWeb and registered, listed and removed a test route.", flush=True)
        if args.check:
            return
        print(f"Dashboard: http://{LOOPBACK}:{manager_port}")
        print(f"Sign in with the temporary admin token from {shlex.quote(str(admin_path))}.")
        print("The demo uses a local Proxmox fixture. Press Ctrl+C to stop and remove its data.", flush=True)
        while manager_proc.poll() is None and gateway_proc.poll() is None:
            time.sleep(0.5)
        raise RuntimeError("a demo service exited unexpectedly")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser("init", help="generate reusable POSIX environment files for a colocated manager and gateway")
    create.add_argument("--directory", type=Path, required=True, help="new or owner-only directory for credentials and route data")
    create.add_argument("--allow-target", action="append", type=network, required=True, metavar="CIDR", help="allowed application guest network (repeatable)")
    create.add_argument("--gateway-port", type=port, default=4180, help="loopback HTTP port behind the TLS proxy (default 4180)")
    create.add_argument("--control-port", type=port, default=4181, help="loopback control API port (default 4181)")
    preview = commands.add_parser("demo", help="try both services with a disposable Proxmox fixture on loopback")
    preview.add_argument("--secureweb", type=Path, default=ROOT.parent / "secureWeb", help="SecureWeb source checkout (default ../secureWeb beside Hostable)")
    preview.add_argument("--hostable-bin", type=Path, help="use an existing manager executable and embedded dashboard")
    preview.add_argument("--gateway-bin", type=Path, help="use an existing secure-gateway executable")
    preview.add_argument("--check", action="store_true", help="exit after verifying the control API")
    args = parser.parse_args()
    if os.name != "posix":
        parser.exit(1, "Run this setup on Linux, macOS or WSL with a POSIX filesystem.\n")
    try:
        if args.command == "init":
            init(args)
        else:
            demo(args)
    except KeyboardInterrupt:
        return 130
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError, http.client.HTTPException) as error:
        parser.exit(1, f"secureweb: {error}\n")
    return 0


if __name__ == "__main__":
    # Route SIGTERM through ExitStack as well when a supervisor stops the demo.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    sys.exit(main())
