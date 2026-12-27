// SPDX-License-Identifier: MIT
//! Deflate (RFC 1951), kernoid's own – raw, for ZIP archives ([`zip`](crate::zip)) and SAML's HTTP-Redirect binding, and
//! in the frames around it: [`zlib`] (RFC 1950) and [`gzip`] (RFC 1952).
//!
//! | | in one go | in pieces |
//! |---|---|---|
//! | compressing | [`deflate`], [`zlib::deflate`], [`gzip::deflate`] | [`Deflater`] |
//! | inflating | [`inflate_at_most`], [`zlib::inflate_at_most`], [`gzip::inflate_at_most`] | [`Inflater`] |
//!
//! Compressing: LZ77 over a window of 32 KiB with hash chains, looking one byte ahead for a longer match, written block
//! by block in whatever is shortest: the block's own Huffman codes (3.2.7), the fixed ones (3.2.6) or as it is (3.2.4).
//!
//! Inflating takes blocks of any writer. Its input may come from anyone, and a few bytes can inflate to gigabytes: the
//! functions `…_at_most` take a limit, an [`Inflater`] gives only as much as it is asked for.

mod compress;
pub mod gzip;
mod inflate;
pub mod zlib;

pub use compress::{Deflater, deflate};
pub use inflate::{InflateError, Inflater, inflate, inflate_at_most};

/// The window: how far back a match may reach.
const WINDOW: usize = 32 * 1024;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;

/// The order in which a block with codes of its own gives the lengths of the code its code lengths are written in (3.2.7).
const CODE_LENGTH_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Base lengths of the length codes 257…285 (3.2.5) and their extra bits.
const LENGTH_BASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
/// Base distances of the distance codes 0…29 and their extra bits.
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// The codes of a canonical Huffman code from its code lengths (RFC 1951, 3.2.2); a length of 0 is no code.
pub(crate) fn canonical_codes(lengths: &[u8]) -> Vec<u16> {
    let max = lengths.iter().copied().max().unwrap_or(0) as usize;
    let mut count = vec![0u16; max + 1];
    for &length in lengths {
        count[length as usize] += 1;
    }
    count[0] = 0;
    let mut next = vec![0u16; max + 2];
    let mut code = 0u16;
    for bits in 1..=max {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&length| {
            if length == 0 {
                0
            } else {
                let code = next[length as usize];
                next[length as usize] += 1;
                code
            }
        })
        .collect()
}

/// The code lengths of the fixed literal/length code (3.2.6).
pub(crate) fn fixed_literal_lengths() -> [u8; 288] {
    let mut lengths = [0u8; 288];
    for (symbol, length) in lengths.iter_mut().enumerate() {
        *length = match symbol {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    lengths
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::{
        compress::{distance_code, length_code},
        *,
    };

    #[test]
    fn canonical_codes_as_in_rfc_1951() {
        // RFC 1951, 3.2.2: lengths (3, 3, 3, 3, 3, 2, 4, 4) for A…H give these codes.
        let codes = canonical_codes(&[3, 3, 3, 3, 3, 2, 4, 4]);
        assert_eq!(codes, [0b010, 0b011, 0b100, 0b101, 0b110, 0b00, 0b1110, 0b1111]);
        // 3.2.6: the fixed literal/length code.
        let fixed = canonical_codes(&fixed_literal_lengths());
        assert_eq!((fixed[0], fixed[143]), (0b0011_0000, 0b1011_1111));
        assert_eq!((fixed[144], fixed[255]), (0b1_1001_0000, 0b1_1111_1111));
        assert_eq!((fixed[256], fixed[279]), (0b000_0000, 0b001_0111));
        assert_eq!((fixed[280], fixed[287]), (0b1100_0000, 0b1100_0111));
    }

    #[test]
    fn length_and_distance_codes() {
        assert_eq!(length_code(3), (0, 0));
        assert_eq!(length_code(12), (8, 1));
        assert_eq!(length_code(257), (27, 30));
        assert_eq!(length_code(258), (28, 0));
        assert_eq!(distance_code(1), (0, 0));
        assert_eq!(distance_code(6), (4, 1));
        assert_eq!(distance_code(32768), (29, 8191));
    }

    /// A little random generator (xorshift), so that the tests need no dependency.
    fn noise(seed: u64, length: usize) -> Vec<u8> {
        let mut state = seed | 1;
        (0..length)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect()
    }

    #[test]
    fn round_trips() {
        let text = "Ein Konto, ein Postfach, ein Kalender. ".repeat(5000).into_bytes();
        let mut inputs = vec![Vec::new(), b"a".to_vec(), b"abcabcabcabcabc".to_vec(), text.clone()];
        for seed in 1..6 {
            inputs.push(noise(seed, 70_000 + seed as usize * 13));
        }
        // Random bytes from a small alphabet: many short matches across block borders.
        inputs.push(noise(9, 300_000).into_iter().map(|b| b'a' + b % 4).collect());
        for input in inputs {
            let compressed = deflate(&input);
            assert_eq!(inflate(&compressed).unwrap(), input, "length {}", input.len());
        }
        // Text shrinks; noise is stored and grows by a few bytes per block only.
        assert!(deflate(&text).len() < text.len() / 20);
        let random = noise(3, 200_000);
        assert!(deflate(&random).len() < random.len() + 100);
    }

    #[test]
    fn input_in_pieces_gives_the_same_stream() {
        let input = "Mail, Dateien, Termine – ".repeat(20_000).into_bytes();
        let mut deflater = Deflater::new(Vec::new());
        for piece in input.chunks(7_777) {
            deflater.write_all(piece).unwrap();
        }
        let pieces = deflater.finish().unwrap();
        assert_eq!(pieces, deflate(&input));
        assert_eq!(inflate(&pieces).unwrap(), input);
    }

    #[test]
    fn python_reads_it() {
        // zlib's inflate as a second reader, when Python is there.
        let Ok(python) = which("python3") else { return };
        let input = "kernoid erasable v1 ".repeat(3000).into_bytes();
        let mixed: Vec<u8> = input.iter().copied().chain(noise(4, 80_000)).collect();
        for data in [input, mixed] {
            let compressed = deflate(&data);
            let mut child = std::process::Command::new(&python)
                .args([
                    "-I",
                    "-c",
                    "import sys, zlib; sys.stdout.buffer.write(zlib.decompress(sys.stdin.buffer.read(), -15))",
                ])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            let writer = std::thread::spawn(move || stdin.write_all(&compressed));
            let output = child.wait_with_output().unwrap();
            writer.join().unwrap().unwrap();
            assert!(output.status.success());
            assert_eq!(output.stdout, data);
        }
    }

    fn which(program: &str) -> Result<std::path::PathBuf, ()> {
        let path = std::env::var_os("PATH").ok_or(())?;
        std::env::split_paths(&path).map(|dir| dir.join(program)).find(|candidate| candidate.is_file()).ok_or(())
    }
}
