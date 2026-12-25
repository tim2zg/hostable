#!/usr/bin/python3
"""Proxmox forced command for exactly one Hostable-managed unprivileged Omada guest."""
import fcntl
import json
import os
import re
import subprocess
import sys
import time
import urllib.request
from html.parser import HTMLParser

PAGE = "https://support.omadanetworks.com/en/download/software/omada-controller/"
VERSION = r"[0-9]{1,6}(?:\.[0-9]{1,6}){3}"
ARCHIVE = re.compile(
    r"https://static\.tp-link\.com/upload/software/[0-9]{4}/[0-9]{6}/[0-9]{8}/"
    rf"Omada_Network_Application_v({VERSION})_linux_x64_[0-9]{{14}}\.tar\.gz"
)
PINNED = {"6.4.0.53": "e83ee4103d0bad78327ab19fda2d3d2dee46fd6ef4761fcca734529f5f085259"}


class Refused(Exception):
    pass


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


class Downloads(HTMLParser):
    def __init__(self):
        super().__init__()
        self.files = {}

    def handle_starttag(self, tag, attrs):
        url = dict(attrs).get("href") or ""
        hit = ARCHIVE.fullmatch(url)
        if tag == "a" and hit:
            self.files.setdefault(hit[1], url)


def releases():
    try:
        client = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect)
        with client.open(PAGE, timeout=12) as stream:
            html = stream.read(4 * 1024 * 1024).decode("utf-8")
        links = Downloads()
        links.feed(html)
        if links.files:
            return links.files
    except (OSError, UnicodeError):
        pass
    raise Refused("Cannot confirm the current Linux x64 release on the official Omada download page.")


def numbers(text):
    if not isinstance(text, str) or not re.fullmatch(VERSION, text):
        raise Refused("Unexpected controller version.")
    return tuple(map(int, text.split(".")))


def offer(current, files):
    installed = numbers(current)
    newest = max(files, key=numbers)
    compatible = [v for v in files if numbers(v)[:2] == installed[:2] and numbers(v) > installed]
    target = max(compatible, key=numbers, default=None)
    return {"current": current, "target": target, "newest": newest}


def identify(vmid, owner, original):
    if not re.fullmatch("[1-9][0-9]{2,8}", vmid) or not re.fullmatch("[a-zA-Z0-9_.-]{1,63}", owner):
        raise Refused("Invalid guest identity.")
    pattern = rf"omada-v1 {vmid} {re.escape(owner)} (inspect|stage|pause|activate|verify|resume) ({VERSION}|-)"
    match = re.fullmatch(pattern, original)
    if not match or ((match[1] in ("inspect", "resume")) != (match[2] == "-")):
        raise Refused("Invalid Omada action.")
    return match.groups()


def validate(config, owner):
    values = dict(line.split(": ", 1) for line in config.splitlines() if ": " in line)
    if (values.get("description") != "hostable.task=" + owner or values.get("unprivileged") != "1"
            or values.get("ostype") != "alpine"):
        raise Refused("The guest is no longer the original unprivileged Alpine controller.")
    mp = values.get("mp0", "").split(",")
    if ":" not in mp[0] or mp[0].startswith("/") or "mp=/var/lib/omada" not in mp or "backup=1" not in mp or "ro=1" in mp:
        raise Refused("Check the managed Omada volume at /var/lib/omada and its backup flag.")


def pct(*args, timeout=30):
    result = subprocess.run(["/usr/sbin/pct", *args], check=True, stdout=subprocess.PIPE,
                            stdin=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=timeout)
    return result.stdout.decode("utf-8", errors="replace")


class Guest:
    def __init__(self, vmid, owner):
        self.vmid, self.owner = vmid, owner

    def shell(self, script, *args, timeout=30):
        validate(pct("config", self.vmid), self.owner)
        return pct("exec", self.vmid, "--", "/bin/sh", "-ec", script, "omada", *args, timeout=timeout)

    def current(self, wait=0, stable=0):
        end = time.monotonic() + wait
        first, reported = None, None
        while True:
            try:
                data = json.loads(self.shell(PROBE))
                if data["errorCode"] == 0:
                    value = data["result"]["controllerVer"]
                    numbers(value)
                    if reported != value:
                        first, reported = time.monotonic(), value
                    if time.monotonic() - first >= stable:
                        return value
                else:
                    first, reported = None, None
            except (ValueError, KeyError, TypeError, subprocess.SubprocessError):
                first, reported = None, None
            if time.monotonic() >= end:
                raise Refused("Omada HTTPS on port 8043 did not return a healthy controller version.")
            time.sleep(3)

    def run(self, action, target):
        if action in ("inspect", "stage"):
            current = self.current(wait=20 if action=="inspect" else 45)
            files = releases()
            info = offer(current, files)
            if action == "inspect":
                return info
            if not info["target"] or target != info["target"]:
                raise Refused("The release changed or requires a different upgrade path. Refresh the controller.")
            try:
                self.shell(STAGE, files[target], target, PINNED.get(target, "-"), current, timeout=945)
            except subprocess.SubprocessError:
                raise Refused("Omada staging failed. Check available root space, DNS, HTTPS and package compatibility.")
        elif action == "pause":
            # Stop-mode vzdump may just have restarted the guest.
            current = self.current(wait=145, stable=15)
            self.shell(PAUSE, target, current, timeout=95)
        elif action == "activate":
            self.shell(ACTIVATE, target, timeout=90)
        elif action == "verify":
            current = self.current(wait=195, stable=18)
            if current != target:
                raise Refused("Running controller version does not match the selected release.")
            return {"current": current}
        elif action == "resume":
            # A snapshot made with the application stopped may already have booted via OpenRC.
            self.shell(RESUME, timeout=45)
            return {"current": self.current(wait=180, stable=18)}
        return {}


PROBE = r"""
test -x /usr/local/bin/omada-start
test -s /var/lib/omada/data/db/WiredTiger
test "$(readlink /opt/tplink/EAPController/data)" = /var/lib/omada/data
test "$(readlink /opt/tplink/EAPController/properties)" = /var/lib/omada/properties
curl -q -kfsS --noproxy '*' --max-time 5 https://127.0.0.1:8043/api/info
"""

STAGE = r"""
umask 027
cd /opt/tplink
test -d EAPController/lib
test ! -L EAPController
test ! -e .omada-previous
# Only this helper owns the staging directory. A previous failed download is disposable.
rm -rf -- .omada-download
test "$(df -Pk . | awk 'END{print $4}')" -ge 1572864
mkdir -m 755 .omada-download
cd .omada-download
curl -q --proto '=https' --noproxy '*' --fail --silent --show-error --max-time 720 \
  --max-filesize 805306368 --connect-timeout 15 --output controller.tgz "$1"
if test "$3" != "-"; then echo "$3  controller.tgz" | sha256sum -c - >/dev/null; fi
sha256sum controller.tgz > archive.sha256
mkdir -m 755 unpack
chown nobody unpack
# Extract without root rights. Reject any special files or links before installing.
su-exec nobody tar -xzf - -C unpack < controller.tgz
test -z "$(find unpack ! -type f ! -type d -print | head -1)"
base="unpack/Omada_Network_Application_v${2}_linux_x64"
test -d "$base/lib"
test -s "$base/properties/omada.properties"
test -s "$base/bin/control.sh"
test -d "$base/data"
grep -Fq "to_be_installed_version_num=\"$2\"" "$base/install.sh"
mv "$base" next
chown -R root:root next
chmod -R go-w,a+rX next
mv next/data next/data.defaults
mv next/properties next/properties.defaults
ln -s /var/lib/omada/data next/data
ln -s /var/lib/omada/properties next/properties
ln -s /usr/bin/mongod next/bin/mongod
sed -i '/^eap\.mongod\.args=/s/ --setParameter tcmallocAggressiveMemoryDecommit=1/ --wiredTigerCacheSizeGB 0.25/' next/properties.defaults/omada.properties
test -n "$(find next/lib -name '*.jar' -print | head -1)"
rm -f controller.tgz
printf '%s\n' "$2" > target
printf '%s\n' "$4" > source
"""

PAUSE = r"""
cd /opt/tplink
test "$(cat .omada-download/target)" = "$1"
test "$(cat .omada-download/source)" = "$2"
# Allow Java and mongod time to checkpoint before OpenRC declares a timeout.
if ! test -f /etc/conf.d/hostable-app; then
    mkdir -p /etc/conf.d
    printf '%s\n' 'retry="TERM/60"' > /etc/conf.d/hostable-app
fi
rc-service hostable-app stop || {
    for i in $(seq 1 18); do
        if ! pidof java >/dev/null && ! pidof mongod >/dev/null; then break; fi
        sleep 1
    done
    if pidof java >/dev/null || pidof mongod >/dev/null; then exit 1; fi
    rc-service hostable-app zap
}
n=0
while pidof java >/dev/null || pidof mongod >/dev/null; do
    n=$((n+1))
    test "$n" -lt 60
    sleep 1
done
"""

ACTIVATE = r"""
cd /opt/tplink
test "$(cat .omada-download/target)" = "$1"
test ! -e .omada-previous
if pidof java >/dev/null || pidof mongod >/dev/null; then exit 1; fi
test -s /var/lib/omada/data/db/WiredTiger
test -s /var/lib/omada/properties/omada.properties
mv EAPController .omada-previous
mv .omada-download/next EAPController
for dir in logs work; do
    if test -d ".omada-previous/$dir" && test ! -e "EAPController/$dir"; then
        mv ".omada-previous/$dir" "EAPController/$dir"
    fi
done
# Keep custom properties, certificates and the database. Seed only new files.
for dir in properties data; do
    su-exec omada:omada cp -Rn "EAPController/$dir.defaults/." "/var/lib/omada/$dir/"
done
cp .omada-download/archive.sha256 EAPController/archive.sha256
rc-service hostable-app start
# The durable recovery point is the Proxmox snapshot.
rm -rf -- .omada-previous .omada-download
"""

RESUME = r"""
if ! rc-service hostable-app status >/dev/null 2>&1; then
    rc-service hostable-app start
fi
"""


def main():
    vmid, owner = sys.argv[1:]
    action, target = identify(vmid, owner, os.environ.get("SSH_ORIGINAL_COMMAND", ""))
    os.environ.clear()
    os.environ.update(PATH="/usr/sbin:/usr/bin:/sbin:/bin", LANG="C")
    with open(f"/run/hostable-omada-{vmid}.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return Guest(vmid, owner).run(action, target)


if __name__ == "__main__":
    try:
        print(json.dumps({"ok": True, **main()}))
    except Refused as error:
        print(json.dumps({"ok": False, "error": str(error)}))
    except (OSError, ValueError, subprocess.SubprocessError):
        print(json.dumps({"ok": False, "error": "Omada helper timed out, is busy or could not complete this step."}))
