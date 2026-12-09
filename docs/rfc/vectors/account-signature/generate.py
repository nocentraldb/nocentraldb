"""Writes the test vectors of RFC 0003's account signature
(docs/rfc/0003-keys-and-cryptography.md, "Account signature") in this
directory, independently of the Rust core and the SDKs: hashlib for SHA-256,
cryptography's Ed25519 and cbor2 (6.2.1, canonical mode) for the account key
statement and the signature's map.

The recovery key derives from the seed 0x22 * 32 and the account key from the
seed 0x11 * 32 (as in docs/rfc/vectors/0003 and 0010); a second account key,
under statement number 2, from 0x33 * 32; another account's recovery key from
0x44 * 32. The cases `valid-largest-number` and `number-too-large` give the
first account key statements numbered 2^53 - 1 and 2^53.

It writes:
  signed-input.hex   the hash input of case `valid`, before SHA-256
  cases.txt          one block per case, separated by a blank line:
                       case <name>
                       identity <hex, or text as the verifier is given it>
                       context <the context, as text>
                       bytes <hex>
                       signature <hex>
                       number <the statement's number> | none
                     A verifier must answer `number` for each: the number
                     of the account key statement that signed, or none
                     when the signature does not verify. A context written
                     `<64 x a>` or `<65 x a>` is that many letters a.

The gates do not run this script; the SDKs' tests check the committed files.

Run: python3 -I generate.py  (needs cbor2==6.2.1 and cryptography==50.0.x;
Ed25519 signatures are deterministic, so a patch version changes no byte)
"""

import hashlib
import pathlib

import cbor2
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

HERE = pathlib.Path(__file__).parent
CONTEXT = b"nocentraldb/account-signature"


def sha256(data):
    return hashlib.sha256(data).digest()


def key(byte):
    return Ed25519PrivateKey.from_private_bytes(bytes([byte]) * 32)


def raw(private):
    return private.public_key().public_bytes(
        serialization.Encoding.Raw, serialization.PublicFormat.Raw
    )


def canonical(value):
    return cbor2.dumps(value, canonical=True)


def statement(recovery, account_public, number):
    body = {1: raw(recovery), 2: account_public, 3: number}
    signature = recovery.sign(
        sha256(b"nocentraldb/account-key-statement" + canonical(body))
    )
    return {**body, 4: signature}


def signed_input(identity, context, data):
    assert 1 <= len(context) <= 64
    assert all(0x21 <= b <= 0x7E for b in context)
    assert len(data) <= 65536
    return (
        CONTEXT
        + identity
        + bytes([len(context)])
        + context
        + len(data).to_bytes(8, "big")
        + data
    )


def sign(account, stated, context, data):
    identity = stated[1]
    signature = account.sign(sha256(signed_input(identity, context, data)))
    return canonical({1: stated, 2: signature})


recovery = key(0x22)
account = key(0x11)
renewed = key(0x33)
other = key(0x44)
identity = raw(recovery)
first = statement(recovery, raw(account), 1)
second = statement(recovery, raw(renewed), 2)

ctx = b"nexflow.it/agent-login"
challenge = bytes(range(32))
valid = sign(account, first, ctx, challenge)

cases = []


def case(name, ident, context, data, signature, number):
    cases.append((name, ident, context, data, signature, number))


case("valid", identity.hex(), ctx.decode(), challenge, valid, 1)
case("valid-empty-bytes", identity.hex(), "a", b"",
     sign(account, first, b"a", b""), 1)
case("valid-renewed-key", identity.hex(), ctx.decode(), challenge,
     sign(renewed, second, ctx, challenge), 2)
# The largest number a statement may carry, 2^53 - 1, which a TypeScript
# number holds exactly; one more does not verify.
largest = 2**53 - 1
case("valid-largest-number", identity.hex(), ctx.decode(), challenge,
     sign(account, statement(recovery, raw(account), largest), ctx, challenge),
     largest)
long_context = b"a" * 64
long_bytes = bytes(i % 251 for i in range(65536))
case("valid-at-the-limits", identity.hex(), "<64 x a>", long_bytes,
     sign(account, first, long_context, long_bytes), 1)
case("number-too-large", identity.hex(), ctx.decode(), challenge,
     sign(account, statement(recovery, raw(account), largest + 1), ctx,
          challenge), None)

case("other-context", identity.hex(), "nexflow.it/agent-logout", challenge,
     valid, None)
case("other-bytes", identity.hex(), ctx.decode(), challenge[:31] + b"\x00",
     valid, None)
case("other-identity", raw(other).hex(), ctx.decode(), challenge, valid, None)
# The context's bytes moved into the bytes: the lengths keep them apart.
shifted = sign(account, first, b"nexflow.it", b"/agent-login" + challenge)
case("context-moved-into-bytes", identity.hex(), ctx.decode(),
     challenge, shifted, None)
# Another recovery key states the account key, without holding it, and
# presents the account's signature under its own identity.
claimed = statement(other, raw(account), 1)
case("claimed-account-key", raw(other).hex(), ctx.decode(), challenge,
     canonical({1: claimed, 2: cbor2.loads(valid)[2]}), None)
broken = dict(first)
broken[4] = bytes([first[4][0] ^ 1]) + first[4][1:]
case("bad-statement-signature", identity.hex(), ctx.decode(), challenge,
     canonical({1: broken, 2: cbor2.loads(valid)[2]}), None)
case("extra-key", identity.hex(), ctx.decode(), challenge,
     canonical({**cbor2.loads(valid), 3: 0}), None)
noncanonical = bytes([0xA2, 0x02]) + valid[valid.index(b"\x02X@") + 1:] \
    + bytes([0x01]) + valid[2:valid.index(b"\x02X@")]
assert cbor2.loads(noncanonical) == cbor2.loads(valid)
assert noncanonical != valid
case("not-canonical", identity.hex(), ctx.decode(), challenge, noncanonical,
     None)
case("context-too-long", identity.hex(), "<65 x a>", challenge,
     sign(account, first, long_context, challenge), None)
case("context-with-space", identity.hex(), "nexflow.it agent", challenge,
     valid, None)
case("bytes-too-long", identity.hex(), ctx.decode(), long_bytes + b"\x00",
     valid, None)
case("identity-uppercase", identity.hex().upper(), ctx.decode(), challenge,
     valid, None)
case("truncated", identity.hex(), ctx.decode(), challenge, valid[:-1], None)
# The identity point as recovery key and account key, with R the identity
# point and S zero: a verifier that does not refuse small-order keys and
# points accepts both signatures.
small = bytes([1]) + bytes(31)
weak_signature = small + bytes(32)
weak = {1: small, 2: small, 3: 1, 4: weak_signature}
case("small-order-keys", small.hex(), ctx.decode(), challenge,
     canonical({1: weak, 2: weak_signature}), None)

(HERE / "signed-input.hex").write_text(
    signed_input(identity, ctx, challenge).hex() + "\n"
)
blocks = []
for name, ident, context, data, signature, number in cases:
    blocks.append(
        f"case {name}\nidentity {ident}\ncontext {context}\nbytes {data.hex()}\n"
        f"signature {signature.hex()}\nnumber {'none' if number is None else number}\n"
    )
(HERE / "cases.txt").write_text("\n".join(blocks))
