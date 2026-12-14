# The MeedyaSuite analysis block

**Status:** version 1, new. Code: `crates/meedya-analysis-block`. Reference reader and writer
(for checking test vectors only): `bindings/python/meedya_analysis_block.py`. Test vectors:
`crates/meedya-analysis-block/tests/vectors/vectors.json`.
Decisions (MeedyaMuxer repository): D-307, D-348, D-386, D-388, D-389. Tracker: MeedyaMuxer #539.

## 1. What it is for, and what it is not

MeedyaMuxer scans a video for scene changes, black stretches and silences. So an unchanged file
is not scanned again, a small summary of those numbers is kept in the file's `.meedyameta` entry
as one block of text.

In plain words, the block is **compressed, scrambled with a key built into MeedyaSuite products,
and sealed with a keyed check**. That stops casual readers and other programs making sense of it,
and it shows damage or editing.

**It is not encryption.** The key has to be inside every product, so anyone who has the key (or
takes it out of a product) can read a block or make a new one that passes its check. The block
holds only whole numbers about pictures and sound, so a forged block can only be a wrong
suggestion. **A block that passes its check is still untrusted input**: use it as a hint, never
as proof, and never let it decide anything that matters.

Nothing confidential may go in it: no paths, names, languages, tags or tool-version text.

## 2. Where it sits in the `.meedyameta` file

```json
"extensions": {
  "com.meedyasuite.analysis": { "version": 1, "block": "<base64 text>" }
}
```

This is an entry-level extension (`entries[i].extensions`). `version` is the extension's own
version (1); a reader that does not know a newer extension version leaves it alone. A block that
cannot be used for any reason is ignored and kept as it is, never deleted or overwritten.

## 3. The block, byte by byte

All numbers are big-endian. The block is turned into text with **strict** base64 (standard
alphabet, padding required, no line breaks or spaces, no spare bits set).

| Bytes | Meaning |
|---|---|
| 4 | magic `MSAB` (`4D 53 41 42`) |
| 1 | format version, currently `1` (`0` is never valid) |
| 1 | key id (see section 6) |
| 16 | nonce: random bytes, new for every block |
| 4 | `n`: length of the scrambled data |
| `n` | scrambled data |
| 32 | HMAC-SHA256 tag over every byte before it |

Limits: the whole block is at most **262144 bytes** (256 KiB); a reader stops unpacking at
**4194304 bytes** (4 MiB), which guards against a "decompression bomb".

### 3.1 The scrambled data

1. Build the payload (section 4) as canonical JSON.
2. Compress it as a **raw deflate** stream (RFC 1951; no zlib or gzip wrapper).
3. XOR it with a keystream.

Two working keys are derived from the build key `K` and the key id byte `id`:

```
enc_key = HMAC-SHA256(K, "MSAB enc" || id)
mac_key = HMAC-SHA256(K, "MSAB mac" || id)
```

The keystream is the concatenation of `HMAC-SHA256(enc_key, nonce || counter)` for
`counter = 0, 1, 2 ...` (32-bit big-endian), cut to the data length. Scrambling and unscrambling
are the same XOR.

### 3.2 The tag

`tag = HMAC-SHA256(mac_key, every block byte before the tag)`, compared in constant time.

## 4. The payload

One JSON object in **canonical form**: keys sorted (by their ASCII bytes), no spaces, no
newlines. Only these things are allowed:

- objects, arrays, `true`, `false`;
- **whole numbers** from -(2^53 - 1) to 2^53 - 1 (no decimals, no exponents; `1.0` is refused);
- **short identifiers**: ASCII `A-Z a-z 0-9 _ - . :`, 1 to 32 characters, as values and as
  object keys. There is no free text.
- nesting at most 8 deep. No `null`.

A reader accepts only the canonical form: after parsing it must produce exactly the same bytes
again. That rules out duplicate keys, other spacing and other key order. (Writers should not
compare the *compressed* bytes of two implementations: two correct compressors give different
bytes. Compare decoded payloads.)

## 5. Reading: the order of checks

The first failure decides the reason word. Nothing is unpacked until the tag has passed.

| Order | Check | Reason |
|---|---|---|
| 1 | text longer than base64 of 262144 bytes | `too-large` |
| 2 | not strict base64 | `not-a-block` |
| 3 | more than 262144 bytes | `too-large` |
| 4 | shorter than 58 bytes (26 header + 32 tag), or wrong magic, or version 0 | `not-a-block` |
| 5 | version above 1 | `newer-version` |
| 6 | key id this reader does not have | `unknown-key` |
| 7 | length field does not match the block | `not-a-block` |
| 8 | tag does not match | `bad-tag` |
| 9 | not a complete deflate stream, or bytes after its end | `bad-compression` |
| 10 | unpacks past 4 MiB | `too-large` |
| 11 | not valid UTF-8 JSON, breaks section 4, or not canonical | `bad-payload` |

On any refusal the caller treats the block as absent: the file is scanned again, and the old block
is left in the file.

## 6. The key

- The key is 32 bytes. It is **not in any public repository**. It is supplied when a product is
  built: the build reads the file named by the environment variable `MEEDYA_ANALYSIS_KEY_FILE`
  (32 raw bytes, or 64 hexadecimal characters). `MEEDYA_ANALYSIS_KEY_ID` (1 to 254, default 1)
  sets the key id.
- Without that variable the crate builds with the **public test key** (key id 255, the 32 ASCII
  bytes `MeedyaSuite-PUBLIC-TEST-KEY-0001`) when its `test-key` feature is on (the default), so
  tests run anywhere. A build made that way can be read and forged by anybody; `uses_test_key()`
  says so. Building with no key and no `test-key` feature is a build error.
- The build prints nothing about the key.
- **Rotation.** A new key gets a new key id. A reader that does not have the id answers
  `unknown-key`, the block is ignored, and the file is scanned again. Losing the key therefore
  costs a rescan, never data.

## 7. The helper program

Products that are not written in Rust call `meedya-analysis-block` (same crate, `src/bin/`), so
they use this same code:

| Command | stdin | stdout | Exit |
|---|---|---|---|
| `meedya-analysis-block encode` | a JSON payload (any key order or spacing; it is made canonical; a repeated object key is refused as `bad-payload`) | the base64 block and a newline | 0 |
| `meedya-analysis-block decode` | a base64 block (exactly one trailing newline, LF or CR LF, allowed; a lone CR is refused as `not-a-block`) | the canonical JSON payload and a newline | 0 |

A refusal prints only the reason word on stderr and exits with **3**. Wrong arguments print
`usage` and exit **2**. `no-random` (exit **4**, encode only) means the system gave no random
bytes. It makes no network calls and reads and writes no files.

## 8. Test vectors

`vectors.json` holds blocks made with the public test key. Each entry is `{name, block, expect}`
where `expect` is `"ok"` (with the expected `payload`) or a reason word; `block_repeat`
`[character, count, ending]` stands in for a very long text. They cover a valid block, a
changed tag, truncation, wrong magic, a newer version, an unknown key, bad base64, an oversize
block, a decompression bomb, damaged compression, and every kind of refused payload.
Regenerate with `python3 bindings/python/make_vectors.py`.

## Release builds and the test key

A release build (any Cargo profile other than `debug`) refuses to build without a usable `MEEDYA_ANALYSIS_KEY_FILE` (an unset or empty variable counts as missing). Set `MEEDYA_ANALYSIS_ALLOW_TEST_KEY=1` only for a throwaway build. Any build that does use the public test key prints a Cargo warning.
