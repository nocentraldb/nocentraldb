//! The AWS backend passes the one backend test suite of RFC 0007 ("The
//! backend interface"), RFC 0019's rules for the pairing mailbox ("In
//! the backend") and the rules of the spaces' file stores (RFC 0007,
//! "Stored files"), against the AWS Emulator. The tests are ignored
//! unless an emulator runs on this machine (docs/aws-emulator.md); the CI
//! job `aws-emulator` runs them.

#[path = "backend/fresh.rs"]
mod fresh;

use fresh::fresh;

ncdb_relay::conformance_suite!(
    fresh,
    ignore = "needs the AWS Emulator on this machine, with telemetry off: see docs/aws-emulator.md"
);

ncdb_relay::pairing_conformance_suite!(
    fresh,
    ignore = "needs the AWS Emulator on this machine, with telemetry off: see docs/aws-emulator.md"
);

ncdb_relay::file_conformance_suite!(
    fresh,
    ignore = "needs the AWS Emulator on this machine, with telemetry off: see docs/aws-emulator.md"
);
