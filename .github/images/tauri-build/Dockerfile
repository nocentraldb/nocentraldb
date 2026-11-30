# The image publish-crates in .github/workflows/release.yml builds the
# crates in (NOC-699, owner 2026-11-30): Ubuntu 24.04 with the WebKitGTK 4.1
# headers and the other system libraries a Tauri 2 crate needs to build on
# Linux (https://v2.tauri.app/start/prerequisites/), so that release.yml
# installs nothing from apt (NOC-221). It holds no Rust and no Node: the job
# mounts the toolchains rust-toolchain.toml and .prototools pin.
#
# .github/workflows/tauri-build-image.yml builds it and pushes it to
# ghcr.io/nocentraldb/tauri-build; release.yml pins the pushed digest. The
# base is pinned by digest; the packages come from Ubuntu's archive as it
# stands when the image is built, so a rebuild may install newer versions.
# Nothing uses a rebuilt image until a reviewed pull request pins its digest
# in release.yml. Ubuntu's dated snapshots (snapshot.ubuntu.com) would pin the
# packages too, but served this image's 433 packages at about one every five
# seconds and with 503s, so the build could not finish in CI (NOC-699).
# scripts/tauri-build-image-workflow.test.mjs asserts these rules.
FROM ubuntu:24.04@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b

LABEL org.opencontainers.image.source="https://github.com/nocentraldb/nocentraldb"
LABEL org.opencontainers.image.description="Ubuntu 24.04 with WebKitGTK 4.1 and the Tauri 2 build libraries, for NoCentralDB's release workflow"

RUN apt-get -o Acquire::Retries=3 update \
  && DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=3 install -y --no-install-recommends build-essential pkg-config ca-certificates file libwebkit2gtk-4.1-dev libssl-dev libxdo-dev libayatana-appindicator3-dev librsvg2-dev \
  && rm -rf /var/lib/apt/lists/*
