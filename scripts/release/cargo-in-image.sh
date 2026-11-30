#!/usr/bin/env bash
# Runs cargo in the image TAURI_BUILD_IMAGE names (NOC-699): the image of
# .github/images/tauri-build, which holds WebKitGTK 4.1, so that
# tauri-plugin-nocentraldb builds on Linux without apt in release.yml
# (NOC-221). publish-crates sets it as CRATES_PUBLISH_CARGO for
# `crates-publish --verify-only`, so `cargo package` builds every crate in
# the image; the publish itself (`cargo publish --no-verify`) stays on the
# runner.
#
# - The arguments go to cargo unchanged.
# - The checkout (the working directory) and the toolchain rust-toolchain.toml
#   pins (RUSTUP_HOME, installed on the runner) are mounted read-only at
#   their own paths, so nothing in the container can change what is published
#   or the cargo that publishes it.
# - cargo runs as the runner's user, with its home and target directory
#   inside the container, which `--rm` removes afterwards.
# - The container gets no variable of the runner's: every --env names its
#   value, so no token (CARGO_REGISTRY_TOKEN, the job's OIDC request token)
#   can reach it.
#
# scripts/release/cargo-in-image.test.mjs tests it with a fake docker.
set -euo pipefail

if [ -z "${TAURI_BUILD_IMAGE:-}" ]; then
  echo "cargo-in-image: TAURI_BUILD_IMAGE is not set" >&2
  exit 2
fi

work=$(pwd -P)
rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
toolchain_bin=$(dirname "$(rustup which cargo)")

exec docker run --rm \
  --user "$(id -u):$(id -g)" \
  --volume "$work:$work:ro" \
  --volume "$rustup_home:$rustup_home:ro" \
  --workdir "$work" \
  --env HOME=/tmp/home \
  --env CARGO_HOME=/tmp/cargo-home \
  --env CARGO_TARGET_DIR=/tmp/target \
  --env "RUSTUP_HOME=$rustup_home" \
  --env "PATH=$toolchain_bin:/usr/local/bin:/usr/bin:/bin" \
  "$TAURI_BUILD_IMAGE" \
  cargo "$@"
