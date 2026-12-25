#!/bin/bash
# Run the actual converted filesystem with the injected application launcher.
set -euo pipefail
image=omada-converted:test
container=omada-test
volume=omada-test-data
docker import "$1" "$image"
docker run --rm "$image" sh -ec '
    cat /etc/alpine-release
    java -version
    mongod --version > /tmp/mongoversion 2>&1
    cat /tmp/mongoversion
    if grep -q "no version information" /tmp/mongoversion; then exit 1; fi
    test -x /sbin/init && test -x /sbin/openrc-run
    test -x /etc/runlevels/default/hostable-app
    test -x /usr/local/bin/hostable-entrypoint.sh
    test -x /etc/init.d/networking && test -s /etc/network/interfaces
    command -v udhcpc && command -v ifup
    ! command -v javac
    ! command -v mongosh
'
docker volume create "$volume"
diagnose() {
    docker logs --tail 60 "$container" 2>&1 | tail -c 5000 || true
    docker cp "$container:/opt/tplink/EAPController/logs" diagnostic || true
    for f in diagnostic/*.log; do test ! -f "$f" || tail -n 28 "$f" | tail -c 4000; done
}
trap 'docker rm -f "$container" >/dev/null 2>&1 || true; docker volume rm "$volume" >/dev/null || true' EXIT
for round in 1 2; do
    echo "Boot $round"
    docker run -d --name "$container" --cpus 2 --memory 2g --mount "type=volume,src=$volume,dst=/var/lib/omada" \
        "$image" /usr/local/bin/hostable-entrypoint.sh
    ready=false
    for i in {1..75}; do
        if [ "$(docker inspect -f '{{.State.Running}}' "$container")" != true ]; then break; fi
        if docker exec "$container" curl -kfSs --max-time 3 https://127.0.0.1:8043/api/info >info.json 2>/dev/null \
            && jq -e '.errorCode == 0 and .result.controllerVer == "6.4.0.53"' info.json >/dev/null 2>&1; then
            ready=true
            break
        fi
        sleep 2
    done
    if [ "$ready" != true ]; then
        jq 'keys, (.result | keys)' info.json 2>/dev/null || true
        diagnose
        exit 1
    fi
    jq '{errorCode,version:.result.controllerVer}' info.json
    docker exec "$container" sh -ec '
        test -s /var/lib/omada/data/db/WiredTiger
        for app in java mongod; do
            pid=$(pidof "$app")
            test "$(awk "/^Uid:/ {print \$2}" /proc/"$pid"/status)" = 508
        done
        netstat -lnt | grep ":27217 " | grep "127.0.0.1:27217"
        ! netstat -lnt | grep -E "(0\.0\.0\.0|:::):?27217 "
    '
    docker exec --user 508:508 "$container" sh -ec '
        cat "/proc/$(pidof mongod)/maps"
    ' > mongo-maps
    grep -m1 '/lib/x86_64-linux-gnu/libcurl' mongo-maps
    if grep -q musl mongo-maps; then exit 1; fi
    if [ "$round" = 1 ]; then
        docker exec -u 508 "$container" touch /var/lib/omada/data/first-boot-marker
    else
        docker exec "$container" test -f /var/lib/omada/data/first-boot-marker
    fi
    docker stop -t 65 "$container"
    code=$(docker inspect -f '{{.State.ExitCode}}' "$container")
    echo "Exit $code"
    test "$code" != 137
    docker rm "$container"
done
