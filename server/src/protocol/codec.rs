// SPDX-License-Identifier: MIT
//! Shared native/Worker exact-token framing and bounded streaming decoder.
use crate::{Error, Result};
use serde::de::DeserializeOwned;
use std::io::{Read, Write};
const BLOCK: usize = 64 * 1024;

/// Typed deserialization uses original tokens, so i64 never visits binary64
/// and duplicate known members stay visible to serde's struct reader.
pub fn json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::new("invalid_request"))?;
    if bytes.iter().find(|b|!b.is_ascii_whitespace())!=Some(&b'{') { return Err(Error::new("invalid_request")); }
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for byte in bytes {
        if quoted {
            if escaped { escaped=false; } else if *byte == b'\\' { escaped=true; } else if *byte == b'"' { quoted=false; }
        } else {
            match *byte {
                b'"' => quoted=true,
                b'[' | b'{' => { depth+=1; if depth>127 { return Err(Error::new("invalid_request")); } },
                b']' | b'}' => { depth=depth.checked_sub(1).ok_or(Error::new("invalid_request"))?; },
                _ => (),
            }
        }
    }
    meguri_model::json_text::parse(text).ok_or(Error::new("invalid_request"))?;
    serde_json::from_slice(bytes).map_err(|_|Error::new("invalid_request"))
}

/// Stream decoded bytes into a sink. Allocation is independent of any declared
/// zstd content size, and the decoder's window has a separate memory bound.
pub fn decode<R: Read, W: Write>(reader: R, sink: &mut W, limit: u64) -> Result<()> {
    decode_with_window(reader, sink, limit, 27)
}

/// Small payloads still need to accept streaming frames with unknown content
/// size: legitimate client compression levels can declare windows up to 8 MiB.
pub(crate) fn decode_small<R: Read, W: Write>(reader:R, sink:&mut W, limit:u64)->Result<()> {
    decode_with_window(reader, sink, limit, 23)
}

/// Hosts with a smaller memory budget select a bounded zstd window.
pub fn decode_with_window<R: Read, W: Write>(reader:R, sink:&mut W, limit:u64, window:u32)->Result<()> {
    let mut decoder = zstd::stream::read::Decoder::new(reader).map_err(|_| Error::new("invalid_request"))?;
    decoder.window_log_max(window).map_err(|_| Error::new("invalid_request"))?;
    let mut block = [0;BLOCK];
    let mut total = 0u64;
    loop {
        // At most the first excess byte is decoded; never write it to the sink.
        let max = ((limit-total).min(BLOCK as u64 - 1) + 1) as usize;
        let count = decoder.read(&mut block[..max]).map_err(|_|Error::new("invalid_request"))?;
        if count == 0 { break; }
        if count as u64 > limit-total { return Err(Error::new("request_too_large")); }
        sink.write_all(&block[..count])?;
        total += count as u64;
    }
    Ok(())
}
