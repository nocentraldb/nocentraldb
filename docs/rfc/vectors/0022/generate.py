"""Writes the test vectors of RFC 0022's sealed file
(docs/rfc/0022-files-and-images.md, "Format of a sealed file"; RFC 0003,
"Sealed file") in this directory, independently of the Rust core and the
SDKs: with PyNaCl (libsodium's XChaCha20-Poly1305), cryptography's
HKDF-SHA256 and hashlib's SHA-256.

A stored file is padded with zero bytes to the length the Padmé rule gives,
then sealed in chunks of 65,536 bytes under a subkey of its file key:

    header  = "nocentraldb/file" || format version 1 (1 byte) ||
              suite id 1 (8 bytes, big-endian)                       25 bytes
    subkey  = HKDF-SHA256(ikm = file key, salt = none, info = "nocentraldb/file-chunk")
    chunk i = nonce (24 bytes) || XChaCha20-Poly1305 ciphertext and tag, with
              associated data "nocentraldb/file-chunk" || header ||
              i (8 bytes, big-endian) || last (1 byte)
    file id = SHA-256("nocentraldb/file-id" || SHA-256(part 0) || ...), each
              part 8,388,608 bytes of the sealed file, the last shorter

Every vector uses the same fixed inputs, so its sealed bytes are
reproducible: the file key is the 32 bytes below; the nonce of chunk i is
the first 24 bytes of SHA-256 of the ASCII text "noc-847 nonce <i>"; byte i
of the file is (31 i + 7) mod 256. A real member draws the key and every
nonce at random. The sizes are 0, 1, 65,536 (one full chunk), 65,537 (a
second chunk; Padmé pads it to 67,584) and 9,000,000 bytes (140 chunks, two
parts). The NOC-847 spike sealed the same files with @noble/ciphers and
WebCrypto in a browser and got the same bytes.

Each vector is `<size>.json`: the inputs, the padded size, the subkey, the
header, the number of chunks, the sealed size and the SHA-256 of the whole
sealed file, each part's SHA-256, the file id, chunk 0 in hex (for a larger chunk,
the first 128 hex digits, its first 64 bytes) and the last chunk's tag. The sealed
bytes themselves are not committed: a 9 MB file is too large, and this
script writes them again. `generate.py --check` regenerates every vector,
compares it with the committed file, and checks that chunk 0 of a file with
more than one chunk does not open as the last chunk.

The gates do not run this script; the core's tests check the committed
files once the sealed format is built (NOC-846, step 3).

Run: python3 -I generate.py [--check]  (needs pynacl==1.5.0 and
cryptography; every input is fixed, so no version changes a byte)
"""

import hashlib
import json
import pathlib
import struct
import sys

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from nacl.bindings import (
    crypto_aead_xchacha20poly1305_ietf_decrypt as aead_open,
    crypto_aead_xchacha20poly1305_ietf_encrypt as aead_seal,
)

HERE = pathlib.Path(__file__).parent
CHUNK = 65_536
PART = 8_388_608
FILE_KEY = bytes.fromhex("21b6cb0c169b41b7def110be628c47a974894f7be5a9996f9e3287280f8d4548")
SIZES = [0, 1, 65_536, 65_537, 9_000_000]
HEADER = b"nocentraldb/file" + bytes([1]) + struct.pack(">Q", 1)
LABEL = b"nocentraldb/file-chunk"


def padme(length):
    """Padmé (Nikitin et al., PETS 2019): keep the top bits, round the rest up."""
    if length <= 1:
        return length
    e = length.bit_length() - 1
    s = e.bit_length()
    mask = (1 << (e - s)) - 1
    return (length + mask) & ~mask


def subkey():
    return HKDF(algorithm=hashes.SHA256(), length=32, salt=None, info=LABEL).derive(FILE_KEY)


def nonce(i):
    return hashlib.sha256(f"noc-847 nonce {i}".encode()).digest()[:24]


def associated_data(i, last):
    return LABEL + HEADER + struct.pack(">Q", i) + bytes([1 if last else 0])


def seal(size):
    plain = bytes((31 * i + 7) % 256 for i in range(size))
    padded = plain + bytes(padme(size) - size)
    chunks = max(1, -(-len(padded) // CHUNK))
    key = subkey()
    out = [HEADER]
    for i in range(chunks):
        last = i == chunks - 1
        n = nonce(i)
        out.append(n + aead_seal(padded[i * CHUNK:(i + 1) * CHUNK], associated_data(i, last), n, key))
    sealed = b"".join(out)
    # Every chunk opens again, and the plaintext comes back.
    opened, off = [], len(HEADER)
    for i in range(chunks):
        length = min(CHUNK, len(padded) - i * CHUNK) + 40
        c = sealed[off:off + length]
        off += length
        opened.append(aead_open(c[24:], associated_data(i, i == chunks - 1), c[:24], key))
    assert off == len(sealed) and b"".join(opened)[:size] == plain
    if chunks > 1:
        c = sealed[len(HEADER):len(HEADER) + CHUNK + 40]
        try:
            aead_open(c[24:], associated_data(0, True), c[:24], key)
        except Exception:
            pass
        else:
            raise AssertionError("chunk 0 opened as the last chunk")
    return padded, chunks, sealed


def vector(size):
    padded, chunks, sealed = seal(size)
    parts = [hashlib.sha256(sealed[j:j + PART]).digest() for j in range(0, len(sealed), PART)]
    chunk0 = sealed[len(HEADER):len(HEADER) + min(CHUNK, len(padded)) + 40]
    return {
        "size": size,
        "plaintext": "byte i = (31 i + 7) mod 256",
        "padded": len(padded),
        "fileKey": FILE_KEY.hex(),
        "nonce": 'first 24 bytes of SHA-256("noc-847 nonce <i>")',
        "subkey": subkey().hex(),
        "header": HEADER.hex(),
        "chunks": chunks,
        "sealedSize": len(sealed),
        "sealedSha256": hashlib.sha256(sealed).hexdigest(),
        "partHashes": [p.hex() for p in parts],
        "fileId": hashlib.sha256(b"nocentraldb/file-id" + b"".join(parts)).hexdigest(),
        "chunk0": chunk0.hex() if len(chunk0) <= 64 else chunk0.hex()[:128],
        "lastChunkTag": sealed[-16:].hex(),
    }


def main():
    check = "--check" in sys.argv[1:]
    for size in SIZES:
        path = HERE / f"{size}.json"
        text = json.dumps(vector(size), indent=1) + "\n"
        if check:
            assert path.read_text() == text, f"{path.name} differs"
        else:
            path.write_text(text)
        print(f"{path.name}: {'ok' if check else 'written'}")


if __name__ == "__main__":
    main()
