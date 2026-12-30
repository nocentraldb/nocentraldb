#!/usr/bin/env bash
# Runs the tests of the crate `ncdb` and of the TypeScript SDK on Node 24.
# Our tools run on the Node .prototools pins, a newer one, but users may
# have "Node.js 24 or later", so ci.yml runs this after its part of the gate,
# on what that part built (NOC-1092). It does not cover the packed npm
# package: packing it needs a release build of the wasm core.
#
# scripts/test-on-node-24.test.mjs runs this against a fake proto and node.
set -euo pipefail

# The one source of the Node 24 these tests run on (docs/repository.md).
NODE_24="24.22.2"
ATTEMPTS=3

cd "$(dirname "$0")/.."

for ((attempt = 1; ; attempt++)); do
	if proto install node "$NODE_24"; then
		break
	fi
	if ((attempt >= ATTEMPTS)); then
		echo "::error title=Toolchain install failed::Node $NODE_24 could not be installed after $ATTEMPTS attempts"
		exit 1
	fi
	sleep $((10 * attempt))
done

# The binary itself, before proto's shims: a shim would run the Node
# .prototools pins. Both suites start `node` from this PATH.
export PATH="${PROTO_HOME:-$HOME/.proto}/tools/node/$NODE_24/bin:$PATH"
actual="$(node --version)"
if [[ "$actual" != "v$NODE_24" ]]; then
	echo "::error title=Wrong Node::the tests would run on Node $actual, not the pinned $NODE_24"
	exit 1
fi
echo "Testing on Node $actual"

cargo test --locked -p ncdb
cd packages/sdk
node ../../node_modules/vitest/vitest.mjs run --fsModuleCachePath node_modules/.vitest-cache
