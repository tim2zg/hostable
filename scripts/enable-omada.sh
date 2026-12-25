#!/usr/bin/env bash
# Run on the Proxmox host of both the Alpine manager and the Omada CT.
# Usage: bash scripts/enable-omada.sh MANAGER_ID OMADA_ID NODE_IP
set -euo pipefail
umask 077
cd -- "$(dirname -- "$(readlink -f "$0")")"
manager=${1:?Provide the manager CT ID}
id=${2:?Provide the Omada guest ID}
address=${3:?Provide the reachable Proxmox node IP}
node=$(hostname -s)
fail(){ echo "$*" >&2; exit 1; }
[[ $EUID == 0 && $manager =~ ^[1-9][0-9]{2,8}$ ]] || fail 'Run as root on the node with a valid manager ID.'
[[ $id =~ ^[1-9][0-9]{2,8}$ && $id != "$manager" ]] || fail 'Supply a separate Omada CT ID.'
python3 -c 'import ipaddress,sys; ipaddress.ip_address(sys.argv[1])' "$address"
pct exec "$manager" -- sh -ec 'test -d /etc/hostable && test -x /usr/local/bin/hostable && command -v ssh >/dev/null'
config=$(pct config "$id")
owner=$(sed -n 's/^description: hostable\.task=//p' <<< "$config")
[[ $owner =~ ^[a-zA-Z0-9_.-]{1,63}$ ]] || fail 'This guest has no Hostable deployment identity.'
grep -Fxq 'ostype: alpine' <<< "$config" && grep -Fxq 'unprivileged: 1' <<< "$config" || fail 'Expected an unprivileged Alpine guest.'
mp=$(sed -n 's/^mp0: //p' <<< "$config")
[[ $mp != /* && $mp == *:* && ,$mp, == *,mp=/var/lib/omada,* && ,$mp, == *,backup=1,* && ,$mp, != *,ro=1,* ]] || fail 'Check the managed Omada volume and backup flag.'
pct exec "$id" -- sh -ec 'test -x /usr/local/bin/omada-start && test -s /var/lib/omada/data/db/WiredTiger'
test -s /etc/ssh/ssh_host_ed25519_key.pub || fail 'Missing Proxmox SSH host public key.'
test -f /root/.ssh/authorized_keys || fail 'Check this node’s existing SSH configuration.'
# Repair only the original Alpine launcher. The controller data stays mounted.
launcher=/usr/local/bin/omada-start
previous=69f7c8bd29baa43e572d5cf13105f8e1efff4434aa5044039bf5c86691c3196a
wanted=$(sha256sum omada-start.sh | cut -d ' ' -f 1)
installed=$(pct exec "$id" -- sha256sum "$launcher" | cut -d ' ' -f 1)
[[ $installed == "$wanted" || $installed == "$previous" ]] || fail 'Unexpected custom launcher. Refusing to replace it.'
if [[ $installed == "$previous" ]]; then
    pct exec "$id" -- sh -ec 'test -s /opt/tplink/EAPController/properties.defaults/log4j2.properties && test ! -e /usr/local/bin/omada-start.new && test ! -L /usr/local/bin/omada-start.new'
    pct push "$id" omada-start.sh "$launcher.new" --perms 0755
    [[ $(pct exec "$id" -- sha256sum "$launcher.new" | cut -d ' ' -f 1) == "$wanted" ]] || fail 'Launcher transfer failed.'
    echo "Installing the logging fix and restarting Omada on CT $id."
    pct exec "$id" -- sh -ec '
        cd /usr/local/bin
        if ! test -e /etc/conf.d/hostable-app; then
            mkdir -p /etc/conf.d
            echo "retry=\"TERM/60\"" > /etc/conf.d/hostable-app
        fi
        cp -p omada-start omada-start.before-logging-fix
        rc-service hostable-app stop || {
            sleep 15
            if pidof java >/dev/null || pidof mongod >/dev/null; then exit 1; fi
            rc-service hostable-app zap
        }
        mv omada-start.new omada-start
        rc-service hostable-app start'
    python3 -I - "$id" "$owner" <<'PYTHON'
import runpy,sys
module=runpy.run_path("omada-node.py")
try:
    version = module["Guest"](sys.argv[1],sys.argv[2]).current(wait=180,stable=18)
except Exception:
    sys.exit("Omada did not become ready. Inspect the controller log before enabling updates.")
print("Controller healthy at", version)
PYTHON
fi
ct(){ pct exec "$manager" -- "$@"; }
dir=/etc/hostable/omada/$id
ct mkdir -p "$dir"
ct chmod 0700 "$dir"
if ! ct sh -c 'command -v ssh-keygen >/dev/null'; then ct apk add --no-cache openssh-keygen; fi
if ! ct test -s "$dir/id_ed25519"; then
    ct ssh-keygen -q -t ed25519 -N '' -C "hostable-omada-$id" -f "$dir/id_ed25519"
fi
pub=$(ct cat "$dir/id_ed25519.pub")
[[ $pub =~ ^ssh-ed25519\ ([a-zA-Z0-9+/=]+)\ hostable-omada-$id$ ]] || fail 'Unexpected guest public key.'
key=${BASH_REMATCH[1]}
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
printf '%s\n' "$node" > "$tmp/node"
printf '%s\n' "$address" > "$tmp/address"
awk -v name="$node" '$1=="ssh-ed25519"{print name,$1,$2}' /etc/ssh/ssh_host_ed25519_key.pub > "$tmp/known_hosts"
test -s "$tmp/known_hosts" || fail 'Check the node host key.'
for f in node address known_hosts; do pct push "$manager" "$tmp/$f" "$dir/$f" --perms 0600; done
helper=/usr/local/lib/hostable-omada-$id.py
install -o root -g root -m 0700 omada-node.py "$helper"
line="restrict,command=\"/usr/bin/python3 -I $helper $id $owner\" $pub"
keys=/root/.ssh/authorized_keys
if grep -Fq " $key " "$keys"; then
    grep -Fxq "$line" "$keys" || fail 'Existing public key has a different restriction. Review it before continuing.'
else
    printf '\n%s\n' "$line" >> "$keys"
fi
ct ssh -F /dev/null -T -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes \
    -o ConnectTimeout=8 -o GlobalKnownHostsFile=/dev/null -o UpdateHostKeys=no \
    -o "UserKnownHostsFile=$dir/known_hosts" -o "HostKeyAlias=$node" -i "$dir/id_ed25519" \
    "root@$address" "omada-v1 $id $owner inspect -" |
    python3 -c 'import json,sys; v=json.load(sys.stdin); sys.exit(v.get("error","Connection failed")) if not v.get("ok") else print("Omada",v["current"],"connected. Use Applications and updates in Hostable.")'
