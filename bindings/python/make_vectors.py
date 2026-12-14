# Copyright (c) 2026 MeedyaSuite
# Licensed under the MIT License. See LICENSE file in the project root.
"""Writes crates/meedya-analysis-block/tests/vectors/vectors.json.

Run from the repository root:  python3 bindings/python/make_vectors.py
Every block uses the PUBLIC test key and a fixed nonce, so the file is stable
apart from the compressed bytes (which only the Python zlib decides). Each
vector says what a reader must do: return a payload, or refuse with a reason.
"""

import base64
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import meedya_analysis_block as m  # noqa: E402

NONCE = bytes(range(16))
SUMMARY = {
    "scenes": [{"at": 1200, "score": 87}, {"at": 5400, "score": 64}],
    "black": [{"from": 0, "to": 480}],
    "silence": [{"from": 90000, "to": 91500}],
    "kind": "scan-v1",
    "ok": True,
    "neg": -3,
}


def raw_payload_block(raw, **kw):
    return base64.b64encode(m.seal_raw(m.deflate_raw(raw), NONCE, **kw)).decode()


vectors = []


def ok(name, payload, text):
    vectors.append({"name": name, "block": text, "expect": "ok", "payload": payload})


def refuse(name, reason, text=None, repeat=None):
    # repeat = [character, count, optional ending]: a long text without a long file.
    v = {"name": name, "expect": reason}
    if repeat is not None:
        v["block_repeat"] = repeat
    else:
        v["block"] = text
    vectors.append(v)


good = m.encode_block(SUMMARY, NONCE)
ok("valid-summary", SUMMARY, good)
ok("valid-empty-object", {}, m.encode_block({}, NONCE))
ok("valid-many-numbers", {"v": list(range(-500, 500)), "big": m.MAX_INT},
   m.encode_block({"v": list(range(-500, 500)), "big": m.MAX_INT}, NONCE))

raw = base64.b64decode(good)
b64 = lambda b: base64.b64encode(b).decode()  # noqa: E731

tampered = bytearray(raw)
tampered[-1] ^= 1
refuse("tampered-tag", "bad-tag", b64(bytes(tampered)))
tampered = bytearray(raw)
tampered[m.HEADER_BYTES] ^= 1
refuse("tampered-data", "bad-tag", b64(bytes(tampered)))
refuse("truncated", "not-a-block", b64(raw[:-5]))
refuse("too-short", "not-a-block", b64(raw[:10]))
refuse("wrong-magic", "not-a-block", b64(b"XXXX" + raw[4:]))
refuse("version-zero", "not-a-block", b64(m.seal_raw(m.deflate_raw(b"{}"), NONCE, version=0)))
refuse("newer-version", "newer-version", b64(m.seal_raw(m.deflate_raw(b"{}"), NONCE, version=2)))
refuse("unknown-key", "unknown-key", b64(m.seal_raw(m.deflate_raw(b"{}"), NONCE, key_id=7)))
refuse("not-base64", "not-a-block", "this is not base64!")
refuse("base64-with-newline", "not-a-block", good + "\n")
refuse("empty", "not-a-block", "")
refuse("oversize-text", "too-large", repeat=["A", 349532])
refuse("oversize-bytes", "too-large", repeat=["A", 349527, "="])  # decodes to 262145 bytes
refuse("bomb", "too-large", raw_payload_block(b"0" * (m.MAX_UNPACKED_BYTES + 10)))
refuse("bad-compression", "bad-compression",
       b64(m.seal_raw(b"\xff\xff\xff\xff not deflate", NONCE)))
refuse("truncated-deflate", "bad-compression",
       b64(m.seal_raw(m.deflate_raw(m.canonical_payload(SUMMARY))[:-6], NONCE)))
refuse("bytes-after-compressed-data", "bad-compression",
       b64(m.seal_raw(m.deflate_raw(m.canonical_payload(SUMMARY)) + b"\x00\x01", NONCE)))
refuse("float", "bad-payload", raw_payload_block(b'{"a":1.5}'))
refuse("exponent", "bad-payload", raw_payload_block(b'{"a":1e3}'))
refuse("free-text", "bad-payload", raw_payload_block(b'{"a":"hello world"}'))
refuse("null", "bad-payload", raw_payload_block(b'{"a":null}'))
refuse("not-object", "bad-payload", raw_payload_block(b'[1,2]'))
refuse("unsorted-keys", "bad-payload", raw_payload_block(b'{"b":1,"a":2}'))
refuse("spaces", "bad-payload", raw_payload_block(b'{"a": 1}'))
refuse("duplicate-key", "bad-payload", raw_payload_block(b'{"a":1,"a":2}'))
refuse("too-big-number", "bad-payload", raw_payload_block(b'{"a":9007199254740992}'))
refuse("too-deep", "bad-payload", raw_payload_block(b'{"a":' * 10 + b"1" + b"}" * 10))
refuse("not-json", "bad-payload", raw_payload_block(b"hello"))

out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..",
                   "crates", "meedya-analysis-block", "tests", "vectors", "vectors.json")
with open(out, "w") as f:
    json.dump({"note": "Made with the PUBLIC test key (id 255). See docs/specs/analysis-block.md.",
               "vectors": vectors}, f, indent=1, sort_keys=True)
    f.write("\n")
print("wrote", len(vectors), "vectors")
