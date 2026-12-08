# Debian 12 build image: the binary links glibc 2.36, so the AppImage runs on glibc >= 2.36
# (Debian 12+, Ubuntu 24.04+).
FROM rust:bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config cmake clang libclang-dev \
    libmpv-dev libx11-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev \
    libasound2-dev libdbus-1-dev libpipewire-0.3-modules \
    wget ca-certificates file patchelf binutils desktop-file-utils squashfs-tools \
 && rm -rf /var/lib/apt/lists/*
ENV AWS_LC_SYS_USE_SYSTEM=0 CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target
