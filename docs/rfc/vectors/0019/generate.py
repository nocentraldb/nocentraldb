"""Writes the test vectors of RFC 0019's fingerprint words
(docs/rfc/0019-pairing-through-the-relay.md, "R2. The fingerprint as words")
in this directory, independently of the Rust core and the SDKs, with hashlib
for SHA-256.

The word list is `pgp-word-list.txt`: the PGP word list, 512 lines, first the
256 two-syllable words for the bytes 0x00 to 0xff, then the 256
three-syllable words for the same bytes, each written with the list's own
capitals. Its SHA-256 stands in `pgp-word-list.txt.sha256` and is checked
first; the core embeds a copy of the same bytes
(crates/ncdb-core/src/fingerprint_words/pgp-word-list.txt). The list is
checked against RFC 0019's example, the bytes E5 82 94 F2 E9 A2 27 48.

A fingerprint's words read its 32-byte digest in order: the byte at an even
offset from the two-syllable list, the byte at an odd offset from the
three-syllable list. Three files, each line `<name>: <words>`, the words
separated by one space:

  example.txt            RFC 0019's example, the eight bytes E5 82 94 F2 E9 A2
                         27 48 at the start of a digest, named by their hex
                         digits, and their eight words

  digests.txt            sixteen digests that together show every word of
                         both lists once: digest k holds the bytes
                         (32 k + j + k // 8) mod 256 at offsets j = 0 to 31,
                         named by the digest's 64 hex digits
  fingerprint-words.txt  the words of each invitation of
                         docs/rfc/vectors/0003, beside its digits in
                         fingerprints.txt there: SHA-256 over the context
                         string and the account's key (its recovery key when
                         it has a statement), or for a member waiting to be
                         paired and a sub-agent, over its member id
                         (RFC 0010, "The fingerprint"; NOC-288)

Both SDKs check the committed files. The gates do not run this script.

Run: python3 -I generate.py
"""

import hashlib
import pathlib

HERE = pathlib.Path(__file__).parent
LIST = HERE / "pgp-word-list.txt"
VECTORS_0003 = HERE / "../0003"

data = LIST.read_bytes()
expected = (HERE / "pgp-word-list.txt.sha256").read_text().split()[0]
assert hashlib.sha256(data).hexdigest() == expected, "not the committed list"
lines = data.decode("ascii").split("\n")
assert lines[-1] == "" and len(lines) == 513, "512 lines, each ending in \\n"
TWO, THREE = lines[:256], lines[256:512]
assert len(set(TWO + THREE)) == 512 and all(w.isalpha() for w in TWO + THREE)


def words(digest):
    """The fingerprint words of a 32-byte digest (RFC 0019, "The form")."""
    assert len(digest) == 32
    return [(THREE if i % 2 else TWO)[byte] for i, byte in enumerate(digest)]


example = bytes.fromhex("e58294f2e9a22748")
example_words = [(THREE if i % 2 else TWO)[b] for i, b in enumerate(example)]
assert example_words == (
    "topmost Istanbul Pluto vagabond treadmill Pacific brackish dictator".split()
), "RFC 0019's example"
(HERE / "example.txt").write_text(f"{example.hex()}: {' '.join(example_words)}\n")

digests = [
    bytes((32 * k + j + k // 8) % 256 for j in range(32)) for k in range(16)
]
seen = [w for d in digests for w in words(d)]
assert sorted(seen) == sorted(TWO + THREE), "every word once"
(HERE / "digests.txt").write_text(
    "".join(f"{d.hex()}: {' '.join(words(d))}\n" for d in digests)
)


def field(name):
    for line in (VECTORS_0003 / "fields.txt").read_text().splitlines():
        if line.startswith(f"{name}: "):
            return bytes.fromhex(line[len(name) + 2 :])
    raise KeyError(name)


def sha256(data):
    return hashlib.sha256(data).digest()


def digits(digest):
    """RFC 0010, "The fingerprint": the same digest as sixty digits."""
    number = int.from_bytes(digest, "big") % 10**60
    text = f"{number:060d}"
    return " ".join(text[i : i + 5] for i in range(0, 60, 5))


ACCOUNT = b"nocentraldb/account-fingerprint"
MEMBER = b"nocentraldb/member-fingerprint"
fingerprints = {
    "invitation": sha256(ACCOUNT + field("account key")),
    "invitation-statement": sha256(ACCOUNT + field("recovery key")),
    "invitation-pairing": sha256(MEMBER + field("member id")),
    "invitation-sub-agent": sha256(MEMBER + field("member id")),
}
shown = dict(
    line.split(": ")
    for line in (VECTORS_0003 / "fingerprints.txt").read_text().splitlines()
)
for name, digest in fingerprints.items():
    assert digits(digest) == shown[name], f"{name}: the digest of its digits"
(HERE / "fingerprint-words.txt").write_text(
    "".join(f"{n}: {' '.join(words(d))}\n" for n, d in fingerprints.items())
)
