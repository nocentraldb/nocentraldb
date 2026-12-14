"""Writes the test vector of RFC 0015's admission, version 2
(docs/rfc/0015-relay-admission.md, "The admission"), in this directory,
independently of the Rust core and the SDKs: with cbor2 (6.2.1, canonical
mode) for the map, hashlib for the hash the admission key signs, and
cryptography's HKDF and Ed25519. generate.py writes version 1's vectors and
is left as it is; this script writes only the files named `-2`.

Version 2 is a canonical CBOR map of keys 1 to 4 as in version 1 (the relay
id, the identity, until in Unix seconds, and the spaces the identity may
create), key 6, file bytes, the stored file bytes the identity's spaces may
hold, required in version 2, and key 5, the admission key's Ed25519 signature over the SHA-256 hash
of "nocentraldb/relay-admission-2" and the canonical map of every key but 5.
As text it is `ncdb-admit-2:` and the map's bytes in unpadded base64url.

The inputs are those of generate.py: the admission key whose secret is 32
bytes 0x5a, the relay id 0x00 to 0x0f, and the identity of the account with
the recovery key derived from the recovery code 0xa0, 0xa1, ... 0xaf. It
admits 20 spaces until 2027-01-01T00:00:00Z and 10 GiB of stored files.

The vector is `admission-2.txt`, its text form, and `admission-2.hex`, the
map's bytes; `fields-2.txt` lists the inputs and the hash the key signs.

`admission-2-no-file-bytes` is the same admission without key 6, signed the
same way over the keys it has. A relay refuses it with `malformed`: key 6 is
required in version 2, and an issuer that sets no file limit writes version
1 (NOC-865). Its hash is `digest without file bytes` in `fields-2.txt`.
`--check` compares the committed files instead of writing them. The gates do
not run this script; the core's tests check the files
(crates/ncdb-core/tests/admission_2_vector.rs).

Run: python3 -I generate_v2.py [--check]  (needs cbor2==6.2.1 and
cryptography; Ed25519 signatures are deterministic, so no version changes a
byte)
"""

import base64
import hashlib
import pathlib
import sys

import cbor2
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.kdf.hkdf import HKDF

HERE = pathlib.Path(__file__).parent
PREFIX = "ncdb-admit-2:"
CONTEXT = b"nocentraldb/relay-admission-2"


def enc(value):
    return cbor2.dumps(value, canonical=True)


def raw(public_key):
    return public_key.public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)


ADMISSION_KEY = Ed25519PrivateKey.from_private_bytes(bytes([0x5A] * 32))
RELAY_ID = bytes(range(16))
RECOVERY_CODE = bytes(0xA0 + i for i in range(16))
RECOVERY_SEED = HKDF(
    algorithm=hashes.SHA256(), length=32, salt=None, info=b"nocentraldb/recovery-key"
).derive(RECOVERY_CODE)
RECOVERY_PUBLIC = raw(Ed25519PrivateKey.from_private_bytes(RECOVERY_SEED).public_key())
UNTIL = 1798761600  # 2027-01-01T00:00:00Z
SPACES = 20
FILE_BYTES = 10 * 1024**3


def signed(unsigned):
    digest = hashlib.sha256(CONTEXT + enc(unsigned)).digest()
    return enc({**unsigned, 5: ADMISSION_KEY.sign(digest)}), digest


def text_form(data):
    return PREFIX + base64.urlsafe_b64encode(data).decode().rstrip("=") + "\n"


def main():
    data, digest = signed({1: RELAY_ID, 2: RECOVERY_PUBLIC, 3: UNTIL, 4: SPACES, 6: FILE_BYTES})
    refused, refused_digest = signed({1: RELAY_ID, 2: RECOVERY_PUBLIC, 3: UNTIL, 4: SPACES})
    files = {
        "admission-2.hex": data.hex() + "\n",
        "admission-2.txt": text_form(data),
        "admission-2-no-file-bytes.hex": refused.hex() + "\n",
        "admission-2-no-file-bytes.txt": text_form(refused),
        "fields-2.txt": "".join(
            f"{name}: {value.hex()}\n"
            for name, value in {
                "admission key": raw(ADMISSION_KEY.public_key()),
                "relay id": RELAY_ID,
                "recovery key": RECOVERY_PUBLIC,
                "until": UNTIL.to_bytes(8, "big"),
                "spaces": SPACES.to_bytes(8, "big"),
                "file bytes": FILE_BYTES.to_bytes(8, "big"),
                "digest": digest,
                "digest without file bytes": refused_digest,
            }.items()
        ),
    }
    check = "--check" in sys.argv[1:]
    for name, text in files.items():
        if check:
            assert (HERE / name).read_text() == text, f"{name} differs"
        else:
            (HERE / name).write_text(text)
        print(f"{name}: {'ok' if check else 'written'}")


if __name__ == "__main__":
    main()
