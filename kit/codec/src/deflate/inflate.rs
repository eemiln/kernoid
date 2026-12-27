// SPDX-License-Identifier: MIT
//! Inflating (RFC 1951): stored, fixed and dynamic blocks of any writer. Its input may come from anyone: nothing is
//! kept or given beyond what the caller asks for, and code lengths that describe no prefix code are refused.

use std::io::{self, Read};

use super::{
    CODE_LENGTH_ORDER, DISTANCE_BASE, DISTANCE_EXTRA, LENGTH_BASE, LENGTH_EXTRA, WINDOW, canonical_codes,
    fixed_literal_lengths,
};

/// Why bytes are not a deflate stream, or one too large.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InflateError {
    /// Not a deflate stream, or not in the frame it should be in: what is wrong.
    #[error("not a deflate stream: {0}")]
    Invalid(&'static str),
    /// The stream inflates to more than the limit.
    #[error("inflates to more than the limit")]
    TooLarge,
}

use InflateError::Invalid;

/// Why inflating stopped: the stream, or the reader it comes from.
#[derive(Debug)]
pub(super) enum Stop {
    Inflate(InflateError),
    Io(io::Error),
}

impl From<InflateError> for Stop {
    fn from(error: InflateError) -> Self {
        Stop::Inflate(error)
    }
}

impl Stop {
    /// For input that is in memory, whose reader does not fail.
    pub(super) fn of_memory(self) -> InflateError {
        match self {
            Stop::Inflate(error) => error,
            Stop::Io(_) => Invalid("unexpected end"),
        }
    }
}

/// How much is read at once.
const INPUT: usize = 32 * 1024;

/// Input as bits, starting with the least significant one of each byte.
pub(super) struct Source<R> {
    reader: R,
    input: Vec<u8>,
    /// What of `input` is not in `buffer` yet: from, to.
    at: usize,
    end: usize,
    /// The next `count` bits. Above them there may be bits of the bytes that follow, which come again.
    buffer: u64,
    count: u32,
}

impl<R: Read> Source<R> {
    pub(super) fn new(reader: R) -> Self {
        Source { reader, input: Vec::new(), at: 0, end: 0, buffer: 0, count: 0 }
    }

    /// Reads on, if all of `input` is used; false at the end.
    fn more(&mut self) -> Result<bool, Stop> {
        if self.at == self.end {
            self.input.resize(INPUT, 0);
            (self.at, self.end) = (0, 0);
            self.end = loop {
                match self.reader.read(&mut self.input) {
                    Ok(length) => break length,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(Stop::Io(error)),
                }
            };
        }
        Ok(self.at < self.end)
    }

    /// At least 56 bits in `buffer`, or all there are.
    #[inline]
    fn fill(&mut self) -> Result<(), Stop> {
        if let Some(eight) = self.input[..self.end].get(self.at..).and_then(|rest| rest.first_chunk::<8>()) {
            self.buffer |= u64::from_le_bytes(*eight) << self.count;
            let taken = (63 - self.count) / 8;
            self.at += taken as usize;
            self.count += taken * 8;
            return Ok(());
        }
        self.fill_slowly()
    }

    #[cold]
    fn fill_slowly(&mut self) -> Result<(), Stop> {
        // The bits above `count` would mix with a byte read anew.
        self.buffer &= (1 << self.count) - 1;
        while self.count < 56 && self.more()? {
            self.buffer |= u64::from(self.input[self.at]) << self.count;
            self.at += 1;
            self.count += 8;
        }
        Ok(())
    }

    /// `count` bits (at most 16) of those in `buffer`.
    #[inline]
    fn take(&mut self, count: u8) -> Result<u32, InflateError> {
        let value = self.buffer as u32 & ((1 << count) - 1);
        self.skip(u32::from(count))?;
        Ok(value)
    }

    #[inline]
    fn skip(&mut self, count: u32) -> Result<(), InflateError> {
        self.count = self.count.checked_sub(count).ok_or(Invalid("unexpected end"))?;
        self.buffer >>= count;
        Ok(())
    }

    /// `count` bits, at most 16.
    fn bits(&mut self, count: u8) -> Result<u32, Stop> {
        if self.count < u32::from(count) {
            self.fill()?;
        }
        Ok(self.take(count)?)
    }

    /// Leaves out what is left of the byte.
    fn align(&mut self) {
        self.buffer >>= self.count % 8;
        self.count -= self.count % 8;
    }

    /// The next bytes, from the start of one on.
    pub(super) fn bytes<const N: usize>(&mut self) -> Result<[u8; N], Stop> {
        self.align();
        let mut bytes = [0; N];
        for byte in &mut bytes {
            *byte = self.bits(8)? as u8;
        }
        Ok(bytes)
    }

    /// Whether nothing follows.
    pub(super) fn is_empty(&mut self) -> Result<bool, Stop> {
        self.align();
        Ok(self.count == 0 && !self.more()?)
    }

    /// Up to `length` whole bytes as they are, onto `out`; how many.
    fn copy(&mut self, length: usize, out: &mut Vec<u8>) -> Result<usize, Stop> {
        if self.count > 0 {
            let [byte] = self.bytes()?;
            out.push(byte);
            return Ok(1);
        }
        self.buffer = 0;
        if !self.more()? {
            return Err(Invalid("short stored block").into());
        }
        let length = length.min(self.end - self.at);
        out.extend_from_slice(&self.input[self.at..self.at + length]);
        self.at += length;
        Ok(length)
    }
}

/// Codes up to this length are found in a table at once.
const TABLE_BITS: u32 = 10;

struct Huffman {
    /// By the next bits: the symbol · 16 + the length of its code; 0 for a longer code, or none.
    table: [u16; 1 << TABLE_BITS],
    /// How many codes have which length.
    count: [u16; 16],
    /// The symbols in the order of their codes.
    symbols: [u16; 288],
}

impl Huffman {
    /// The code of `lengths`, refused if they over-subscribe the code space (more codes of a length than fit, which
    /// RFC 1951, 3.2.2 cannot assign). An incomplete code is taken; a code it lacks is an error when read.
    fn new(lengths: &[u8]) -> Result<Self, InflateError> {
        let mut count = [0u16; 16];
        for &length in lengths {
            *count.get_mut(length as usize).ok_or(Invalid("a code length beyond 15"))? += 1;
        }
        count[0] = 0;
        let mut room = 1i32;
        for &codes in &count[1..] {
            room = room * 2 - i32::from(codes);
            if room < 0 {
                return Err(Invalid("over-subscribed code lengths"));
            }
        }
        let mut next = [0u16; 16];
        for length in 1..16 {
            next[length] = next[length - 1] + count[length - 1];
        }
        let mut table = [0; 1 << TABLE_BITS];
        let mut symbols = [0; 288];
        for (symbol, (&length, code)) in lengths.iter().zip(canonical_codes(lengths)).enumerate() {
            if length == 0 {
                continue;
            }
            symbols[next[length as usize] as usize] = symbol as u16;
            next[length as usize] += 1;
            if u32::from(length) <= TABLE_BITS {
                // A code comes with its most significant bit first.
                let first = (code.reverse_bits() >> (16 - length)) as usize;
                for entry in table[first..].iter_mut().step_by(1 << length) {
                    *entry = (symbol as u16) << 4 | u16::from(length);
                }
            }
        }
        Ok(Huffman { table, count, symbols })
    }

    /// The next symbol, its code among the bits `source` holds.
    #[inline]
    fn decode<R: Read>(&self, source: &mut Source<R>) -> Result<u16, InflateError> {
        let entry = self.table[source.buffer as usize % (1 << TABLE_BITS)];
        if entry == 0 {
            return self.decode_long(source);
        }
        source.skip(u32::from(entry & 15))?;
        Ok(entry >> 4)
    }

    /// Bit by bit: of each length, the codes follow one another.
    #[cold]
    fn decode_long<R: Read>(&self, source: &mut Source<R>) -> Result<u16, InflateError> {
        let (mut code, mut first, mut index) = (0u32, 0u32, 0u32);
        for length in 1..16 {
            code |= (source.buffer >> (length - 1)) as u32 & 1;
            let count = u32::from(self.count[length]);
            if code < first + count {
                source.skip(length as u32)?;
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(Invalid(if source.count < 15 { "unexpected end" } else { "no such code" }))
    }
}

/// The codes of a block: literals and lengths, distances.
struct Codes {
    literals: Huffman,
    distances: Huffman,
    /// The fixed codes (3.2.6), which need not be made again for the next block.
    fixed: bool,
}

/// Where in a stream an [`Inflate`] is.
enum State {
    /// Before a block.
    Block,
    /// Within a stored block: how many bytes are left.
    Stored(usize),
    /// Within a block in Huffman codes.
    Codes,
    Done,
}

/// Inflates step by step onto a `Vec` that holds the window.
struct Inflate {
    state: State,
    last: bool,
    codes: Option<Box<Codes>>,
}

impl Inflate {
    fn new() -> Self {
        Inflate { state: State::Block, last: false, codes: None }
    }

    /// Goes on until `out` holds at least `enough` bytes – at most 32 KiB more – or the stream ends. The end of `out` is the
    /// window: it has to hold the last 32 KiB of what was inflated.
    fn run<R: Read>(&mut self, source: &mut Source<R>, out: &mut Vec<u8>, enough: usize) -> Result<(), Stop> {
        while out.len() < enough {
            match self.state {
                State::Done => break,
                State::Block => self.block(source)?,
                State::Stored(left) => {
                    let left = left - source.copy(left, out)?;
                    self.state = if left > 0 { State::Stored(left) } else { self.after_block() };
                }
                State::Codes => {
                    let Some(codes) = &self.codes else { return Err(Invalid("no codes").into()) };
                    if codes.run(source, out, enough)? {
                        self.state = self.after_block();
                    }
                }
            }
        }
        Ok(())
    }

    fn after_block(&self) -> State {
        if self.last { State::Done } else { State::Block }
    }

    /// Reads the start of a block.
    fn block<R: Read>(&mut self, source: &mut Source<R>) -> Result<(), Stop> {
        self.last = source.bits(1)? == 1;
        self.state = match source.bits(2)? {
            0 => {
                let [a, b, c, d] = source.bytes()?;
                let length = u16::from_le_bytes([a, b]);
                if length != !u16::from_le_bytes([c, d]) {
                    return Err(Invalid("LEN and NLEN differ").into());
                }
                if length == 0 { self.after_block() } else { State::Stored(length as usize) }
            }
            1 => {
                if !self.codes.as_ref().is_some_and(|codes| codes.fixed) {
                    let literals = Huffman::new(&fixed_literal_lengths())?;
                    self.codes = Some(Box::new(Codes { literals, distances: Huffman::new(&[5; 30])?, fixed: true }));
                }
                State::Codes
            }
            2 => {
                self.codes = Some(Box::new(dynamic(source)?));
                State::Codes
            }
            _ => return Err(Invalid("reserved block type").into()),
        };
        Ok(())
    }
}

impl Codes {
    /// Inflates until the block ends (true) or `out` holds `enough`.
    fn run<R: Read>(&self, source: &mut Source<R>, out: &mut Vec<u8>, enough: usize) -> Result<bool, Stop> {
        while out.len() < enough {
            // At most 15 + 5 + 15 + 13 bits are read before the next fill.
            source.fill()?;
            let mut symbol = self.literals.decode(source)?;
            if symbol < 256 {
                out.push(symbol as u8);
                if source.count < 48 || out.len() >= enough {
                    continue;
                }
                symbol = self.literals.decode(source)?;
                if symbol < 256 {
                    out.push(symbol as u8);
                    continue;
                }
                if source.count < 33 {
                    source.fill()?;
                }
            }
            if symbol == 256 {
                return Ok(true);
            }
            let l = (symbol - 257) as usize;
            let length = *LENGTH_BASE.get(l).ok_or(Invalid("bad symbol"))? as usize;
            let length = length + source.take(LENGTH_EXTRA[l])? as usize;
            let d = self.distances.decode(source)? as usize;
            let distance = *DISTANCE_BASE.get(d).ok_or(Invalid("bad distance"))? as usize;
            let distance = distance + source.take(DISTANCE_EXTRA[d])? as usize;
            let from = out.len().checked_sub(distance).ok_or(Invalid("distance too far back"))?;
            if distance >= length {
                out.extend_from_within(from..from + length);
            } else if distance == 1 {
                out.resize(out.len() + length, out[from]);
            } else {
                // The copy reaches into itself: what is there already, again and again.
                let mut left = length;
                while left > 0 {
                    let piece = left.min(out.len() - from);
                    out.extend_from_within(from..from + piece);
                    left -= piece;
                }
            }
        }
        Ok(false)
    }
}

/// The codes a block brings along (3.2.7).
fn dynamic<R: Read>(source: &mut Source<R>) -> Result<Codes, Stop> {
    let literals = source.bits(5)? as usize + 257;
    let distances = source.bits(5)? as usize + 1;
    let code_lengths = source.bits(4)? as usize + 4;
    let mut lengths = [0u8; 19];
    for &index in &CODE_LENGTH_ORDER[..code_lengths] {
        lengths[index] = source.bits(3)? as u8;
    }
    let code = Huffman::new(&lengths)?;
    // A run is at most 138 long.
    let mut all = Vec::with_capacity(literals + distances + 138);
    while all.len() < literals + distances {
        source.fill()?;
        let (value, times) = match code.decode(source)? {
            symbol @ 0..=15 => (symbol as u8, 1),
            16 => (*all.last().ok_or(Invalid("repeat without a length"))?, 3 + source.take(2)?),
            17 => (0, 3 + source.take(3)?),
            _ => (0, 11 + source.take(7)?),
        };
        all.resize(all.len() + times as usize, value);
    }
    if all.len() > literals + distances {
        return Err(Invalid("code lengths beyond their count").into());
    }
    if literals > 286 || distances > 30 {
        return Err(Invalid("more codes than the alphabet has").into());
    }
    if all[256] == 0 {
        return Err(Invalid("no code for the end of a block").into());
    }
    let (literals, distances) = all.split_at(literals);
    Ok(Codes { literals: Huffman::new(literals)?, distances: Huffman::new(distances)?, fixed: false })
}

/// One stream of `source`, at most `limit` bytes of it, onto `out`, which is empty.
pub(super) fn stream<R: Read>(source: &mut Source<R>, out: &mut Vec<u8>, limit: usize) -> Result<(), Stop> {
    let mut inflate = Inflate::new();
    inflate.run(source, out, limit.saturating_add(1))?;
    if out.len() > limit {
        return Err(InflateError::TooLarge.into());
    }
    Ok(())
}

/// The inflated bytes of `data`, without a limit – only for input kernoid wrote itself.
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, InflateError> {
    inflate_at_most(data, usize::MAX)
}

/// The inflated bytes of `data`; [`InflateError::TooLarge`] once there would be more than `limit` of them. Bytes after
/// the last block are ignored, as a raw deflate stream has no length of its own.
pub fn inflate_at_most(data: &[u8], limit: usize) -> Result<Vec<u8>, InflateError> {
    let mut out = Vec::new();
    stream(&mut Source::new(data), &mut out, limit).map_err(Stop::of_memory)?;
    Ok(out)
}

/// Inflates a raw deflate stream as it is read, in less than 256 KiB of memory however large it is. It takes no limit: what
/// reads from it knows how much it wants ([`Read::take`]).
///
/// It ends with the stream's last block, but may have read further in its reader by then. A stream that is damaged or
/// cut short is an error of kind [`InvalidData`](io::ErrorKind::InvalidData) with the [`InflateError`] in it; what came
/// before is given first.
///
/// ```
/// use std::io::Read;
///
/// let stream = kernoid_codec::deflate::deflate(b"a file of any size");
/// let mut text = String::new();
/// kernoid_codec::deflate::Inflater::new(&stream[..]).read_to_string(&mut text)?;
/// assert_eq!(text, "a file of any size");
/// # std::io::Result::Ok(())
/// ```
pub struct Inflater<R> {
    source: Source<R>,
    inflate: Inflate,
    /// The window, then what is inflated but not given yet, from `given` on.
    out: Vec<u8>,
    given: usize,
    /// Why there is no more, once it is known; given after `out`.
    broken: Option<io::Error>,
}

impl<R> std::fmt::Debug for Inflater<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inflater").finish_non_exhaustive()
    }
}

/// How much an [`Inflater`] inflates at once.
const AT_ONCE: usize = 64 * 1024;

impl<R: Read> Inflater<R> {
    /// An inflater reading from `reader`, which needs no buffer of its own.
    pub fn new(reader: R) -> Self {
        Inflater { source: Source::new(reader), inflate: Inflate::new(), out: Vec::new(), given: 0, broken: None }
    }
}

impl<R: Read> Read for Inflater<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if self.given == self.out.len() && self.broken.is_none() {
            self.out.drain(..self.out.len().saturating_sub(WINDOW));
            self.given = self.out.len();
            self.broken = match self.inflate.run(&mut self.source, &mut self.out, self.given + AT_ONCE) {
                Ok(()) => None,
                Err(Stop::Inflate(error)) => Some(io::Error::new(io::ErrorKind::InvalidData, error)),
                Err(Stop::Io(error)) => Some(error),
            };
        }
        let length = buffer.len().min(self.out.len() - self.given);
        if length == 0
            && let Some(error) = &mut self.broken
        {
            // The same again for whoever goes on asking, but for what a reader's own error held.
            let again = match error.get_ref().and_then(|error| error.downcast_ref::<InflateError>()) {
                Some(invalid) => io::Error::new(error.kind(), invalid.clone()),
                None => io::Error::from(error.kind()),
            };
            return Err(std::mem::replace(error, again));
        }
        buffer[..length].copy_from_slice(&self.out[self.given..self.given + length]);
        self.given += length;
        Ok(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deflate::deflate;

    /// zlib (level 9, raw) of [`TEXT`]: one block with dynamic codes.
    const DYNAMIC: &str = "cd8ed956c24010447fa51577435c70c5150d02222ee0bee18469a165d2839399e0feed264ffe826f55e7d4bda702345047\
        c3205c0ce57c4390f2a026912d5981161c4b680d903a3d343ef4d3a526090ec3345114599084d0d44a2143a21932418c2649b519fa678a\
        058784164d119018a1c44364e9b8eb651d026191232d51291f82ff780a46467363e3139353d333b35ede9f9b5f582c2c2dafacaead1737\
        36b7b677764b7bfb41f9a052ad1dd68f1ac727a767cdd6f9c5e5d5f5cdedddfdc363fb49841d89cfdd1ebdf455c47af06a62eb92e1dbfb\
        c7e7d7f7cf2f";

    fn text() -> Vec<u8> {
        let mut text =
            b"Der Kern aus E-Mail, Identitaet und Speicher. kernoid uebernimmt die Rollen von Mailserver und \
            Identitaetsanbieter: eine Anwendung, ein Datenmodell. "
                .repeat(2);
        text.extend(32u8..127);
        text
    }

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        digits.chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
    }

    #[test]
    fn dynamic_blocks_of_zlib() {
        let stream = hex(DYNAMIC);
        assert_eq!((stream[0] >> 1) & 3, 2, "a dynamic block");
        assert_eq!(inflate(&stream).unwrap(), text());
        assert_eq!(inflate_at_most(&stream, text().len()).unwrap(), text());
        assert_eq!(inflate_at_most(&stream, text().len() - 1), Err(InflateError::TooLarge));
    }

    #[test]
    fn the_limit_holds_for_every_kind_of_block() {
        // A stored block of 5 bytes.
        let stored = [0x01, 0x05, 0x00, 0xfa, 0xff, b'h', b'e', b'l', b'l', b'o'];
        assert_eq!(inflate(&stored).unwrap(), b"hello");
        assert_eq!(inflate_at_most(&stored, 4), Err(InflateError::TooLarge));
        // A bomb: a megabyte of zeros in some hundred bytes, read with a small limit.
        let bomb = super::super::deflate(&vec![0u8; 1 << 20]);
        assert!(bomb.len() < 20_000);
        assert_eq!(inflate_at_most(&bomb, 1000), Err(InflateError::TooLarge));
    }

    #[test]
    fn what_is_no_deflate_stream_is_refused() {
        let invalid = |data: &[u8]| matches!(inflate(data), Err(InflateError::Invalid(_)));
        assert!(invalid(&[]), "empty");
        assert!(invalid(&[0x07]), "the reserved block type");
        assert!(invalid(&[0x01, 0x05, 0x00, 0xfa, 0xfe, 1, 2, 3, 4, 5]), "LEN and NLEN differ");
        assert!(invalid(&[0x01, 0x05, 0x00, 0xfa, 0xff, 1, 2]), "a short stored block");
        assert!(invalid(&[0x00, 0x00, 0x00, 0xff, 0xff]), "no last block");
        // A fixed block that copies from before its start: length 3 (code 257), distance 1, as the first symbol.
        let mut bits = Bits::default();
        bits.put(1, 1);
        bits.put(1, 2);
        bits.code(0b000_0001, 7);
        bits.code(0, 5);
        bits.code(0, 7);
        assert_eq!(inflate(&bits.bytes), Err(InflateError::Invalid("distance too far back")));
        let mut stream = hex(DYNAMIC);
        stream.truncate(stream.len() - 20);
        assert!(invalid(&stream), "cut short");
    }

    #[test]
    fn over_subscribed_codes_are_refused() {
        assert!(Huffman::new(&[1, 1, 1]).is_err());
        assert!(Huffman::new(&[2, 2, 2, 2, 2]).is_err());
        assert!(Huffman::new(&[1, 2, 2]).is_ok(), "complete");
        assert!(Huffman::new(&[1, 2]).is_ok(), "incomplete");
        assert!(Huffman::new(&[16]).is_err());
        // A dynamic block whose code-length code gives three symbols a length of 1.
        let mut bits = Bits::default();
        bits.put(1, 1); // last
        bits.put(2, 2); // dynamic
        bits.put(0, 5); // 257 literal/length codes
        bits.put(0, 5); // 1 distance code
        bits.put(0, 4); // 4 code length codes: 16, 17, 18, 0
        for _ in 0..3 {
            bits.put(1, 3);
        }
        bits.put(0, 3);
        assert!(matches!(inflate(&bits.bytes), Err(InflateError::Invalid("over-subscribed code lengths"))));
    }

    /// A reader that gives a few bytes at a time.
    struct Slow<'a>(&'a [u8], usize);

    impl Read for Slow<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let length = self.1.min(buffer.len()).min(self.0.len());
            buffer[..length].copy_from_slice(&self.0[..length]);
            self.0 = &self.0[length..];
            Ok(length)
        }
    }

    #[test]
    fn in_pieces_as_in_one_go() {
        // Text, noise and text again: blocks of every kind, matches across the pieces.
        let mut state = 7u32;
        let noise = std::iter::repeat_with(|| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        });
        let words = "Konto, Postfach, Kalender und Dateien. ".repeat(3000).into_bytes();
        let input: Vec<u8> = words.iter().copied().chain(noise.take(70_000)).chain(words.iter().copied()).collect();
        for stream in [deflate(&input), hex(DYNAMIC)] {
            let whole = inflate(&stream).unwrap();
            for (give, take) in [(1, 100_000), (7, 13), (4096, 1000), (usize::MAX, 300_000)] {
                let mut inflater = Inflater::new(Slow(&stream, give));
                let (mut out, mut piece) = (Vec::new(), vec![0; take]);
                loop {
                    let length = inflater.read(&mut piece).unwrap();
                    if length == 0 {
                        break;
                    }
                    out.extend_from_slice(&piece[..length]);
                }
                assert!(out == whole, "{give} in, {take} out");
                assert_eq!(inflater.read(&mut piece).unwrap(), 0, "and stays at the end");
            }
        }
    }

    #[test]
    fn an_inflater_keeps_no_more_than_it_needs() {
        let bomb = deflate(&vec![0u8; 64 << 20]);
        let mut inflater = Inflater::new(&bomb[..]);
        let mut piece = vec![0; 100_000];
        for _ in 0..200 {
            inflater.read_exact(&mut piece).unwrap();
            assert!(inflater.out.capacity() < 512 * 1024, "{}", inflater.out.capacity());
        }
    }

    #[test]
    fn an_inflater_says_what_is_wrong_and_goes_on_saying_it() {
        let mut stream = hex(DYNAMIC);
        stream.truncate(stream.len() - 20);
        let mut inflater = Inflater::new(&stream[..]);
        let mut out = Vec::new();
        for _ in 0..2 {
            let error = inflater.read_to_end(&mut out).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(error.to_string(), "not a deflate stream: unexpected end");
        }
        assert!(text().starts_with(&out) && !out.is_empty());
        // The reader's own errors come through as they are.
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::from(io::ErrorKind::ConnectionReset))
            }
        }
        let error = Inflater::new(Broken).read(&mut [0]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
    }

    #[test]
    fn codes_longer_than_the_table() {
        // Counts like Fibonacci's numbers give codes of up to 15 bits.
        let (mut input, mut a, mut b) = (Vec::new(), 1usize, 1usize);
        for byte in 0..22u8 {
            // Never the same byte twice in a row, so that nothing repeats for long.
            input.extend((0..a).flat_map(|n| [byte, 100 + (n * n % 97) as u8]));
            (a, b) = (b, a + b);
        }
        let mut order: Vec<usize> = (0..input.len()).collect();
        order.sort_by_key(|n| (*n as u32).wrapping_mul(2_654_435_761));
        let input: Vec<u8> = order.into_iter().map(|n| input[n]).collect();
        assert!(inflate(&deflate(&input)).unwrap() == input);
        let mut lengths: Vec<u8> = (1..=15).collect();
        lengths.push(15);
        let code = Huffman::new(&lengths).unwrap();
        for (symbol, (value, length)) in canonical_codes(&lengths).into_iter().zip(&lengths).enumerate() {
            let mut bits = Bits::default();
            bits.code(u32::from(value), u32::from(*length));
            let mut source = Source::new(&bits.bytes[..]);
            source.fill().unwrap();
            assert_eq!(code.decode(&mut source).unwrap() as usize, symbol);
            assert_eq!(source.count, bits.bytes.len() as u32 * 8 - u32::from(*length));
        }
    }

    #[derive(Default)]
    struct Bits {
        bytes: Vec<u8>,
        used: u32,
    }

    impl Bits {
        fn put(&mut self, value: u32, count: u32) {
            for i in 0..count {
                if self.used.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let last = self.bytes.last_mut().unwrap();
                *last |= (((value >> i) & 1) as u8) << (self.used % 8);
                self.used += 1;
            }
        }

        /// A Huffman code: its most significant bit first.
        fn code(&mut self, code: u32, length: u32) {
            for i in (0..length).rev() {
                self.put((code >> i) & 1, 1);
            }
        }
    }
}
