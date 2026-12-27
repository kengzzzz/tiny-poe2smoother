//! Interface textures are a BC7 `.dds` plus a `.dds.header` that holds its last mips as RGBA.

const DDS_HEADER_LEN: usize = 128;
const PREVIEW_AT: usize = 28;
const DX10_DDS_HEADER_LEN: usize = 148;
const DXGI_BC7: [u32; 2] = [98, 99];
const RGBA_MASKS: [u32; 4] = [0xff, 0xff00, 0xff_0000, 0xff00_0000];
// BC7 mode 6 with every endpoint, p-bit and index at zero decodes to transparent black.
pub(super) const TRANSPARENT_BC7_BLOCK: [u8; 16] =
    [0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const BC7_WEIGHTS: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

type Pixel = [u8; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Mips {
    pub width: u32,
    pub height: u32,
    pub count: u32,
}

impl Mips {
    fn sizes(self) -> impl Iterator<Item = (u32, u32)> {
        (0..self.count)
            .map(move |level| ((self.width >> level).max(1), (self.height >> level).max(1)))
    }
}

/// The mip levels of a `.dds`, or what is wrong with it.
pub(super) fn check_texture(bytes: &[u8]) -> Result<Mips, &'static str> {
    let Some((header, blocks)) = bytes.split_at_checked(DX10_DDS_HEADER_LEN) else {
        return Err("is not a DDS texture");
    };
    let field = |at| le_u32(header, at);
    if &header[..4] != b"DDS " || field(4) != 124 {
        return Err("is not a DDS texture");
    }
    if &header[84..88] != b"DX10"
        || !DXGI_BC7.contains(&field(128))
        || field(132) != 3
        || field(140) != 1
    {
        return Err("is not a BC7 texture");
    }
    let mips = Mips {
        width: field(16),
        height: field(12),
        count: field(28),
    };
    if blocks.len() % 16 != 0 || bc7_len(mips) != Some(blocks.len()) {
        return Err("does not hold the mip levels its header lists");
    }
    Ok(mips)
}

/// The mip levels a `.dds.header` holds, or what is wrong with it.
pub(super) fn check_preview(bytes: &[u8]) -> Result<Mips, &'static str> {
    const NOT_BC7: &str = "no longer describes a BC7 texture";
    let Some((header, pixels)) = bytes.split_at_checked(PREVIEW_AT + DDS_HEADER_LEN) else {
        return Err(NOT_BC7);
    };
    let field = |at| le_u32(header, at);
    // The game's prefix: version, width, height, mips, format code, preview length, .dds length.
    let version = field(0);
    let texture = Mips {
        width: field(4),
        height: field(8),
        count: field(12),
    };
    let (preview_len, dds_len) = (field(20) as usize, field(24) as usize);
    let describes_texture = version == 3
        && preview_len == bytes.len() - PREVIEW_AT
        && bc7_len(texture)
            .and_then(|len| len.checked_add(DX10_DDS_HEADER_LEN))
            .is_some_and(|len| len == dds_len);
    if !describes_texture {
        return Err(NOT_BC7);
    }
    let field = |at| field(PREVIEW_AT + at);
    let preview = Mips {
        width: field(16),
        height: field(12),
        count: field(28),
    };
    let is_rgba = &header[PREVIEW_AT..PREVIEW_AT + 4] == b"DDS "
        && field(4) == 124
        && preview.width.checked_mul(4) == Some(field(20))
        && field(76) == 32
        && field(80) == 0x41
        && field(84) == 0
        && field(88) == 32
        && (0..4).all(|mask| field(92 + 4 * mask) == RGBA_MASKS[mask]);
    let is_last_mips = texture
        .count
        .checked_sub(preview.count)
        .is_some_and(|skipped| {
            let level = |size: u32| size.checked_shr(skipped).unwrap_or(0).max(1);
            level(texture.width) == preview.width && level(texture.height) == preview.height
        });
    if !is_rgba || !is_last_mips || rgba_len(preview) != Some(pixels.len()) {
        return Err("no longer holds an uncompressed preview of the texture");
    }
    Ok(preview)
}

pub(super) fn blank_texture(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    check_texture(bytes)?;
    let mut out = bytes.to_vec();
    out[DX10_DDS_HEADER_LEN..]
        .as_chunks_mut::<16>()
        .0
        .fill(TRANSPARENT_BC7_BLOCK);
    Ok(out)
}

pub(super) fn blank_preview(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    check_preview(bytes)?;
    let mut out = bytes.to_vec();
    out[PREVIEW_AT + DDS_HEADER_LEN..].fill(0);
    Ok(out)
}

pub(super) fn repaint_texture(bytes: &[u8], picture: &Picture) -> Result<Vec<u8>, &'static str> {
    let mips = check_texture(bytes)?;
    let mut out = bytes[..DX10_DDS_HEADER_LEN].to_vec();
    out.reserve(bytes.len() - DX10_DDS_HEADER_LEN);
    let mut level = Vec::new();
    for (width, height) in mips.sizes() {
        picture.scaled(width, height, &mut level);
        for top in (0..height).step_by(4) {
            for left in (0..width).step_by(4) {
                let block = std::array::from_fn(|at| {
                    let x = (left + at as u32 % 4).min(width - 1);
                    let y = (top + at as u32 / 4).min(height - 1);
                    level[(y * width + x) as usize]
                });
                out.extend_from_slice(&bc7_block(&block));
            }
        }
    }
    Ok(out)
}

pub(super) fn repaint_preview(bytes: &[u8], picture: &Picture) -> Result<Vec<u8>, &'static str> {
    let mips = check_preview(bytes)?;
    let mut out = bytes[..PREVIEW_AT + DDS_HEADER_LEN].to_vec();
    out.reserve(bytes.len() - out.len());
    let mut level = Vec::new();
    for (width, height) in mips.sizes() {
        picture.scaled(width, height, &mut level);
        out.extend_from_slice(level.as_flattened());
    }
    Ok(out)
}

/// A square picture in premultiplied RGBA, which interface textures use.
pub(super) struct Picture {
    size: u32,
    pixels: Vec<Pixel>,
}

impl Picture {
    /// `paint` takes a position in pixels and is sampled 4x4 times per pixel.
    #[expect(clippy::cast_sign_loss)]
    pub(super) fn paint(size: u32, paint: impl Fn(f32, f32) -> [f32; 4]) -> Self {
        const SAMPLES: u32 = 4;
        let step = 1.0 / SAMPLES as f32;
        let mut pixels = Vec::with_capacity((size * size) as usize);
        for y in 0..size {
            for x in 0..size {
                let mut sum = [0.0; 4];
                for sample in 0..SAMPLES * SAMPLES {
                    let color = paint(
                        x as f32 + ((sample % SAMPLES) as f32 + 0.5) * step,
                        y as f32 + ((sample / SAMPLES) as f32 + 0.5) * step,
                    );
                    for (sum, channel) in sum.iter_mut().zip(color) {
                        *sum += channel;
                    }
                }
                pixels.push(sum.map(|sum| (sum * step * step * 255.0).round() as u8));
            }
        }
        Self { size, pixels }
    }

    #[cfg(test)]
    pub(super) fn pixel(&self, x: u32, y: u32) -> Pixel {
        self.pixels[(y * self.size + x) as usize]
    }

    fn scaled(&self, width: u32, height: u32, out: &mut Vec<Pixel>) {
        let span = |at: u32, len: u32| {
            let start = at * self.size / len;
            start..((at + 1) * self.size / len).max(start + 1)
        };
        out.clear();
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0; 4];
                let mut count = 0;
                for from_y in span(y, height) {
                    for from_x in span(x, width) {
                        let pixel = self.pixels[(from_y * self.size + from_x) as usize];
                        for (sum, channel) in sum.iter_mut().zip(pixel) {
                            *sum += u32::from(channel);
                        }
                        count += 1;
                    }
                }
                out.push(sum.map(|sum| ((sum + count / 2) / count) as u8));
            }
        }
    }
}

/// Mode 6 only: one color line with alpha and 16 steps, which suits flat shapes and glows.
fn bc7_block(pixels: &[Pixel; 16]) -> [u8; 16] {
    /// Far below what shows, so only blocks with three unrelated colors search every line.
    const GOOD_ENOUGH: i32 = 1500;
    let pairs = || {
        pixels
            .iter()
            .enumerate()
            .flat_map(|(at, first)| pixels[at..].iter().map(move |second| (*first, *second)))
    };
    let widest = pairs()
        .max_by_key(|(first, second)| distance(*first, *second))
        .unwrap_or((pixels[0], pixels[0]));
    let mut line = Bc7Line::new(pixels, widest);
    if line.error > GOOD_ENOUGH {
        for ends in pairs() {
            let other = Bc7Line::new(pixels, ends);
            if other.error < line.error {
                line = other;
            }
        }
    }
    line.encode()
}

struct Bc7Line {
    low: Pixel,
    high: Pixel,
    indices: [u8; 16],
    error: i32,
}

impl Bc7Line {
    fn new(pixels: &[Pixel; 16], (low, high): (Pixel, Pixel)) -> Self {
        let (low, high) = (bc7_endpoint(low), bc7_endpoint(high));
        let steps = bc7_steps(low, high);
        let mut error = 0;
        let indices = pixels.map(|pixel| {
            let (index, distance) = (0..16u8)
                .map(|index| (index, distance(pixel, steps[usize::from(index)])))
                .min_by_key(|&(_, distance)| distance)
                .unwrap_or((0, 0));
            error += distance;
            index
        });
        Self {
            low,
            high,
            indices,
            error,
        }
    }

    fn encode(mut self) -> [u8; 16] {
        // The first index is stored without its top bit. The steps are symmetric, so turning
        // the line around keeps every color.
        if self.indices[0] >= 8 {
            std::mem::swap(&mut self.low, &mut self.high);
            self.indices = self.indices.map(|index| 15 - index);
        }
        let mut bits = 1u128 << 6;
        let mut at = 7;
        let mut push = |value: u8, len: u32| {
            bits |= u128::from(value) << at;
            at += len;
        };
        for (low, high) in self.low.into_iter().zip(self.high) {
            push(low >> 1, 7);
            push(high >> 1, 7);
        }
        push(self.low[0] & 1, 1);
        push(self.high[0] & 1, 1);
        for (at, index) in self.indices.into_iter().enumerate() {
            push(index, if at == 0 { 3 } else { 4 });
        }
        bits.to_le_bytes()
    }
}

/// An endpoint keeps 7 bits per channel, and all four share the lowest bit.
fn bc7_endpoint(pixel: Pixel) -> Pixel {
    let with_low_bit = |bit: u8| {
        pixel.map(|channel| {
            let kept = channel.saturating_sub(bit).div_ceil(2).min(127);
            kept << 1 | bit
        })
    };
    let (even, odd) = (with_low_bit(0), with_low_bit(1));
    if distance(pixel, odd) < distance(pixel, even) {
        odd
    } else {
        even
    }
}

fn bc7_steps(low: Pixel, high: Pixel) -> [Pixel; 16] {
    BC7_WEIGHTS.map(|weight| {
        std::array::from_fn(|channel| {
            let (low, high) = (u32::from(low[channel]), u32::from(high[channel]));
            (((64 - weight) * low + weight * high + 32) >> 6) as u8
        })
    })
}

fn distance(a: Pixel, b: Pixel) -> i32 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (i32::from(a) - i32::from(b)).pow(2))
        .sum()
}

fn le_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn bc7_len(mips: Mips) -> Option<usize> {
    mip_chain_len(mips, |width, height| {
        width.div_ceil(4) * height.div_ceil(4) * 16
    })
}

fn rgba_len(mips: Mips) -> Option<usize> {
    mip_chain_len(mips, |width, height| width * height * 4)
}

fn mip_chain_len(mips: Mips, level_len: impl Fn(u128, u128) -> u128) -> Option<usize> {
    let levels = mips.width.max(mips.height).bit_width();
    if mips.width == 0 || mips.height == 0 || mips.count == 0 || mips.count > levels {
        return None;
    }
    let total: u128 = mips
        .sizes()
        .map(|(width, height)| level_len(u128::from(width), u128::from(height)))
        .sum();
    usize::try_from(total).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes mode 6 by the format's rules, apart from the encoder's own tables.
    fn decode(block: [u8; 16]) -> [Pixel; 16] {
        let bits = u128::from_le_bytes(block);
        let mut at = 0;
        let mut take = |len: u32| {
            let value = (bits >> at) & ((1 << len) - 1);
            at += len;
            value as u32
        };
        assert_eq!(take(7), 0b100_0000, "mode 6");
        let ends: [[u32; 2]; 4] = std::array::from_fn(|_| [take(7), take(7)]);
        let low_bits = [take(1), take(1)];
        let indices: [u32; 16] = std::array::from_fn(|at| take(if at == 0 { 3 } else { 4 }));
        assert_eq!(at, 128);
        indices.map(|index| {
            let weight = BC7_WEIGHTS[index as usize];
            ends.map(|end| {
                let [low, high] = [0, 1].map(|side| end[side] << 1 | low_bits[side]);
                (((64 - weight) * low + weight * high + 32) >> 6) as u8
            })
        })
    }

    #[test]
    fn a_transparent_block_is_the_known_one() {
        assert_eq!(bc7_block(&[[0; 4]; 16]), TRANSPARENT_BC7_BLOCK);
    }

    #[test]
    fn a_solid_block_keeps_its_color() {
        for pixel in [[255; 4], [34, 211, 238, 255], [1, 2, 3, 4]] {
            for decoded in decode(bc7_block(&[pixel; 16])) {
                assert!(distance(decoded, pixel) <= 4, "{pixel:?} {decoded:?}");
            }
        }
    }

    #[test]
    fn a_fading_block_keeps_every_step_in_both_directions() {
        let fade: [Pixel; 16] = std::array::from_fn(|at| {
            let alpha = at as u32 * 17;
            [34, 211, 238, 255].map(|channel: u32| (channel * alpha / 255) as u8)
        });
        let mut reversed = fade;
        reversed.reverse();
        for block in [fade, reversed] {
            for (decoded, pixel) in decode(bc7_block(&block)).into_iter().zip(block) {
                assert!(distance(decoded, pixel) <= 60, "{pixel:?} {decoded:?}");
            }
        }
    }

    #[test]
    fn smaller_levels_average_the_whole_picture() {
        let picture = Picture::paint(8, |x, _| if x < 4.0 { [1.0; 4] } else { [0.0; 4] });
        let mut level = Vec::new();
        picture.scaled(2, 2, &mut level);
        assert_eq!(level, [[255; 4], [0; 4], [255; 4], [0; 4]]);
        picture.scaled(1, 1, &mut level);
        assert_eq!(level, [[128; 4]]);
    }
}
