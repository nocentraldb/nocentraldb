"""Writes the test vectors of RFC 0022's file reference
(docs/rfc/0022-files-and-images.md, "How a field refers to a stored file")
in this directory as reference.json, independently of the Rust core and
the SDKs: with a canonical CBOR encoder of its own, RFC 0002's profile.

The reference is the value of a set on a stored file's field:

    reference (CBOR map)
    1 file id     32 bytes
    2 file key    32 bytes
    3 size        uint: the file's length in bytes, before padding
    4 media type  text
    5 name        text, optional

Canonical CBOR sorts a map's keys by their encoded bytes, which for the
unsigned keys 1 to 5 is their numeric order, and writes every length and
integer in its shortest form.

reference.json holds two lists. `encode` holds references and their
canonical CBOR. Each takes the file id and the file key of one of this
directory's sealed-file vectors, so it names a file that vector seals: the
empty file and a file of 1 byte with the media type a member writes when
the app gives none and no name, a file of 65,537 bytes with a name that is
not ASCII, and a file of 9,000,000 bytes with a media type and a name. One
more takes the id and key of 1.json with the size of the largest stored
file, 1 GiB, 1,073,741,824 bytes; it names no sealed vector, since a 1 GiB
file is too large to seal here.

`read` holds maps a reader meets and what it reads them as: `reference`,
with the CBOR the reference encodes to again (a key from 64 up is ignored,
so it drops out); `mustUnderstand`, for a key 6 to 63, which parks the
operation; and `notAReference`, for a value that does not fit, such as a
size above 1 GiB.

Run: python3 -I reference.py [--check]  (standard library only)
"""

import json
import pathlib
import sys

HERE = pathlib.Path(__file__).parent
LARGEST = 1_073_741_824


def head(major, n):
    """A CBOR item's head in its shortest form."""
    if n < 24:
        return bytes([major << 5 | n])
    for extra, width in ((24, 1), (25, 2), (26, 4), (27, 8)):
        if n < 1 << (8 * width):
            return bytes([major << 5 | extra]) + n.to_bytes(width, "big")
    raise ValueError(n)


def encode(value):
    if isinstance(value, int):
        return head(0, value)
    if isinstance(value, bytes):
        return head(2, len(value)) + value
    if isinstance(value, str):
        data = value.encode("utf-8")
        return head(3, len(data)) + data
    if isinstance(value, dict):
        items = sorted((encode(k), encode(v)) for k, v in value.items())
        return head(5, len(items)) + b"".join(k + v for k, v in items)
    raise TypeError(value)


def reference_map(sealed, size, media_type, name):
    reference = {
        1: bytes.fromhex(sealed["fileId"]),
        2: bytes.fromhex(sealed["fileKey"]),
        3: size,
        4: media_type,
    }
    if name is not None:
        reference[5] = name
    return reference


def vector(source, media_type, name, size=None):
    sealed = json.loads((HERE / source).read_text())
    size = sealed["size"] if size is None else size
    out = {
        "sealedFile": source if size == sealed["size"] else None,
        "fileId": sealed["fileId"],
        "fileKey": sealed["fileKey"],
        "size": size,
        "mediaType": media_type,
    }
    if name is not None:
        out["name"] = name
    out["cbor"] = encode(reference_map(sealed, size, media_type, name)).hex()
    return out


def read(why, extra, outcome):
    """A map of 1.json's reference with the entries of `extra`."""
    sealed = json.loads((HERE / "1.json").read_text())
    base = reference_map(sealed, sealed["size"], "application/octet-stream", None)
    out = {"why": why, "cbor": encode({**base, **extra}).hex(), "outcome": outcome}
    if outcome == "reference":
        out["encodesTo"] = encode(base).hex()
    return out


def main():
    check = "--check" in sys.argv[1:]
    vectors = {
        "encode": [
            vector("0.json", "application/octet-stream", None),
            vector("1.json", "application/octet-stream", None),
            vector("65537.json", "application/pdf", "Quittung März 2026 – 領収書.pdf"),
            vector("9000000.json", "application/pdf", "receipt.pdf"),
            vector("1.json", "application/octet-stream", None, size=LARGEST),
        ],
        "read": [
            read("key 64 may be ignored", {64: "later"}, "reference"),
            read("key 6 must be understood", {6: 1}, "mustUnderstand"),
            read("a size above 1 GiB", {3: LARGEST + 1}, "notAReference"),
        ],
    }
    path = HERE / "reference.json"
    text = json.dumps(vectors, indent=1, ensure_ascii=False) + "\n"
    if check:
        assert path.read_text(encoding="utf-8") == text, f"{path.name} differs"
    else:
        path.write_text(text, encoding="utf-8")
    print(f"{path.name}: {'ok' if check else 'written'}")


if __name__ == "__main__":
    main()
