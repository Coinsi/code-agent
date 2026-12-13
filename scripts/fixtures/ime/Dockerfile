FROM codeagent-desktop-local:1.99.1
RUN DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=2 update && \
    DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=2 install --no-install-recommends -y \
    dbus-x11 ibus ibus-gtk3 ibus-libpinyin xterm xdotool xclip libvte-2.91-0 \
    python3-gi gir1.2-vte-2.91 gir1.2-gtk-3.0 x11-utils imagemagick fonts-dejavu-core xfonts-base
ENV LANG=C.UTF-8 LC_ALL=C.UTF-8
USER 65534:65534
