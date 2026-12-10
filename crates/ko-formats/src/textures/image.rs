//! BMP and TGA pixels in top-left, tightly packed RGBA8 order (51a §1.8).

use std::{error, fmt};

use super::dxt::MAX_DIMENSION;

const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;
const TGA_FOOTER: &[u8; 18] = b"TRUEVISION-XFILE.\0";

#[derive(Debug, Clone, Copy)]
pub struct Error(&'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid direct image: {}", self.0)
    }
}

impl error::Error for Error {}

#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub premultiplied: bool,
}

fn extent(width: u32, height: u32) -> Result<usize, Error> {
    if !(1..=MAX_DIMENSION).contains(&width) || !(1..=MAX_DIMENSION).contains(&height) {
        return Err(Error("dimensions outside texture limits"));
    }
    let pixels = width as usize * height as usize;
    if pixels * 4 > MAX_RGBA_BYTES {
        return Err(Error("decoded RGBA8 data exceeds size limit"));
    }
    Ok(pixels)
}

fn array<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], Error> {
    bytes
        .get(offset..)
        .and_then(|bytes| bytes.first_chunk())
        .copied()
        .ok_or(Error("truncated header or pixels"))
}

fn region(bytes: &[u8], offset: usize, size: usize) -> Result<&[u8], Error> {
    bytes
        .get(offset..)
        .and_then(|tail| tail.get(..size))
        .ok_or(Error("truncated header or pixels"))
}

fn word(bytes: &[u8], offset: usize) -> Result<u16, Error> {
    Ok(u16::from_le_bytes(array(bytes, offset)?))
}

fn dword(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(array(bytes, offset)?))
}

fn rgb555(word: u16) -> [u8; 3] {
    [10, 5, 0].map(|shift| {
        let n = ((word >> shift) & 31) as u8;
        (n << 3) | (n >> 2)
    })
}

fn bgr_pixel(bytes: &[u8], has_alpha: bool) -> Result<[u8; 4], Error> {
    match *bytes {
        [b, g, r] => Ok([r, g, b, 255]),
        [b, g, r, a] => Ok([r, g, b, if has_alpha { a } else { 255 }]),
        _ => Err(Error("unsupported colour depth")),
    }
}

pub fn read_bmp(bytes: &[u8]) -> Result<Image, Error> {
    if !bytes.starts_with(b"BM") {
        return Err(Error("missing BMP signature"));
    }
    let data_offset = dword(bytes, 10)? as usize;
    let header_size = dword(bytes, 14)? as usize;
    let dib = region(bytes, 14, header_size)?;
    let (width, height, planes, depth, compression, colors, entry_size) = match header_size {
        12 => (
            u32::from(word(dib, 4)?),
            i32::from(word(dib, 6)?),
            word(dib, 8)?,
            word(dib, 10)?,
            0,
            0,
            3,
        ),
        40 | 52 | 56 | 108 | 124 => (
            dword(dib, 4)?,
            dword(dib, 8)? as i32,
            word(dib, 12)?,
            word(dib, 14)?,
            dword(dib, 16)?,
            dword(dib, 32)? as usize,
            4,
        ),
        _ => return Err(Error("unsupported BMP DIB header")),
    };
    if planes != 1 || !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32) {
        return Err(Error("unsupported BMP pixel layout"));
    }
    let mut palette_offset = 14 + header_size;
    let masks = match (compression, depth) {
        (0, _) => None,
        (3 | 6, 16 | 32) => {
            let mask_count = if compression == 6 || header_size >= 56 {
                4
            } else {
                3
            };
            let mask_bytes = if header_size == 40 {
                let mask_bytes = region(bytes, palette_offset, mask_count * 4)?;
                palette_offset += mask_count * 4;
                mask_bytes
            } else {
                region(dib, 40, mask_count * 4)?
            };
            let mut masks = [0; 4];
            let mut union = 0;
            for (i, mask) in masks[..mask_count].iter_mut().enumerate() {
                *mask = dword(mask_bytes, i * 4)?;
                let value = *mask >> mask.trailing_zeros().min(31);
                if (*mask == 0 && i < 3)
                    || (*mask & union != 0)
                    || (*mask >> (depth - 1) > 1)
                    || (value & value.wrapping_add(1) != 0)
                {
                    return Err(Error("invalid BMP channel mask"));
                }
                union |= *mask;
            }
            Some(masks)
        }
        _ => return Err(Error("unsupported BMP compression")),
    };

    let height_abs = height.unsigned_abs();
    let count = extent(width, height_abs)?;
    let row_bytes = (width as usize * usize::from(depth)).div_ceil(32) * 4;
    let rows = region(bytes, data_offset, row_bytes * height_abs as usize)?;
    let palette = if depth <= 8 {
        let max_colors = 1 << depth;
        let colors = if colors == 0 { max_colors } else { colors };
        if colors > max_colors {
            return Err(Error("invalid BMP palette size"));
        }
        region(bytes, palette_offset, colors * entry_size)?
    } else {
        &[]
    };
    if data_offset < palette_offset + palette.len() {
        return Err(Error("BMP header or palette overlaps pixels"));
    }

    let mut rgba = Vec::with_capacity(count * 4);
    for y in 0..height_abs as usize {
        let row = if height < 0 {
            y
        } else {
            height_abs as usize - 1 - y
        };
        let row = &rows[row * row_bytes..][..row_bytes];
        for x in 0..width as usize {
            let rgba_pixel = if depth <= 8 {
                let depth = usize::from(depth);
                let shift = 8 - depth - (x * depth % 8);
                let index = usize::from(row[x * depth / 8] >> shift) & ((1 << depth) - 1);
                bgr_pixel(region(palette, index * entry_size, 3)?, false)?
            } else if let Some(masks) = masks {
                let value = if depth == 16 {
                    u32::from(word(row, x * 2)?)
                } else {
                    dword(row, x * 4)?
                };
                masks.map(|mask| {
                    if mask == 0 {
                        return 255;
                    }
                    let shift = mask.trailing_zeros();
                    let component = u64::from((value & mask) >> shift);
                    let max = u64::from(mask >> shift);
                    ((component * 255 + max / 2) / max) as u8
                })
            } else if depth == 16 {
                let [r, g, b] = rgb555(word(row, x * 2)?);
                [r, g, b, 255]
            } else {
                let size = usize::from(depth / 8);
                bgr_pixel(region(row, x * size, size)?, false)?
            };
            rgba.extend(rgba_pixel);
        }
    }
    Ok(Image {
        width,
        height: height_abs,
        rgba,
        premultiplied: false,
    })
}

struct Tga<'a> {
    width: u32,
    height: u32,
    descriptor: u8,
    image_type: u8,
    depth: u8,
    palette_start: usize,
    palette_depth: u8,
    palette: &'a [u8],
    data: &'a [u8],
    alpha: bool,
    premultiplied: bool,
}

fn tga_header(bytes: &[u8]) -> Result<Tga<'_>, Error> {
    let header: [u8; 18] = array(bytes, 0)?;
    let [id_len, palette_flag, image_type, ..] = header;
    let depth = header[16];
    let descriptor = header[17];
    let palette_depth = header[7];
    let max_alpha_bits = match (image_type & 7, depth, palette_depth) {
        (1, 8 | 16, 15 | 16 | 24 | 32) if palette_flag == 1 => match palette_depth {
            16 => 1,
            32 => 8,
            _ => 0,
        },
        (2, 15 | 16 | 24 | 32, _) if palette_flag <= 1 => match depth {
            16 => 1,
            32 => 8,
            _ => 0,
        },
        (3, 8 | 16, _) if palette_flag == 0 => {
            if depth == 16 {
                8
            } else {
                0
            }
        }
        _ => return Err(Error("unsupported TGA image type or pixel depth")),
    };
    if image_type >= 16 || descriptor & 0xc0 != 0 || descriptor & 15 > max_alpha_bits {
        return Err(Error("unsupported TGA image descriptor"));
    }
    let palette_start = usize::from(word(&header, 3)?);
    let palette_len = usize::from(word(&header, 5)?);
    let width = u32::from(word(&header, 12)?);
    let height = u32::from(word(&header, 14)?);
    let palette_offset = 18 + usize::from(id_len);
    let palette_size = usize::from(palette_flag) * palette_len * usize::from(palette_depth.div_ceil(8));
    let palette = region(bytes, palette_offset, palette_size)?;
    let data_start = palette_offset + palette_size;
    let mut alpha = descriptor & 15 != 0;
    let mut premultiplied = false;
    let mut data_end = bytes.len();
    if bytes.ends_with(TGA_FOOTER) {
        let footer = bytes.len().checked_sub(26).ok_or(Error("truncated TGA footer"))?;
        data_end = footer;
        let extension = dword(bytes, footer)? as usize;
        let developer = dword(bytes, footer + 4)? as usize;
        if extension != 0 {
            if extension < data_start || footer.saturating_sub(extension) < 495 {
                return Err(Error("invalid TGA extension offset"));
            }
            match bytes[extension + 494] {
                0 | 1 => alpha = false,
                2 | 3 => alpha = max_alpha_bits != 0,
                4 => {
                    alpha = max_alpha_bits != 0;
                    premultiplied = alpha;
                }
                _ => {}
            }
            data_end = extension;
        }
        if developer != 0 {
            if developer < data_start || developer >= footer {
                return Err(Error("invalid TGA developer area offset"));
            }
            data_end = data_end.min(developer);
        }
    }
    let data = bytes
        .get(data_start..data_end)
        .ok_or(Error("TGA sections overlap"))?;
    Ok(Tga {
        width,
        height,
        descriptor,
        image_type,
        depth,
        palette_start,
        palette_depth,
        palette,
        data,
        alpha,
        premultiplied,
    })
}

fn tga_color(pixel: &[u8], alpha: bool) -> Result<[u8; 4], Error> {
    if pixel.len() == 2 {
        let word = word(pixel, 0)?;
        let [r, g, b] = rgb555(word);
        return Ok([r, g, b, if alpha && word & 0x8000 == 0 { 0 } else { 255 }]);
    }
    bgr_pixel(pixel, alpha)
}

pub fn read_tga(bytes: &[u8]) -> Result<Image, Error> {
    let tga = tga_header(bytes)?;
    let count = extent(tga.width, tga.height)?;
    let pixel_size = usize::from(tga.depth.div_ceil(8));
    let rle = tga.image_type & 8 != 0;
    let min_bytes = if rle {
        count.div_ceil(128) * (pixel_size + 1)
    } else {
        count * pixel_size
    };
    if tga.data.len() < min_bytes {
        return Err(Error("truncated TGA pixels"));
    }
    let mut source = tga.data;
    let decode = |bytes: &[u8]| match tga.image_type & 7 {
        1 => {
            let index = if pixel_size == 1 {
                usize::from(bytes[0])
            } else {
                usize::from(word(bytes, 0)?)
            };
            let index = index
                .checked_sub(tga.palette_start)
                .ok_or(Error("invalid TGA palette index"))?;
            let stride = usize::from(tga.palette_depth.div_ceil(8));
            tga_color(region(tga.palette, index * stride, stride)?, tga.alpha)
        }
        2 => tga_color(bytes, tga.alpha),
        3 => Ok([
            bytes[0],
            bytes[0],
            bytes[0],
            if tga.alpha && pixel_size == 2 {
                bytes[1]
            } else {
                255
            },
        ]),
        _ => Err(Error("unsupported TGA image type")),
    };
    let mut rgba = Vec::with_capacity(count * 4);
    while rgba.len() < count * 4 {
        let (pixels, repeated) = if rle {
            let (&packet, tail) = source.split_first().ok_or(Error("truncated TGA packet"))?;
            source = tail;
            (usize::from(packet & 127) + 1, packet & 128 != 0)
        } else {
            (count, false)
        };
        if pixels > count - rgba.len() / 4 {
            return Err(Error("TGA packet extends beyond image"));
        }
        let samples = if repeated { 1 } else { pixels };
        let (data, rest) = source
            .split_at_checked(samples * pixel_size)
            .ok_or(Error("truncated TGA packet"))?;
        source = rest;
        if repeated {
            let value = decode(data)?;
            for _ in 0..pixels {
                rgba.extend(value);
            }
        } else {
            for pixel in data.chunks_exact(pixel_size) {
                rgba.extend(decode(pixel)?);
            }
        }
    }

    let row_size = tga.width as usize * 4;
    if tga.descriptor & 0x10 != 0 {
        for row in rgba.chunks_exact_mut(row_size) {
            for x in 0..row_size / 8 {
                let a = x * 4;
                let b = row_size - 4 - a;
                let (left, right) = row.split_at_mut(b);
                left[a..a + 4].swap_with_slice(&mut right[..4]);
            }
        }
    }
    if tga.descriptor & 0x20 == 0 {
        for y in 0..tga.height as usize / 2 {
            let a = y * row_size;
            let b = (tga.height as usize - 1 - y) * row_size;
            let (top, bottom) = rgba.split_at_mut(b);
            top[a..a + row_size].swap_with_slice(&mut bottom[..row_size]);
        }
    }
    Ok(Image {
        width: tga.width,
        height: tga.height,
        rgba,
        premultiplied: tga.premultiplied,
    })
}

/// The documented mislabeled input is a true-colour TGA 2.0 with 32-bit pixels.
/// Check its actual layout instead of matching any stock file name.
pub fn is_misnamed_tga(bytes: &[u8]) -> bool {
    bytes.ends_with(TGA_FOOTER)
        && tga_header(bytes).is_ok_and(|tga| matches!(tga.image_type, 2 | 10) && tga.depth == 32)
        && read_tga(bytes).is_ok()
}
