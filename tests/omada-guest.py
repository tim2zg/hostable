"""Isolated guest exercise using the real controller and MongoDB on Alpine."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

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
        try:
            response=subprocess.check_output(["docker","exec","omada-test","/bin/sh","-ec",script,"omada",*args],
                                             text=True,timeout=timeout)
        except subprocess.CalledProcessError as e:
            if script==om.PROBE:
                print("probe return code",e.returncode,flush=True)
            raise
        if script==om.PROBE:
            try:
                obj=json.loads(response)
                print("API",obj.get("errorCode"),str(obj.get("msg") or obj.get("errorMsg"))[:110],list((obj.get("result") or {}).keys())[:8],flush=True)
            except (ValueError,AttributeError):
                print("Non-JSON API reply, length",len(response),flush=True)
        return response

guest=Sandbox("200","task")
subprocess.run(["docker","cp","scripts/omada-start.sh","omada-test:/usr/local/bin/omada-start"],check=True)
guest.shell("chmod 0755 /usr/local/bin/omada-start")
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
time.sleep(8)
print(guest.shell("""cd /opt/tplink/EAPController
ls -la properties/ properties.defaults/
grep -inE 'log4j|jsvc|classpath|java_opt|linuxmain|logback| -cp | -D' bin/control.sh | cut -c1-300
ls lib | grep -iE 'log|slf|daemon'
ls -l logs/
grep -Ei 'log4j|configurat|\.properties|appender|exception' /var/log/hostable-application.log | head -70 | cut -c1-310
"""),flush=True)
try:
    assert guest.current(65,stable=18)==release
finally:
    print(guest.shell("tail -n 32 /var/log/hostable-application.log | cut -c1-200"),flush=True)
