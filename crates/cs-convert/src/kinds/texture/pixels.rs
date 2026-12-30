use cs_formats::texture::{PixelFormat, expand_packed_pixel};

pub(super) fn average(format: PixelFormat, width: u32, height: u32, bytes: &[u8]) -> [u8; 4] {
    let mut sums = [0_u64; 4];
    let mut add = |texel: [u8; 4]| {
        for (sum, value) in sums.iter_mut().zip(texel) {
            *sum += u64::from(value);
        }
    };

    match format {
        PixelFormat::Bc1Rgba | PixelFormat::Bc2 | PixelFormat::Bc3 => {
            let columns = width.div_ceil(4) as usize;
            let (_, _, block_bytes) = format.block_layout();
            for (i, block) in bytes.chunks_exact(block_bytes as usize).enumerate() {
                let x = (i % columns) as u32 * 4;
                let y = (i / columns) as u32 * 4;
                visit_block(format, block, (width - x).min(4), (height - y).min(4), &mut add);
            }
        }
        PixelFormat::Packed16(format) => {
            for &pixel in bytes.as_chunks::<2>().0 {
                add(expand_packed_pixel(format, u16::from_le_bytes(pixel)));
            }
        }
        PixelFormat::Rgba8 | PixelFormat::Bgra8 => {
            for &[r, g, b, a] in bytes.as_chunks::<4>().0 {
                add(if format == PixelFormat::Bgra8 {
                    [b, g, r, a]
                } else {
                    [r, g, b, a]
                });
            }
        }
        _ => {}
    }
    let count = u64::from(width) * u64::from(height);
    sums.map(|sum| ((sum + count / 2) / count) as u8)
}

/// MAP-154 (Q-2582): `bytes` of `format` at `width` × `height` as RGBA8, row by row from the top left: for a cell of a
/// picture sheet that isn't whole blocks, which is then written as RGBA.
pub(super) fn decode_rgba(format: PixelFormat, width: u32, height: u32, bytes: &[u8]) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut rgba = vec![0; w * h * 4];
    match format {
        PixelFormat::Bc1Rgba | PixelFormat::Bc2 | PixelFormat::Bc3 => {
            let columns = width.div_ceil(4) as usize;
            let (_, _, block_bytes) = format.block_layout();
            for (i, block) in bytes.chunks_exact(block_bytes as usize).enumerate() {
                let (x0, y0) = ((i % columns) * 4, (i / columns) * 4);
                if y0 >= h {
                    break;
                }
                let (bw, bh) = ((w - x0).min(4), (h - y0).min(4));
                let mut at = 0;
                visit_block(format, block, bw as u32, bh as u32, |texel| {
                    let (x, y) = (x0 + at % bw, y0 + at / bw);
                    rgba[(y * w + x) * 4..][..4].copy_from_slice(&texel);
                    at += 1;
                });
            }
        }
        PixelFormat::Packed16(packed) => {
            for (out, &pixel) in rgba
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(bytes.as_chunks::<2>().0)
            {
                *out = expand_packed_pixel(packed, u16::from_le_bytes(pixel));
            }
        }
        PixelFormat::Rgba8 | PixelFormat::Bgra8 => {
            for (out, &[r, g, b, a]) in rgba
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(bytes.as_chunks::<4>().0)
            {
                *out = if format == PixelFormat::Bgra8 {
                    [b, g, r, a]
                } else {
                    [r, g, b, a]
                };
            }
        }
        _ => {}
    }
    rgba
}

/// Decode only for placeholder metadata. The writer receives the original blocks.
fn visit_block(format: PixelFormat, block: &[u8], width: u32, height: u32, mut add: impl FnMut([u8; 4])) {
    let color = if format == PixelFormat::Bc1Rgba {
        block
    } else {
        &block[8..]
    };
    let a = u16::from_le_bytes([color[0], color[1]]);
    let b = u16::from_le_bytes([color[2], color[3]]);
    let rgb565 = |word: u16| {
        let r = ((word >> 11) & 31) as u8;
        let g = ((word >> 5) & 63) as u8;
        let b = (word & 31) as u8;
        [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2), 255]
    };
    let a_color = rgb565(a);
    let b_color = rgb565(b);
    let interpolate = |p: u16, q: u16| {
        std::array::from_fn(|c| ((p * u16::from(a_color[c]) + q * u16::from(b_color[c])) / (p + q)) as u8)
    };
    let colors = if format == PixelFormat::Bc1Rgba && a <= b {
        [a_color, b_color, interpolate(1, 1), [0; 4]]
    } else {
        [a_color, b_color, interpolate(2, 1), interpolate(1, 2)]
    };
    let indices = u32::from_le_bytes([color[4], color[5], color[6], color[7]]);
    let (alpha_indices, alphas) = match format {
        PixelFormat::Bc2 => (
            u64::from_le_bytes([
                block[0], block[1], block[2], block[3], block[4], block[5], block[6], block[7],
            ]),
            [0; 8],
        ),
        PixelFormat::Bc3 => (
            u64::from_le_bytes([block[2], block[3], block[4], block[5], block[6], block[7], 0, 0]),
            bc3_alphas(block[0], block[1]),
        ),
        _ => (0, [0; 8]),
    };
    for y in 0..height {
        for x in 0..width {
            let texel = y * 4 + x;
            let mut rgba = colors[((indices >> (texel * 2)) & 3) as usize];
            match format {
                PixelFormat::Bc2 => rgba[3] = ((alpha_indices >> (texel * 4)) & 15) as u8 * 17,
                PixelFormat::Bc3 => rgba[3] = alphas[((alpha_indices >> (texel * 3)) & 7) as usize],
                _ => {}
            }
            add(rgba);
        }
    }
}

fn bc3_alphas(a: u8, b: u8) -> [u8; 8] {
    std::array::from_fn(|index| match index {
        0 => a,
        1 => b,
        6 if a <= b => 0,
        7 if a <= b => 255,
        _ => {
            let denominator = if a > b { 7 } else { 5 };
            let weight = index as u16 - 1;
            (((denominator - weight) * u16::from(a) + weight * u16::from(b)) / denominator) as u8
        }
    })
}

/// D3DX-style triangle downsampling. The widening kernel keeps its shape for odd
/// extents, and coordinates over an edge reflect about the image boundary.
pub(super) fn triangle_mips(mut width: u32, mut height: u32, base: &[u8]) -> Vec<Vec<u8>> {
    let mut levels: Vec<Vec<u8>> = Vec::new();
    while width > 1 || height > 1 {
        let parent = levels.last().map_or(base, Vec::as_slice);
        let (next_width, next_height) = ((width / 2).max(1), (height / 2).max(1));
        let xs = triangle_weights(width, next_width);
        let ys = triangle_weights(height, next_height);
        let mut pixels = Vec::with_capacity((next_width * next_height * 4) as usize);
        for ys in &ys {
            for xs in &xs {
                let mut sums = [0_u64; 4];
                let mut total = 0;
                for &(y, wy) in ys {
                    for &(x, wx) in xs {
                        let weight = u64::from(wx) * u64::from(wy);
                        let offset = (y * width as usize + x) * 4;
                        for (sum, &value) in sums.iter_mut().zip(&parent[offset..offset + 4]) {
                            *sum += u64::from(value) * weight;
                        }
                        total += weight;
                    }
                }
                pixels.extend(sums.map(|sum| ((sum + total / 2) / total) as u8));
            }
        }
        levels.push(pixels);
        (width, height) = (next_width, next_height);
    }
    levels
}

fn triangle_weights(input: u32, output: u32) -> Vec<Vec<(usize, u32)>> {
    let radius = i64::from(input.div_ceil(output));
    let (input, output) = (i64::from(input), i64::from(output));
    (0..output)
        .map(|dst| {
            let center = (2 * dst + 1) * input;
            let nearest = center / (2 * output);
            (nearest - radius..=nearest + radius)
                .filter_map(|src| {
                    let weight = 2 * input - ((2 * src + 1) * output - center).abs();
                    let reflected = src.rem_euclid(2 * input);
                    let sample = reflected.min(2 * input - 1 - reflected);
                    (weight > 0).then_some((sample as usize, weight as u32))
                })
                .collect()
        })
        .collect()
}
