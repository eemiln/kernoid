// SPDX-License-Identifier: MIT
//! zlib (RFC 1950): deflate between a header of two bytes and an Adler-32 – in PDF, PNG and token status lists.

use super::{
    InflateError,
    InflateError::Invalid,
    inflate::{Source, Stop, stream},
};
use crate::checksum::adler32;

/// `bytes` compressed in one go.
pub fn deflate(bytes: &[u8]) -> Vec<u8> {
    // CMF: deflate with a window of 32 KiB; FLG: the default level, and check bits that make the two a multiple of 31.
    let mut deflater = super::Deflater::new(vec![0x78, 0x9C]);
    let mut out = deflater.write_all(bytes).and_then(|()| deflater.finish()).unwrap_or_default();
    out.extend(adler32(bytes).to_be_bytes());
    out
}

/// The inflated bytes of `data`, a whole zlib stream and nothing after it; [`InflateError::TooLarge`] once there would
/// be more than `limit` of them. A stream that needs a preset dictionary is refused.
pub fn inflate_at_most(data: &[u8], limit: usize) -> Result<Vec<u8>, InflateError> {
    let mut source = Source::new(data);
    read(&mut source, limit).map_err(Stop::of_memory)
}

fn read(source: &mut Source<&[u8]>, limit: usize) -> Result<Vec<u8>, Stop> {
    let [cmf, flg] = source.bytes()?;
    if cmf & 0x0F != 8 || cmf >> 4 > 7 || !u16::from_be_bytes([cmf, flg]).is_multiple_of(31) {
        return Err(Invalid("no zlib header").into());
    }
    if flg & 0x20 != 0 {
        return Err(Invalid("a preset dictionary").into());
    }
    let mut out = Vec::new();
    stream(source, &mut out, limit)?;
    if u32::from_be_bytes(source.bytes()?) != adler32(&out) {
        return Err(Invalid("the Adler-32 does not match").into());
    }
    if !source.is_empty()? {
        return Err(Invalid("bytes after the zlib stream").into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Python's `zlib.compress(b"kernoid " * 4, level)`.
    const FAST: &[u8] = b"\x78\x01\xcb\x4e\x2d\xca\xcb\xcf\x4c\x51\xc8\xc6\x41\x03\x00\xcd\x90\x0c\x31";
    const BEST: &[u8] = b"\x78\xda\xcb\x4e\x2d\xca\xcb\xcf\x4c\x51\xc8\xc6\x41\x03\x00\xcd\x90\x0c\x31";
    /// The same with `zlib.compressobj(zdict=b"kernoid")`.
    const DICTIONARY: &[u8] = b"\x78\xbb\x0b\xc7\x02\xed\xcb\x86\x50\x0a\xb8\x68\x00\xcd\x90\x0c\x31";

    #[test]
    fn reads_what_zlib_writes() {
        let text = b"kernoid ".repeat(4);
        for stream in [FAST, BEST, &deflate(&text)] {
            assert_eq!(inflate_at_most(stream, 32).unwrap(), text);
            assert_eq!(inflate_at_most(stream, 31), Err(InflateError::TooLarge));
        }
        assert_eq!(inflate_at_most(DICTIONARY, 32), Err(Invalid("a preset dictionary")));
        assert_eq!(deflate(b""), [0x78, 0x9C, 3, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn refuses_what_is_damaged() {
        let stream = deflate(&b"kernoid ".repeat(40));
        for cut in 0..stream.len() {
            assert!(matches!(inflate_at_most(&stream[..cut], 1000), Err(Invalid(_))), "cut to {cut}");
        }
        for at in 0..stream.len() {
            // FLEVEL says nothing about the content; every other bit does, if only through a checksum.
            let mut damaged = stream.clone();
            damaged[at] ^= 0x10;
            assert!(inflate_at_most(&damaged, 1000).is_err(), "changed at {at}");
        }
        assert_eq!(inflate_at_most(&[&stream[..], b"x"].concat(), 1000), Err(Invalid("bytes after the zlib stream")));
        assert_eq!(inflate_at_most(b"<html>", 1000), Err(Invalid("no zlib header")));
        // A window of 64 KiB is none that RFC 1950 knows.
        assert_eq!(inflate_at_most(&[0x88, 0x1C], 1000), Err(Invalid("no zlib header")));
    }
}
