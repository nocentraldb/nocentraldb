// Runs a crate's wasm32 tests with every test binary in parallel (NOC-629).
//
//   node scripts/wasm-test.mjs -p ncdb-core [more cargo test arguments]
//
// `cargo test --target wasm32-unknown-unknown` runs its test binaries one
// after another, and each pays about 3 s of wasm-bindgen-test-runner and
// Node start-up before its first test. ncdb-core has about 190 of them. So
// this script builds them with `cargo test --no-run`, which lists each test
// binary it builds, and runs every one through the runner that
// CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER names, as cargo would, in a pool
// of WASM_TEST_JOBS (default: the number of CPUs). Each binary's output is
// printed whole when it ends; the run fails when any binary fails, after all
// have run, and names the ones that failed.
import { spawn } from "node:child_process";
import { availableParallelism } from "node:os";
import { basename } from "node:path";
import { fileURLToPath } from "node:url";

const TARGET = "wasm32-unknown-unknown";
const RUNNER_ENV = "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER";

/** The test binaries a `cargo ... --message-format=json` build lists. */
export function testExecutables(stdout) {
  const binaries = [];
  for (const line of stdout.split("\n")) {
    if (!line.startsWith("{")) continue;
    const message = JSON.parse(line);
    if (
      message.reason === "compiler-artifact" &&
      message.profile?.test &&
      message.executable
    ) {
      binaries.push(message.executable);
    }
  }
  return binaries;
}

/**
 * Runs `run(binary)` for every binary, at most `jobs` at once, and calls
 * `report(binary, result)` as each ends. Returns the binaries whose result
 * has a non-zero code, in the order given.
 */
export async function runAll(binaries, { jobs, run, report }) {
  const codes = new Map();
  let next = 0;
  const worker = async () => {
    while (next < binaries.length) {
      const binary = binaries[next];
      next += 1;
      const result = await run(binary);
      codes.set(binary, result.code);
      report(binary, result);
    }
  };
  const count = Math.max(1, Math.min(jobs, binaries.length));
  await Promise.all(Array.from({ length: count }, worker));
  return binaries.filter((binary) => codes.get(binary) !== 0);
}

/** Runs a command; resolves with its exit code and its combined output. */
function capture(command, args, options = {}) {
  return new Promise((resolve) => {
    const child = spawn(command, args, {
      ...options,
      stdio: ["ignore", "pipe", "pipe"],
    });
    const chunks = [];
    child.stdout.on("data", (chunk) => chunks.push(chunk));
    child.stderr.on("data", (chunk) => chunks.push(chunk));
    child.on("error", (error) =>
      resolve({ code: 1, output: `${error.message}\n` }),
    );
    child.on("close", (code, signal) =>
      resolve({
        code: code ?? 1,
        output:
          Buffer.concat(chunks).toString() +
          (signal ? `killed by ${signal}\n` : ""),
      }),
    );
  });
}

/** `cargo test --no-run` for wasm32: the build's stdout, or exits on failure. */
function build(args) {
  return new Promise((resolve) => {
    const cargoArgs = [
      "test",
      "--locked",
      "--target",
      TARGET,
      "--no-run",
      "--message-format=json-render-diagnostics",
      ...args,
    ];
    const child = spawn("cargo", cargoArgs, {
      stdio: ["ignore", "pipe", "inherit"],
    });
    const chunks = [];
    child.stdout.on("data", (chunk) => chunks.push(chunk));
    child.on("error", (error) => {
      console.error(`wasm-test: cargo did not start: ${error.message}`);
      process.exit(1);
    });
    child.on("close", (code) => {
      if (code !== 0) process.exit(code ?? 1);
      resolve(Buffer.concat(chunks).toString());
    });
  });
}

async function main() {
  const runner = process.env[RUNNER_ENV];
  if (!runner) {
    console.error(`wasm-test: ${RUNNER_ENV} names no test runner`);
    process.exit(1);
  }
  const binaries = testExecutables(await build(process.argv.slice(2)));
  if (binaries.length === 0) {
    console.error("wasm-test: the build listed no test binary");
    process.exit(1);
  }
  const jobs = Number(process.env.WASM_TEST_JOBS) || availableParallelism();
  console.log(`wasm-test: ${binaries.length} test binaries, ${jobs} at a time`);
  let done = 0;
  const failed = await runAll(binaries, {
    jobs,
    run: (binary) => capture(runner, [binary]),
    report: (binary, { code, output }) => {
      done += 1;
      const status = code === 0 ? "ok" : `FAILED (exit ${code})`;
      process.stdout.write(
        `\n[${done}/${binaries.length}] ${basename(binary)}: ${status}\n${output}`,
      );
    },
  });
  if (failed.length > 0) {
    console.error(
      `\nwasm-test: ${failed.length} of ${binaries.length} test binaries failed:`,
    );
    for (const binary of failed) console.error(`  ${binary}`);
    process.exit(1);
  }
  console.log(`\nwasm-test: all ${binaries.length} test binaries passed`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
