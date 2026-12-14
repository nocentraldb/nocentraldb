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

The vectors take the file ids and the file key of this directory's
sealed-file vectors 1.json and 9000000.json, so each reference names a
file that vector seals: one with the media type a member writes when the
app gives none and no name, one with a media type and a name.

Run: python3 -I reference.py [--check]  (standard library only)
"""

import json
import pathlib
import sys

HERE = pathlib.Path(__file__).parent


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


def vector(source, media_type, name):
    sealed = json.loads((HERE / source).read_text())
    reference = {
        1: bytes.fromhex(sealed["fileId"]),
        2: bytes.fromhex(sealed["fileKey"]),
        3: sealed["size"],
        4: media_type,
    }
    if name is not None:
        reference[5] = name
    out = {
        "sealedFile": source,
        "fileId": sealed["fileId"],
        "fileKey": sealed["fileKey"],
        "size": sealed["size"],
        "mediaType": media_type,
    }
    if name is not None:
        out["name"] = name
    out["cbor"] = encode(reference).hex()
    return out


def main():
    check = "--check" in sys.argv[1:]
    vectors = [
        vector("1.json", "application/octet-stream", None),
        vector("9000000.json", "application/pdf", "receipt.pdf"),
    ]
    path = HERE / "reference.json"
    text = json.dumps(vectors, indent=1) + "\n"
    if check:
        assert path.read_text() == text, f"{path.name} differs"
    else:
        path.write_text(text)
    print(f"{path.name}: {'ok' if check else 'written'}")


if __name__ == "__main__":
    main()
