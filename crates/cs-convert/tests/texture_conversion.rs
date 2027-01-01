#[path = "common/program.rs"]
mod program;

use std::{fs, io::Read, path::Path, process::Command};

use cs_convert::{
    cli,
    index::ClientIndex,
    ko_formats::textures::dxt,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed, Registry},
    texture::TextureFormat,
};
use cs_formats::texture::{self, AlphaHint, ColorSpace, Payload, PixelFormat, Supercompression};
use serde_json::Value;

const BC1: [u8; 4] = *b"DXT1";
const BC2: [u8; 4] = *b"DXT3";
const BGRA: [u8; 4] = 21_u32.to_le_bytes();
const PACKED_1555: [u8; 4] = 25_u32.to_le_bytes();

fn write(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn record(code: [u8; 4], size: (i32, i32), mips: i32, pixels: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(4_i32.to_le_bytes());
    bytes.extend(b"demoNTF\x03");
    bytes.extend(size.0.to_le_bytes());
    bytes.extend(size.1.to_le_bytes());
    bytes.extend(code);
    bytes.extend(mips.to_le_bytes());
    bytes.extend(pixels);
    bytes
}

fn convert(client: &Path, out: &Path, args: &[&str]) -> u8 {
    let result = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(["convert", "--client"])
        .arg(client)
        .arg("--out")
        .arg(out)
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.status.code().unwrap() as u8
}

fn inspect(root: &Path, name: &str) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("inspect")
        .arg(root.join(name))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn report(out: &Path) -> Value {
    serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap()
}

fn asset(out: &Path, id: &str) -> Vec<u8> {
    let bytes = fs::read(out.join("ko1534.base").join(id)).unwrap();
    texture::validate(&bytes).unwrap();
    bytes
}

#[test]
fn texture_map_585_commander_symbols_use_canonical_ids() {
    let dir = tempfile::tempdir().unwrap();
    let client = dir.path().join("client");
    let out = dir.path().join("out");
    let dxt = record(BC1, (4, 4), 0, &[0; 16]);
    write(&client, "Symbol_US/S_0_1_0.DXT", &dxt);
    write(&client, "Symbol_US/S_0_2_0.DXT", &dxt);
    write(&client, "ko/symbol/nation_1.dxt", &dxt);
    program::write_program(&client);
    assert_eq!(convert(&client, &out, &["--only", "texture", "--all"]), 0);
    asset(&out, "ko/symbol/nation_1.ktx2");
    asset(&out, "ko/symbol/nation_2.ktx2");
    asset(&out, "ko/symbol/nation_1.dxt.ktx2");
    assert!(!out.join("ko1534.base/symbol_us/s_0_1_0.ktx2").exists());
}

struct Variant {
    code: [u8; 4],
    base: &'static [u8],
    mip: &'static [u8],
    format: PixelFormat,
    alpha: AlphaHint,
    average: [u8; 4],
}

#[test]
fn texture_map_020_and_tex_005_convert_every_ntf_format_and_preserve_bc_bytes() {
    use AlphaHint::{Blend, Mask, Opaque};
    use PixelFormat::{Bc1Rgba, Bc2, Bc3, Bgra8, Packed16};
    let variants = [
        Variant {
            code: BC1,
            base: &[0, 248, 0, 0, 0, 0, 0, 0],
            mip: &[224, 7, 0, 0, 0, 0, 0, 0],
            format: Bc1Rgba,
            alpha: Mask,
            average: [255, 0, 0, 255],
        },
        Variant {
            code: *b"DXT2",
            base: &[
                0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0, 128, 0, 0, 0, 0, 0, 0,
            ],
            mip: &[0x44; 16],
            format: Bc2,
            alpha: Blend,
            average: [132, 0, 0, 136],
        },
        Variant {
            code: BC2,
            base: &[
                0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 31, 0, 0, 0, 0, 0, 0, 0,
            ],
            mip: &[0xff; 16],
            format: Bc2,
            alpha: Blend,
            average: [0, 0, 255, 85],
        },
        Variant {
            code: *b"DXT4",
            base: &[137, 41, 0, 0, 0, 0, 0, 0, 0, 128, 0, 0, 0, 0, 0, 0],
            mip: &[0x7e; 16],
            format: Bc3,
            alpha: Blend,
            average: [132, 0, 0, 137],
        },
        Variant {
            code: *b"DXT5",
            base: &[
                160, 0, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24, 224, 7, 0, 0, 0, 0, 0, 0,
            ],
            mip: &[0x1e; 16],
            format: Bc3,
            alpha: Blend,
            average: [0, 255, 0, 0],
        },
        Variant {
            code: PACKED_1555,
            base: &[0x30, 0xa0],
            mip: &[0, 0],
            format: Packed16(cs_formats::texture::Packed16::A1R5G5B5),
            alpha: Mask,
            average: [66, 8, 132, 255],
        },
        Variant {
            code: 26_u32.to_le_bytes(),
            base: &[0x2b, 0x47],
            mip: &[0, 0],
            format: Packed16(cs_formats::texture::Packed16::A4R4G4B4),
            alpha: Blend,
            average: [119, 34, 187, 68],
        },
        Variant {
            code: 20_u32.to_le_bytes(),
            base: &[83, 47, 11],
            mip: &[10, 20, 30],
            format: Bgra8,
            alpha: Opaque,
            average: [11, 47, 83, 255],
        },
        Variant {
            code: BGRA,
            base: &[84, 49, 12, 101],
            mip: &[5, 6, 7, 8],
            format: Bgra8,
            alpha: Blend,
            average: [12, 49, 84, 101],
        },
        Variant {
            code: 22_u32.to_le_bytes(),
            base: &[85, 50, 13, 0],
            mip: &[8, 9, 10, 11],
            format: Bgra8,
            alpha: Opaque,
            average: [13, 50, 85, 255],
        },
    ];
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    let mut expected = Vec::new();
    for (i, variant) in variants.iter().enumerate() {
        // 12×8 and 6×4 include non-square and partial block levels.
        let (base_count, mip_count) = if variant.code.starts_with(b"DXT") {
            (6, 2)
        } else {
            (96, 24)
        };
        for mipped in [false, true] {
            let base = variant.base.repeat(base_count);
            let mip = variant.mip.repeat(mip_count);
            let mut pixels = base.clone();
            if mipped {
                pixels.extend(&mip);
            }
            if variant.code.starts_with(b"DXT") {
                pixels.extend([0x9a; 6 * 4 * 2]);
            }
            let name = format!("case-{i}-{mipped}");
            write(
                &client,
                &format!("MiX/{name}.DXT"),
                record(variant.code, (12, 8), i32::from(mipped), &pixels),
            );
            expected.push((name, variant, base, mipped.then_some(mip)));
        }
    }
    program::write_program(&client);

    assert_eq!(
        convert(&client, &out, &["--all", "--only", "texture", "--jobs", "2"]),
        0
    );
    assert_eq!(report(&out)["kinds"]["texture"]["converted"], 20);
    for (name, variant, base, mip) in expected {
        let id = format!("mix/{name}.ktx2");
        let bytes = asset(&out, &id);
        let parsed = texture::read(&bytes).unwrap();
        let info = parsed.info();
        assert_eq!(info.payload, Payload::Native(variant.format));
        assert_eq!(info.color_space, ColorSpace::Srgb);
        assert_eq!(parsed.supercompression(), Supercompression::None);
        assert_eq!(info.metadata.orientation, Some("rd"));
        assert_eq!(info.metadata.alpha, Some(variant.alpha));
        assert_eq!(info.metadata.placeholder_rgba(), variant.average);
        assert_eq!(
            info.metadata.source.unwrap(),
            format!("cs-convert: mix/{name}.dxt")
        );
        assert_eq!(
            info.premultiplied_alpha,
            [*b"DXT2", *b"DXT4"].contains(&variant.code)
        );
        for (level, input) in parsed
            .levels()
            .iter()
            .zip(std::iter::once(base).chain(mip.clone()))
        {
            let output = match u32::from_le_bytes(variant.code) {
                // MAP-020 (Q-1211): R8G8B8 and X8R8G8B8 become B8G8R8A8 with alpha 255.
                20 => input
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|c| [c[0], c[1], c[2], 255])
                    .collect(),
                22 => input
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|c| [c[0], c[1], c[2], 255])
                    .collect(),
                _ => input,
            };
            assert_eq!(level.stored_bytes, output);
        }
        let sizes: Vec<_> = parsed
            .levels()
            .iter()
            .map(|level| (level.width, level.height))
            .collect();
        assert_eq!(
            sizes,
            if mip.is_some() {
                vec![(12, 8), (6, 4)]
            } else {
                vec![(12, 8)]
            }
        );
    }
}

#[test]
fn texture_map_020_022_and_conv_002_check_fallbacks_groups_crests_and_inspect() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    let bc_base = [7; 1024 / 4 * 8];
    let mut pixels = bc_base.to_vec();
    pixels.extend([9; 512 * 2 * 2]);
    pixels.extend([8; 256 * 256 * 2]);
    let bc_large = record(BC1, (1024, 4), 0, &pixels);
    write(&client, "blocks.dxt", &bc_large);
    let uncompressed_base = [2; 512 * 3 * 2];
    let mut pixels = uncompressed_base.to_vec();
    pixels.extend([3; 256 * 256 * 2]);
    write(&client, "pixels.dxt", record(PACKED_1555, (512, 3), 0, &pixels));

    let crest_base = [4; 32 * 32 * 2];
    let mut crest = record(PACKED_1555, (32, 32), 0, &crest_base);
    crest[11] = 4;
    crest.splice(28..28, [19_u32.to_le_bytes(), 29_u32.to_le_bytes()].concat());
    write(&client, "crest.dxt", &crest);
    write(&client, "Terrain/Sheet.GTT", [&bc_large[..], &crest].concat());
    write(&client, "Terrain/Single.GTT", &crest);
    program::write_program(&client);

    assert_eq!(convert(&client, &out, &["--only", "texture"]), 0);
    assert_eq!(report(&out)["kinds"]["texture"]["converted"], 0);
    assert_eq!(convert(&client, &out, &["--only", "texture", "--all"]), 0);
    let group = inspect(&client, "Terrain/Sheet.GTT");
    assert_eq!(group["records"][0]["fallback_levels"][0]["byte_len"], 2048);
    assert_eq!(group["records"][0]["extra"]["byte_len"], 131_072);
    assert_eq!(group["records"][1]["crest"]["id"], 19);
    assert_eq!(group["records"][1]["crest"]["revision"], 29);
    for (id, pixels) in [
        ("blocks.ktx2", bc_base.as_slice()),
        ("pixels.ktx2", &uncompressed_base),
        ("crest.ktx2", &crest_base),
        ("terrain/sheet.0.ktx2", &bc_base),
        ("terrain/sheet.1.ktx2", &crest_base),
        ("terrain/single.0.ktx2", &crest_base),
    ] {
        let bytes = asset(&out, id);
        let parsed = texture::read(&bytes).unwrap();
        assert_eq!(parsed.levels().len(), 1);
        assert_eq!(parsed.levels()[0].stored_bytes, pixels);
    }
    let bytes = asset(&out, "terrain/sheet.1.ktx2");
    assert_eq!(
        texture::read(&bytes).unwrap().info().metadata.source,
        Some("cs-convert: terrain/sheet.gtt#1")
    );
}

fn tga_32() -> Vec<u8> {
    let mut tga = [0; 18].to_vec();
    tga[2] = 2;
    tga[12] = 2;
    tga[14] = 1;
    tga[16] = 32;
    tga[17] = 0x38; // right to left, top to bottom, eight alpha bits
    tga.extend([10, 20, 30, 40, 50, 60, 70, 80]);
    tga.extend([0; 8]);
    tga.extend(b"TRUEVISION-XFILE.\0");
    tga
}

#[test]
fn texture_map_023_decodes_direct_images_and_makes_mirrored_triangle_mips() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    write(&client, "Fancy.TgA", tga_32());

    let mut bmp = vec![0; 54];
    bmp[..2].copy_from_slice(b"BM");
    for (offset, field) in [(2, 78_u32), (10, 54), (14, 40), (18, 4), (22, 2), (34, 24)] {
        bmp[offset..offset + 4].copy_from_slice(&field.to_le_bytes());
    }
    bmp[26..30].copy_from_slice(&[1, 0, 24, 0]);
    // BMP stores bottom row first and uses BGR component order.
    bmp.extend([4, 8, 0, 4, 8, 0, 4, 8, 0, 4, 8, 0]);
    bmp.extend([4, 8, 0, 4, 8, 80, 4, 8, 160, 4, 8, 240]);
    write(&client, "Ramp.BmP", &bmp);
    program::write_program(&client);

    assert_eq!(convert(&client, &out, &["--all", "--only", "texture"]), 0);
    assert_eq!(inspect(&client, "Fancy.TgA")["format"], "RGBA8");
    let bytes = asset(&out, "fancy.ktx2");
    let parsed = texture::read(&bytes).unwrap();
    assert_eq!(parsed.info().payload, Payload::Native(PixelFormat::Rgba8));
    assert_eq!(parsed.info().metadata.alpha, Some(AlphaHint::Blend));
    assert_eq!(parsed.info().metadata.placeholder_rgba(), [50, 40, 30, 60]);
    assert_eq!(parsed.levels()[0].stored_bytes, [70, 60, 50, 80, 30, 20, 10, 40]);
    assert_eq!(parsed.levels()[1].stored_bytes, [50, 40, 30, 60]);

    let bytes = asset(&out, "ramp.ktx2");
    let parsed = texture::read(&bytes).unwrap();
    assert_eq!(parsed.info().metadata.alpha, Some(AlphaHint::Opaque));
    assert_eq!(
        parsed.levels()[0].stored_bytes[..16],
        [0, 8, 4, 255, 80, 8, 4, 255, 160, 8, 4, 255, 240, 8, 4, 255]
    );
    assert_eq!(parsed.levels()[1].stored_bytes, [25, 8, 4, 255, 95, 8, 4, 255]);
    assert_eq!(parsed.levels()[2].stored_bytes, [60, 8, 4, 255]);
}

struct ReferenceFixture;

impl Format for ReferenceFixture {
    type Data = Vec<String>;
    const KIND: &'static str = "reference-fixture";
    const EXTENSIONS: &'static [&'static str] = &["testlist", "n3cpart", "n3cplug", "n3shape"];

    fn roots(&self, _index: &ClientIndex) -> Vec<String> {
        vec!["roots.testlist".into()]
    }

    fn read(&self, mut file: cs_convert::index::DataFile) -> FormatResult<Parsed<Self::Data>> {
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        let refs: Vec<_> = text.lines().map(str::to_owned).collect();
        Ok(Parsed {
            references: refs.clone(),
            known_defects: Vec::new(),
            data: refs,
        })
    }

    fn convert(
        &self,
        _: &str,
        references: &Self::Data,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        for reference in references {
            if reference.eq_ignore_ascii_case("Tex\\Misnamed.DXT") {
                assert!(context.resolve(reference).is_none());
            }
        }
        Ok(Converted::default())
    }

    fn inspect(&self, _: &Self::Data) -> FormatResult<Value> {
        Ok(Value::Null)
    }
}

fn convert_with_references(client: &Path, out: &Path) {
    let mut registry = Registry::default();
    registry.register(TextureFormat).unwrap();
    registry.register(ReferenceFixture).unwrap();
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let code = cli::run(
        &registry,
        [
            "cs-convert".as_ref(),
            "convert".as_ref(),
            "--client".as_ref(),
            client.as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
            "--strict".as_ref(),
        ],
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
}

#[test]
fn texture_map_021_025_and_conv_012_keep_every_stored_level_and_report_character_uses() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    write(
        &client,
        "roots.testlist",
        "First.n3cpart\nMiddle.n3shape\nLast.n3cplug",
    );
    write(
        &client,
        "First.n3cpart",
        "Tex\\Both.DXT\nTex\\Mip.DXT\nTex\\Small.DXT\nTex\\Raw.DXT",
    );
    write(&client, "Middle.n3shape", "Tex\\Both.DXT\nTex\\Other.DXT");
    write(&client, "Last.n3cplug", "Tex\\Other.DXT");
    let base: Vec<u8> = (0..128).collect();
    let n = record(BC1, (16, 16), 0, &[base.as_slice(), &[0xf1; 8 * 8 * 2]].concat());
    for name in ["Both", "Other", "Unused"] {
        write(&client, &format!("Tex/{name}.DXT"), &n);
    }
    let mip = [0x32; 32];
    let tail = [0x91; 8];
    let m = record(
        BC1,
        (16, 16),
        -1,
        &[base.as_slice(), &mip, &tail, &[0x53; 160]].concat(),
    );
    write(&client, "Tex/Mip.DXT", &m);
    let small = record(BC1, (12, 8), 0, &[0x25; 48 + 6 * 4 * 2]);
    write(&client, "Tex/Small.DXT", &small);
    let raw: Vec<u8> = (0..512).map(|i| ((i * 17) % 251) as u8).collect();
    write(&client, "Tex/Raw.DXT", record(PACKED_1555, (16, 16), 0, &raw));
    program::write_program(&client);

    convert_with_references(&client, &out);
    // MAP-021 (Q-1210): no size is baked; `video.texture_quality_characters` halves at run time.
    for (id, width, levels) in [
        ("both", 16, vec![&base[..]]),
        ("other", 16, vec![&base[..]]),
        ("mip", 16, vec![&base[..], &mip, &tail]),
        ("small", 12, vec![&[0x25; 48][..]]),
        ("raw", 16, vec![&raw[..]]),
    ] {
        let data = asset(&out, &format!("tex/{id}.ktx2"));
        let parsed = texture::read(&data).unwrap();
        assert_eq!(parsed.info().width, width);
        assert_eq!(
            parsed
                .levels()
                .iter()
                .map(|level| level.stored_bytes)
                .collect::<Vec<_>>(),
            levels
        );
    }
    assert!(!out.join("ko1534.base/tex/unused.ktx2").exists());
    let report = report(&out);
    assert!(
        report["unused_files"]
            .as_array()
            .unwrap()
            .contains(&Value::from("tex/unused.dxt"))
    );
    // MAP-025: textures both characters and other kinds use, and character textures without mips (which the
    // stock client cropped), are reported.
    assert_eq!(report["deviations"][0]["requirement"], "MAP-025");
    assert_eq!(
        report["deviations"][0]["files"],
        serde_json::json!(["tex/both.dxt", "tex/other.dxt"])
    );
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(
        warnings
            .iter()
            .map(|warning| warning["file"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["tex/both.dxt", "tex/other.dxt", "tex/raw.dxt"]
    );
    assert!(
        warnings
            .iter()
            .all(|warning| warning["reason"].as_str().unwrap().starts_with("MAP-025:"))
    );
}

#[test]
fn texture_map_024_and_conv_032_warn_and_follow_stock_failure_and_header_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    write(&client, "roots.testlist", "A.n3shape");
    write(
        &client,
        "A.n3shape",
        "Tex\\Misnamed.DXT\nTex\\Magic.DXT\nTex\\Version.DXT\nTex\\Name.DXT",
    );
    write(&client, "Tex/Misnamed.DXT", tga_32());
    let mut bad_magic = record(BGRA, (2, 2), 0, &[12; 16]);
    bad_magic[8..12].copy_from_slice(b"BAD\x04");
    write(&client, "Tex/Magic.DXT", &bad_magic);
    let mut bad_version = bad_magic.clone();
    bad_version[8..12].copy_from_slice(b"NTF\x01");
    write(&client, "Tex/Version.DXT", &bad_version);
    let mut long_name = record(BGRA, (2, 2), 0, &[34; 16]);
    long_name.splice(..8, 256_i32.to_le_bytes());
    write(&client, "Tex/Name.DXT", &long_name);
    program::write_program(&client);

    convert_with_references(&client, &out);
    let report = report(&out);
    assert_eq!(report["errors"], serde_json::json!([]));
    assert_eq!(report["warnings"].as_array().unwrap().len(), 4);
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|warning| warning["class"] == "known_defect")
    );
    assert_eq!(report["kinds"]["texture"]["converted"], 3);
    assert_eq!(report["kinds"]["texture"]["skipped"], 1);
    assert_eq!(report["missing_references"][0]["reason"], "failed_to_read");
    assert_eq!(report["missing_references"][0]["reference"], "Tex\\Misnamed.DXT");
    assert_eq!(inspect(&client, "Tex/Misnamed.DXT")["available"], false);
    assert_eq!(inspect(&client, "Tex/Magic.DXT")["crest"], Value::Null);
    assert_eq!(inspect(&client, "Tex/Name.DXT")["name"], "");
    assert!(!out.join("ko1534.base/tex/misnamed.ktx2").exists());
}

#[test]
fn texture_51a_strict_lengths_and_bounds_reject_invalid_records() {
    let mut bc = record(BC1, (12, 12), 3, &[0x11; 72 + 32 + 6 * 6 * 2]);
    let parsed = dxt::read(bc.as_slice(), bc.len() as u64).unwrap();
    assert_eq!(
        parsed
            .levels
            .iter()
            .map(|level| level.layout.byte_len)
            .collect::<Vec<_>>(),
        [72, 32]
    );
    assert_eq!(parsed.fallback[0].byte_len, 72);
    for size in 0..bc.len() {
        assert!(dxt::read(&bc[..size], size as u64).is_err());
    }
    bc.push(0);
    assert!(dxt::read(bc.as_slice(), bc.len() as u64).is_err());
    assert!(dxt::read_group(bc.as_slice(), bc.len() as u64).is_err());

    let mut declared_huge = record(BGRA, (i32::MAX, 1), 1, &[]);
    assert!(dxt::read(declared_huge.as_slice(), declared_huge.len() as u64).is_err());
    declared_huge[12..16].copy_from_slice(&16_384_i32.to_le_bytes());
    declared_huge[16..20].copy_from_slice(&16_384_i32.to_le_bytes());
    assert!(dxt::read(declared_huge.as_slice(), declared_huge.len() as u64).is_err());
    let mut unknown = record(999_u32.to_le_bytes(), (1, 1), 0, &[]);
    assert!(matches!(
        dxt::read(unknown.as_slice(), unknown.len() as u64),
        Err(dxt::Error::UnsupportedFormat(999))
    ));
    unknown[..4].copy_from_slice(&(-3_i32).to_le_bytes());
    unknown.drain(4..8);
    unknown[16..20].copy_from_slice(&BGRA);
    unknown.extend([0; 4]);
    assert!(
        dxt::read(unknown.as_slice(), unknown.len() as u64)
            .unwrap()
            .name
            .is_empty()
    );
}

// CONV-065 (51a §1.11): a version 7 texture is told by its header's version alone and is reported as found and not
// decoded; none of its pixel data is read, as a record or in a group.
#[test]
fn texture_conv_065_version_7_is_found_not_decoded() {
    let mut encrypted = record(BC1, (4, 4), 0, &[0x5a; 8 + 8]);
    encrypted[11] = 7;
    for result in [
        dxt::read(encrypted.as_slice(), encrypted.len() as u64).map(|_| ()),
        dxt::read_group(encrypted.as_slice(), encrypted.len() as u64).map(|_| ()),
    ] {
        let error = result.unwrap_err();
        assert!(matches!(error, dxt::Error::Encrypted));
        assert_eq!(error.to_string(), dxt::ENCRYPTED);
    }
    let temp = tempfile::tempdir().unwrap();
    write(temp.path(), "Locked.dxt", &encrypted);
    let file = fs::File::open(temp.path().join("Locked.dxt")).unwrap();
    let error = TextureFormat
        .read_named("tex/locked.dxt", file.into())
        .err()
        .unwrap();
    assert!(error.to_string().contains(dxt::ENCRYPTED), "{error}");
}

// T-CONV-06 (CONV-020, Q-1212): spaces (one before the extension) and upper case become `_` and lower case, a
// `.dxt` beside a `.tga` keeps `<stem>.ktx2` and the `.tga` takes `<stem>.tga.ktx2`.
#[test]
fn texture_t_conv_06_escapes_names_and_keeps_dxt_tga_pairs_apart() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    let ntf = record(BGRA, (1, 1), 0, &[1, 2, 3, 4]);
    for name in ["Skill Icon", "Skill Icon ", "Tile", "Sheet.0"] {
        write(&client, &format!("Foo Bar/{name}.DXT"), &ntf);
    }
    write(&client, "Foo Bar/Tile.TGA", tga_32());
    write(&client, "Foo Bar/Sheet.GTT", &ntf);
    program::write_program(&client);
    assert_eq!(convert(&client, &out, &["--all", "--only", "texture"]), 0);
    for id in [
        "skill_icon",
        "skill_icon_",
        "tile",
        "tile.tga",
        "sheet.0",
        "sheet.0.dxt",
    ] {
        asset(&out, &format!("foo_bar/{id}.ktx2"));
    }
    let report = report(&out);
    let deviations = report["deviations"].as_array().unwrap();
    assert_eq!(deviations.len(), 2);
    assert!(
        deviations
            .iter()
            .all(|deviation| deviation["requirement"] == "CONV-020")
    );
    let files = |reason: &str| {
        deviations
            .iter()
            .find(|deviation| deviation["reason"].as_str().unwrap().contains(reason))
            .unwrap()["files"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(files("replaced characters"), 6);
    assert_eq!(files("<stem>.<ext>.ktx2"), 2);
}

// T-CONV-06 (CONV-020, Q-1212, Q-2633): two files whose names give one asset ID both stay out, each naming the other:
// here nothing uses either name, so it is a warning, not an error.
#[test]
fn texture_t_conv_06_two_files_of_one_asset_id_fail_naming_both() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    let ntf = record(BGRA, (1, 1), 0, &[1, 2, 3, 4]);
    for name in ["A B", "A_B", "Tile", "Tile.tga", "Other"] {
        write(&client, &format!("Clash/{name}.DXT"), &ntf);
    }
    write(&client, "Clash/Tile.TGA", tga_32());
    program::write_program(&client);
    assert_eq!(convert(&client, &out, &["--all", "--only", "texture"]), 0);
    let report = report(&out);
    assert_eq!(report["errors"], serde_json::json!([]));
    let warnings: Vec<_> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| {
            (
                warning["file"].as_str().unwrap().to_owned(),
                warning["reason"].as_str().unwrap().to_owned(),
            )
        })
        .filter(|(_, reason)| reason.starts_with("CONV-020 (Q-2633):"))
        .collect();
    for (file, other) in [
        ("clash/a b.dxt", "clash/a_b.dxt"),
        ("clash/a_b.dxt", "clash/a b.dxt"),
        ("clash/tile.tga", "clash/tile.tga.dxt"),
        ("clash/tile.tga.dxt", "clash/tile.tga"),
    ] {
        assert!(
            warnings
                .iter()
                .any(|(f, reason)| f == file && reason.contains(other)),
            "{file}: {warnings:?}"
        );
    }
    assert_eq!(warnings.len(), 4);
    asset(&out, "clash/other.ktx2");
    asset(&out, "clash/tile.ktx2");
}

#[test]
fn texture_tex_005_averages_only_visible_bc1_texels_and_counts_transparency() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    let blocks = [
        [0, 248, 0, 0, 0, 0, 0, 0],           // 16 red texels
        [224, 7, 0, 0, 0, 0, 0, 0],           // 4 green texels
        [0, 0, 255, 255, 255, 255, 255, 255], // 4 transparent texels
        [31, 0, 0, 0, 0, 0, 0, 0],            // 1 blue texel
    ]
    .concat();
    write(
        &client,
        "edge.dxt",
        record(BC1, (5, 5), 0, &[blocks.as_slice(), &[0; 8]].concat()),
    );
    program::write_program(&client);
    assert_eq!(convert(&client, &out, &["--all"]), 0);
    let data = asset(&out, "edge.ktx2");
    let parsed = texture::read(&data).unwrap();
    assert_eq!(parsed.info().metadata.placeholder_rgba(), [163, 41, 10, 214]);
    assert_eq!(parsed.levels()[0].stored_bytes, blocks);
}
