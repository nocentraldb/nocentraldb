#!/usr/bin/env bash
# Which builds the macOS keychain admits to a database's entry (RFC 0003,
# "The member key"; NOC-987 B plus C; NOC-988). Runs on a macOS runner from
# .github/workflows/macos-keychain.yml, against a temporary keychain made the
# user's default, never against the login keychain.
#
# Two self-signed identities sign copies of examples/keychain_probe.rs that
# differ in their bytes, under one fixed identifier. The probe turns the
# keychain's prompts off, as where no prompt can be shown. It checks:
#   1. the build that wrote an entry opens it again;
#   2. a build signed with another identity gets KeyStoreAccessDenied (C);
#   3. an unsigned build (ad hoc on Apple Silicon) gets KeyStoreAccessDenied,
#      and so does a signed build on the entry an unsigned build wrote;
#   4. deleting a database whose entry is refused fails with
#      KeyStoreAccessDenied, and its files stay;
#   5. with the keychain locked, opening fails with KeyStoreUnavailable.
# That a later build of the same team opens the entry needs an Apple-issued
# identity, which CI does not hold (Carsten, 2026-12-15, NOC-989); it is
# checked by hand before the beta.
set -euo pipefail

work="${RUNNER_TEMP:-$(mktemp -d)}/ncdb-keychain"
rm -rf "$work"
mkdir -p "$work"
keychain="$work/probe.keychain-db"
password="probe-$RANDOM$RANDOM"
identifier="io.nocentraldb.keychain-probe"
failures=0

restore() {
  security default-keychain -d user -s login.keychain-db >/dev/null 2>&1 || true
  security delete-keychain "$keychain" >/dev/null 2>&1 || true
}
trap restore EXIT

security create-keychain -p "$password" "$keychain"
# No lock after a timeout or on sleep while the job runs.
security set-keychain-settings "$keychain"
security unlock-keychain -p "$password" "$keychain"
existing=$(security list-keychains -d user | tr -d '"')
# shellcheck disable=SC2086
security list-keychains -d user -s "$keychain" $existing
security default-keychain -d user -s "$keychain"

# A self-signed code-signing identity named $1, imported into the keychain;
# prints its SHA-1, which codesign takes whether or not the certificate is
# trusted.
identity() {
  local name="$1" base="$work/$2"
  openssl req -x509 -newkey rsa:2048 -nodes -days 2 \
    -keyout "$base.key" -out "$base.pem" -subj "/CN=$name" \
    -addext "keyUsage=critical,digitalSignature" \
    -addext "extendedKeyUsage=critical,codeSigning" 2>/dev/null
  # The keychain's import reads 3DES and a SHA-1 MAC; newer defaults of
  # OpenSSL and LibreSSL fail its MAC check.
  openssl pkcs12 -export -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES \
    -macalg sha1 -inkey "$base.key" -in "$base.pem" \
    -out "$base.p12" -passout "pass:$password" -name "$name"
  security import "$base.p12" -k "$keychain" -P "$password" \
    -T /usr/bin/codesign >/dev/null
  openssl x509 -in "$base.pem" -noout -fingerprint -sha1 |
    sed 's/.*=//; s/://g'
}
one=$(identity "NoCentralDB probe one" one)
two=$(identity "NoCentralDB probe two" two)
# codesign may use the imported keys without a prompt.
security set-key-partition-list -S apple-tool:,apple:,codesign: -s \
  -k "$password" "$keychain" >/dev/null

# A copy of the probe built with NCDB_PROBE_BUILD=$1, so the copies differ.
build() {
  NCDB_PROBE_BUILD="$1" cargo build --locked -q -p nocentraldb --example keychain_probe
  cp target/debug/examples/keychain_probe "$work/probe-$1"
  echo "$work/probe-$1"
}
signed_one=$(build one)
codesign --force -s "$one" -i "$identifier" --keychain "$keychain" "$signed_one"
signed_two=$(build two)
codesign --force -s "$two" -i "$identifier" --keychain "$keychain" "$signed_two"
unsigned=$(build unsigned)
codesign -dvv "$signed_one" 2>&1 | grep -E '^(Identifier|Authority)=' || true

# Runs probe $2 with verb $3 on database $4 and expects outcome $1.
expect() {
  local want="$1" probe="$2" verb="$3" dir="$4" got
  got=$("$probe" "$verb" "$dir" 2>"$work/stderr" || true)
  if [ "$got" = "$want" ]; then
    echo "ok: $(basename "$probe") $verb $(basename "$dir") -> $got"
  else
    echo "FAILED: $(basename "$probe") $verb $(basename "$dir"): want $want, got ${got:-nothing}"
    sed 's/^/  /' "$work/stderr"
    failures=$((failures + 1))
  fi
}

signed="$work/written-by-signed"
expect ok "$signed_one" open "$signed"
expect ok "$signed_one" open "$signed"
expect KeyStoreAccessDenied "$signed_two" open "$signed"
expect KeyStoreAccessDenied "$unsigned" open "$signed"

by_unsigned="$work/written-by-unsigned"
expect ok "$unsigned" open "$by_unsigned"
expect KeyStoreAccessDenied "$signed_one" open "$by_unsigned"

expect KeyStoreAccessDenied "$signed_two" delete "$signed"
if [ -f "$signed/nocentraldb.sqlite" ]; then
  echo "ok: the refused delete left the database's files"
else
  echo "FAILED: the refused delete removed the database's files"
  failures=$((failures + 1))
fi
expect ok "$signed_one" open "$signed"

security lock-keychain "$keychain"
expect KeyStoreUnavailable "$signed_one" open "$signed"
security unlock-keychain -p "$password" "$keychain"
expect ok "$signed_one" open "$signed"

if [ "$failures" -gt 0 ]; then
  echo "$failures check(s) failed"
  exit 1
fi
echo "all checks passed"
