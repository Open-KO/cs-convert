//! Directly loaded images (51a §1.8): Windows BMP and Truevision TGA files built to the published layouts, decoded
//! to top-left RGBA8.

use ko_formats::textures::image::{Error, Image, is_misnamed_tga, read_bmp, read_tga};

fn message(result: Result<Image, Error>) -> String {
    result.expect_err("the image should be refused").to_string()
}

fn refused(result: Result<Image, Error>, reason: &str) {
    assert_eq!(message(result), format!("invalid direct image: {reason}"));
}

fn pixels(image: &Image) -> Vec<[u8; 4]> {
    image.rgba.as_chunks::<4>().0.to_vec()
}

/// A BMP file: the 14-byte file header, then the DIB header, then `after_header` (BITFIELDS masks after a 40-byte
/// header), the palette and the pixel rows.
struct Bmp<'a> {
    header_size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    compression: u32,
    colors: u32,
    in_header: &'a [u8],
    after_header: &'a [u8],
    palette: &'a [u8],
    rows: &'a [u8],
    data_offset: Option<u32>,
}

fn bmp_of(depth: u16, width: i32, height: i32, rows: &[u8]) -> Bmp<'_> {
    Bmp {
        header_size: 40,
        width,
        height,
        planes: 1,
        depth,
        compression: 0,
        colors: 0,
        in_header: &[],
        after_header: &[],
        palette: &[],
        rows,
        data_offset: None,
    }
}

fn bmp(b: &Bmp<'_>) -> Vec<u8> {
    let mut dib = Vec::new();
    dib.extend(b.header_size.to_le_bytes());
    if b.header_size == 12 {
        dib.extend((b.width as u16).to_le_bytes());
        dib.extend((b.height as u16).to_le_bytes());
        dib.extend(b.planes.to_le_bytes());
        dib.extend(b.depth.to_le_bytes());
    } else {
        dib.extend(b.width.to_le_bytes());
        dib.extend(b.height.to_le_bytes());
        dib.extend(b.planes.to_le_bytes());
        dib.extend(b.depth.to_le_bytes());
        dib.extend(b.compression.to_le_bytes());
        dib.extend([0; 12]);
        dib.extend(b.colors.to_le_bytes());
        dib.extend([0; 4]);
        dib.extend(b.in_header);
        dib.resize(b.header_size as usize, 0);
    }
    let offset = b
        .data_offset
        .unwrap_or((14 + dib.len() + b.after_header.len() + b.palette.len()) as u32);
    let mut file = b"BM".to_vec();
    file.extend(0u32.to_le_bytes());
    file.extend(0u32.to_le_bytes());
    file.extend(offset.to_le_bytes());
    file.extend(dib);
    file.extend(b.after_header);
    file.extend(b.palette);
    file.extend(b.rows);
    file
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

#[test]
fn a_bottom_up_24_bit_bmp_is_flipped_and_its_rows_padded() {
    let rows = [1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0];
    let image = read_bmp(&bmp(&bmp_of(24, 2, 2, &rows))).unwrap();
    assert_eq!((image.width, image.height, image.premultiplied), (2, 2, false));
    assert_eq!(
        pixels(&image),
        [[9, 8, 7, 255], [12, 11, 10, 255], [3, 2, 1, 255], [6, 5, 4, 255]]
    );
}

#[test]
fn a_top_down_32_bit_bmp_keeps_its_row_order_and_ignores_the_fourth_byte() {
    let rows = [1, 2, 3, 4, 5, 6, 7, 8];
    let image = read_bmp(&bmp(&bmp_of(32, 1, -2, &rows))).unwrap();
    assert_eq!(image.height, 2);
    assert_eq!(pixels(&image), [[3, 2, 1, 255], [7, 6, 5, 255]]);
}

#[test]
fn a_16_bit_bmp_without_masks_is_5_5_5_with_the_top_bit_ignored() {
    let word = |value: u16| value.to_le_bytes();
    let rows: Vec<u8> = [
        word(0x7C00),
        word(0x03E0),
        word(0x801F),
        [0, 0],
        word(0x4022),
        word(0),
        word(0x7FFF),
        [0, 0],
    ]
    .concat();
    let image = read_bmp(&bmp(&bmp_of(16, 3, 2, &rows))).unwrap();
    assert_eq!(
        pixels(&image),
        [
            [132, 8, 16, 255],
            [0, 0, 0, 255],
            [255, 255, 255, 255],
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
        ]
    );
}

#[test]
fn palette_bmps_read_their_indices_from_the_high_bits_first() {
    let palette = [0, 0, 0, 0, 255, 128, 0, 0];
    let one_bit = Bmp {
        palette: &palette,
        ..bmp_of(1, 9, 1, &[0b1011_0000, 0b1000_0000, 0, 0])
    };
    let image = read_bmp(&bmp(&one_bit)).unwrap();
    let (black, orange) = ([0, 0, 0, 255], [0, 128, 255, 255]);
    assert_eq!(
        pixels(&image),
        [orange, black, orange, orange, black, black, black, black, orange]
    );

    let palette = [10, 20, 30, 0, 40, 50, 60, 0, 70, 80, 90, 0];
    let four_bit = Bmp {
        colors: 3,
        palette: &palette,
        ..bmp_of(4, 3, 1, &[0x20, 0x10, 0, 0])
    };
    let image = read_bmp(&bmp(&four_bit)).unwrap();
    assert_eq!(
        pixels(&image),
        [[90, 80, 70, 255], [30, 20, 10, 255], [60, 50, 40, 255]]
    );

    // An index past the stored colours is refused.
    let past = Bmp {
        colors: 3,
        palette: &palette,
        ..bmp_of(4, 1, 1, &[0x30, 0, 0, 0])
    };
    refused(read_bmp(&bmp(&past)), "truncated header or pixels");

    let mut palette = vec![0; 256 * 4];
    palette[255 * 4..255 * 4 + 3].copy_from_slice(&[7, 8, 9]);
    let eight_bit = Bmp {
        palette: &palette,
        ..bmp_of(8, 2, 1, &[255, 0, 0, 0])
    };
    let image = read_bmp(&bmp(&eight_bit)).unwrap();
    assert_eq!(pixels(&image), [[9, 8, 7, 255], [0, 0, 0, 255]]);
}

#[test]
fn a_core_header_bmp_has_16_bit_sizes_and_3_byte_palette_entries() {
    let mut palette = vec![0; 256 * 3];
    palette[3..6].copy_from_slice(&[1, 2, 3]);
    palette[255 * 3..].copy_from_slice(&[4, 5, 6]);
    let core = Bmp {
        header_size: 12,
        palette: &palette,
        ..bmp_of(8, 2, 1, &[1, 255, 0, 0])
    };
    let image = read_bmp(&bmp(&core)).unwrap();
    assert_eq!((image.width, image.height), (2, 1));
    assert_eq!(pixels(&image), [[3, 2, 1, 255], [6, 5, 4, 255]]);
    // A core header has no colour count: all 256 entries come before the pixels.
    let short = Bmp {
        header_size: 12,
        palette: &palette[..255 * 3],
        ..bmp_of(8, 2, 1, &[1, 255, 0, 0])
    };
    refused(read_bmp(&bmp(&short)), "BMP header or palette overlaps pixels");
}

#[test]
fn bitfield_bmps_scale_each_channel_to_8_bits_with_rounding() {
    // Masks after a 40-byte header: three of them with BI_BITFIELDS.
    let masks = words(&[0xF800, 0x07E0, 0x001F]);
    let rows = [0x00, 0xF8, 0x00, 0x0C];
    let rgb565 = Bmp {
        compression: 3,
        after_header: &masks,
        ..bmp_of(16, 2, 1, &rows)
    };
    let image = read_bmp(&bmp(&rgb565)).unwrap();
    assert_eq!(pixels(&image), [[255, 0, 0, 255], [8, 130, 0, 255]]);

    // A top-bit channel is inside a 16-bit pixel.
    let masks = words(&[0x8000, 0x7C00, 0x001F]);
    let top_bit = Bmp {
        compression: 3,
        after_header: &masks,
        ..bmp_of(16, 1, 1, &[0x1F, 0x80, 0, 0])
    };
    let image = read_bmp(&bmp(&top_bit)).unwrap();
    assert_eq!(pixels(&image), [[255, 0, 255, 255]]);

    // Four masks inside a 108-byte header, alpha included.
    let masks = words(&[0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000]);
    let pixel = 0x8011_2233u32.to_le_bytes();
    let v4 = Bmp {
        header_size: 108,
        compression: 3,
        in_header: &masks,
        ..bmp_of(32, 1, 1, &pixel)
    };
    let image = read_bmp(&bmp(&v4)).unwrap();
    assert_eq!(pixels(&image), [[0x11, 0x22, 0x33, 0x80]]);

    // BI_ALPHABITFIELDS after a 40-byte header has four masks; a zero alpha mask is opaque.
    let masks = words(&[0xFF, 0xFF00, 0xFF_0000, 0xFF00_0000]);
    let alpha = Bmp {
        compression: 6,
        after_header: &masks,
        ..bmp_of(32, 1, 1, &[1, 2, 3, 4])
    };
    assert_eq!(pixels(&read_bmp(&bmp(&alpha)).unwrap()), [[1, 2, 3, 4]]);
    let masks = words(&[0xFF, 0xFF00, 0xFF_0000, 0]);
    let opaque = Bmp {
        compression: 6,
        after_header: &masks,
        ..bmp_of(32, 1, 1, &[1, 2, 3, 4])
    };
    assert_eq!(pixels(&read_bmp(&bmp(&opaque)).unwrap()), [[1, 2, 3, 255]]);

    // A 32-bit bitfield row reads each pixel at its own four bytes.
    let masks = words(&[0x00FF_0000, 0x0000_FF00, 0x0000_00FF]);
    let pixels_32 = words(&[0x0011_2233, 0x0044_5566]);
    let wide = Bmp {
        compression: 3,
        after_header: &masks,
        ..bmp_of(32, 2, 1, &pixels_32)
    };
    assert_eq!(
        pixels(&read_bmp(&bmp(&wide)).unwrap()),
        [[0x11, 0x22, 0x33, 255], [0x44, 0x55, 0x66, 255]]
    );

    // The masks after a 40-byte header come before the pixels: pixel data that starts inside them is refused.
    let masks = words(&[0xF800, 0x07E0, 0x001F]);
    let rows = [0; 16];
    for (offset, ok) in [(14 + 40 + 12, true), (14 + 40 + 11, false)] {
        let file = bmp(&Bmp {
            compression: 3,
            after_header: &masks,
            data_offset: Some(offset),
            ..bmp_of(16, 2, 1, &rows)
        });
        match read_bmp(&file) {
            Ok(_) => assert!(ok, "offset {offset}"),
            Err(error) => {
                assert!(!ok, "offset {offset}: {error}");
                assert_eq!(
                    error.to_string(),
                    "invalid direct image: BMP header or palette overlaps pixels"
                );
            }
        }
    }
}

#[test]
fn bitfield_masks_must_be_present_disjoint_inside_the_pixel_and_contiguous() {
    for masks in [
        [0, 0x07E0, 0x001F],
        [0xF800, 0x0FE0, 0x001F],
        [0x1_0000, 0x07E0, 0x001F],
        [0x0005, 0x07E0, 0xF800],
    ] {
        let masks = words(&masks);
        let file = Bmp {
            compression: 3,
            after_header: &masks,
            ..bmp_of(16, 1, 1, &[0; 4])
        };
        refused(read_bmp(&bmp(&file)), "invalid BMP channel mask");
    }
}

#[test]
fn bmp_headers_and_layouts_outside_the_format_are_refused() {
    refused(read_bmp(b"MB\0\0"), "missing BMP signature");
    refused(read_bmp(b"BM\0\0"), "truncated header or pixels");
    let header = |size| {
        bmp(&Bmp {
            header_size: size,
            ..bmp_of(24, 1, 1, &[0; 4])
        })
    };
    refused(read_bmp(&header(64)), "unsupported BMP DIB header");
    for size in [52, 56, 124] {
        assert!(read_bmp(&header(size)).is_ok(), "{size}");
    }
    let planes = Bmp {
        planes: 2,
        ..bmp_of(24, 1, 1, &[0; 4])
    };
    refused(read_bmp(&bmp(&planes)), "unsupported BMP pixel layout");
    refused(
        read_bmp(&bmp(&bmp_of(2, 1, 1, &[0; 4]))),
        "unsupported BMP pixel layout",
    );
    for (compression, depth) in [(1, 8), (3, 24), (2, 4)] {
        let file = Bmp {
            compression,
            ..bmp_of(depth, 1, 1, &[0; 4])
        };
        refused(read_bmp(&bmp(&file)), "unsupported BMP compression");
    }
    let palette = [0; 12];
    let too_many = Bmp {
        colors: 3,
        palette: &palette,
        ..bmp_of(1, 1, 1, &[0; 4])
    };
    refused(read_bmp(&bmp(&too_many)), "invalid BMP palette size");
    let overlap = Bmp {
        data_offset: Some(50),
        ..bmp_of(24, 1, 1, &[0; 8])
    };
    refused(read_bmp(&bmp(&overlap)), "BMP header or palette overlaps pixels");
    refused(
        read_bmp(&bmp(&bmp_of(24, 2, 2, &[0; 15]))),
        "truncated header or pixels",
    );
}

#[test]
fn bmp_sizes_are_held_to_the_texture_limits() {
    let limits = "dimensions outside texture limits";
    refused(read_bmp(&bmp(&bmp_of(24, 0, 1, &[]))), limits);
    refused(read_bmp(&bmp(&bmp_of(24, 1, 0, &[]))), limits);
    refused(read_bmp(&bmp(&bmp_of(1, 16_385, 1, &[]))), limits);
    refused(read_bmp(&bmp(&bmp_of(1, 1, 16_385, &[]))), limits);
    // The widest and tallest sizes pass the limit and only then miss their pixels.
    refused(
        read_bmp(&bmp(&bmp_of(1, 16_384, 1, &[]))),
        "truncated header or pixels",
    );
    refused(
        read_bmp(&bmp(&bmp_of(1, 1, 16_384, &[]))),
        "truncated header or pixels",
    );
    // 64 MiB of RGBA8 is the most a decoded image may take.
    refused(
        read_bmp(&bmp(&bmp_of(1, 4096, 4096, &[]))),
        "truncated header or pixels",
    );
    refused(
        read_bmp(&bmp(&bmp_of(1, 4097, 4096, &[]))),
        "decoded RGBA8 data exceeds size limit",
    );
}

const FOOTER: &[u8; 18] = b"TRUEVISION-XFILE.\0";

/// A TGA file: the 18-byte header, the image ID, the colour map and the pixel data.
struct Tga<'a> {
    image_type: u8,
    depth: u8,
    descriptor: u8,
    width: u16,
    height: u16,
    palette_flag: u8,
    palette_start: u16,
    palette_len: u16,
    palette_depth: u8,
    palette: &'a [u8],
    id: &'a [u8],
    data: &'a [u8],
}

fn tga_of(image_type: u8, depth: u8, descriptor: u8, width: u16, height: u16, data: &[u8]) -> Tga<'_> {
    Tga {
        image_type,
        depth,
        descriptor,
        width,
        height,
        palette_flag: 0,
        palette_start: 0,
        palette_len: 0,
        palette_depth: 0,
        palette: &[],
        id: &[],
        data,
    }
}

fn tga(t: &Tga<'_>) -> Vec<u8> {
    let mut file = vec![t.id.len() as u8, t.palette_flag, t.image_type];
    file.extend(t.palette_start.to_le_bytes());
    file.extend(t.palette_len.to_le_bytes());
    file.push(t.palette_depth);
    file.extend([0; 4]);
    file.extend(t.width.to_le_bytes());
    file.extend(t.height.to_le_bytes());
    file.extend([t.depth, t.descriptor]);
    file.extend(t.id);
    file.extend(t.palette);
    file.extend(t.data);
    file
}

/// `file` with a TGA 2.0 footer naming the extension and developer areas.
fn with_footer(mut file: Vec<u8>, extension: u32, developer: u32) -> Vec<u8> {
    file.extend(extension.to_le_bytes());
    file.extend(developer.to_le_bytes());
    file.extend(FOOTER);
    file
}

/// `file` with a 495-byte extension area whose attributes type is `attributes`, and the footer naming it.
fn with_extension(mut file: Vec<u8>, attributes: u8) -> Vec<u8> {
    let extension = file.len() as u32;
    let mut area = vec![0; 495];
    area[494] = attributes;
    file.extend(area);
    with_footer(file, extension, 0)
}

#[test]
fn a_true_colour_tga_from_the_bottom_left_is_flipped_and_skips_its_id() {
    let data = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let file = tga(&Tga {
        id: b"abc",
        ..tga_of(2, 24, 0, 2, 2, &data)
    });
    let image = read_tga(&file).unwrap();
    assert_eq!((image.width, image.height, image.premultiplied), (2, 2, false));
    assert_eq!(
        pixels(&image),
        [[9, 8, 7, 255], [12, 11, 10, 255], [3, 2, 1, 255], [6, 5, 4, 255]]
    );
}

#[test]
fn a_bottom_up_tga_of_four_rows_reverses_every_row() {
    let data: Vec<u8> = (1..=4).flat_map(|row| [row, row, row]).collect();
    let image = read_tga(&tga(&tga_of(2, 24, 0, 1, 4, &data))).unwrap();
    assert_eq!(
        pixels(&image),
        [[4, 4, 4, 255], [3, 3, 3, 255], [2, 2, 2, 255], [1, 1, 1, 255]]
    );
}

#[test]
fn tga_origins_flip_rows_and_columns() {
    let row: Vec<u8> = (1..=16).collect();
    // Top-right origin: columns reversed, rows kept.
    let image = read_tga(&tga(&tga_of(2, 32, 0x38, 4, 1, &row))).unwrap();
    assert_eq!(
        pixels(&image),
        [[15, 14, 13, 16], [11, 10, 9, 12], [7, 6, 5, 8], [3, 2, 1, 4]]
    );
    // Three columns: the middle one stays.
    let image = read_tga(&tga(&tga_of(2, 32, 0x38, 3, 1, &row[..12]))).unwrap();
    assert_eq!(pixels(&image), [[11, 10, 9, 12], [7, 6, 5, 8], [3, 2, 1, 4]]);
    // Bottom-left origin over three rows: the middle row stays.
    let image = read_tga(&tga(&tga_of(2, 32, 0x08, 1, 3, &row[..12]))).unwrap();
    assert_eq!(pixels(&image), [[11, 10, 9, 12], [7, 6, 5, 8], [3, 2, 1, 4]]);
    // Bottom-right origin: both.
    let image = read_tga(&tga(&tga_of(2, 32, 0x18, 2, 2, &row))).unwrap();
    assert_eq!(
        pixels(&image),
        [[15, 14, 13, 16], [11, 10, 9, 12], [7, 6, 5, 8], [3, 2, 1, 4]]
    );
}

#[test]
fn a_16_bit_tga_reads_its_top_bit_as_alpha_only_with_an_alpha_bit() {
    let data = [0x00, 0x7C, 0x00, 0xFC];
    let image = read_tga(&tga(&tga_of(2, 16, 0x21, 2, 1, &data))).unwrap();
    assert_eq!(pixels(&image), [[255, 0, 0, 0], [255, 0, 0, 255]]);
    let image = read_tga(&tga(&tga_of(2, 16, 0x20, 2, 1, &data))).unwrap();
    assert_eq!(pixels(&image), [[255, 0, 0, 255], [255, 0, 0, 255]]);
    let image = read_tga(&tga(&tga_of(2, 15, 0x20, 2, 1, &data))).unwrap();
    assert_eq!(pixels(&image), [[255, 0, 0, 255], [255, 0, 0, 255]]);
    // A 32-bit pixel's alpha byte is read only with alpha bits.
    let image = read_tga(&tga(&tga_of(2, 32, 0x20, 1, 1, &[1, 2, 3, 4]))).unwrap();
    assert_eq!(pixels(&image), [[3, 2, 1, 255]]);
}

#[test]
fn colour_mapped_tgas_index_from_the_first_entry() {
    let palette = [10, 20, 30, 40, 50, 60];
    let mapped = |data| Tga {
        palette_flag: 1,
        palette_start: 1,
        palette_len: 2,
        palette_depth: 24,
        palette: &palette,
        ..tga_of(1, 8, 0x20, 2, 1, data)
    };
    let image = read_tga(&tga(&mapped(&[1, 2]))).unwrap();
    assert_eq!(pixels(&image), [[30, 20, 10, 255], [60, 50, 40, 255]]);
    refused(read_tga(&tga(&mapped(&[0, 1]))), "invalid TGA palette index");
    refused(read_tga(&tga(&mapped(&[1, 3]))), "truncated header or pixels");

    // 16-bit indices and 32-bit entries with alpha.
    let palette = [1, 2, 3, 4, 5, 6, 7, 8];
    let wide = Tga {
        palette_flag: 1,
        palette_start: 256,
        palette_len: 2,
        palette_depth: 32,
        palette: &palette,
        ..tga_of(1, 16, 0x28, 2, 1, &[0x01, 0x01, 0x00, 0x01])
    };
    let image = read_tga(&tga(&wide)).unwrap();
    assert_eq!(pixels(&image), [[7, 6, 5, 8], [3, 2, 1, 4]]);

    // 16-bit entries carry one alpha bit.
    let palette = [0x00, 0x7C, 0x00, 0xFC];
    let entries16 = Tga {
        palette_flag: 1,
        palette_len: 2,
        palette_depth: 16,
        palette: &palette,
        ..tga_of(1, 8, 0x21, 2, 1, &[0, 1])
    };
    let image = read_tga(&tga(&entries16)).unwrap();
    assert_eq!(pixels(&image), [[255, 0, 0, 0], [255, 0, 0, 255]]);
}

#[test]
fn greyscale_tgas_repeat_the_grey_and_take_a_second_byte_as_alpha() {
    let image = read_tga(&tga(&tga_of(3, 8, 0x20, 2, 1, &[7, 9]))).unwrap();
    assert_eq!(pixels(&image), [[7, 7, 7, 255], [9, 9, 9, 255]]);
    let image = read_tga(&tga(&tga_of(3, 16, 0x28, 1, 1, &[7, 9]))).unwrap();
    assert_eq!(pixels(&image), [[7, 7, 7, 9]]);
    let image = read_tga(&tga(&tga_of(3, 16, 0x20, 1, 1, &[7, 9]))).unwrap();
    assert_eq!(pixels(&image), [[7, 7, 7, 255]]);
}

#[test]
fn run_length_tgas_mix_repeated_and_raw_packets() {
    let data = [0x81, 1, 2, 3, 0x00, 4, 5, 6];
    let image = read_tga(&tga(&tga_of(10, 24, 0x20, 3, 1, &data))).unwrap();
    assert_eq!(pixels(&image), [[3, 2, 1, 255], [3, 2, 1, 255], [6, 5, 4, 255]]);
    // A raw packet of two pixels, then a run across the row break.
    let data = [0x01, 1, 2, 0x81, 3];
    let image = read_tga(&tga(&tga_of(11, 8, 0x20, 2, 2, &data))).unwrap();
    assert_eq!(
        pixels(&image),
        [[1, 1, 1, 255], [2, 2, 2, 255], [3, 3, 3, 255], [3, 3, 3, 255]]
    );
    let palette = [10, 20, 30];
    let mapped = Tga {
        palette_flag: 1,
        palette_len: 1,
        palette_depth: 24,
        palette: &palette,
        ..tga_of(9, 8, 0x20, 2, 1, &[0x81, 0])
    };
    assert_eq!(pixels(&read_tga(&tga(&mapped)).unwrap()), [[30, 20, 10, 255]; 2]);

    refused(
        read_tga(&tga(&tga_of(10, 24, 0x20, 3, 1, &[0x83, 1, 2, 3]))),
        "TGA packet extends beyond image",
    );
    // A packet that only overruns after the pixels already read is refused too.
    refused(
        read_tga(&tga(&tga_of(
            10,
            24,
            0x20,
            3,
            1,
            &[0x01, 1, 2, 3, 4, 5, 6, 0x81, 7, 8, 9],
        ))),
        "TGA packet extends beyond image",
    );
    refused(
        read_tga(&tga(&tga_of(10, 24, 0x20, 3, 1, &[0x81, 1, 2, 3]))),
        "truncated TGA packet",
    );
    refused(
        read_tga(&tga(&tga_of(10, 24, 0x20, 3, 1, &[0x81, 1, 2, 3, 0x00, 4, 5]))),
        "truncated TGA packet",
    );
    // At least one packet header and pixel for each 128 pixels.
    refused(
        read_tga(&tga(&tga_of(10, 24, 0x20, 3, 1, &[0x82, 1, 2]))),
        "truncated TGA pixels",
    );
    let long: Vec<u8> = [[0xFF, 1], [0x80, 2]].concat();
    let image = read_tga(&tga(&tga_of(11, 8, 0x20, 129, 1, &long))).unwrap();
    assert_eq!(pixels(&image)[128], [2, 2, 2, 255]);
    refused(
        read_tga(&tga(&tga_of(11, 8, 0x20, 129, 1, &long[..3]))),
        "truncated TGA pixels",
    );
}

#[test]
fn uncompressed_tga_pixels_must_all_be_there() {
    refused(
        read_tga(&tga(&tga_of(2, 24, 0x20, 2, 1, &[0; 5]))),
        "truncated TGA pixels",
    );
    refused(read_tga(&[0; 17]), "truncated header or pixels");
    refused(
        read_tga(&tga(&tga_of(2, 24, 0x20, 0, 1, &[]))),
        "dimensions outside texture limits",
    );
}

#[test]
fn a_tga_extension_areas_attributes_type_decides_alpha() {
    let file = || tga(&tga_of(2, 32, 0x28, 1, 1, &[1, 2, 3, 4]));
    for (attributes, alpha, premultiplied) in [
        (0, 255, false),
        (1, 255, false),
        (2, 4, false),
        (3, 4, false),
        (4, 4, true),
        (5, 4, false),
    ] {
        let image = read_tga(&with_extension(file(), attributes)).unwrap();
        assert_eq!(pixels(&image), [[3, 2, 1, alpha]], "{attributes}");
        assert_eq!(image.premultiplied, premultiplied, "{attributes}");
    }
    // Alpha bits in the descriptor are not needed for 32-bit pixels.
    let no_bits = || tga(&tga_of(2, 32, 0x20, 1, 1, &[1, 2, 3, 4]));
    let image = read_tga(&with_extension(no_bits(), 3)).unwrap();
    assert_eq!(pixels(&image), [[3, 2, 1, 4]]);
    // A 24-bit image has no alpha to keep, premultiplied or not.
    let opaque = || tga(&tga_of(2, 24, 0x20, 1, 1, &[1, 2, 3]));
    for attributes in [3, 4] {
        let image = read_tga(&with_extension(opaque(), attributes)).unwrap();
        assert_eq!(pixels(&image), [[3, 2, 1, 255]]);
        assert!(!image.premultiplied);
    }
}

#[test]
fn tga_footer_offsets_must_point_past_the_pixels_and_before_the_footer() {
    let file = || tga(&tga_of(2, 32, 0x28, 1, 1, &[1, 2, 3, 4]));
    let data_start = 18;
    refused(
        read_tga(&with_footer(file(), data_start - 1, 0)),
        "invalid TGA extension offset",
    );
    // An extension area at the start of the pixels is allowed; it leaves the pixels no room.
    let mut at_start = file();
    at_start.extend([0; 495]);
    refused(
        read_tga(&with_footer(at_start, data_start, 0)),
        "truncated TGA pixels",
    );
    // An extension area inside the colour map is refused, however much room follows it.
    let map = [0; 600];
    let mut early = tga(&Tga {
        palette_flag: 1,
        palette_len: 200,
        palette_depth: 24,
        palette: &map,
        ..tga_of(2, 32, 0x28, 1, 1, &[1, 2, 3, 4])
    });
    early.extend([0; 495]);
    refused(
        read_tga(&with_footer(early, 100, 0)),
        "invalid TGA extension offset",
    );
    // The extension area is 495 bytes: one short is refused.
    let mut short = file();
    let extension = short.len() as u32;
    short.extend([0; 494]);
    refused(
        read_tga(&with_footer(short, extension, 0)),
        "invalid TGA extension offset",
    );
    // The developer area ends the pixels.
    let mut developer = file();
    let offset = developer.len() as u32;
    developer.extend([9; 3]);
    refused(
        read_tga(&with_footer(developer.clone(), offset, 0)),
        "invalid TGA extension offset",
    );
    let image = read_tga(&with_footer(developer.clone(), 0, offset)).unwrap();
    assert_eq!(pixels(&image), [[3, 2, 1, 4]]);
    // A developer area that starts with the pixels leaves none.
    refused(
        read_tga(&with_footer(developer.clone(), 0, data_start)),
        "truncated TGA pixels",
    );
    refused(
        read_tga(&with_footer(developer.clone(), 0, data_start - 1)),
        "invalid TGA developer area offset",
    );
    let footer = developer.len() as u32;
    refused(
        read_tga(&with_footer(developer.clone(), 0, footer)),
        "invalid TGA developer area offset",
    );
    assert!(read_tga(&with_footer(developer, 0, footer - 1)).is_ok());
    // Without either area the footer itself ends the pixels.
    refused(
        read_tga(&with_footer(tga(&tga_of(2, 32, 0x28, 2, 1, &[1, 2, 3, 4])), 0, 0)),
        "truncated TGA pixels",
    );
    // An image ID running past the footer overlaps it.
    let mut overlap = tga(&tga_of(2, 32, 0x28, 1, 1, &[]));
    overlap[0] = 20;
    refused(read_tga(&with_footer(overlap, 0, 0)), "TGA sections overlap");
}

#[test]
fn tga_types_depths_and_descriptors_outside_the_format_are_refused() {
    let unsupported = "unsupported TGA image type or pixel depth";
    let descriptor = "unsupported TGA image descriptor";
    let entries = [0; 6];
    let mapped = |depth, palette_depth, descriptor| Tga {
        palette_flag: 1,
        palette_len: 2,
        palette_depth,
        palette: &entries,
        ..tga_of(1, depth, descriptor, 1, 1, &[0, 0])
    };
    refused(read_tga(&tga(&mapped(8, 8, 0))), unsupported);
    refused(read_tga(&tga(&mapped(24, 24, 0))), unsupported);
    refused(
        read_tga(&tga(&Tga {
            palette_flag: 0,
            ..mapped(8, 24, 0)
        })),
        unsupported,
    );
    refused(read_tga(&tga(&mapped(8, 24, 1))), descriptor);
    refused(read_tga(&tga(&mapped(8, 16, 2))), descriptor);
    assert!(read_tga(&tga(&mapped(8, 16, 1))).is_ok());
    assert!(read_tga(&tga(&mapped(8, 15, 0))).is_ok());
    refused(read_tga(&tga(&mapped(8, 32, 9))), descriptor);

    let true_colour = |depth, descriptor| tga(&tga_of(2, depth, descriptor, 1, 1, &[0; 4]));
    refused(read_tga(&true_colour(8, 0)), unsupported);
    refused(read_tga(&true_colour(24, 1)), descriptor);
    refused(read_tga(&true_colour(15, 1)), descriptor);
    refused(read_tga(&true_colour(16, 2)), descriptor);
    refused(read_tga(&true_colour(32, 9)), descriptor);
    assert!(read_tga(&true_colour(32, 8)).is_ok());
    // A true-colour image may carry a colour map it does not use, but not a flag above 1.
    let ignored = [0; 3];
    let with_map = |flag| Tga {
        palette_flag: flag,
        palette_len: 1,
        palette_depth: 24,
        palette: &ignored,
        ..tga_of(2, 24, 0x20, 1, 1, &[1, 2, 3])
    };
    assert_eq!(pixels(&read_tga(&tga(&with_map(1))).unwrap()), [[3, 2, 1, 255]]);
    refused(read_tga(&tga(&with_map(2))), unsupported);

    let grey = |depth, descriptor| tga(&tga_of(3, depth, descriptor, 1, 1, &[0; 2]));
    refused(read_tga(&grey(24, 0)), unsupported);
    refused(read_tga(&grey(8, 1)), descriptor);
    refused(read_tga(&grey(16, 9)), descriptor);
    refused(
        read_tga(&tga(&Tga {
            palette_flag: 1,
            ..tga_of(3, 8, 0, 1, 1, &[0])
        })),
        unsupported,
    );

    for image_type in [0, 4, 18, 26] {
        assert!(
            read_tga(&tga(&tga_of(image_type, 24, 0, 1, 1, &[0; 3]))).is_err(),
            "{image_type}"
        );
    }
    refused(read_tga(&tga(&tga_of(18, 24, 0, 1, 1, &[0; 3]))), descriptor);
    for bits in [0x40, 0x80] {
        refused(read_tga(&true_colour(24, bits)), descriptor);
    }
}

#[test]
fn a_misnamed_tga_is_a_true_colour_32_bit_tga_2_file() {
    let raw = || tga(&tga_of(2, 32, 0x28, 1, 1, &[1, 2, 3, 4]));
    assert!(is_misnamed_tga(&with_footer(raw(), 0, 0)));
    assert!(!is_misnamed_tga(&raw()));
    let rle = tga(&tga_of(10, 32, 0x28, 2, 1, &[0x81, 1, 2, 3, 4]));
    assert!(is_misnamed_tga(&with_footer(rle, 0, 0)));
    let deep24 = tga(&tga_of(2, 24, 0x20, 1, 1, &[1, 2, 3]));
    assert!(!is_misnamed_tga(&with_footer(deep24, 0, 0)));
    let grey = tga(&tga_of(3, 16, 0x28, 2, 1, &[1, 2, 3, 4]));
    assert!(!is_misnamed_tga(&with_footer(grey, 0, 0)));
    let short = tga(&tga_of(2, 32, 0x28, 2, 1, &[1, 2, 3, 4]));
    assert!(!is_misnamed_tga(&with_footer(short, 0, 0)));
}
