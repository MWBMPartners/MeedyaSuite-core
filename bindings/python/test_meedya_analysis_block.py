# Copyright (c) 2026 MeedyaSuite
# Licensed under the MIT License. See LICENSE file in the project root.
"""Cross-checks the reference code against the shared vectors, and (when the
Rust helper is built) against the helper program. Standard library only.

    python3 -m unittest discover -s bindings/python
    MEEDYA_ANALYSIS_HELPER=target/debug/meedya-analysis-block python3 -m unittest discover -s bindings/python

The helper cross-check only makes sense for a helper built with the public test
key; it is skipped when the variable is not set.
"""

import base64
import json
import os
import random
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import meedya_analysis_block as m  # noqa: E402

VECTORS = os.path.join(HERE, "..", "..", "crates", "meedya-analysis-block",
                       "tests", "vectors", "vectors.json")
HELPER = os.environ.get("MEEDYA_ANALYSIS_HELPER")


def load():
    with open(VECTORS) as f:
        return json.load(f)["vectors"]


def block_text(v):
    if "block_repeat" in v:
        ch, n, *end = v["block_repeat"]
        return ch * n + "".join(end)
    return v["block"]


def run_helper(mode, data):
    p = subprocess.run([HELPER, mode], input=data.encode("ascii"),
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    return p.returncode, p.stdout.decode(), p.stderr.decode()


class VectorTests(unittest.TestCase):
    def test_vectors_with_reference(self):
        for v in load():
            with self.subTest(v["name"]):
                text = block_text(v)
                if v["expect"] == "ok":
                    self.assertEqual(m.decode_block(text), v["payload"])
                else:
                    with self.assertRaises(m.BlockError) as cm:
                        m.decode_block(text)
                    self.assertEqual(cm.exception.reason, v["expect"])

    def test_round_trip_and_fuzz(self):
        rng = random.Random(7)
        for _ in range(200):
            payload = {"k%d" % i: [rng.randint(-10**6, 10**6) for _ in range(rng.randint(0, 20))]
                       for i in range(rng.randint(0, 6))}
            nonce = bytes(rng.getrandbits(8) for _ in range(16))
            self.assertEqual(m.decode_block(m.encode_block(payload, nonce)), payload)

    def test_every_single_bit_flip_is_refused(self):
        good = m.encode_block({"a": [1, 2, 3]}, bytes(16))
        import base64
        raw = bytearray(base64.b64decode(good))
        for i in range(len(raw)):
            bad = bytearray(raw)
            bad[i] ^= 0x01
            with self.assertRaises(m.BlockError):
                m.decode_block(base64.b64encode(bytes(bad)).decode())

    def test_very_deep_nesting_is_bad_payload_not_a_crash(self):
        # A million nested brackets (2 MB, under the 4 MiB cap) sealed as a
        # valid block: json.loads raises RecursionError (Python 3.9 already at
        # 100 000 deep), which must come out as bad-payload.
        raw = b"[" * 1000000 + b"]" * 1000000
        block = base64.b64encode(m.seal_raw(m.deflate_raw(raw), bytes(16))).decode()
        with self.assertRaises(m.BlockError) as cm:
            m.decode_block(block)
        self.assertEqual(cm.exception.reason, "bad-payload")

    @unittest.skipUnless(HELPER, "set MEEDYA_ANALYSIS_HELPER to a test-key helper build")
    def test_helper_refuses_duplicate_keys_on_encode(self):
        for text in ('{"a":1,"a":2}', '{"x":{"a":1,"b":2,"a":3}}'):
            code, out, err = run_helper("encode", text)
            self.assertEqual((code, out, err), (3, "", "bad-payload\n"))
        code, out, err = run_helper("encode", '{"a":1,"b":2}')
        self.assertEqual((code, err), (0, ""))

    @unittest.skipUnless(HELPER, "set MEEDYA_ANALYSIS_HELPER to a test-key helper build")
    def test_helper_decode_accepts_only_lf_or_crlf_at_the_end(self):
        block = m.encode_block({"a": [1]}, bytes(16))
        for ok in (block, block + "\n", block + "\r\n"):
            code, out, err = run_helper("decode", ok)
            self.assertEqual((code, err), (0, ""), repr(ok[-3:]))
        for bad in (block + "\r", block + "\n\r", block + "\n\n", block + "\r\r\n"):
            code, out, err = run_helper("decode", bad)
            self.assertEqual((code, out, err), (3, "", "not-a-block\n"), repr(bad[-4:]))

    @unittest.skipUnless(HELPER, "set MEEDYA_ANALYSIS_HELPER to a test-key helper build")
    def test_helper_decodes_vectors_and_reference_decodes_helper(self):
        for v in load():
            # The helper deliberately drops ONE trailing newline from stdin, and
            # very long texts are covered by the Rust tests.
            if "block_repeat" in v or v["name"] == "base64-with-newline":
                continue
            with self.subTest(v["name"]):
                code, out, err = run_helper("decode", v["block"])
                if v["expect"] == "ok":
                    self.assertEqual((code, err), (0, ""))
                    self.assertEqual(json.loads(out), v["payload"])
                else:
                    self.assertEqual((code, out, err), (3, "", v["expect"] + "\n"))
        payload = {"x": [1, -2, 3], "name": "abc"}
        code, out, err = run_helper("encode", json.dumps(payload))
        self.assertEqual((code, err), (0, ""))
        self.assertEqual(m.decode_block(out.strip()), payload)


if __name__ == "__main__":
    unittest.main()
