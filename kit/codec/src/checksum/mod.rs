// SPDX-License-Identifier: MIT
//! The checksums of the formats around deflate: [`crc32`] (ZIP, gzip, PNG) and [`adler32`] (zlib). They find damage,
//! not forgery.

pub mod crc32;

pub use crc32::{Crc32, crc32};

/// The Adler-32 of `bytes` (RFC 1950, 8.2).
pub fn adler32(bytes: &[u8]) -> u32 {
    const LANES: usize = 32;
    let (mut a, mut b) = (1u32, 0u32);
    // 5536: a multiple of 32 after which `b` still fits.
    for chunk in bytes.chunks(5536) {
        let (blocks, rest) = chunk.as_chunks::<LANES>();
        for block in blocks {
            // What `b` gains from a block: `a` once for each byte, and each byte once for itself and those after it.
            b += LANES as u32 * a;
            a += block.iter().map(|&byte| u32::from(byte)).sum::<u32>();
            b += (0..LANES).map(|n| (LANES - n) as u32 * u32::from(block[n])).sum::<u32>();
        }
        for &byte in rest {
            a += u32::from(byte);
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adler_32() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        let one_by_one = |bytes: &[u8]| {
            bytes
                .iter()
                .fold((1, 0), |(a, b), &byte| ((a + u32::from(byte)) % 65_521, (b + a + u32::from(byte)) % 65_521))
        };
        let bytes: Vec<u8> = (0..200u32).map(|n| (n * n * 31 + 7) as u8).collect();
        for length in 0..bytes.len() {
            let (a, b) = one_by_one(&bytes[..length]);
            assert_eq!(adler32(&bytes[..length]), b << 16 | a, "{length} bytes");
        }
        // Python's zlib.adler32 of a million bytes of 0xff.
        assert_eq!(adler32(&vec![0xff; 1_000_000]), 0x3843_E1BE);
    }
}
