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
# BusyBox cp -Rn can skip an existing destination directory, including required defaults.
seed_defaults() (
    cd "$1"
    find . -type f -exec sh -ec '
        dest=$1
        shift
        for file do
            mkdir -p "$dest/${file%/*}"
            if [ ! -e "$dest/$file" ] && [ ! -L "$dest/$file" ]; then
                cp "$file" "$dest/$file"
            fi
        done
    ' seed "$2" {} +
)
for subdir in data properties; do
    if [ ! -f "$state/.$subdir-seeded-v2" ]; then
        mkdir -p "$state/$subdir"
        seed_defaults "$home/$subdir.defaults" "$state/$subdir"
        touch "$state/.$subdir-seeded-v2"
    fi
done
test -s "$state/properties/log4j2.properties"
test -s "$state/properties/omada.properties"
mkdir -p "$state/data/db" "$state/data/pdf"
exec java -server -Xms128m -Xmx1024m -XX:ActiveProcessorCount=2 \
    -XX:MaxHeapFreeRatio=60 -XX:MinHeapFreeRatio=30 -Djava.awt.headless=true \
    -Djdk.lang.Process.launchMechanism=vfork -Duser.home="$state" \
    -cp "$home/lib/*:$home/properties" com.tplink.smb.omada.starter.OmadaLinuxMain start
