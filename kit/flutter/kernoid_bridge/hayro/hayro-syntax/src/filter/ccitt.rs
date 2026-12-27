use crate::budget;
use crate::object::Dict;
use crate::object::dict::keys::{
    BLACK_IS_1, COLUMNS, ENCODED_BYTE_ALIGN, END_OF_BLOCK, END_OF_LINE, K, ROWS,
};
use crate::object::stream::{FilterResult, ImageColorSpace, ImageData, ImageDecodeParams};
use alloc::borrow::Cow;
use alloc::vec;
use alloc::vec::Vec;
use hayro_ccitt::{DecodeSettings, Decoder, EncodingMode};

pub(crate) fn decode(
    data: &[u8],
    params: &Dict<'_>,
    image_params: &ImageDecodeParams,
) -> Option<FilterResult<'static>> {
    let columns = params.get::<usize>(COLUMNS).unwrap_or(1728) as u32;
    // The image height takes precedence over `Rows`.
    let rows = if image_params.height > 0 {
        image_params.height
    } else {
        params.get::<u32>(ROWS).unwrap_or(0)
    };
    let output_len = (columns as usize).checked_mul(rows as usize)?;
    if let Some(factor) = reduction(columns, rows, image_params) {
        return decode_reduced(data, params, factor, columns, rows);
    }
    // kernoid: within the budget; without a height the rows are only known in the end.
    let most_rows = if rows == 0 { 1 << 16 } else { rows as usize };
    if !budget::fits((columns as usize).saturating_mul(most_rows)) {
        return None;
    }

    let settings = settings(params, columns, rows);
    let white: u8 = if params.get::<bool>(BLACK_IS_1).unwrap_or(false) {
        0x00
    } else {
        0xFF
    };

    // Expand to 8 bpc unless indexed, for easier RGBA8 conversion.
    let (decoded, bpc, decoded_rows) = if image_params.is_indexed {
        struct BitPackDecoder {
            output: Vec<u8>,
            columns: u32,
            stride: usize,
            white: u8,
            last_byte_mask: u8,
            decoded_rows: u32,
        }

        impl Decoder for BitPackDecoder {
            fn push_row(&mut self, changes: &[u32]) {
                let start = self.decoded_rows as usize * self.stride;
                let end = start + self.stride;

                if self.output.len() < end {
                    self.output.resize(end, self.white);
                }

                let row = &mut self.output[start..end];

                // Rows are prefilled with white, so flipping a span makes it black.
                for (start, end) in black_spans(changes, self.columns) {
                    let (first, last) = (start / 8, (end - 1) / 8);
                    let first_mask = 0xFF_u8 >> (start % 8);
                    let last_mask = 0xFF_u8 << (7 - (end - 1) % 8);

                    if first == last {
                        row[first] ^= first_mask & last_mask;
                    } else {
                        row[first] ^= first_mask;
                        fill_short(&mut row[first + 1..last], !self.white);
                        row[last] ^= last_mask;
                    }
                }

                if let Some(last) = row.last_mut() {
                    *last &= self.last_byte_mask;
                }

                self.decoded_rows += 1;
            }
        }

        let stride = (columns as usize).div_ceil(8);
        let mut decoder = BitPackDecoder {
            output: vec![white; stride.checked_mul(rows as usize)?],
            columns,
            stride,
            white,
            last_byte_mask: 0xFF_u8 << ((8 - columns % 8) % 8),
            decoded_rows: 0,
        };
        let result = hayro_ccitt::decode(data, &mut decoder, &settings);

        // Lenient: return partial output if at least one row decoded (0001763.pdf).
        if result.is_err() && decoder.decoded_rows == 0 {
            return None;
        }

        decoder
            .output
            .truncate(decoder.decoded_rows as usize * stride);

        (decoder.output, 1, decoder.decoded_rows)
    } else {
        struct Luma8Decoder {
            output: Vec<u8>,
            columns: u32,
            white: u8,
            decoded_rows: u32,
        }

        impl Decoder for Luma8Decoder {
            fn push_row(&mut self, changes: &[u32]) {
                let start = self.decoded_rows as usize * self.columns as usize;
                let end = start + self.columns as usize;

                if self.output.len() < end {
                    self.output.resize(end, self.white);
                }

                let row = &mut self.output[start..end];

                for (start, end) in black_spans(changes, self.columns) {
                    fill_short(&mut row[start..end], !self.white);
                }

                self.decoded_rows += 1;
            }
        }

        let mut decoder = Luma8Decoder {
            output: vec![white; output_len],
            columns,
            white,
            decoded_rows: 0,
        };
        let result = hayro_ccitt::decode(data, &mut decoder, &settings);

        if result.is_err() && decoder.decoded_rows == 0 {
            return None;
        }

        if result.is_err() || rows == 0 {
            decoder
                .output
                .truncate(decoder.decoded_rows as usize * columns as usize);
        }

        (decoder.output, 8, decoder.decoded_rows)
    };

    Some(FilterResult {
        data: Cow::Owned(decoded),
        image_data: Some(ImageData {
            alpha: None,
            color_space: Some(ImageColorSpace::Gray),
            bits_per_component: bpc,
            width: columns,
            height: if rows == 0 { decoded_rows } else { rows },
        }),
    })
}

fn settings(params: &Dict<'_>, columns: u32, rows: u32) -> DecodeSettings {
    let k = params.get::<i32>(K).unwrap_or(0);

    DecodeSettings {
        columns,
        rows,
        end_of_block: params.get::<bool>(END_OF_BLOCK).unwrap_or(true),
        end_of_line: params.get::<bool>(END_OF_LINE).unwrap_or(false),
        rows_are_byte_aligned: params.get::<bool>(ENCODED_BYTE_ALIGN).unwrap_or(false),
        encoding: if k < 0 {
            EncodingMode::Group4
        } else if k == 0 {
            EncodingMode::Group3_1D
        } else {
            EncodingMode::Group3_2D
        },
        strict: false,
        cancel: Some(hayro_ccitt::CancelHandle::new(|| !budget::go_on())),
    }
}

/// kernoid: larger pictures than this many pixels are made smaller while they are read.
const REDUCE_FROM: u64 = 1 << 26;

/// kernoid: by how much a large picture can be reduced, as so many pixels are not asked for: a plan on A0 with 600 dpi
/// would take 560 MB as grey.
fn reduction(columns: u32, rows: u32, image_params: &ImageDecodeParams) -> Option<u32> {
    let (width, height) = image_params.target_dimension?;
    let large = u64::from(columns) * u64::from(rows) >= REDUCE_FROM;
    let factor = (columns / width.max(1)).min(rows / height.max(1)).min(255);
    (large && !image_params.is_indexed && factor >= 2).then_some(factor)
}

/// kernoid: decodes to the mean of squares of `factor` times `factor` pixels.
fn decode_reduced(
    data: &[u8],
    params: &Dict<'_>,
    factor: u32,
    columns: u32,
    rows: u32,
) -> Option<FilterResult<'static>> {
    struct Reducer {
        output: Vec<u8>,
        /// The black pixels of the squares that are not complete.
        black: Vec<u32>,
        columns: u32,
        factor: u32,
        rows: u32,
        black_is_1: bool,
    }

    impl Reducer {
        fn finish_squares(&mut self) {
            let area = self.factor * self.factor;
            for black in &mut self.black {
                let black = core::mem::take(black).min(area);
                let share = if self.black_is_1 { black } else { area - black };
                self.output.push((share * 255 / area) as u8);
            }
        }
    }

    impl Decoder for Reducer {
        fn push_row(&mut self, changes: &[u32]) {
            for (start, end) in black_spans(changes, self.columns) {
                let (mut start, end) = (start as u32, (end as u32).min(self.columns));
                while start < end {
                    let square = start / self.factor;
                    let until = ((square + 1) * self.factor).min(end);
                    self.black[square as usize] += until - start;
                    start = until;
                }
            }
            self.rows += 1;
            if self.rows.is_multiple_of(self.factor) {
                self.finish_squares();
            }
        }
    }

    // What is left over at the right and at the bottom is less than a pixel of the target.
    let (width, height) = (columns / factor, rows / factor);
    let len = width as usize * height as usize;
    if !budget::fits(len * 2) {
        return None;
    }
    let mut decoder = Reducer {
        output: Vec::with_capacity(len),
        black: vec![0; width as usize],
        columns: width * factor,
        factor,
        rows: 0,
        black_is_1: params.get::<bool>(BLACK_IS_1).unwrap_or(false),
    };
    let result = hayro_ccitt::decode(data, &mut decoder, &settings(params, columns, rows));
    if result.is_err() && decoder.rows == 0 {
        return None;
    }
    let white = if decoder.black_is_1 { 0 } else { 255 };
    decoder.output.resize(len, white);

    Some(FilterResult {
        data: Cow::Owned(decoder.output),
        image_data: Some(ImageData {
            alpha: None,
            color_space: Some(ImageColorSpace::Gray),
            bits_per_component: 8,
            width,
            height,
        }),
    })
}

fn black_spans(changes: &[u32], columns: u32) -> impl Iterator<Item = (usize, usize)> + '_ {
    changes.chunks(2).map(move |span| {
        let end = span.get(1).copied().unwrap_or(columns);
        (span[0] as usize, end as usize)
    })
}

#[inline(always)]
fn fill_short<T: Copy>(slice: &mut [T], value: T) {
    let len = slice.len();

    // Overlapping fixed-size stores beat `memset` for spans up to 32.
    match len {
        0 => {}
        1..4 => {
            slice[0] = value;
            slice[len / 2] = value;
            slice[len - 1] = value;
        }
        4..8 => {
            slice[..4].copy_from_slice(&[value; 4]);
            slice[len - 4..].copy_from_slice(&[value; 4]);
        }
        8..16 => {
            slice[..8].copy_from_slice(&[value; 8]);
            slice[len - 8..].copy_from_slice(&[value; 8]);
        }
        16..=32 => {
            slice[..16].copy_from_slice(&[value; 16]);
            slice[len - 16..].copy_from_slice(&[value; 16]);
        }
        _ => slice.fill(value),
    }
}

#[cfg(test)]
mod tests {
    use super::decode;
    use crate::object::FromBytes;
    use crate::object::dict::Dict;
    use crate::object::stream::ImageDecodeParams;

    #[test]
    fn issue1258() {
        let params = Dict::from_bytes(b"<< /K 0 /Columns 8 /Rows 1 >>").unwrap();

        let decoded = decode(&[0x35, 0x14], &params, &ImageDecodeParams::default()).unwrap();

        assert_eq!(decoded.data.as_ref(), &[0; 8]);
        assert_eq!(decoded.image_data.unwrap().height, 1);
    }

    #[test]
    fn unknown_rows() {
        let params = Dict::from_bytes(b"<< /K 0 /Columns 8 >>").unwrap();

        let decoded = decode(&[0x35, 0x14], &params, &ImageDecodeParams::default()).unwrap();
        assert_eq!(decoded.data.as_ref(), &[0; 8]);
        assert_eq!(decoded.image_data.unwrap().height, 1);

        let image_params = ImageDecodeParams {
            is_indexed: true,
            ..Default::default()
        };
        let decoded = decode(&[0x35, 0x14], &params, &image_params).unwrap();
        assert_eq!(decoded.data.as_ref(), &[0]);
        assert_eq!(decoded.image_data.unwrap().height, 1);
    }
}
