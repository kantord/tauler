# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
#
# Minimal desktops with tauler running in them. Two final targets share one
# build of tauler and one set of fonts:
#
#   --target i3    X11 + i3 (Xvfb, scrot)      -> tauler-e2e-i3:local
#   --target sway  headless Sway (grim)        -> tauler-e2e-sway:local
#
# `just e2e-image-i3` / `just e2e-image-sway` build them; the harness picks the
# image from `tauler_e2e::Backend`.
#
# tauler is compiled here rather than copied in from the host: a binary built on
# a rolling distro links a glibc newer than any stable base image ships, and
# glibc is forward-compatible only. See docs/adr/0004.
#
# Build context is the repo root, not this directory:
#   docker buildx build -f tauler-e2e/Dockerfile --target i3 .

FROM rust:1.100.1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
        libwayland-dev libxkbcommon-dev libfontconfig-dev libxcb1-dev pkg-config \
        gcc libatspi2.0-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build
COPY . .

# The cache mounts are what make an in-container build tolerable, and they are
# BuildKit-only — which is why the image is built by `just e2e-image` rather
# than by testcontainers, whose builder does not support them.
#
# `target/` lives in a cache mount, so the binaries must be copied out inside
# the same RUN: nothing under it survives the layer.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --release -p tauler -p tauler-i3 \
    && cargo build --release -p tauler-e2e --bin e2e-pointer \
    && mkdir -p /artifacts \
    && cp target/release/tauler target/release/tauler-i3 target/release/e2e-pointer /artifacts/

# The tiny a11y probe is plain C against libatspi — no runtime besides the
# client library, which at-spi2-core pulls in. Compiled here so the runtime
# image does not need a toolchain.
RUN gcc -O2 -o /artifacts/a11y-probe tauler-e2e/a11y-probe.c \
        $(pkg-config --cflags atspi-2) \
        $(pkg-config --libs atspi-2 gobject-2.0)

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS base

# Everything both desktops need and nothing that only one of them does: the
# tauler binary, its runtime libraries, and the fonts. A change to either
# desktop's own packages never invalidates this layer.
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates \
        fontconfig \
        fonts-jetbrains-mono \
        libwayland-client0 libxkbcommon0 libfontconfig1 libxcb1 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /artifacts/tauler /usr/local/bin/

# /usr/local/share/fonts, not /usr/local/share/tauler/fonts: nothing reads the
# latter. tauler resolves fonts through fontconfig, and falls back to walking
# the platform font directories only when fontconfig answers nothing — neither
# path has ever looked under a `tauler/` subdirectory, so these fonts were
# invisible to the very binary they were shipped for.
#
# This is also what puts Symbols Nerd Font Mono where `append_symbol_fallback`
# probes for it. Without it every <Icon> in this image renders as tofu.
COPY assets/fonts /usr/local/share/fonts
COPY tauler-e2e/docker/fonts.conf /etc/fonts/conf.d/99-tauler-e2e.conf
RUN fc-cache -f
COPY tauler-e2e/docker/ /usr/local/share/e2e/
RUN chmod +x /usr/local/share/e2e/bin/*

# `~/.local/bin` is on PATH because a rice fixture installs its own scripts
# there, the way a real dotfiles repo does — a `startup` then says
# `monolith-pane 1` rather than naming a path under /fixtures.
ENV PATH="/usr/local/share/e2e/bin:/root/.local/bin:${PATH}" \
    HOME=/root

# ─── Sway ─────────────────────────────────────────────────────────────────
#
# A headless Sway: no GPU, no seat, no X. The environment is set here rather
# than in the entrypoint because `docker exec` — which is how the harness runs
# `grim` — inherits the image's environment and nothing the entrypoint exported.
# Sway names its socket wayland-1 here (wayland-0 is skipped, as in
# taulerbox's compartment), so that is what is exported.
FROM base AS sway

RUN apt-get update && apt-get install -y --no-install-recommends \
        sway \
        grim \
    && rm -rf /var/lib/apt/lists/*

# Sway here has no input devices, so a scenario that clicks brings its own
# pointer (see tauler-e2e/src/bin/e2e-pointer.rs).
COPY --from=builder /artifacts/e2e-pointer /usr/local/bin/

ENV XDG_RUNTIME_DIR=/run/user/0 \
    WAYLAND_DISPLAY=wayland-1 \
    WLR_BACKENDS=headless \
    WLR_RENDERER=pixman \
    WLR_LIBINPUT_NO_DEVICES=1 \
    SCREEN=1920x1080x24

ENTRYPOINT ["e2e-entrypoint-sway"]

# ─── i3 ───────────────────────────────────────────────────────────────────
#
# Last, so a bare `docker build` without --target still yields the original
# desktop.
FROM base AS i3

# dunst, rofi and kitty are here so that a rice can ship a real
# `~/.config/dunst/dunstrc`, a real `.rasi` and a real `kitty.conf`, and so that
# what each of them can and cannot paint is answered from evidence rather than
# from its documentation. Nothing outside a fixture's own `startup` runs them.
#
# xdotool and ffmpeg are the motion half of the harness. A settled screenshot is
# structurally incapable of answering anything about latency or flicker — it is
# defined as the frame after the screen stopped changing — so the questions round
# one could not touch need a desktop that moves and a camera pointed at it.
# ffmpeg writes PNG frames rather than a video: no encode, no yuv420p colour
# conversion, and the analysis compares exact pixels.
#
# kitty needs OpenGL, hence `libgl1-mesa-dri`: under Xvfb that resolves to
# llvmpipe. It was measured before being added — kitty maps in ~310ms on
# llvmpipe, which is well inside the harness's stability budget. It is the only
# terminal here that can be told to change its own background at runtime, which
# is the whole reason it is worth ~200MB of image.
RUN apt-get update && apt-get install -y --no-install-recommends \
        i3-wm \
        xvfb \
        x11-utils \
        x11-xserver-utils \
        xterm \
        rxvt-unicode \
        kitty \
        git ca-certificates \
        libgl1-mesa-dri \
        dunst \
        rofi \
        scrot \
        xdotool \
        ffmpeg \
        # The accessibility bus tauler's tree lives on, plus a session D-Bus
        # to host it. Only the a11y scenario starts either, but the bus
        # launcher and client library must be present for it to work at all.
        at-spi2-core \
        dbus-x11 \
    && rm -rf /var/lib/apt/lists/*

# Nautilus, to show a GTK4 / libadwaita application drawn in a theme's colours — the one kind of
# window that is neither a terminal nor tauler's own. Its own layer, so adding or changing a GTK
# app never invalidates the large one above. `adwaita-icon-theme` is the icons it draws with;
# there is no GNOME session here, so no settings daemon either, and the colour scheme is told to
# libadwaita by `ADW_DEBUG_COLOR_SCHEME` (see `fixtures/builtin-theme-*/startup`).
RUN apt-get update && apt-get install -y --no-install-recommends \
        nautilus \
        adwaita-icon-theme \
        gvfs \
    && rm -rf /var/lib/apt/lists/*

# shell-color-scripts (MIT) — a terminal showing the 16 ANSI colours as art, which is what a
# theme's `ansi-*` tokens are for. Pinned to a commit and copied rather than `make install`ed,
# because the whole install is two `cp`s and `make` is not otherwise in this image. Used by
# `e2e-demo-session`, never by tauler.
RUN git clone --quiet https://gitlab.com/dwt1/shell-color-scripts /tmp/scs \
    && git -C /tmp/scs checkout --quiet 576735cf656ece1bfd314e617b91c0e9d486d262 \
    && mkdir -p /opt/shell-color-scripts/colorscripts \
    && cp -rf /tmp/scs/colorscripts/* /opt/shell-color-scripts/colorscripts \
    && cp /tmp/scs/colorscript.sh /usr/local/bin/colorscript \
    && rm -rf /tmp/scs

# The components package the themed fixtures import (`@gh/kantord/dotfiles-tauler`), cloned at a
# pinned commit into the place tauler looks for a pinned package, so nothing is fetched at run time.
# Each fixture's `tauler-pkg.lock` names the same commit; change both together.
RUN git clone --quiet https://github.com/kantord/dotfiles-tauler /tmp/dt \
    && git -C /tmp/dt checkout --quiet 600e73fa0bc85718e79f84b1497c09c79c2b13f1 \
    && mkdir -p /root/.cache/tauler/pkg/gh/kantord/dotfiles-tauler/600e73fa0bc85718e79f84b1497c09c79c2b13f1 \
    && cp -rf /tmp/dt/. /root/.cache/tauler/pkg/gh/kantord/dotfiles-tauler/600e73fa0bc85718e79f84b1497c09c79c2b13f1/ \
    && rm -rf /tmp/dt

COPY --from=builder /artifacts/tauler-i3 /artifacts/a11y-probe /usr/local/bin/

ENV DISPLAY=:99 \
    SCREEN=1920x1080x24 \
    DPI=96

ENTRYPOINT ["e2e-entrypoint"]
