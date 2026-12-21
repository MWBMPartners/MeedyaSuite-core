# Copyright (c) 2026 MeedyaSuite
# Licensed under the MIT License. See LICENSE file in the project root.
"""Reference reader and writer for the MeedyaSuite analysis block.

This is NOT what apps use. Apps use the Rust crate `meedya-analysis-block`
(directly, or through its `meedya-analysis-block` helper program). This file is
a second, independent, standard-library-only (Python 3.9) implementation used
only to cross-check the shared test vectors in
`crates/meedya-analysis-block/tests/vectors/`. Compare DECODED payloads, never
the compressed bytes: two correct deflate encoders give different bytes.

The format is in docs/specs/analysis-block.md. It is compressed, scrambled with
a key built into MeedyaSuite products and sealed with a keyed check. It is not
encryption.
"""

import base64
import binascii
import hashlib
import hmac
import json
import re
import struct
import zlib

MAGIC = b"MSAB"
FORMAT_VERSION = 1
MAX_BLOCK_BYTES = 262144
MAX_UNPACKED_BYTES = 4194304
HEADER_BYTES = 26
TAG_BYTES = 32
MAX_DEPTH = 8
MAX_INT = 9007199254740991

# The PUBLIC test key and its id. Never a real key.
TEST_KEY = b"MeedyaSuite-PUBLIC-TEST-KEY-0001"
TEST_KEY_ID = 255

_IDENT = re.compile(r"\A[A-Za-z0-9_.:\-]{1,32}\Z")


class BlockError(Exception):
    """Carries one of the fixed reason words in `.reason`."""

    def __init__(self, reason):
        Exception.__init__(self, reason)
        self.reason = reason


def _ident(s):
    return isinstance(s, str) and _IDENT.match(s) is not None


def _check_value(v, depth):
    if isinstance(v, bool):
        return
    if isinstance(v, int):
        if -MAX_INT <= v <= MAX_INT:
            return
        raise BlockError("bad-payload")
    if isinstance(v, str):
        if _ident(v):
            return
        raise BlockError("bad-payload")
    if isinstance(v, list) and depth < MAX_DEPTH:
        for x in v:
            _check_value(x, depth + 1)
        return
    if isinstance(v, dict) and depth < MAX_DEPTH:
        for k, x in v.items():
            if not _ident(k):
                raise BlockError("bad-payload")
            _check_value(x, depth + 1)
        return
    raise BlockError("bad-payload")  # float, null, free text, too deep


def check_payload(v):
    if not isinstance(v, dict):
        raise BlockError("bad-payload")
    _check_value(v, 0)


def canonical_payload(v):
    check_payload(v)
    return json.dumps(v, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=True).encode("ascii")


def _subkeys(key, key_id):
    enc = hmac.new(key, b"MSAB enc" + bytes([key_id]), hashlib.sha256).digest()
    mac = hmac.new(key, b"MSAB mac" + bytes([key_id]), hashlib.sha256).digest()
    return enc, mac


def _keystream_xor(enc_key, nonce, data):
    out = bytearray(len(data))
    for counter in range((len(data) + 31) // 32):
        pad = hmac.new(enc_key, nonce + struct.pack(">I", counter),
                       hashlib.sha256).digest()
        chunk = data[counter * 32:counter * 32 + 32]
        for i, b in enumerate(chunk):
            out[counter * 32 + i] = b ^ pad[i]
    return bytes(out)


def seal_raw(packed, nonce, key=TEST_KEY, key_id=TEST_KEY_ID, version=FORMAT_VERSION):
    """Wraps already-compressed bytes in a block. Used to make odd vectors."""
    enc_key, mac_key = _subkeys(key, key_id)
    scrambled = _keystream_xor(enc_key, nonce, packed)
    body = (MAGIC + bytes([version, key_id]) + nonce
            + struct.pack(">I", len(scrambled)) + scrambled)
    return body + hmac.new(mac_key, body, hashlib.sha256).digest()


def deflate_raw(data):
    c = zlib.compressobj(9, zlib.DEFLATED, -15)
    return c.compress(data) + c.flush()


def encode_block(payload, nonce, key=TEST_KEY, key_id=TEST_KEY_ID):
    if len(nonce) != 16:
        raise ValueError("nonce must be 16 bytes")
    block = seal_raw(deflate_raw(canonical_payload(payload)), nonce, key, key_id)
    if len(block) > MAX_BLOCK_BYTES:
        raise BlockError("too-large")
    return base64.b64encode(block).decode("ascii")


def _no_dupes(pairs):
    d = {}
    for k, v in pairs:
        if k in d:
            raise ValueError("duplicate key")
        d[k] = v
    return d


def _no_float(text):
    raise ValueError("float")


def decode_block(text, key=TEST_KEY, key_id=TEST_KEY_ID):
    if len(text) > 4 * ((MAX_BLOCK_BYTES + 2) // 3):
        raise BlockError("too-large")
    try:
        data = base64.b64decode(text.encode("ascii"), validate=True)
        # b64decode(validate=True) accepts some non-canonical forms; compare back.
        if base64.b64encode(data).decode("ascii") != text:
            raise ValueError("not canonical")
    except (ValueError, binascii.Error, UnicodeError):
        raise BlockError("not-a-block")
    if len(data) > MAX_BLOCK_BYTES:
        raise BlockError("too-large")
    if len(data) < HEADER_BYTES + TAG_BYTES or data[:4] != MAGIC:
        raise BlockError("not-a-block")
    version = data[4]
    if version == 0:
        raise BlockError("not-a-block")
    if version > FORMAT_VERSION:
        raise BlockError("newer-version")
    if data[5] != key_id:
        raise BlockError("unknown-key")
    nonce = data[6:22]
    (length,) = struct.unpack(">I", data[22:26])
    if len(data) != HEADER_BYTES + length + TAG_BYTES:
        raise BlockError("not-a-block")
    enc_key, mac_key = _subkeys(key, key_id)
    body, tag = data[:HEADER_BYTES + length], data[HEADER_BYTES + length:]
    if not hmac.compare_digest(hmac.new(mac_key, body, hashlib.sha256).digest(), tag):
        raise BlockError("bad-tag")
    packed = _keystream_xor(enc_key, nonce, body[HEADER_BYTES:])
    d = zlib.decompressobj(-15)
    try:
        raw = d.decompress(packed, MAX_UNPACKED_BYTES + 1)
        if len(raw) <= MAX_UNPACKED_BYTES and not d.eof:
            raise BlockError("bad-compression")
    except zlib.error:
        raise BlockError("bad-compression")
    if len(raw) > MAX_UNPACKED_BYTES:
        raise BlockError("too-large")
    if d.unused_data:
        raise BlockError("bad-compression")  # bytes after the end of the stream
    try:
        value = json.loads(raw.decode("ascii"), object_pairs_hook=_no_dupes,
                           parse_float=_no_float, parse_constant=_no_float)
    except (ValueError, UnicodeError, RecursionError, MemoryError):
        # Very deep nesting makes json.loads raise RecursionError; the Rust
        # reader answers bad-payload for it too.
        raise BlockError("bad-payload")
    if canonical_payload(value) != raw:
        raise BlockError("bad-payload")
    return value
