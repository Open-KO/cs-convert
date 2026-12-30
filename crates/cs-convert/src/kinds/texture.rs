//! Stock texture assets (MAP-020 through MAP-024).

use std::{
    borrow::Cow,
    io::{BufReader, Read, Seek, SeekFrom},
};

use crate::index::DataFile;

use cs_formats::texture::{
    self, AlphaHint, ColorSpace, Metadata, Packed16, Payload, PixelFormat, Supercompression, TextureInfo,
    TextureShape, WriteTexture,
};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::textures::{
    dxt::{self, Format as DxtFormat, Layout, Record},
    image::{self, Image},
};
use ko_formats::zones::SNOW_TEXTURE;
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target, escape_path, texture_record_id},
    index::{ClientIndex, extension},
    plugin::{ConversionContext, Converted, DeviationNote, Format, FormatResult, Parsed},
};

#[path = "texture/pixels.rs"]
mod pixels;

const MISNAMED_TGA: &str = "MAP-024: .dxt contains a TGA 2.0 image and is unreadable by the stock NTF loader";
const MAX_DIRECT_FILE_BYTES: u64 = 64 * 1024 * 1024;

pub struct TextureFormat;

pub enum TextureInput {
    Dxt(Record),
    Group(Vec<Record>),
    Direct(Image),
    MisnamedTga,
}

impl Format for TextureFormat {
    type Data = TextureInput;

    const KIND: &'static str = "texture";
    const EXTENSIONS: &'static [&'static str] = &["dxt", "gtt", "tga", "bmp"];

    /// Textures are reached through references, except MAP-129's texture cursors when they stand in for the
    /// program's: the cursor map names them, and nothing else does (CONV-012).
    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        crate::profile::cursors::stand_in_roots(index)
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        self.read_named("texture.dxt", file)
    }

    fn read_named(&self, source: &str, mut file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let len = file.len()?;
        let data = match extension(source) {
            Some("dxt") => match dxt::read(BufReader::new(&mut file), len) {
                Ok(record) => TextureInput::Dxt(record),
                Err(error) => {
                    if !(26..=MAX_DIRECT_FILE_BYTES).contains(&len) {
                        return Err(error.into());
                    }
                    let mut footer = [0; 18];
                    file.seek(SeekFrom::End(-18))?;
                    file.read_exact(&mut footer)?;
                    if &footer != b"TRUEVISION-XFILE.\0" {
                        return Err(error.into());
                    }
                    file.rewind()?;
                    let bytes = read_image_bytes(file, len)?;
                    if source == SNOW_TEXTURE {
                        TextureInput::Direct(image::read_tga(&bytes)?)
                    } else if image::is_misnamed_tga(&bytes) {
                        TextureInput::MisnamedTga
                    } else {
                        return Err(error.into());
                    }
                }
            },
            Some("gtt") => TextureInput::Group(dxt::read_group(BufReader::new(file), len)?),
            Some("tga") => TextureInput::Direct(image::read_tga(&read_image_bytes(file, len)?)?),
            Some("bmp") => TextureInput::Direct(image::read_bmp(&read_image_bytes(file, len)?)?),
            _ => return Err("unsupported stock texture extension".into()),
        };
        let known_defects = match &data {
            TextureInput::Dxt(record) => defects(record),
            TextureInput::Group(records) => records
                .iter()
                .enumerate()
                .flat_map(|(i, record)| {
                    defects(record)
                        .into_iter()
                        .map(move |defect| format!("record {i}: {defect}"))
                })
                .collect(),
            TextureInput::Direct(_) => Vec::new(),
            TextureInput::MisnamedTga => vec![MISNAMED_TGA.to_owned()],
        };
        Ok(Parsed {
            data,
            references: Vec::new(),
            known_defects,
        })
    }

    fn is_available(&self, data: &Self::Data) -> bool {
        !matches!(data, TextureInput::MisnamedTga)
    }

    fn convert(
        &self,
        source: &str,
        data: &Self::Data,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let mapping = MappedSource::new(context.index, source)?;
        let mut converted = Converted::default();
        if mapping.escaped {
            converted.deviations.push(DeviationNote {
                requirement: "CONV-020".into(),
                reason: crate::cli::sound::ESCAPED.into(),
            });
        }
        if mapping.disambiguated {
            converted.deviations.push(DeviationNote {
                requirement: "CONV-020".into(),
                reason: PAIRED.into(),
            });
        }
        match data {
            TextureInput::Dxt(record) => {
                if context.texture_uses.get(source).is_some_and(|usage| usage.mixed) {
                    converted.deviations.push(DeviationNote {
                        requirement: "MAP-025".into(),
                        reason: MIXED_USE.into(),
                    });
                }
                converted
                    .assets
                    .push(convert_dxt(mapping.id(None)?, source, record)?);
            }
            TextureInput::Group(records) => {
                for (i, record) in records.iter().enumerate() {
                    converted.assets.push(convert_dxt(
                        mapping.id(Some(i))?,
                        &format!("{source}#{i}"),
                        record,
                    )?);
                }
            }
            TextureInput::Direct(image) => {
                if source == SNOW_TEXTURE {
                    converted.deviations.push(DeviationNote {
                        requirement: "MAP-184".into(),
                        reason: "used MAP-023 for the weather snow image's TGA payload under a DXT name"
                            .into(),
                    });
                }
                converted
                    .assets
                    .push(convert_image(mapping.id(None)?, source, image)?);
            }
            TextureInput::MisnamedTga => {}
        }
        Ok(converted)
    }

    fn conversion_warnings(
        &self,
        source: &str,
        data: &Self::Data,
        context: &ConversionContext<'_>,
    ) -> Vec<String> {
        if let TextureInput::Dxt(record) = data
            && !record.has_mips
            && stock_reduced_character(context, source, record)
        {
            return vec![
                "MAP-025: character texture without mips is shown whole; the stock client drew a cropped prefix"
                    .into(),
            ];
        }
        Vec::new()
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(match data {
            TextureInput::Dxt(record) => inspect_record(record),
            TextureInput::Group(records) => json!({
                "records": records.iter().map(inspect_record).collect::<Vec<_>>(),
            }),
            TextureInput::Direct(image) => json!({
                "width": image.width,
                "height": image.height,
                "format": "RGBA8",
                "premultiplied_alpha": image.premultiplied,
                "byte_len": image.rgba.len(),
            }),
            TextureInput::MisnamedTga => json!({ "available": false, "warnings": [MISNAMED_TGA] }),
        })
    }
}

/// Resolve a texture reference to the same asset ID used by this converter.
/// For a group, supply its zero-based record number. Unavailable textures
/// (including a group record outside its range) resolve as missing.
pub fn referenced_asset_id(
    context: &ConversionContext<'_>,
    reference: &str,
    record: Option<usize>,
) -> FormatResult<Option<AssetId>> {
    let Some(source) = context.resolve(reference) else {
        return Ok(None);
    };
    let available = match (context.reference::<TextureInput>(source), record) {
        (Some(TextureInput::Group(records)), Some(i)) => i < records.len(),
        (Some(TextureInput::Dxt(_) | TextureInput::Direct(_)), None) => true,
        _ => false,
    };
    if !available {
        return Ok(None);
    }
    Ok(Some(MappedSource::new(context.index, source)?.id(record)?))
}

/// The asset ID a client texture is converted to, by the index alone, for a caller that checks the package has it.
/// `None` when the client has no such file.
pub fn source_asset_id(index: &ClientIndex, reference: &str) -> FormatResult<Option<AssetId>> {
    let Some(file) = index.lookup(reference) else {
        return Ok(None);
    };
    Ok(Some(MappedSource::new(index, file.key())?.id(None)?))
}

const PAIRED: &str =
    "kept the stock extension as <stem>.<ext>.ktx2 beside a texture of the same asset ID (Q-1212)";
const MIXED_USE: &str = "character and non-character uses share one texture at the highest quality their groups \
                         ask for, where the stock client used the first load's reduction";

struct MappedSource {
    path: String,
    escaped: bool,
    disambiguated: bool,
}

// MAP-585 gives the commander, party-leader and king symbols canonical texture IDs (Q-1162).
const NATION_SYMBOLS: [(&str, &str); 4] = [
    ("symbol_us/s_0_1_0.dxt", "ko/symbol/nation_1"),
    ("symbol_us/s_0_2_0.dxt", "ko/symbol/nation_2"),
    ("symbol_us/s_0_3_0.dxt", "ko/symbol/party_leader"),
    ("symbol_us/s_0_4_0.dxt", "ko/symbol/title_1"),
];

impl MappedSource {
    fn new(index: &ClientIndex, source: &str) -> FormatResult<Self> {
        let (stem, suffix) = source.rsplit_once('.').ok_or("texture source has no extension")?;
        if let Some((_, target)) = NATION_SYMBOLS.iter().find(|(input, _)| *input == source) {
            return Ok(Self {
                path: format!("{target}.{suffix}"),
                escaped: false,
                disambiguated: false,
            });
        }
        // CONV-020 (Q-1212): a `.dxt` keeps `<stem>.ktx2` and a `.tga` or `.bmp` beside it takes
        // `<stem>.<ext>.ktx2`. The numbered group IDs (MAP-001) and MAP-585's symbols keep theirs the same way.
        // Any other two files of one ID fail (`check_names`).
        let numbered_group = stem.rsplit_once('.').is_some_and(|(group, n)| {
            n.parse::<usize>().is_ok_and(|value| value.to_string() == n)
                && index.lookup(&format!("{group}.gtt")).is_some()
        });
        let disambiguated = suffix != "gtt"
            && (NATION_SYMBOLS
                .iter()
                .any(|(input, target)| *target == stem && index.lookup(input).is_some())
                || numbered_group
                || (suffix != "dxt" && index.lookup(&format!("{stem}.dxt")).is_some()));
        let mut path = escape_path(stem);
        let escaped = path != stem;
        if disambiguated {
            path.push('.');
            path.push_str(suffix);
        }
        path.push('.');
        path.push_str(suffix);
        Ok(Self {
            path,
            escaped,
            disambiguated,
        })
    }

    fn id(&self, record: Option<usize>) -> FormatResult<AssetId> {
        match record {
            Some(i) => texture_record_id(&self.path, i),
            None => Target::Texture.asset_id(&self.path),
        }
    }
}

fn read_image_bytes(file: DataFile, len: u64) -> FormatResult<Vec<u8>> {
    // Direct images are expanded to RGBA8. Bound the encoded allocation independently.
    if len > MAX_DIRECT_FILE_BYTES {
        return Err("encoded direct image exceeds size limit".into());
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(len + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != len {
        return Err("direct image length changed while reading".into());
    }
    Ok(bytes)
}

fn defects(record: &Record) -> Vec<String> {
    let mut defects = Vec::new();
    if record.name_length >= 256 {
        defects.push("oversized NTF object name ignored without advancing the header".into());
    }
    if record.has_unknown_signature() {
        defects.push("unknown NTF magic or version read with the stock version-3 layout".into());
    }
    defects
}

fn layout_json(layout: Layout) -> Value {
    json!({ "width": layout.width, "height": layout.height, "byte_len": layout.byte_len })
}

pub(crate) fn inspect_record(record: &Record) -> Value {
    json!({
        "name": record.name,
        "name_length": record.name_length,
        "magic": record.magic,
        "version": record.version,
        "format": format!("{:?}", record.format).to_ascii_uppercase(),
        "has_mips": record.has_mips,
        "crest": record.crest.as_ref().map(|crest| json!({ "id": crest.id, "revision": crest.revision })),
        "levels": record.levels.iter().map(|level| layout_json(level.layout)).collect::<Vec<_>>(),
        "fallback_format": record.format.fallback_format().map(|format| format!("{format:?}").to_ascii_uppercase()),
        "fallback_levels": record.fallback.iter().copied().map(layout_json).collect::<Vec<_>>(),
        "extra": record.extra.map(layout_json),
        "warnings": defects(record),
    })
}

/// A texture a character uses that the stock client drew one level down (MAP-021: both sides at least 16). The
/// converter keeps every stored level; `video.texture_quality_characters` halves at run time (Q-1210).
fn stock_reduced_character(context: &ConversionContext<'_>, source: &str, record: &Record) -> bool {
    context
        .texture_uses
        .get(source)
        .is_some_and(|usage| usage.character_first || usage.mixed)
        && record
            .levels
            .first()
            .is_some_and(|level| level.layout.width >= 16 && level.layout.height >= 16)
}

pub(crate) fn convert_dxt(id: AssetId, source: &str, record: &Record) -> FormatResult<Asset> {
    use DxtFormat::*;
    let (format, alpha) = match record.format {
        Dxt1 => (PixelFormat::Bc1Rgba, AlphaHint::Mask),
        Dxt2 | Dxt3 => (PixelFormat::Bc2, AlphaHint::Blend),
        Dxt4 | Dxt5 => (PixelFormat::Bc3, AlphaHint::Blend),
        A1R5G5B5 => (PixelFormat::Packed16(Packed16::A1R5G5B5), AlphaHint::Mask),
        A4R4G4B4 => (PixelFormat::Packed16(Packed16::A4R4G4B4), AlphaHint::Blend),
        A8R8G8B8 => (PixelFormat::Bgra8, AlphaHint::Blend),
        // MAP-020 (Q-1211): both become B8G8R8A8 with alpha 255; the stock pad byte is ignored.
        X8R8G8B8 | R8G8B8 => (PixelFormat::Bgra8, AlphaHint::Opaque),
    };

    // MAP-020, MAP-021 (Q-1210): the whole stored chain, never reduced.
    let levels = record.levels.as_slice();
    let layout = levels.first().ok_or("NTF texture has no base level")?.layout;
    let mut encoded = Vec::with_capacity(levels.len());
    for level in levels {
        let data = level
            .bytes
            .get(..level.layout.byte_len)
            .ok_or("truncated NTF source level")?;
        encoded.push(match record.format {
            X8R8G8B8 => {
                let mut rgba = data.to_vec();
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    pixel[3] = 255;
                }
                Cow::Owned(rgba)
            }
            R8G8B8 => Cow::Owned(
                data.as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
                    .collect(),
            ),
            _ => Cow::Borrowed(data),
        });
    }
    let premultiplied = matches!(record.format, Dxt2 | Dxt4);
    let average = pixels::average(format, layout.width, layout.height, &encoded[0]);
    let levels: Vec<_> = encoded.iter().map(|level| level.as_ref()).collect();
    write_asset(
        id,
        source,
        (layout.width, layout.height),
        format,
        premultiplied,
        (alpha, average),
        &levels,
    )
}

/// MAP-154 (Q-2582): how a picture sheet's cell was cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellChain {
    /// The stored levels copied, block by block; 0 for a cell decoded and written as RGBA with its own levels.
    pub copied: usize,
    /// The sides of the cell's last copied level, or of the cell itself where it was decoded.
    pub smallest: (u32, u32),
}

/// MAP-154 (Q-2582): cell `cell` of the picture sheet `record` of `columns` × `rows` equal cells, counted from the top
/// left, left to right and then down, as a texture of its own with the ID `id`. Each stored level is copied block by
/// block for as long as the cell's sides there are whole 4-texel blocks, and the chain ends at the last such level; a
/// cell that isn't whole blocks at the sheet's own size is decoded and written as RGBA with its own levels.
pub(crate) fn convert_cell(
    id: AssetId,
    source: &str,
    record: &Record,
    (columns, rows): (u32, u32),
    cell: u32,
) -> FormatResult<(Asset, CellChain)> {
    let (column, row) = (cell % columns, cell / columns);
    let (block, unit) = match record.format {
        DxtFormat::Dxt1 => (4, 8),
        DxtFormat::Dxt2 | DxtFormat::Dxt3 | DxtFormat::Dxt4 | DxtFormat::Dxt5 => (4, 16),
        DxtFormat::A1R5G5B5 | DxtFormat::A4R4G4B4 => (1, 2),
        DxtFormat::R8G8B8 => (1, 3),
        DxtFormat::A8R8G8B8 | DxtFormat::X8R8G8B8 => (1, 4),
    };
    let mut levels = Vec::new();
    for level in &record.levels {
        let (width, height) = (level.layout.width, level.layout.height);
        if width % columns != 0 || height % rows != 0 {
            break;
        }
        let (cell_width, cell_height) = (width / columns, height / rows);
        if cell_width % 4 != 0 || cell_height % 4 != 0 {
            break;
        }
        let stride = (width / block) as usize * unit;
        let (x0, y0) = (
            (column * cell_width / block) as usize,
            (row * cell_height / block) as usize,
        );
        let (span, lines) = (
            (cell_width / block) as usize * unit,
            (cell_height / block) as usize,
        );
        let mut bytes = Vec::with_capacity(span * lines);
        for line in y0..y0 + lines {
            let start = line * stride + x0 * unit;
            bytes.extend_from_slice(
                level
                    .bytes
                    .get(start..start + span)
                    .ok_or("truncated NTF source level")?,
            );
        }
        levels.push(ko_formats::textures::dxt::Level {
            layout: record.format.layout(cell_width, cell_height)?,
            bytes,
        });
    }
    if let Some(last) = levels.last() {
        let smallest = (last.layout.width, last.layout.height);
        let copied = levels.len();
        let cut = Record {
            name_length: record.name_length,
            name: record.name.clone(),
            magic: record.magic,
            version: record.version,
            format: record.format,
            has_mips: copied > 1,
            crest: None,
            levels,
            fallback: Vec::new(),
            extra: None,
        };
        return Ok((convert_dxt(id, source, &cut)?, CellChain { copied, smallest }));
    }
    // Not whole blocks at the sheet's own size: the cell is decoded from level 0 and written as RGBA.
    let base = record.levels.first().ok_or("NTF texture has no base level")?;
    let (width, height) = (base.layout.width, base.layout.height);
    let (format, premultiplied) = cell_pixels(record.format);
    let normalised = normalised_level(
        record.format,
        &base.bytes[..base.layout.byte_len.min(base.bytes.len())],
    );
    let rgba = pixels::decode_rgba(format, width, height, &normalised);
    let (left, right) = (column * width / columns, (column + 1) * width / columns);
    let (top, bottom) = (row * height / rows, (row + 1) * height / rows);
    let (cell_width, cell_height) = (right - left, bottom - top);
    let mut cut = Vec::with_capacity((cell_width * cell_height * 4) as usize);
    for y in top..bottom {
        let start = ((y * width + left) * 4) as usize;
        cut.extend_from_slice(&rgba[start..start + (cell_width * 4) as usize]);
    }
    let image = Image {
        width: cell_width,
        height: cell_height,
        rgba: cut,
        premultiplied,
    };
    Ok((
        convert_image(id, source, &image)?,
        CellChain {
            copied: 0,
            smallest: (cell_width, cell_height),
        },
    ))
}

/// The pixel format [`convert_dxt`] writes a stock format as, and whether its colours are premultiplied.
fn cell_pixels(format: DxtFormat) -> (PixelFormat, bool) {
    use DxtFormat::*;
    match format {
        Dxt1 => (PixelFormat::Bc1Rgba, false),
        Dxt2 | Dxt3 => (PixelFormat::Bc2, matches!(format, Dxt2)),
        Dxt4 | Dxt5 => (PixelFormat::Bc3, matches!(format, Dxt4)),
        A1R5G5B5 => (PixelFormat::Packed16(Packed16::A1R5G5B5), false),
        A4R4G4B4 => (PixelFormat::Packed16(Packed16::A4R4G4B4), false),
        A8R8G8B8 | X8R8G8B8 | R8G8B8 => (PixelFormat::Bgra8, false),
    }
}

/// A stored level's bytes as [`convert_dxt`] writes them: X8R8G8B8 with alpha 255, R8G8B8 widened to four bytes.
fn normalised_level(format: DxtFormat, data: &[u8]) -> Vec<u8> {
    match format {
        DxtFormat::X8R8G8B8 => data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[b, g, r, _]| [b, g, r, 255])
            .collect(),
        DxtFormat::R8G8B8 => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect(),
        _ => data.to_vec(),
    }
}

fn convert_image(id: AssetId, source: &str, image: &Image) -> FormatResult<Asset> {
    let mips = pixels::triangle_mips(image.width, image.height, &image.rgba);
    let levels: Vec<_> = std::iter::once(image.rgba.as_slice())
        .chain(mips.iter().map(Vec::as_slice))
        .collect();
    let mut alpha = AlphaHint::Opaque;
    let base_average = pixels::average(PixelFormat::Rgba8, image.width, image.height, &image.rgba);
    for level in &levels {
        for pixel in level.as_chunks::<4>().0 {
            match pixel[3] {
                255 => {}
                0 if alpha == AlphaHint::Opaque => alpha = AlphaHint::Mask,
                0 => {}
                _ => alpha = AlphaHint::Blend,
            }
        }
    }
    write_asset(
        id,
        source,
        (image.width, image.height),
        PixelFormat::Rgba8,
        image.premultiplied,
        (alpha, base_average),
        &levels,
    )
}

fn write_asset(
    id: AssetId,
    source: &str,
    (width, height): (u32, u32),
    format: PixelFormat,
    premultiplied_alpha: bool,
    (alpha, average): (AlphaHint, [u8; 4]),
    levels: &[&[u8]],
) -> FormatResult<Asset> {
    let provenance = format!("cs-convert: {source}");
    let bytes = texture::write(&WriteTexture {
        info: TextureInfo {
            width,
            height,
            shape: TextureShape::D2,
            payload: Payload::Native(format),
            color_space: ColorSpace::Srgb,
            color_primaries: 1,
            premultiplied_alpha,
            metadata: Metadata {
                alpha: Some(alpha),
                source: Some(&provenance),
                average_rgba: Some(average),
                orientation: Some("rd"),
                ..Metadata::default()
            },
        },
        supercompression: Supercompression::None,
        levels,
        global_data: &[],
    })?;
    Ok(Asset {
        id,
        kind: AssetKind::Texture,
        role: Role::Client,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cs_formats::texture::{AlphaHint, ColorSpace, Packed16, Payload, PixelFormat};

    use super::{TextureFormat, referenced_asset_id};
    use crate::{
        plugin::TextureUse,
        report::RunOptions,
        test_support::{Client, Parsed, convert_with},
        writer::Package,
        zone::zone_fixture,
    };

    /// A stock NTF record (51a §1): name, magic and version 3, size, format code, mip flag, then the pixel bytes.
    fn ntf(code: [u8; 4], (width, height): (u32, u32), mips: bool, pixels: &[u8]) -> Vec<u8> {
        let mut bytes = 4_i32.to_le_bytes().to_vec();
        bytes.extend(b"testNTF\x03");
        for word in [width, height, u32::from_le_bytes(code), u32::from(mips)] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend(pixels);
        bytes
    }

    /// MAP-154 (Q-2582): a 64 × 64 DXT1 sheet of 4 × 4 cells, each block holding its level and place: cell n's levels
    /// are its own blocks copied for as long as its sides are whole blocks (16, 8 and 4 texels), and the chain ends
    /// there; a sheet whose cells aren't whole blocks gives an RGBA cell of the cell's size.
    #[test]
    fn map_154_q_2582_a_sheet_s_cells_are_cut_by_blocks() {
        // The stored chain down to 4 × 4, then the 16-bit fallback copy of every level but the first (51a §1).
        let mut pixels = Vec::new();
        let mut side = 64_u32;
        let mut level = 0_u8;
        while side >= 4 {
            let blocks = side / 4;
            for y in 0..blocks {
                for x in 0..blocks {
                    pixels.extend([level, x as u8, y as u8, 0, 0, 0, 0, 0]);
                }
            }
            side /= 2;
            level += 1;
        }
        for side in [32_usize, 16, 8, 4] {
            pixels.extend(vec![0; side * side * 2]);
        }
        let bytes = ntf(*b"DXT1", (64, 64), true, &pixels);
        let record = super::dxt::read(bytes.as_slice(), bytes.len() as u64).unwrap();
        for cell in [0, 5, 6] {
            let (column, row) = (cell % 4, cell / 4);
            let (asset, chain) = super::convert_cell(
                "fx/sheet_cell.ktx2".parse().unwrap(),
                "fx/sheet.dxt",
                &record,
                (4, 4),
                cell,
            )
            .unwrap();
            assert_eq!(
                chain,
                super::CellChain {
                    copied: 3,
                    smallest: (4, 4)
                },
                "{cell}"
            );
            let texture = cs_formats::texture::read(&asset.bytes).unwrap();
            let got = levels(&texture);
            assert_eq!(got.len(), 3, "{cell}");
            for (level, (width, height, stored)) in got.into_iter().enumerate() {
                let side = 16 >> level;
                assert_eq!((width, height), (side, side), "{cell} {level}");
                let blocks = side / 4;
                let expected: Vec<u8> = (0..blocks)
                    .flat_map(|y| {
                        (0..blocks).flat_map(move |x| {
                            [
                                level as u8,
                                (column * blocks + x) as u8,
                                (row * blocks + y) as u8,
                                0,
                                0,
                                0,
                                0,
                                0,
                            ]
                        })
                    })
                    .collect();
                assert_eq!(stored, expected, "{cell} {level}");
            }
        }
        // 24 × 24 in 4 × 4 cells of 6 texels: decoded and written as RGBA with its own levels.
        let pixels = vec![0_u8; 6 * 6 * 8 + 12 * 12 * 2];
        let bytes = ntf(*b"DXT1", (24, 24), false, &pixels);
        let record = super::dxt::read(bytes.as_slice(), bytes.len() as u64).unwrap();
        let (asset, chain) = super::convert_cell(
            "fx/odd_cell.ktx2".parse().unwrap(),
            "fx/odd.dxt",
            &record,
            (4, 4),
            3,
        )
        .unwrap();
        assert_eq!(
            chain,
            super::CellChain {
                copied: 0,
                smallest: (6, 6)
            }
        );
        let texture = cs_formats::texture::read(&asset.bytes).unwrap();
        assert_eq!(texture.info().payload, Payload::Native(PixelFormat::Rgba8));
        assert_eq!(levels(&texture)[0].0, 6);
    }

    /// A 32-bit uncompressed TGA (bottom-up) of `width` × 1 grey pixels, with the TGA 2.0 footer.
    fn grey_tga(values: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 18];
        bytes[2] = 2;
        bytes[12..14].copy_from_slice(&(values.len() as u16).to_le_bytes());
        bytes[14] = 1;
        bytes[16] = 32;
        bytes[17] = 8;
        for &value in values {
            bytes.extend([value, value, value, 255]);
        }
        bytes.extend([0; 8]);
        bytes.extend(b"TRUEVISION-XFILE.\0");
        bytes
    }

    fn texture<'a>(package: &'a Package, id: &str) -> cs_formats::texture::Texture<'a> {
        let asset = package
            .asset(&id.parse().unwrap())
            .unwrap_or_else(|| panic!("{id}"));
        cs_formats::texture::read(&asset.bytes).unwrap()
    }

    fn levels(texture: &cs_formats::texture::Texture) -> Vec<(u32, u32, Vec<u8>)> {
        texture
            .levels()
            .iter()
            .map(|level| (level.width, level.height, level.stored_bytes.to_vec()))
            .collect()
    }

    fn all_textures() -> RunOptions {
        RunOptions {
            all: true,
            only: ["texture".to_owned()].into(),
            ..RunOptions::default()
        }
    }

    /// MAP-020 (Q-1211): each NTF format code to its KTX2 format, alpha hint and premultiplication, sRGB; the stored
    /// mip chain copied level by level, X8R8G8B8 and R8G8B8 widened with alpha 255; the low-hardware fallback copy
    /// and the extra 256×256 copy dropped. MAP-022: each `.gtt` record its own asset. MAP-023 (Q-1311): `.tga` and
    /// `.bmp` decoded to RGBA8 with a triangle-filtered, edge-mirrored mip chain on the stored 8-bit values.
    #[test]
    fn map_020_022_023_stock_textures_convert_in_process() {
        use AlphaHint::{Blend, Mask, Opaque};
        // (code, stored bytes per texel or per 4×4 block, KTX2 format, alpha, premultiplied)
        let variants: [([u8; 4], usize, PixelFormat, AlphaHint, bool); 10] = [
            (*b"DXT1", 8, PixelFormat::Bc1Rgba, Mask, false),
            (*b"DXT2", 16, PixelFormat::Bc2, Blend, true),
            (*b"DXT3", 16, PixelFormat::Bc2, Blend, false),
            (*b"DXT4", 16, PixelFormat::Bc3, Blend, true),
            (*b"DXT5", 16, PixelFormat::Bc3, Blend, false),
            (
                25_u32.to_le_bytes(),
                2,
                PixelFormat::Packed16(Packed16::A1R5G5B5),
                Mask,
                false,
            ),
            (
                26_u32.to_le_bytes(),
                2,
                PixelFormat::Packed16(Packed16::A4R4G4B4),
                Blend,
                false,
            ),
            (21_u32.to_le_bytes(), 4, PixelFormat::Bgra8, Blend, false),
            (22_u32.to_le_bytes(), 4, PixelFormat::Bgra8, Opaque, false),
            (20_u32.to_le_bytes(), 3, PixelFormat::Bgra8, Opaque, false),
        ];
        let client = Client::new();
        let mut expected = Vec::new();
        for (index, &(code, unit, ..)) in variants.iter().enumerate() {
            let block = code.starts_with(b"DXT");
            // An 8×8 base and its 4×4 level; a DXT file also stores the 16-bit fallback of the 4×4 level.
            let sizes = [(8_u32, 8_u32), (4, 4)];
            let stored: Vec<Vec<u8>> = sizes
                .iter()
                .enumerate()
                .map(|(level, &(width, height))| {
                    let units = if block {
                        (width * height / 16) as usize
                    } else {
                        (width * height) as usize
                    };
                    (0..units * unit)
                        .map(|byte| (byte * 7 + level * 3 + index) as u8)
                        .collect()
                })
                .collect();
            let mut pixels = stored.concat();
            if block {
                pixels.extend([0x9a; 4 * 4 * 2]);
            }
            client.file(&format!("tex/case{index}.dxt"), ntf(code, (8, 8), true, &pixels));
            expected.push((index, stored));
        }
        // Without mips: a DXT1 file's half-size fallback and a 512-wide 16-bit file's extra 256×256 copy.
        let bc_base = [0x5a; 4 * 2 * 8];
        client.file(
            "tex/single.dxt",
            ntf(
                *b"DXT1",
                (16, 8),
                false,
                &[&bc_base[..], &[0x9a; 8 * 4 * 2]].concat(),
            ),
        );
        let wide_base = [0x21; 512 * 2];
        client.file(
            "tex/wide.dxt",
            ntf(
                25_u32.to_le_bytes(),
                (512, 1),
                false,
                &[&wide_base[..], &[0x9a; 256 * 256 * 2]].concat(),
            ),
        );
        // MAP-022: a group of two records.
        let first = ntf(*b"DXT1", (4, 4), false, &[[0x11; 8], [0x9a; 8]].concat());
        let second = ntf(21_u32.to_le_bytes(), (2, 1), false, &[1, 2, 3, 4, 5, 6, 7, 8]);
        client.file("tex/sheet.gtt", [first, second].concat());
        // MAP-023.
        client.file("tex/grey.tga", grey_tga(&[0, 64, 128, 255]));
        client.file("tex/pal.bmp", zone_fixture::bmp());

        let (package, report) = convert_with(&client, all_textures());
        assert!(report.errors.is_empty(), "{:?}", report.errors);

        for (index, stored) in expected {
            let (code, _, format, alpha, premultiplied) = variants[index];
            let texture = texture(&package, &format!("tex/case{index}.ktx2"));
            let info = texture.info();
            assert_eq!(info.payload, Payload::Native(format), "{index}");
            assert_eq!(info.metadata.alpha, Some(alpha), "{index}");
            assert_eq!(info.premultiplied_alpha, premultiplied, "{index}");
            assert_eq!(info.color_space, ColorSpace::Srgb, "{index}");
            let written: Vec<Vec<u8>> = stored
                .into_iter()
                .map(|level| match u32::from_le_bytes(code) {
                    22 => level
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| [p[0], p[1], p[2], 255])
                        .collect(),
                    20 => level
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .flat_map(|p| [p[0], p[1], p[2], 255])
                        .collect(),
                    _ => level,
                })
                .collect();
            assert_eq!(
                levels(&texture),
                [(8, 8, written[0].clone()), (4, 4, written[1].clone())],
                "{index}"
            );
        }
        assert_eq!(
            levels(&texture(&package, "tex/single.ktx2")),
            [(16, 8, bc_base.to_vec())]
        );
        assert_eq!(
            levels(&texture(&package, "tex/wide.ktx2")),
            [(512, 1, wide_base.to_vec())]
        );

        assert_eq!(
            levels(&texture(&package, "tex/sheet.0.ktx2")),
            [(4, 4, vec![0x11; 8])]
        );
        let second = texture(&package, "tex/sheet.1.ktx2");
        assert_eq!(second.info().payload, Payload::Native(PixelFormat::Bgra8));
        assert_eq!(levels(&second), [(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8])]);
        assert!(package.asset(&"tex/sheet.ktx2".parse().unwrap()).is_none());

        // 4 → 2 → 1 texels: weights 8:6:2 and 2:6:8 over 16, then 1:1, rounded; no sRGB decoding.
        let grey = texture(&package, "tex/grey.ktx2");
        assert_eq!(grey.info().payload, Payload::Native(PixelFormat::Rgba8));
        let rgba = |values: &[u8]| values.iter().flat_map(|&v| [v, v, v, 255]).collect::<Vec<_>>();
        assert_eq!(
            levels(&grey),
            [
                (4, 1, rgba(&[0, 64, 128, 255])),
                (2, 1, rgba(&[40, 184])),
                (1, 1, rgba(&[112]))
            ]
        );
        assert_eq!(
            levels(&texture(&package, "tex/pal.ktx2")),
            [(1, 1, vec![2, 3, 4, 255])]
        );
    }

    /// MAP-024: a misnamed image (a TGA under a `.dxt` name) is not converted and references to it resolve as
    /// missing, while a readable texture beside it resolves.
    #[test]
    fn map_024_misnamed_image_is_not_converted_and_resolves_missing() {
        let client = Client::new();
        client.file("misc/odd.dxt", zone_fixture::tga());
        client.file("misc/fine.dxt", zone_fixture::dxt());
        let index = client.index();
        let mut parsed = Parsed::default();
        parsed
            .read(&index, &TextureFormat, "misc/odd.dxt")
            .read(&index, &TextureFormat, "misc/fine.dxt");
        assert_eq!(parsed.0["misc/odd.dxt"].known_defects, [super::MISNAMED_TGA]);
        assert!(!parsed.0["misc/odd.dxt"].available);
        let uses = BTreeMap::new();
        let (converted, _) = parsed
            .convert(&index, &TextureFormat, "misc/odd.dxt", &uses)
            .unwrap();
        assert!(converted.assets.is_empty());
        parsed.with_context(&index, &uses, None, |context| {
            assert_eq!(referenced_asset_id(context, "misc/odd.dxt", None).unwrap(), None);
            assert_eq!(
                referenced_asset_id(context, "MISC\\FINE.DXT", None)
                    .unwrap()
                    .unwrap()
                    .as_str(),
                "misc/fine.ktx2"
            );
        });
    }

    /// MAP-025 (Q-1210): a character texture without mips keeps its whole stored image, and the stock reduction it
    /// replaces is reported; a texture both characters and other kinds use is reported too.
    #[test]
    fn map_025_character_texture_without_mips_is_whole_and_reported() {
        let client = Client::new();
        let base: Vec<u8> = (0..16 * 8).map(|byte| byte as u8).collect();
        client.file(
            "item/cloth.dxt",
            ntf(
                *b"DXT1",
                (16, 16),
                false,
                &[&base[..], &[0x9a; 8 * 8 * 2]].concat(),
            ),
        );
        let index = client.index();
        let mut parsed = Parsed::default();
        parsed.read(&index, &TextureFormat, "item/cloth.dxt");

        let (converted, warnings) = parsed
            .convert(&index, &TextureFormat, "item/cloth.dxt", &BTreeMap::new())
            .unwrap();
        assert!(warnings.is_empty() && converted.deviations.is_empty());

        let uses = BTreeMap::from([(
            "item/cloth.dxt",
            TextureUse {
                character_first: true,
                mixed: true,
            },
        )]);
        let (converted, warnings) = parsed
            .convert(&index, &TextureFormat, "item/cloth.dxt", &uses)
            .unwrap();
        assert_eq!(
            warnings,
            [
                "MAP-025: character texture without mips is shown whole; the stock client drew a cropped prefix"
            ]
        );
        assert!(
            converted
                .deviations
                .iter()
                .any(|note| note.requirement == "MAP-025" && note.reason == super::MIXED_USE)
        );
        let texture = cs_formats::texture::read(&converted.assets[0].bytes).unwrap();
        assert_eq!(levels(&texture), [(16, 16, base)]);
    }
}
