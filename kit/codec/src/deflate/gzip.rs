// SPDX-License-Identifier: MIT
//! gzip (RFC 1952): deflate between a header that may name a file and a CRC-32 with the length – `.gz` files and HTTP's
//! `Content-Encoding: gzip`.

use super::{
    InflateError,
    InflateError::Invalid,
    inflate::{Source, Stop, stream},
};
use crate::checksum::{Crc32, crc32};

const MAGIC: [u8; 2] = [0x1F, 0x8B];
const DEFLATE: u8 = 8;
/// Bits of FLG: a CRC-16 of the header, extra fields, a file name, a comment. (The lowest, FTEXT, is a hint.)
const HEADER_CRC: u8 = 1 << 1;
const EXTRA: u8 = 1 << 2;
const NAME: u8 = 1 << 3;
const COMMENT: u8 = 1 << 4;
const RESERVED: u8 = 0xE0;

/// `bytes` compressed in one go, as one member without name or time.
pub fn deflate(bytes: &[u8]) -> Vec<u8> {
    // No flags, no time, no word on the level, an unknown system.
    let header = vec![MAGIC[0], MAGIC[1], DEFLATE, 0, 0, 0, 0, 0, 0, 0xFF];
    let mut deflater = super::Deflater::new(header);
    let mut out = deflater.write_all(bytes).and_then(|()| deflater.finish()).unwrap_or_default();
    out.extend(crc32(bytes).to_le_bytes());
    out.extend((bytes.len() as u32).to_le_bytes());
    out
}

/// The inflated bytes of `data`: of all its members, one after the other, and nothing else after them;
/// [`InflateError::TooLarge`] once there would be more than `limit` of them. Names, times and comments are read over.
pub fn inflate_at_most(data: &[u8], limit: usize) -> Result<Vec<u8>, InflateError> {
    let mut source = Source::new(data);
    read(&mut source, limit).map_err(Stop::of_memory)
}

fn read(source: &mut Source<&[u8]>, limit: usize) -> Result<Vec<u8>, Stop> {
    let mut all = Vec::new();
    loop {
        header(source)?;
        // A match reaches back into its own member only.
        let mut out = Vec::new();
        stream(source, &mut out, limit - all.len())?;
        if u32::from_le_bytes(source.bytes()?) != crc32(&out) {
            return Err(Invalid("the CRC-32 does not match").into());
        }
        if u32::from_le_bytes(source.bytes()?) != out.len() as u32 {
            return Err(Invalid("the length does not match").into());
        }
        if all.is_empty() {
            all = out;
        } else {
            all.extend(out);
        }
        if source.is_empty()? {
            return Ok(all);
        }
    }
}

/// Reads a member's header.
fn header(source: &mut Source<&[u8]>) -> Result<(), Stop> {
    let mut crc = Crc32::default();
    let mut bytes = |count: usize| -> Result<u8, Stop> {
        let mut last = 0;
        for _ in 0..count {
            [last] = source.bytes()?;
            crc.update(&[last]);
        }
        Ok(last)
    };
    if [bytes(1)?, bytes(1)?] != MAGIC {
        return Err(Invalid("no gzip header").into());
    }
    if bytes(1)? != DEFLATE {
        return Err(Invalid("a compression method other than deflate").into());
    }
    let flags = bytes(1)?;
    if flags & RESERVED != 0 {
        return Err(Invalid("reserved flags in the gzip header").into());
    }
    // MTIME, XFL, OS.
    bytes(6)?;
    if flags & EXTRA != 0 {
        let length = u16::from_le_bytes([bytes(1)?, bytes(1)?]);
        bytes(length.into())?;
    }
    for text in [NAME, COMMENT] {
        if flags & text != 0 {
            while bytes(1)? != 0 {}
        }
    }
    if flags & HEADER_CRC != 0 && u16::from_le_bytes(source.bytes()?) != crc.value() as u16 {
        return Err(Invalid("the header's CRC-16 does not match").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Python's `gzip.compress(b"kernoid " * 4, mtime=1)`.
    const PYTHON: &[u8] = b"\x1f\x8b\x08\x00\x01\x00\x00\x00\x00\xff\xcb\x4e\x2d\xca\xcb\xcf\x4c\x51\xc8\xc6\x41\x03\x00\x3b\x72\xa6\x6d\x20\x00\x00\x00";

    /// A header with every field, its CRC-16 right.
    fn every_field() -> Vec<u8> {
        let mut header = vec![0x1F, 0x8B, 8, 0b1_1111, 1, 2, 3, 4, 0, 3];
        header.extend([4, 0, b'A', b'p', 0, 0]);
        header.extend(b"file.txt\0a comment\0");
        header.extend((crc32(&header) as u16).to_le_bytes());
        header
    }

    #[test]
    fn reads_what_others_write() {
        let text = b"kernoid ".repeat(4);
        let own = deflate(&text);
        let full = [&every_field()[..], &own[10..]].concat();
        for stream in [PYTHON, &own, &full] {
            assert_eq!(inflate_at_most(stream, 32).unwrap(), text);
            assert_eq!(inflate_at_most(stream, 31), Err(InflateError::TooLarge));
        }
        // Members one after the other are one file; the limit is for all of them.
        let two = [PYTHON, &full].concat();
        assert_eq!(inflate_at_most(&two, 64).unwrap(), text.repeat(2));
        assert_eq!(inflate_at_most(&two, 63), Err(InflateError::TooLarge));
        assert_eq!(inflate_at_most(&deflate(b""), 0).unwrap(), b"");
    }

    #[test]
    fn refuses_what_is_damaged() {
        let stream = [&every_field()[..], &deflate(&b"kernoid ".repeat(40))[10..]].concat();
        for cut in 0..stream.len() {
            assert!(matches!(inflate_at_most(&stream[..cut], 1000), Err(Invalid(_))), "cut to {cut}");
        }
        for at in 0..stream.len() {
            let mut damaged = stream.clone();
            damaged[at] ^= 0x10;
            assert!(inflate_at_most(&damaged, 1000).is_err(), "changed at {at}");
        }
        assert_eq!(inflate_at_most(&[&stream[..], b"\0\0"].concat(), 1000), Err(Invalid("no gzip header")));
        assert_eq!(inflate_at_most(b"", 1000), Err(Invalid("unexpected end")));
        assert_eq!(inflate_at_most(b"\x1f\x8b\x08\x20", 1000), Err(Invalid("reserved flags in the gzip header")));
        assert_eq!(inflate_at_most(b"PK\x03\x04", 1000), Err(Invalid("no gzip header")));
    }
}
