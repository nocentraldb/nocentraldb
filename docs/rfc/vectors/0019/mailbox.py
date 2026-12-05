"""Writes the test vectors of RFC 0019's pairing mailbox ("The mailbox key" and
"The request and the answer") in this directory, independently of the Rust
core and the SDKs. The gates do not run this script;
crates/ncdb-core/tests/mailbox_vector.rs checks the committed files, natively
and in wasm32.

Run: python3 -I mailbox.py  (needs cbor2==6.2.1 and cryptography==50.0.1)

The mailbox key:

    mailbox seed = HKDF-SHA256(ikm = the account key's 32-byte Ed25519 seed,
                               salt = none,
                               info = "nocentraldb/pairing-mailbox-key")
    mailbox key  = DeriveKeyPair(mailbox seed) of DHKEM(X25519, HKDF-SHA256)

The mailbox record is the canonical CBOR map {1: account key statement,
2: mailbox key's public half, 3: signature}, where the account key signs
H("nocentraldb/pairing-mailbox" || canonical map of keys 1 and 2).

A request seals `invitation length (2 bytes, big-endian) || invitation ||
zero bytes up to 269 bytes` to the mailbox key, with HPKE base mode, RFC
0003's suite, info "nocentraldb/pairing-request" || recovery key || statement
number (8 bytes, big-endian), and no associated data: 32 + 285 = 317 bytes.

An answer seals `answer length (2 bytes, big-endian) || answer || zero bytes
up to 350 bytes` to the new device's agreement key, with info
"nocentraldb/pairing-answer" || recovery key || the new device's member id:
32 + 366 = 398 bytes.

HPKE is written out below from cryptography's X25519, HMAC-SHA256 and
ChaCha20-Poly1305, as docs/rfc/vectors/0010/pairing_answer.py writes it, so
that the ephemeral key comes from a fixed ikmE; DeriveKeyPair is checked
against RFC 9180's vector A.2.1, and each seal is opened with cryptography's
own HPKE, a second implementation.

The inputs are those of docs/rfc/vectors/0010/pairing_answer.py: the account
key of seed 0x11 * 32, number 2, of the recovery code whose 128 bits are all
0x42, and the member of signing seed 0x10..0x2f and agreement secret
0x60..0x7f. The request seals docs/rfc/vectors/0003/invitation-pairing.hex,
the answer docs/rfc/vectors/0010/pairing-answer.device.txt. Files:

    mailbox-key.public.hex   the mailbox key's X25519 public key
    mailbox-record.hex       the canonical bytes of the mailbox record
    request.info.hex         the request's HPKE info
    request.sealed.hex       the sealed request, ikmE 0xc0..0xdf
    answer.info.hex          the answer's HPKE info
    answer.sealed.hex        the sealed answer, ikmE 0xd0..0xef
"""

import base64
import hashlib
import hmac
import pathlib

import cbor2
from cryptography.hazmat.primitives import hpke, serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305

HERE = pathlib.Path(__file__).parent
VECTORS = HERE.parent
RAW = serialization.Encoding.Raw, serialization.PublicFormat.Raw

KEM_ID, KDF_ID, AEAD_ID = 0x0020, 0x0001, 0x0003
KEM_SUITE = b"KEM" + KEM_ID.to_bytes(2, "big")
HPKE_SUITE = b"HPKE" + KEM_ID.to_bytes(2, "big") + KDF_ID.to_bytes(2, "big") + AEAD_ID.to_bytes(2, "big")


def extract(salt, ikm):
    return hmac.new(salt or bytes(32), ikm, hashlib.sha256).digest()


def expand(prk, info, length):
    out, block, counter = b"", b"", 1
    while len(out) < length:
        block = hmac.new(prk, block + info + bytes([counter]), hashlib.sha256).digest()
        out += block
        counter += 1
    return out[:length]


def labeled_extract(suite, salt, label, ikm):
    return extract(salt, b"HPKE-v1" + suite + label + ikm)


def labeled_expand(suite, prk, label, info, length):
    return expand(prk, length.to_bytes(2, "big") + b"HPKE-v1" + suite + label + info, length)


def derive_keypair(ikm):
    dkp_prk = labeled_extract(KEM_SUITE, b"", b"dkp_prk", ikm)
    sk = labeled_expand(KEM_SUITE, dkp_prk, b"sk", b"", 32)
    return sk, X25519PrivateKey.from_private_bytes(sk).public_key().public_bytes(*RAW)


def seal_base(pk_r, info, plaintext, ikm_e):
    sk_e, enc = derive_keypair(ikm_e)
    dh = X25519PrivateKey.from_private_bytes(sk_e).exchange(X25519PublicKey.from_public_bytes(pk_r))
    eae_prk = labeled_extract(KEM_SUITE, b"", b"eae_prk", dh)
    shared = labeled_expand(KEM_SUITE, eae_prk, b"shared_secret", enc + pk_r, 32)
    psk_id_hash = labeled_extract(HPKE_SUITE, b"", b"psk_id_hash", b"")
    info_hash = labeled_extract(HPKE_SUITE, b"", b"info_hash", info)
    context = bytes([0]) + psk_id_hash + info_hash
    secret = labeled_extract(HPKE_SUITE, shared, b"secret", b"")
    key = labeled_expand(HPKE_SUITE, secret, b"key", context, 32)
    base_nonce = labeled_expand(HPKE_SUITE, secret, b"base_nonce", context, 12)
    return enc, ChaCha20Poly1305(key).encrypt(base_nonce, plaintext, b"")


h = bytes.fromhex
assert derive_keypair(h("1ac01f181fdf9f352797655161c58b75c656a6cc2716dcb66372da835542e1df"))[1] == h(
    "4310ee97d88cc1f088a5576c77ab0cf5c3ac797f3d95139c6c84b5429c59662a"
), "DeriveKeyPair differs from RFC 9180 A.2.1"


def ed25519_public(seed):
    return Ed25519PrivateKey.from_private_bytes(seed).public_key().public_bytes(*RAW)


def sign(seed, context, fields):
    digest = hashlib.sha256(context + cbor2.dumps(fields, canonical=True)).digest()
    return Ed25519PrivateKey.from_private_bytes(seed).sign(digest)


def padded(data, size):
    assert len(data) <= size - 2
    return len(data).to_bytes(2, "big") + data + bytes(size - 2 - len(data))


# The inputs.
RECOVERY_CODE_BITS = bytes([0x42] * 16)
ACCOUNT_SEED = bytes([0x11] * 32)
SIGNING_SEED = bytes(0x10 + i for i in range(32))
AGREEMENT_SECRET = bytes(0x60 + i for i in range(32))
REQUEST_IKM_E = bytes(0xC0 + i for i in range(32))
ANSWER_IKM_E = bytes(0xD0 + i for i in range(32))
NUMBER = 2

recovery_seed = expand(extract(b"", RECOVERY_CODE_BITS), b"nocentraldb/recovery-key", 32)
recovery_key = ed25519_public(recovery_seed)
account_key = ed25519_public(ACCOUNT_SEED)
signing_public = ed25519_public(SIGNING_SEED)
agreement_private = X25519PrivateKey.from_private_bytes(AGREEMENT_SECRET)
agreement_public = agreement_private.public_key().public_bytes(*RAW)
member_id = hashlib.sha256(b"nocentraldb/member-id" + signing_public + agreement_public).digest()

statement = {
    1: recovery_key,
    2: account_key,
    3: NUMBER,
    4: sign(recovery_seed, b"nocentraldb/account-key-statement", {1: recovery_key, 2: account_key, 3: NUMBER}),
}

# The mailbox key and its record.
mailbox_seed = expand(extract(b"", ACCOUNT_SEED), b"nocentraldb/pairing-mailbox-key", 32)
mailbox_secret, mailbox_public = derive_keypair(mailbox_seed)
record = cbor2.dumps(
    {
        1: statement,
        2: mailbox_public,
        3: sign(ACCOUNT_SEED, b"nocentraldb/pairing-mailbox", {1: statement, 2: mailbox_public}),
    },
    canonical=True,
)

suite = hpke.Suite(hpke.KEM.X25519, hpke.KDF.HKDF_SHA256, hpke.AEAD.CHACHA20_POLY1305)

# The request: the invitation of RFC 0003's pairing vector.
invitation = h((VECTORS / "0003/invitation-pairing.hex").read_text().replace("\n", ""))
request_info = b"nocentraldb/pairing-request" + recovery_key + NUMBER.to_bytes(8, "big")
enc, sealed = seal_base(mailbox_public, request_info, padded(invitation, 269), REQUEST_IKM_E)
request = enc + sealed
assert len(request) == 317
opened = suite.decrypt(request, X25519PrivateKey.from_private_bytes(mailbox_secret), info=request_info)
assert opened == padded(invitation, 269)

# The answer: RFC 0010's device answer vector, sealed to the member.
text = (VECTORS / "0010/pairing-answer.device.txt").read_text().strip()
answer_bytes = base64.urlsafe_b64decode(text.removeprefix("ncdb-pair-1:") + "==")
answer_info = b"nocentraldb/pairing-answer" + recovery_key + member_id
enc, sealed = seal_base(agreement_public, answer_info, padded(answer_bytes, 350), ANSWER_IKM_E)
answer = enc + sealed
assert len(answer) == 398
assert suite.decrypt(answer, agreement_private, info=answer_info) == padded(answer_bytes, 350)

(HERE / "mailbox-key.public.hex").write_text(mailbox_public.hex() + "\n")
(HERE / "mailbox-record.hex").write_text(record.hex() + "\n")
(HERE / "request.info.hex").write_text(request_info.hex() + "\n")
(HERE / "request.sealed.hex").write_text(request.hex() + "\n")
(HERE / "answer.info.hex").write_text(answer_info.hex() + "\n")
(HERE / "answer.sealed.hex").write_text(answer.hex() + "\n")
