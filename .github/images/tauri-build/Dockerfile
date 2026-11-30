# The image publish-crates in .github/workflows/release.yml builds the
# crates in (NOC-699, owner 2026-11-30): Ubuntu 24.04 with the WebKitGTK 4.1
# headers and the other system libraries a Tauri 2 crate needs to build on
# Linux (https://v2.tauri.app/start/prerequisites/), so that release.yml
# installs nothing from apt (NOC-221). It holds no Rust and no Node: the job
# mounts the toolchains rust-toolchain.toml and .prototools pin.
#
# .github/workflows/tauri-build-image.yml builds it and pushes it to
# ghcr.io/nocentraldb/tauri-build; release.yml pins the pushed digest. The
# base is pinned by digest and apt reads Ubuntu's snapshot of SNAPSHOT, so
# a rebuild installs the same packages. To update them, raise SNAPSHOT (and
# the base digest), let the workflow push, and pin the new digest.
# scripts/tauri-build-image-workflow.test.mjs asserts these rules.
FROM ubuntu:24.04@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b

LABEL org.opencontainers.image.source="https://github.com/nocentraldb/nocentraldb"
LABEL org.opencontainers.image.description="Ubuntu 24.04 with WebKitGTK 4.1 and the Tauri 2 build libraries, for NoCentralDB's release workflow"

ARG SNAPSHOT=20261130T000000Z

# Ubuntu's snapshots are served over HTTPS only, and the base image has no
# CA certificates. So ca-certificates comes first, from the noble release
# pocket alone (http, signed like every Ubuntu archive), which never
# changes after the release; everything else then comes from the snapshot.
RUN mkdir /tmp/release-only \
  && printf 'deb http://archive.ubuntu.com/ubuntu noble main\n' > /tmp/release-only/noble.list \
  && apt-get update -o Dir::Etc::SourceList=/tmp/release-only/noble.list -o Dir::Etc::SourceParts=/tmp/release-only/none \
  && DEBIAN_FRONTEND=noninteractive apt-get install -o Dir::Etc::SourceList=/tmp/release-only/noble.list -o Dir::Etc::SourceParts=/tmp/release-only/none -y --no-install-recommends ca-certificates \
  && rm -rf /tmp/release-only /var/lib/apt/lists/* \
  && apt-get update --snapshot "$SNAPSHOT" \
  && DEBIAN_FRONTEND=noninteractive apt-get install --snapshot "$SNAPSHOT" -y --no-install-recommends build-essential pkg-config ca-certificates file libwebkit2gtk-4.1-dev libssl-dev libxdo-dev libayatana-appindicator3-dev librsvg2-dev \
  && rm -rf /var/lib/apt/lists/*
