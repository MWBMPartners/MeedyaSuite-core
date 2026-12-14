// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Small helper program so apps that are not written in Rust (MeedyaMuxer's
//! Python worker) use the same block code as everything else.
//!
//! ```text
//! meedya-analysis-block encode   JSON payload on stdin  -> base64 block on stdout
//! meedya-analysis-block decode   base64 block on stdin  -> canonical JSON on stdout
//! ```
//!
//! Exit 0 on success (one line on stdout, nothing on stderr). When the block or
//! payload is refused it exits with code 3 and writes only the reason word to
//! stderr (for example `bad-tag`). Wrong arguments give exit 2 and `usage`.
//! Exit 4 with `no-random` means the system gave no random bytes. No network,
//! no files, no other output.

use std::io::{Read, Write};
use std::process::ExitCode;

use meedya_analysis_block::{
    decode_block, encode_block, BlockError, MAX_BLOCK_BYTES, MAX_UNPACKED_BYTES,
};

fn fail(reason: &str, code: u8) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "{reason}");
    ExitCode::from(code)
}

fn refuse(e: BlockError) -> ExitCode {
    fail(e.reason(), if e == BlockError::NoRandom { 4 } else { 3 })
}

/// Reads stdin, giving up (as too large) past `limit` bytes.
fn read_stdin(limit: usize) -> Result<Vec<u8>, BlockError> {
    let mut buf = Vec::new();
    std::io::stdin()
        .lock()
        .take(limit as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| BlockError::NotABlock)?;
    if buf.len() > limit {
        return Err(BlockError::TooLarge);
    }
    Ok(buf)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mode] = args.as_slice() else {
        return fail("usage", 2);
    };
    match mode.as_str() {
        "encode" => {
            let input = match read_stdin(MAX_UNPACKED_BYTES) {
                Ok(b) => b,
                Err(e) => return refuse(e),
            };
            // Refuses a repeated object key instead of keeping the last one.
            let value = match meedya_analysis_block::parse_summary(&input) {
                Ok(v) => v,
                Err(e) => return refuse(e),
            };
            match encode_block(&value, None) {
                Ok(block) => {
                    let _ = writeln!(std::io::stdout(), "{block}");
                    ExitCode::SUCCESS
                }
                Err(e) => refuse(e),
            }
        }
        "decode" => {
            // Base64 text is a third bigger than the bytes it holds; allow that
            // plus one trailing newline.
            let input = match read_stdin(MAX_BLOCK_BYTES / 3 * 4 + 16) {
                Ok(b) => b,
                Err(e) => return refuse(e),
            };
            let Ok(text) = std::str::from_utf8(&input) else {
                return refuse(BlockError::NotABlock);
            };
            // Exactly one trailing LF or CR LF; a lone CR stays and is refused.
            let text = meedya_analysis_block::strip_trailing_newline(text);
            match decode_block(text) {
                Ok(v) => match meedya_analysis_block::canonical_payload(&v) {
                    Ok(json) => {
                        let mut out = std::io::stdout();
                        let _ = out.write_all(&json);
                        let _ = out.write_all(b"\n");
                        ExitCode::SUCCESS
                    }
                    Err(e) => refuse(e),
                },
                Err(e) => refuse(e),
            }
        }
        _ => fail("usage", 2),
    }
}
