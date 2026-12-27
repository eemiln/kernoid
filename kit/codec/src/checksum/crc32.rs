// SPDX-License-Identifier: MIT
//! CRC-32 as ZIP, gzip and PNG use it (ISO 3309, ITU-T V.42; the reflected polynomial 0xEDB88320), eight bytes at a
//! time from tables.

/// `TABLES[0]` is the CRC of one byte, `TABLES[n]` of that byte with `n` zero bytes after it.
const TABLES: [[u32; 256]; 8] = {
    let mut tables = [[0u32; 256]; 8];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        tables[0][n] = c;
        n += 1;
    }
    let mut zeros = 1;
    while zeros < 8 {
        let mut n = 0;
        while n < 256 {
            let c = tables[zeros - 1][n];
            tables[zeros][n] = tables[0][(c & 0xFF) as usize] ^ (c >> 8);
            n += 1;
        }
        zeros += 1;
    }
    tables
};

/// A running CRC-32.
#[derive(Debug, Clone, Copy)]
pub struct Crc32(u32);

impl Default for Crc32 {
    fn default() -> Self {
        Crc32(0xFFFF_FFFF)
    }
}

impl Crc32 {
    /// Takes `bytes` in.
    pub fn update(&mut self, bytes: &[u8]) {
        let mut c = self.0;
        let (eights, rest) = bytes.as_chunks::<8>();
        for eight in eights {
            let word = u64::from_le_bytes(*eight) ^ u64::from(c);
            let at = |byte: u32| ((word >> (8 * byte)) & 0xFF) as usize;
            c = TABLES[7][at(0)]
                ^ TABLES[6][at(1)]
                ^ TABLES[5][at(2)]
                ^ TABLES[4][at(3)]
                ^ TABLES[3][at(4)]
                ^ TABLES[2][at(5)]
                ^ TABLES[1][at(6)]
                ^ TABLES[0][at(7)];
        }
        for &byte in rest {
            c = TABLES[0][((c ^ u32::from(byte)) & 0xFF) as usize] ^ (c >> 8);
        }
        self.0 = c;
    }

    /// The CRC-32 of what was taken in so far.
    pub fn value(&self) -> u32 {
        self.0 ^ 0xFFFF_FFFF
    }
}

/// The CRC-32 of `bytes`.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::default();
    crc.update(bytes);
    crc.value()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_value() {
        // The check value of CRC-32 (the catalogue of parametrised CRC algorithms, "CRC-32/ISO-HDLC").
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
        let mut running = Crc32::default();
        running.update(b"1234");
        running.update(b"56789");
        assert_eq!(running.value(), 0xCBF4_3926);
    }

    #[test]
    fn eight_at_a_time_as_one_by_one() {
        let bytes: Vec<u8> = (0..200u32).map(|n| (n * n * 31 + 7) as u8).collect();
        for length in 0..bytes.len() {
            let mut slow = Crc32::default();
            for byte in &bytes[..length] {
                slow.update(&[*byte]);
            }
            assert_eq!(crc32(&bytes[..length]), slow.value(), "{length} bytes");
        }
    }
}
