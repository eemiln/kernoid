// SPDX-License-Identifier: MIT
//! Deflating (RFC 1951): LZ77 with hash chains and lazy matching, blocks with their own Huffman codes.

use std::io::{self, Write};

use super::{
    CODE_LENGTH_ORDER, DISTANCE_EXTRA, LENGTH_EXTRA, MAX_MATCH, MIN_MATCH, WINDOW, canonical_codes,
    fixed_literal_lengths,
};

/// How many earlier positions with the same hash are tried, and how many when the match at hand is good already.
const MAX_CHAIN: usize = 128;
const GOOD_CHAIN: usize = 32;
const GOOD_MATCH: usize = 8;
/// A match this long is taken without looking for a longer one one byte on.
const LAZY_MATCH: usize = 16;
/// A match this long ends the search.
const NICE_MATCH: usize = 128;
/// The shortest match costs more than three literals when it reaches further back than this.
const FAR: usize = 4096;
const HASH_BITS: u32 = 15;

/// A block ends after this many literals and matches, or this much input.
const BLOCK_TOKENS: usize = 32 * 1024;
const BLOCK_INPUT: usize = 128 * 1024;
/// How much input is taken in before it is compressed.
const TAKE: usize = 64 * 1024;
/// A position is compressed once this much is known after it, so that the output does not depend on how input arrives.
const AHEAD: usize = MAX_MATCH + 1 + MIN_MATCH;
/// The most bytes of a stored block.
const STORED: usize = 65_535;

/// Literal/length symbols in use (0…285), distance symbols (0…29), symbols of the code for code lengths.
const LITERALS: usize = 286;
const DISTANCES: usize = 30;
const CODE_LENGTHS: usize = 19;
const END_OF_BLOCK: usize = 256;

/// The symbol for a match's length (as an index from 257 on) and the value of its extra bits (3.2.5).
pub(super) fn length_code(length: u16) -> (usize, u16) {
    let length = length - MIN_MATCH as u16;
    match length {
        0..8 => (length as usize, 0),
        255 => (28, 0),
        _ => {
            // Four codes for each power of two, the two bits after the highest say which.
            let extra = length.ilog2() - 2;
            ((extra * 4) as usize + usize::from(length >> extra), length & ((1 << extra) - 1))
        }
    }
}

/// The symbol for a match's distance and the value of its extra bits (3.2.5).
pub(super) fn distance_code(distance: u16) -> (usize, u16) {
    let distance = distance - 1;
    match distance {
        0..4 => (distance as usize, 0),
        _ => {
            // Two codes for each power of two.
            let extra = distance.ilog2() - 1;
            ((extra * 2) as usize + usize::from(distance >> extra), distance & ((1 << extra) - 1))
        }
    }
}

/// `code` of `length` bits in reverse order: Huffman codes are packed starting with their most significant bit.
fn reverse(code: u16, length: u8) -> u16 {
    if length == 0 { 0 } else { code.reverse_bits() >> (16 - length) }
}

/// Symbol → (code reversed for writing least significant bit first, length).
fn codes(lengths: &[u8]) -> Vec<(u16, u8)> {
    canonical_codes(lengths).into_iter().zip(lengths).map(|(code, &length)| (reverse(code, length), length)).collect()
}

/// The lengths of a Huffman code for symbols that occur `counts` times, none longer than `limit` bits; 0 for symbols
/// that do not occur. At least two symbols get a code: some readers take no code of a single symbol.
fn code_lengths(counts: &[u32], limit: usize) -> Vec<u8> {
    let mut used: Vec<(u32, usize)> =
        counts.iter().enumerate().filter(|(_, count)| **count > 0).map(|(symbol, &count)| (count, symbol)).collect();
    let unused = counts.iter().enumerate().filter(|(_, count)| **count == 0).map(|(symbol, _)| (1, symbol));
    used.extend(unused.take(2usize.saturating_sub(used.len())));
    used.sort_unstable();
    let leaves = used.len();
    // Huffman's algorithm with two queues: the leaves in order, and the nodes, which come out in order.
    let mut weight: Vec<u64> = used.iter().map(|&(count, _)| u64::from(count)).collect();
    let mut parent = vec![0usize; 2 * leaves - 1];
    let (mut leaf, mut node) = (0, leaves);
    for new in leaves..2 * leaves - 1 {
        let mut sum = 0;
        for _ in 0..2 {
            let next =
                if leaf < leaves && (node >= new || weight[leaf] <= weight[node]) { &mut leaf } else { &mut node };
            sum += weight[*next];
            parent[*next] = new;
            *next += 1;
        }
        weight.push(sum);
    }
    // How many codes have which length.
    let mut depth = vec![0usize; 2 * leaves - 1];
    let mut count = vec![0usize; limit + 1];
    for n in (0..2 * leaves - 2).rev() {
        depth[n] = depth[parent[n]] + 1;
        if n < leaves {
            count[depth[n].min(limit)] += 1;
        }
    }
    // Codes cut to the limit take more room than there is: each step takes one of them, and gives a shorter code's place
    // to it and to that code, one bit longer.
    let mut room: usize = (1..=limit).map(|length| count[length] << (limit - length)).sum();
    while room > 1 << limit {
        count[limit] -= 1;
        if let Some(length) = (1..limit).rev().find(|&length| count[length] > 0) {
            count[length] -= 1;
            count[length + 1] += 2;
        }
        room -= 1;
    }
    let mut lengths = vec![0u8; counts.len()];
    let mut rarest = used.iter();
    for length in (1..=limit).rev() {
        for &(_, symbol) in rarest.by_ref().take(count[length]) {
            lengths[symbol] = length as u8;
        }
    }
    lengths
}

/// Bits packed into bytes starting with the least significant bit (3.1.1).
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    buffer: u64,
    count: u32,
}

impl Bits {
    /// At most 32 bits.
    #[inline]
    fn put(&mut self, value: u32, bits: u8) {
        self.buffer |= u64::from(value) << self.count;
        self.count += u32::from(bits);
        if self.count >= 32 {
            self.out.extend_from_slice(&(self.buffer as u32).to_le_bytes());
            self.buffer >>= 32;
            self.count -= 32;
        }
    }

    fn align(&mut self) {
        let bytes = self.count.div_ceil(8) as usize;
        self.out.extend_from_slice(&self.buffer.to_le_bytes()[..bytes]);
        self.buffer = 0;
        self.count = 0;
    }
}

/// A literal, or a match of length 3…258 and distance 1…32768, in one number.
#[derive(Debug, Clone, Copy)]
struct Token(u32);

impl Token {
    const MATCH: u32 = 1 << 31;

    fn literal(byte: u8) -> Self {
        Token(u32::from(byte))
    }

    fn found(length: usize, distance: usize) -> Self {
        Token(Self::MATCH | (length as u32) << 16 | (distance - 1) as u32)
    }

    /// The literal, or the length and distance.
    #[inline]
    fn read(self) -> Result<u8, (u16, u16)> {
        if self.0 & Self::MATCH == 0 {
            Ok(self.0 as u8)
        } else {
            Err(((self.0 >> 16) as u16 & 0x1FF, (self.0 as u16 & 0x7FFF) + 1))
        }
    }
}

/// The code lengths of a block, run together (3.2.7): (symbol, value of its extra bits, how many).
fn run_lengths(lengths: &[u8]) -> Vec<(u8, u8, u8)> {
    let mut out = Vec::new();
    for run in lengths.chunk_by(|a, b| a == b) {
        let (value, mut left) = (run[0], run.len());
        if value != 0 {
            out.push((value, 0, 0));
            left -= 1;
        }
        while left >= 3 {
            let (symbol, base, bits, most) = match (value, left) {
                (0, 11..) => (18, 11, 7, 138),
                (0, _) => (17, 3, 3, 10),
                _ => (16, 3, 2, 6),
            };
            let taken = left.min(most);
            out.push((symbol, (taken - base) as u8, bits));
            left -= taken;
        }
        out.extend(std::iter::repeat_n((value, 0, 0), left));
    }
    out
}

/// The Huffman codes a block is written in, and what stands before it.
struct Codes {
    literal: Vec<(u16, u8)>,
    distance: Vec<(u16, u8)>,
}

impl Codes {
    fn fixed() -> Self {
        Codes { literal: codes(&fixed_literal_lengths()), distance: codes(&[5; DISTANCES]) }
    }

    /// How many bits a block's symbols take in these codes, the extra bits left out.
    fn bits(&self, counts: &Counts) -> u64 {
        let sum = |counts: &[u32], codes: &[(u16, u8)]| -> u64 {
            counts.iter().zip(codes).map(|(&count, &(_, length))| u64::from(count) * u64::from(length)).sum()
        };
        sum(&counts.literal, &self.literal) + sum(&counts.distance, &self.distance)
    }
}

/// How often a block's symbols occur.
struct Counts {
    literal: [u32; LITERALS],
    distance: [u32; DISTANCES],
}

/// The start of a block with codes of its own: what gives the codes.
struct Header {
    literals: usize,
    distances: usize,
    code_lengths: usize,
    lengths: Vec<u8>,
    runs: Vec<(u8, u8, u8)>,
}

impl Header {
    fn new(literal: &[u8], distance: &[u8]) -> Self {
        let used = |lengths: &[u8], least: usize| {
            lengths.iter().rposition(|&length| length > 0).map_or(least, |last| (last + 1).max(least))
        };
        let (literals, distances) = (used(literal, 257), used(distance, 1));
        let runs = run_lengths(&[&literal[..literals], &distance[..distances]].concat());
        let mut counts = [0u32; CODE_LENGTHS];
        for &(symbol, _, _) in &runs {
            counts[symbol as usize] += 1;
        }
        let lengths = code_lengths(&counts, 7);
        let last = CODE_LENGTH_ORDER.iter().rposition(|&symbol| lengths[symbol] > 0).unwrap_or(0);
        Header { literals, distances, code_lengths: (last + 1).max(4), lengths, runs }
    }

    fn bits(&self) -> u64 {
        let runs: u64 =
            self.runs.iter().map(|&(symbol, _, extra)| u64::from(self.lengths[symbol as usize] + extra)).sum();
        5 + 5 + 4 + 3 * self.code_lengths as u64 + runs
    }

    fn write(&self, bits: &mut Bits) {
        bits.put((self.literals - 257) as u32, 5);
        bits.put((self.distances - 1) as u32, 5);
        bits.put((self.code_lengths - 4) as u32, 4);
        for &symbol in &CODE_LENGTH_ORDER[..self.code_lengths] {
            bits.put(u32::from(self.lengths[symbol]), 3);
        }
        let codes = codes(&self.lengths);
        for &(symbol, value, extra) in &self.runs {
            let (code, length) = codes[symbol as usize];
            bits.put(u32::from(code) | u32::from(value) << length, length + extra);
        }
    }
}

fn hash(bytes: &[u8]) -> usize {
    let value = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]);
    (value.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// How many bytes `a` and `b` share at their start.
#[inline]
fn shared(a: &[u8], b: &[u8]) -> usize {
    let (a_eights, a_rest) = a.as_chunks::<8>();
    let (b_eights, b_rest) = b.as_chunks::<8>();
    let mut length = 0;
    for (a, b) in a_eights.iter().zip(b_eights) {
        let differ = u64::from_le_bytes(*a) ^ u64::from_le_bytes(*b);
        if differ != 0 {
            return length + (differ.trailing_zeros() / 8) as usize;
        }
        length += 8;
    }
    length + a_rest.iter().zip(b_rest).take_while(|(a, b)| a == b).count()
}

/// Zeros that never lie on the stack.
fn zeros<const N: usize>() -> Box<[u32; N]> {
    vec![0; N].into_boxed_slice().try_into().expect("as many as asked for")
}

/// Earlier positions by the hash of the three bytes there. Positions are kept one higher; 0 is none.
struct Chains {
    head: Box<[u32; 1 << HASH_BITS]>,
    /// By position modulo the window: the position before with the same hash.
    previous: Box<[u32; WINDOW]>,
}

impl Chains {
    fn new() -> Self {
        Chains { head: zeros(), previous: zeros() }
    }

    /// Notes `position`; the position before it with the same hash.
    #[inline]
    fn insert(&mut self, data: &[u8], position: usize) -> u32 {
        let head = &mut self.head[hash(&data[position..position + MIN_MATCH])];
        let before = *head;
        self.previous[position % WINDOW] = before;
        *head = position as u32 + 1;
        before
    }

    /// The longest match for `position` among the positions from `candidate` on, if longer than `longest`: its length
    /// and distance.
    fn longest(&self, data: &[u8], position: usize, mut candidate: u32, longest: usize) -> Option<(usize, usize)> {
        let here = &data[position..data.len().min(position + MAX_MATCH)];
        let nice = here.len().min(NICE_MATCH);
        let (mut longest, mut found) = (longest.max(MIN_MATCH - 1), None);
        if here.len() <= longest {
            return None;
        }
        // The two bytes a longer match has to share.
        let last_two = |start: usize, longest: usize| data[start + longest - 1..].first_chunk::<2>();
        let mut last = last_two(position, longest);
        for _ in 0..if longest >= GOOD_MATCH { GOOD_CHAIN } else { MAX_CHAIN } {
            let Some(start) = (candidate as usize).checked_sub(1) else { break };
            let distance = position - start;
            if distance > WINDOW {
                break;
            }
            // Most candidates differ where the match would have to go on.
            if last_two(start, longest) == last {
                let length = shared(here, &data[start..start + here.len()]);
                if length > longest {
                    (longest, found) = (length, Some((length, distance)));
                    if length >= nice {
                        break;
                    }
                    last = last_two(position, longest);
                }
            }
            let before = self.previous[start % WINDOW];
            // A place written anew since: the chain has left the window.
            if before >= candidate {
                break;
            }
            candidate = before;
        }
        found.filter(|&(length, distance)| length > MIN_MATCH || distance <= FAR)
    }

    /// The input moves forward by `by` bytes, a multiple of the window.
    fn slide(&mut self, by: usize) {
        for position in self.head.iter_mut().chain(self.previous.iter_mut()) {
            *position = position.saturating_sub(by as u32);
        }
    }
}

/// A deflate stream written to `W` as input arrives; [`finish`](Deflater::finish) ends it.
pub struct Deflater<W: Write> {
    out: W,
    fixed: Codes,
    bits: Bits,
    chains: Chains,
    /// The window before the block, the block, and the input not yet compressed.
    data: Vec<u8>,
    /// Where the block starts in `data`, and what is compressed next.
    block: usize,
    position: usize,
    /// The match found at `position - 1`, if that byte is not written yet: length (0: none) and distance.
    waiting: Option<(usize, usize)>,
    tokens: Vec<Token>,
    counts: Counts,
    /// Bytes written to `out`.
    written: u64,
}

impl<W: Write> std::fmt::Debug for Deflater<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deflater").field("written", &self.written).finish_non_exhaustive()
    }
}

impl<W: Write> Deflater<W> {
    /// A deflater writing to `out`.
    pub fn new(out: W) -> Self {
        Deflater {
            out,
            fixed: Codes::fixed(),
            bits: Bits::default(),
            chains: Chains::new(),
            data: Vec::new(),
            block: 0,
            position: 0,
            waiting: None,
            tokens: Vec::new(),
            counts: Counts { literal: [0; LITERALS], distance: [0; DISTANCES] },
            written: 0,
        }
    }

    /// Bytes of compressed output so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    fn literal(&mut self, byte: u8) {
        self.tokens.push(Token::literal(byte));
        self.counts.literal[byte as usize] += 1;
    }

    fn found(&mut self, length: usize, distance: usize) {
        self.tokens.push(Token::found(length, distance));
        self.counts.literal[257 + length_code(length as u16).0] += 1;
        self.counts.distance[distance_code(distance as u16).0] += 1;
    }

    /// Compresses what has enough input after it – to the end, if there is no more to come.
    fn compress(&mut self, last: bool) -> io::Result<()> {
        loop {
            // A block written moves both.
            let (known, position) = (self.data.len(), self.position);
            if position >= known || (!last && position + AHEAD > known) {
                break;
            }
            let before = self.waiting.map_or(0, |(length, _)| length);
            let mut here = (0, 0);
            if position + MIN_MATCH <= known {
                let candidate = self.chains.insert(&self.data, position);
                if before < LAZY_MATCH {
                    here = self.chains.longest(&self.data, position, candidate, before).unwrap_or_default();
                }
            }
            match self.waiting {
                // The match one byte before is no shorter: it stands.
                Some((length, distance)) if length >= MIN_MATCH && here.0 <= length => {
                    self.found(length, distance);
                    let end = position - 1 + length;
                    for skipped in position + 1..end.min((known + 1).saturating_sub(MIN_MATCH)) {
                        self.chains.insert(&self.data, skipped);
                    }
                    self.waiting = None;
                    self.position = end;
                }
                waiting => {
                    if waiting.is_some() {
                        self.literal(self.data[position - 1]);
                    }
                    self.waiting = Some(here);
                    self.position += 1;
                }
            }
            // A block ends between two tokens; the byte that waits belongs to the next one.
            let end = self.position - usize::from(self.waiting.is_some());
            if self.tokens.len() >= BLOCK_TOKENS || end - self.block >= BLOCK_INPUT {
                self.write_block(end, false)?;
            }
        }
        if last {
            if self.waiting.take().is_some() {
                self.literal(self.data[self.position - 1]);
            }
            self.write_block(self.position, true)?;
        }
        Ok(())
    }

    /// Writes the input up to `end` as a block, in the shortest of the three ways.
    fn write_block(&mut self, end: usize, last: bool) -> io::Result<()> {
        self.counts.literal[END_OF_BLOCK] = 1;
        let literal = code_lengths(&self.counts.literal, 15);
        let distance = code_lengths(&self.counts.distance, 15);
        let header = Header::new(&literal, &distance);
        let own = Codes { literal: codes(&literal), distance: codes(&distance) };

        let extra = |counts: &[u32], bits: &[u8]| -> u64 {
            counts.iter().zip(bits).map(|(&count, &bits)| u64::from(count) * u64::from(bits)).sum()
        };
        let extra = extra(&self.counts.literal[257..], &LENGTH_EXTRA) + extra(&self.counts.distance, &DISTANCE_EXTRA);
        let own_bits = 3 + header.bits() + own.bits(&self.counts) + extra;
        let fixed_bits = 3 + self.fixed.bits(&self.counts) + extra;
        let input = &self.data[self.block..end];
        // A stored block: 3 bits, up to 7 of padding, LEN and NLEN, the bytes.
        let stored_bits = (3 + 7 + 32) * input.len().div_ceil(STORED).max(1) as u64 + 8 * input.len() as u64;

        let bits = &mut self.bits;
        bits.out.reserve(own_bits.min(fixed_bits).min(stored_bits) as usize / 8 + 16);
        if stored_bits < own_bits.min(fixed_bits) {
            let mut pieces = input.chunks(STORED).peekable();
            while let Some(piece) = pieces.next() {
                bits.put(u32::from(last && pieces.peek().is_none()), 3);
                bits.align();
                let length = piece.len() as u16;
                bits.out.extend_from_slice(&length.to_le_bytes());
                bits.out.extend_from_slice(&(!length).to_le_bytes());
                bits.out.extend_from_slice(piece);
            }
        } else {
            let codes = if fixed_bits <= own_bits {
                bits.put(u32::from(last) | 0b01 << 1, 3);
                &self.fixed
            } else {
                bits.put(u32::from(last) | 0b10 << 1, 3);
                header.write(bits);
                &own
            };
            for token in &self.tokens {
                match token.read() {
                    Ok(byte) => {
                        let (code, length) = codes.literal[byte as usize];
                        bits.put(u32::from(code), length);
                    }
                    Err((length, distance)) => {
                        // At most 15 + 5 bits, then 15 + 13.
                        let (symbol, extra) = length_code(length);
                        let (code, length) = codes.literal[257 + symbol];
                        bits.put(u32::from(code) | u32::from(extra) << length, length + LENGTH_EXTRA[symbol]);
                        let (symbol, extra) = distance_code(distance);
                        let (code, length) = codes.distance[symbol];
                        bits.put(u32::from(code) | u32::from(extra) << length, length + DISTANCE_EXTRA[symbol]);
                    }
                }
            }
            let (code, length) = codes.literal[END_OF_BLOCK];
            bits.put(u32::from(code), length);
        }
        if last {
            bits.align();
        }
        self.out.write_all(&bits.out)?;
        self.written += bits.out.len() as u64;
        bits.out.clear();
        self.tokens.clear();
        self.counts = Counts { literal: [0; LITERALS], distance: [0; DISTANCES] };
        self.block = end;
        // Keep the last window for matches to come.
        let gone = end.saturating_sub(WINDOW) / WINDOW * WINDOW;
        if gone >= 2 * WINDOW {
            self.data.drain(..gone);
            self.chains.slide(gone);
            self.block -= gone;
            self.position -= gone;
        }
        Ok(())
    }

    /// Compresses `bytes`; what they become is written block by block, as more input follows.
    pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        for piece in bytes.chunks(TAKE) {
            self.data.extend_from_slice(piece);
            self.compress(false)?;
        }
        Ok(())
    }

    /// Writes the last block and gives the writer back.
    pub fn finish(mut self) -> io::Result<W> {
        self.compress(true)?;
        Ok(self.out)
    }
}

#[cfg(feature = "zip")]
impl Deflater<Vec<u8>> {
    /// The output so far, taken out: for a writer that passes it on itself.
    pub(crate) fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }
}

/// `bytes` compressed in one go.
pub fn deflate(bytes: &[u8]) -> Vec<u8> {
    let mut deflater = Deflater::new(Vec::new());
    deflater.write_all(bytes).and_then(|()| deflater.finish()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The room codes of these lengths take, of 2^15: a whole code takes all of it.
    fn room(lengths: &[u8]) -> u32 {
        lengths.iter().filter(|&&length| length > 0).map(|&length| 1 << (15 - length)).sum()
    }

    #[test]
    fn huffman_codes_are_whole_and_within_their_limit() {
        // The counts of the classic example: the code of 45 is one bit long, those of 5 and 9 four.
        assert_eq!(code_lengths(&[45, 13, 12, 16, 9, 5], 15), [1, 3, 3, 3, 4, 4]);
        // Fibonacci's numbers make the longest codes there are.
        let mut fibonacci = vec![1u32, 1];
        while fibonacci.len() < 40 {
            fibonacci.push(fibonacci[fibonacci.len() - 1] + fibonacci[fibonacci.len() - 2]);
        }
        for limit in [7, 15] {
            let lengths = code_lengths(&fibonacci, limit);
            assert_eq!(*lengths.iter().max().unwrap() as usize, limit);
            assert_eq!(room(&lengths), 1 << 15, "limit {limit}");
            assert!(lengths.is_sorted_by(|a, b| a >= b), "the rarer, the longer: {lengths:?}");
        }
        // Two symbols at least.
        assert_eq!(code_lengths(&[0, 0, 7], 15), [1, 0, 1]);
        assert_eq!(code_lengths(&[3, 0, 0], 15), [1, 1, 0]);
        assert_eq!(code_lengths(&[0, 0, 0], 15), [1, 1, 0]);
    }

    #[test]
    fn code_lengths_run_together() {
        let mut lengths = vec![0u8; 140];
        lengths.extend([5; 8]);
        lengths.extend([0, 0, 7, 0, 0, 0]);
        assert_eq!(
            run_lengths(&lengths),
            [(18, 127, 7), (0, 0, 0), (0, 0, 0), (5, 0, 0), (16, 3, 2), (5, 0, 0)]
                .into_iter()
                .chain([(0, 0, 0), (0, 0, 0), (7, 0, 0), (17, 0, 3)])
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn every_length_and_distance_has_its_code() {
        use crate::deflate::{DISTANCE_BASE, LENGTH_BASE};
        for length in 3..=258u16 {
            let (code, extra) = length_code(length);
            assert_eq!(LENGTH_BASE[code] + extra, length);
            assert!(u32::from(extra) < 1 << LENGTH_EXTRA[code]);
        }
        for distance in 1..=32_768u16 {
            let (code, extra) = distance_code(distance);
            assert_eq!(DISTANCE_BASE[code] + extra, distance);
            assert!(u32::from(extra) < 1 << DISTANCE_EXTRA[code]);
        }
    }

    #[test]
    fn each_kind_of_block_where_it_is_shortest() {
        let kind = |bytes: &[u8]| (deflate(bytes)[0] >> 1) & 3;
        assert_eq!(kind(b"a"), 1, "fixed codes for a few bytes");
        assert_eq!(kind(&(0..=255).collect::<Vec<u8>>()), 0, "stored where nothing repeats");
        let digits: Vec<u8> = (0..5000u32).flat_map(|n| (n * n % 7919).to_string().into_bytes()).collect();
        assert_eq!(kind(&digits), 2, "codes of its own for digits");
        // As short as zlib's level 6 makes it (9639 of 19 246 bytes), or nearly.
        assert!(deflate(&digits).len() < digits.len() * 11 / 20);
    }
}
