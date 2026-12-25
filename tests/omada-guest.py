"""Isolated guest exercise using the real controller and MongoDB on Alpine."""
import importlib.util
from pathlib import Path
import subprocess
import sys

spec = importlib.util.spec_from_file_location("helper", Path("scripts/omada-node.py"))
om = importlib.util.module_from_spec(spec)
spec.loader.exec_module(om)
release = "6.4.0.53"
url = "https://static.tp-link.com/upload/software/2026/202612/20261216/Omada_Network_Application_v6.4.0.53_linux_x64_20261212093455.tar.gz"
candidate = url.replace("6.4.0.53","6.4.0.54")
page = om.Downloads()
page.feed(f'<a href="{url}"></a><a href="{candidate}"></a><a href="{url.replace("6.4.0.53","6.5.0.1")}"></a>')
assert om.offer(release,page.files)["target"] == "6.4.0.54"
assert om.offer("6.4.0.54",page.files)["target"] is None
assert not om.ARCHIVE.fullmatch(url.replace("static.tp-link.com","example.org"))
assert om.identify("200","task","omada-v1 200 task inspect -")==("inspect","-")
for command in ["omada-v1 201 task inspect -","omada-v1 200 other inspect -","omada-v1 200 task activate -","omada-v1 200 task stage ../","omada-v1 200 task sh -"]:
    try:
        om.identify("200","task",command)
        raise AssertionError("unexpected command accepted")
    except om.Refused:
        pass
config="description: hostable.task=task\nostype: alpine\nunprivileged: 1\nmp0: disks:guest,mp=/var/lib/omada,backup=1"
om.validate(config,"task")
for invalid in ["backup=1","unprivileged: 1","mp=/var/lib/omada","task=task"]:
    try:
        om.validate(config.replace(invalid,""),"task")
        raise AssertionError("invalid guest accepted")
    except om.Refused:
        pass
print("PASS: release series, URL restrictions, guest identity and command scope",flush=True)

class Sandbox(om.Guest):
    def shell(self,script,*args,timeout=30):
        return subprocess.check_output(["docker","exec","omada-test","/bin/sh","-ec",script,"omada",*args],
                                       text=True,timeout=timeout)

guest=Sandbox("200","task")
subprocess.run(["docker","cp","scripts/omada-start.sh","omada-test:/usr/local/bin/omada-start"],check=True)
guest.shell("chmod 0755 /usr/local/bin/omada-start")
patch = "--patch" in sys.argv
if patch:
    # Seed a fresh, empty volume with the previous Linux release before first startup.
    source, release = "6.3.0.111", "6.3.0.112"
    available=om.releases()
    print("Testing available 6.3 packages", [v for v in available if v.startswith("6.3.")],flush=True)
    guest.shell(om.STAGE,available[source],source,om.PINNED.get(source,"-"),source,timeout=940)
    guest.shell("""cd /opt/tplink
test ! -e /var/lib/omada/data
mv EAPController fixture-original
mv .omada-download/next EAPController
rm -rf .omada-download""")
    # A future release must not change the chosen fixture versions.
    om.releases=lambda: {v:available[v] for v in (source,release)}
else:
    source=release
guest.shell("""mkdir -p /run/openrc /var/log
touch /run/openrc/softlevel
cat >/etc/init.d/hostable-app <<'EOF'
#!/sbin/openrc-run
command=/usr/local/bin/omada-start
command_background=true
pidfile=/run/hostable-app.pid
directory=/opt/tplink/EAPController/lib
output_log=/var/log/hostable-application.log
error_log=/var/log/hostable-application.log
EOF
chmod 755 /etc/init.d/hostable-app
rc-service hostable-app start""")
try:
    assert guest.current(120,stable=18)==source
except Exception:
    print(guest.shell("ls -l /var/lib/omada/properties/; tail -n 22 /var/log/hostable-application.log | cut -c1-200"))
    raise
print('PASS: initial controller stable', source, flush=True)
guest.shell("touch /var/lib/omada/data/test-sentinel; touch /var/lib/omada/properties/test-key")
if patch:
    assert guest.run("inspect","-")["target"]==release
    guest.run("stage",release)
else:
    # Reinstall the 6.4 package in this disposable guest without assuming a new release.
    guest.shell(om.STAGE,url,release,om.PINNED[release],release,timeout=940)
guest.run("pause",release)
guest.run("activate",release)
try:
    assert guest.run("verify",release)["current"]==release
except Exception:
    print(guest.shell("ls -l /var/lib/omada/properties/; tail -n 22 /var/log/hostable-application.log | cut -c1-200"))
    raise
guest.shell("""test -f /var/lib/omada/data/test-sentinel
test -s /var/lib/omada/data/db/WiredTiger
test -f /var/lib/omada/properties/test-key
test ! -e /opt/tplink/.omada-download
test -s /opt/tplink/EAPController/archive.sha256
test -x /opt/tplink/EAPController/bin/mongod
test "$(awk '/^Uid:/ {print $2}' /proc/$(pidof java)/status)" = 508""")
print(f"PASS: Omada {source} -> {release}, vendor archive, real OpenRC restart, MongoDB, port 8043, properties and persistent data")
