#!/bin/sh
# Hostable starts the OCI entrypoint as guest root. Only initialize directory ownership here.
set -eu
umask 027
home=/opt/tplink/EAPController
state=/var/lib/omada
if [ "$(id -u)" = 0 ]; then
    grep -qw avx /proc/cpuinfo || { echo 'MongoDB 8 needs AVX on this amd64 host.' >&2; exit 1; }
    mkdir -p "$state" "$home/logs" "$home/work"
    chown omada:omada "$state" "$home/logs" "$home/work"
    export HOME="$state"
    exec su-exec omada:omada /sbin/tini -s -- /usr/local/bin/omada-start
fi
cd "$home/lib"
for subdir in data properties; do
    if [ ! -f "$state/.$subdir-initialized" ]; then
        mkdir -p "$state/$subdir"
        cp -Rn "$home/$subdir.defaults/." "$state/$subdir/"
        touch "$state/.$subdir-initialized"
    fi
done
mkdir -p "$state/data/db" "$state/data/pdf"
exec java -server -Dlog4j2.debug=true -Dlog4j2.configurationFile=file:/var/lib/omada/properties/log4j2.properties -Dlog4j.configurationFile=file:/var/lib/omada/properties/log4j2.properties -Xms128m -Xmx1024m -XX:ActiveProcessorCount=2 \
    -XX:MaxHeapFreeRatio=60 -XX:MinHeapFreeRatio=30 -Djava.awt.headless=true \
    -Djdk.lang.Process.launchMechanism=vfork -Duser.home="$state" \
    -cp "$home/lib/*:$home/properties" com.tplink.smb.omada.starter.OmadaLinuxMain start
