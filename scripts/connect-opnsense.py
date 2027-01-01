#!/usr/bin/env python3
"""Create the OPNsense connection inside the Hostable manager, without putting secrets on argv."""
import argparse
import getpass
import json
import os
import ssl
import sys
import tempfile
from pathlib import Path
from urllib.parse import urlsplit


def credentials(path):
    if path is None:
        if not sys.stdin.isatty():
            raise ValueError("Use an interactive terminal or supply --credentials FILE.")
        pair = {k: getpass.getpass("OPNsense API " + k + " (hidden) ").strip() for k in ("key", "secret")}
    else:
        pair = {}
        for line in path.read_text(encoding="utf-8-sig").splitlines():
            key, sep, value = line.partition("=")
            key = key.strip()
            if sep and key in ("key", "secret"):
                if key in pair:
                    raise ValueError("Duplicate entry in OPNsense key file.")
                pair[key] = value.strip()
    if not pair.get("key") or not pair.get("secret") or ":" in pair["key"]:
        raise ValueError("Expected a nonempty key and secret from OPNsense.")
    return pair


def origin(value):
    parts = urlsplit(value)
    if (parts.scheme != "https" or not parts.hostname or parts.username is not None
            or parts.password is not None or parts.path not in ("", "/")
            or "?" in value or "#" in value or "\\" in value or parts.port == 0
            or any(ch.isspace() for ch in value)):
        raise ValueError("Use the trusted HTTPS origin only, including its port if needed.")
    return "https://" + parts.netloc


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", help="Firewall HTTPS origin, without a path")
    parser.add_argument("--credentials", type=Path, help="OPNsense key download (prompt if omitted)")
    parser.add_argument("--ca-cert", type=Path, help="Permanent path to the trusted issuing CA in PEM format")
    parser.add_argument("--enable-updates", action="store_true", help="Permit manually confirmed standard updates")
    parser.add_argument("--replace", action="store_true", help="Replace this manager's existing connection")
    parser.add_argument("--data-dir", type=Path, default=Path(os.getenv("HOSTABLE_DATA_DIR", "/etc/hostable")))
    args = parser.parse_args()
    os.umask(0o077)
    folder = args.data_dir.resolve(strict=True)
    target = folder / "opnsense.json"
    if target.is_symlink() or (target.exists() and not args.replace):
        raise ValueError("Connection file exists. Review it privately before using --replace.")
    config = {"url": origin(args.url or input("OPNsense HTTPS origin ").strip()),
              "allow_updates": args.enable_updates}
    if args.ca_cert:
        ca = args.ca_cert.resolve(strict=True)
        ssl.create_default_context(cafile=str(ca))
        config["ca_cert"] = str(ca)
    config.update(credentials(args.credentials))
    fd, name = tempfile.mkstemp(dir=folder, prefix=".opnsense-")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(config, stream)
            stream.flush()
            os.fsync(stream.fileno())
        if args.replace:
            os.replace(name, target)
        else:
            os.link(name, target)
    finally:
        Path(name).unlink(missing_ok=True)
    mode = "manual firmware installation allowed" if args.enable_updates else "installation disabled"
    print(f"Saved {target} ({mode}). Restart the Hostable service to load this connection.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, EOFError) as exc:
        if type(exc) is ValueError and str(exc).startswith(("Expected ", "Use ", "Connection ", "Duplicate ")):
            sys.exit(str(exc))
        sys.exit("Unable to save the connection. Check the URL, certificate, credential file and data directory.")
