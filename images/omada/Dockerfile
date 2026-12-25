# syntax=docker/dockerfile:1
# MongoDB has a glibc ABI. Retain only mongod and its shared-library closure.
FROM debian:bookworm-slim AS payload
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates libcurl4 libssl3 libsasl2-2
RUN curl -fsSL --retry 4 --proto '=https' --proto-redir '=https' \
      https://fastdl.mongodb.org/linux/mongodb-linux-x86_64-debian12-8.0.40.tgz -o mongo.tgz \
 && echo "ef0b888cf863835418f76fc11f167963ef238c7fa28594e3322b406b7d4b8bd1  mongo.tgz" | sha256sum -c - \
 && mkdir -p /rootfs/usr/bin /rootfs/opt/mongodb/bin /rootfs/usr/share/licenses/mongodb \
 && tar -xzf mongo.tgz --strip-components=1 \
 && install -m755 bin/mongod /rootfs/opt/mongodb/bin/mongod \
 && ln -s /opt/mongodb/bin/mongod /rootfs/usr/bin/mongod \
 && find . -maxdepth 1 -type f -name '*.txt' -exec cp '{}' /rootfs/usr/share/licenses/mongodb/ \; \
 && ldd bin/mongod > libs && cat libs && ! grep -q 'not found' libs \
 && awk '/=> \// {print $3} $1 ~ /^\// {print $1}' libs | sort -u | xargs cp -L --parents -t /rootfs \
 && /rootfs/opt/mongodb/bin/mongod --version
RUN curl -fsSL --retry 4 --proto '=https' --proto-redir '=https' \
      https://static.tp-link.com/upload/software/2026/202612/20261216/Omada_Network_Application_v6.4.0.53_linux_x64_20261212093455.tar.gz -o omada.tgz \
 && echo "e83ee4103d0bad78327ab19fda2d3d2dee46fd6ef4761fcca734529f5f085259  omada.tgz" | sha256sum -c - \
 && mkdir -p /rootfs/opt/tplink/EAPController /rootfs/usr/share/licenses/omada \
 && tar -xzf omada.tgz --no-same-owner -C /rootfs/opt/tplink/EAPController --strip-components=1 \
 && tar -xOf omada.tgz readme.txt >/rootfs/usr/share/licenses/omada/readme.txt \
 && cd /rootfs/opt/tplink/EAPController \
 && mv data data.defaults && mv properties properties.defaults \
 && ln -s /var/lib/omada/data data && ln -s /var/lib/omada/properties properties \
 && ln -s /usr/bin/mongod bin/mongod \
 && sed -i '/^eap\.mongod\.args=/s/ --setParameter tcmallocAggressiveMemoryDecommit=1/ --wiredTigerCacheSizeGB 0.25/' properties.defaults/omada.properties \
 && chmod -R go-w . && chmod -R a+rX .

FROM alpine:3.23
LABEL org.opencontainers.image.title="Omada Network Application for Hostable" \
      org.opencontainers.image.version="6.4.0.53"
RUN apk add --no-cache openjdk21-jre-headless font-dejavu ca-certificates tzdata \
       openrc ifupdown-ng su-exec tini curl \
 && addgroup -S -g 508 omada && adduser -S -D -H -u 508 -G omada -h /var/lib/omada omada \
 && mkdir -p /etc/network /etc/runlevels/boot /etc/runlevels/default /etc/runlevels/shutdown /var/lib/omada \
 && printf '\nrc_sys="lxc"\n' >> /etc/rc.conf \
 && printf 'auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet dhcp\n' > /etc/network/interfaces \
 && test -x /sbin/openrc-run && test -x /sbin/init && test -f /etc/inittab \
 && command -v ifup && command -v udhcpc && command -v setsid && command -v java
COPY --from=payload /rootfs/ /
# Keep mongod's origin-relative library search away from Alpine's musl libraries.
RUN /lib64/ld-linux-x86-64.so.2 --list /opt/mongodb/bin/mongod > /tmp/mongo-libs 2>&1 \
 && cat /tmp/mongo-libs && ! grep -Eq 'musl|no version information|not found' /tmp/mongo-libs \
 && grep -Eq 'libcurl.so.4 => /(usr/)?lib/x86_64-linux-gnu/' /tmp/mongo-libs \
 && rm /tmp/mongo-libs
COPY --chmod=0755 entrypoint.sh /usr/local/bin/omada-start
WORKDIR /opt/tplink/EAPController/lib
EXPOSE 8043 8044 8088 8843 19810/udp 27001/udp 29810/udp 29811 29812 29813 29814 29815 29816 29817
STOPSIGNAL SIGTERM
HEALTHCHECK --start-period=120s --interval=30s --timeout=6s CMD curl -kfSs --max-time 5 https://127.0.0.1:8043/api/info >/dev/null || exit 1
ENTRYPOINT ["/usr/local/bin/omada-start"]
