//! KOP-030 (Q-2585): "CS Sans Wide", a Verdana-metric family made over from DejaVu Sans for the 2613 look: the
//! advances of characters 32 to 126 from 51f §2.3's table, an accented Latin letter its base letter's advance, every
//! other glyph its own; each glyph moved sideways by half the change of its advance, rounded toward zero, its outline
//! otherwise kept; usWinAscent 2059 and usWinDescent 430, hhea the same with line gap 0; renamed. The output is
//! deterministic, so the checked-in faces can be made again byte for byte.

use std::collections::BTreeMap;

/// The family's name, which holds none of the names the source's licence reserves.
pub(crate) const FAMILY: &str = "CS Sans Wide";
const ASCENT: i16 = 2059;
const DESCENT: i16 = 430;

/// 51f §2.3 (Q-2585): Verdana's advances in font units for the characters 32 to 126 in order, regular and bold.
pub(crate) const REGULAR: [u16; 95] = [
    721, 806, 940, 1676, 1301, 2204, 1488, 549, 931, 931, 1301, 1676, 745, 931, 745, 931, 1301, 1301, 1301,
    1301, 1301, 1301, 1301, 1301, 1301, 1301, 931, 931, 1676, 1676, 1676, 1117, 2048, 1400, 1404, 1430, 1579,
    1296, 1177, 1588, 1540, 862, 931, 1419, 1139, 1726, 1532, 1612, 1234, 1612, 1424, 1400, 1262, 1499, 1400,
    2026, 1404, 1260, 1404, 931, 931, 931, 1676, 1301, 1301, 1231, 1275, 1067, 1275, 1219, 721, 1275, 1296,
    562, 706, 1212, 562, 1992, 1296, 1244, 1275, 1275, 873, 1067, 806, 1296, 1212, 1676, 1212, 1212, 1076,
    1300, 931, 1300, 1676,
];
pub(crate) const BOLD: [u16; 95] = [
    700, 823, 1202, 1776, 1456, 2605, 1765, 680, 1112, 1112, 1456, 1776, 739, 983, 739, 1411, 1456, 1456,
    1456, 1456, 1456, 1456, 1456, 1456, 1456, 1456, 823, 823, 1776, 1776, 1776, 1264, 1974, 1589, 1561, 1483,
    1700, 1399, 1331, 1661, 1714, 1118, 1137, 1579, 1305, 1942, 1735, 1741, 1501, 1741, 1602, 1454, 1397,
    1663, 1565, 2310, 1565, 1509, 1417, 1112, 1411, 1112, 1776, 1456, 1456, 1368, 1432, 1204, 1432, 1360,
    864, 1432, 1458, 700, 825, 1374, 700, 2167, 1458, 1407, 1432, 1432, 1018, 1214, 934, 1458, 1331, 2005,
    1370, 1333, 1223, 1456, 1112, 1456, 1776,
];

/// The accented Latin letters of U+00C0 to U+024F and U+1E00 to U+1EFF with their base letter (the first character of
/// their canonical decomposition), from the Unicode character database.
const ACCENTED: &[(u32, u8)] = &[
    (0x00C0, b'A'),
    (0x00C1, b'A'),
    (0x00C2, b'A'),
    (0x00C3, b'A'),
    (0x00C4, b'A'),
    (0x00C5, b'A'),
    (0x00C7, b'C'),
    (0x00C8, b'E'),
    (0x00C9, b'E'),
    (0x00CA, b'E'),
    (0x00CB, b'E'),
    (0x00CC, b'I'),
    (0x00CD, b'I'),
    (0x00CE, b'I'),
    (0x00CF, b'I'),
    (0x00D1, b'N'),
    (0x00D2, b'O'),
    (0x00D3, b'O'),
    (0x00D4, b'O'),
    (0x00D5, b'O'),
    (0x00D6, b'O'),
    (0x00D9, b'U'),
    (0x00DA, b'U'),
    (0x00DB, b'U'),
    (0x00DC, b'U'),
    (0x00DD, b'Y'),
    (0x00E0, b'a'),
    (0x00E1, b'a'),
    (0x00E2, b'a'),
    (0x00E3, b'a'),
    (0x00E4, b'a'),
    (0x00E5, b'a'),
    (0x00E7, b'c'),
    (0x00E8, b'e'),
    (0x00E9, b'e'),
    (0x00EA, b'e'),
    (0x00EB, b'e'),
    (0x00EC, b'i'),
    (0x00ED, b'i'),
    (0x00EE, b'i'),
    (0x00EF, b'i'),
    (0x00F1, b'n'),
    (0x00F2, b'o'),
    (0x00F3, b'o'),
    (0x00F4, b'o'),
    (0x00F5, b'o'),
    (0x00F6, b'o'),
    (0x00F9, b'u'),
    (0x00FA, b'u'),
    (0x00FB, b'u'),
    (0x00FC, b'u'),
    (0x00FD, b'y'),
    (0x00FF, b'y'),
    (0x0100, b'A'),
    (0x0101, b'a'),
    (0x0102, b'A'),
    (0x0103, b'a'),
    (0x0104, b'A'),
    (0x0105, b'a'),
    (0x0106, b'C'),
    (0x0107, b'c'),
    (0x0108, b'C'),
    (0x0109, b'c'),
    (0x010A, b'C'),
    (0x010B, b'c'),
    (0x010C, b'C'),
    (0x010D, b'c'),
    (0x010E, b'D'),
    (0x010F, b'd'),
    (0x0112, b'E'),
    (0x0113, b'e'),
    (0x0114, b'E'),
    (0x0115, b'e'),
    (0x0116, b'E'),
    (0x0117, b'e'),
    (0x0118, b'E'),
    (0x0119, b'e'),
    (0x011A, b'E'),
    (0x011B, b'e'),
    (0x011C, b'G'),
    (0x011D, b'g'),
    (0x011E, b'G'),
    (0x011F, b'g'),
    (0x0120, b'G'),
    (0x0121, b'g'),
    (0x0122, b'G'),
    (0x0123, b'g'),
    (0x0124, b'H'),
    (0x0125, b'h'),
    (0x0128, b'I'),
    (0x0129, b'i'),
    (0x012A, b'I'),
    (0x012B, b'i'),
    (0x012C, b'I'),
    (0x012D, b'i'),
    (0x012E, b'I'),
    (0x012F, b'i'),
    (0x0130, b'I'),
    (0x0134, b'J'),
    (0x0135, b'j'),
    (0x0136, b'K'),
    (0x0137, b'k'),
    (0x0139, b'L'),
    (0x013A, b'l'),
    (0x013B, b'L'),
    (0x013C, b'l'),
    (0x013D, b'L'),
    (0x013E, b'l'),
    (0x0143, b'N'),
    (0x0144, b'n'),
    (0x0145, b'N'),
    (0x0146, b'n'),
    (0x0147, b'N'),
    (0x0148, b'n'),
    (0x014C, b'O'),
    (0x014D, b'o'),
    (0x014E, b'O'),
    (0x014F, b'o'),
    (0x0150, b'O'),
    (0x0151, b'o'),
    (0x0154, b'R'),
    (0x0155, b'r'),
    (0x0156, b'R'),
    (0x0157, b'r'),
    (0x0158, b'R'),
    (0x0159, b'r'),
    (0x015A, b'S'),
    (0x015B, b's'),
    (0x015C, b'S'),
    (0x015D, b's'),
    (0x015E, b'S'),
    (0x015F, b's'),
    (0x0160, b'S'),
    (0x0161, b's'),
    (0x0162, b'T'),
    (0x0163, b't'),
    (0x0164, b'T'),
    (0x0165, b't'),
    (0x0168, b'U'),
    (0x0169, b'u'),
    (0x016A, b'U'),
    (0x016B, b'u'),
    (0x016C, b'U'),
    (0x016D, b'u'),
    (0x016E, b'U'),
    (0x016F, b'u'),
    (0x0170, b'U'),
    (0x0171, b'u'),
    (0x0172, b'U'),
    (0x0173, b'u'),
    (0x0174, b'W'),
    (0x0175, b'w'),
    (0x0176, b'Y'),
    (0x0177, b'y'),
    (0x0178, b'Y'),
    (0x0179, b'Z'),
    (0x017A, b'z'),
    (0x017B, b'Z'),
    (0x017C, b'z'),
    (0x017D, b'Z'),
    (0x017E, b'z'),
    (0x01A0, b'O'),
    (0x01A1, b'o'),
    (0x01AF, b'U'),
    (0x01B0, b'u'),
    (0x01CD, b'A'),
    (0x01CE, b'a'),
    (0x01CF, b'I'),
    (0x01D0, b'i'),
    (0x01D1, b'O'),
    (0x01D2, b'o'),
    (0x01D3, b'U'),
    (0x01D4, b'u'),
    (0x01D5, b'U'),
    (0x01D6, b'u'),
    (0x01D7, b'U'),
    (0x01D8, b'u'),
    (0x01D9, b'U'),
    (0x01DA, b'u'),
    (0x01DB, b'U'),
    (0x01DC, b'u'),
    (0x01DE, b'A'),
    (0x01DF, b'a'),
    (0x01E0, b'A'),
    (0x01E1, b'a'),
    (0x01E6, b'G'),
    (0x01E7, b'g'),
    (0x01E8, b'K'),
    (0x01E9, b'k'),
    (0x01EA, b'O'),
    (0x01EB, b'o'),
    (0x01EC, b'O'),
    (0x01ED, b'o'),
    (0x01F0, b'j'),
    (0x01F4, b'G'),
    (0x01F5, b'g'),
    (0x01F8, b'N'),
    (0x01F9, b'n'),
    (0x01FA, b'A'),
    (0x01FB, b'a'),
    (0x0200, b'A'),
    (0x0201, b'a'),
    (0x0202, b'A'),
    (0x0203, b'a'),
    (0x0204, b'E'),
    (0x0205, b'e'),
    (0x0206, b'E'),
    (0x0207, b'e'),
    (0x0208, b'I'),
    (0x0209, b'i'),
    (0x020A, b'I'),
    (0x020B, b'i'),
    (0x020C, b'O'),
    (0x020D, b'o'),
    (0x020E, b'O'),
    (0x020F, b'o'),
    (0x0210, b'R'),
    (0x0211, b'r'),
    (0x0212, b'R'),
    (0x0213, b'r'),
    (0x0214, b'U'),
    (0x0215, b'u'),
    (0x0216, b'U'),
    (0x0217, b'u'),
    (0x0218, b'S'),
    (0x0219, b's'),
    (0x021A, b'T'),
    (0x021B, b't'),
    (0x021E, b'H'),
    (0x021F, b'h'),
    (0x0226, b'A'),
    (0x0227, b'a'),
    (0x0228, b'E'),
    (0x0229, b'e'),
    (0x022A, b'O'),
    (0x022B, b'o'),
    (0x022C, b'O'),
    (0x022D, b'o'),
    (0x022E, b'O'),
    (0x022F, b'o'),
    (0x0230, b'O'),
    (0x0231, b'o'),
    (0x0232, b'Y'),
    (0x0233, b'y'),
    (0x1E00, b'A'),
    (0x1E01, b'a'),
    (0x1E02, b'B'),
    (0x1E03, b'b'),
    (0x1E04, b'B'),
    (0x1E05, b'b'),
    (0x1E06, b'B'),
    (0x1E07, b'b'),
    (0x1E08, b'C'),
    (0x1E09, b'c'),
    (0x1E0A, b'D'),
    (0x1E0B, b'd'),
    (0x1E0C, b'D'),
    (0x1E0D, b'd'),
    (0x1E0E, b'D'),
    (0x1E0F, b'd'),
    (0x1E10, b'D'),
    (0x1E11, b'd'),
    (0x1E12, b'D'),
    (0x1E13, b'd'),
    (0x1E14, b'E'),
    (0x1E15, b'e'),
    (0x1E16, b'E'),
    (0x1E17, b'e'),
    (0x1E18, b'E'),
    (0x1E19, b'e'),
    (0x1E1A, b'E'),
    (0x1E1B, b'e'),
    (0x1E1C, b'E'),
    (0x1E1D, b'e'),
    (0x1E1E, b'F'),
    (0x1E1F, b'f'),
    (0x1E20, b'G'),
    (0x1E21, b'g'),
    (0x1E22, b'H'),
    (0x1E23, b'h'),
    (0x1E24, b'H'),
    (0x1E25, b'h'),
    (0x1E26, b'H'),
    (0x1E27, b'h'),
    (0x1E28, b'H'),
    (0x1E29, b'h'),
    (0x1E2A, b'H'),
    (0x1E2B, b'h'),
    (0x1E2C, b'I'),
    (0x1E2D, b'i'),
    (0x1E2E, b'I'),
    (0x1E2F, b'i'),
    (0x1E30, b'K'),
    (0x1E31, b'k'),
    (0x1E32, b'K'),
    (0x1E33, b'k'),
    (0x1E34, b'K'),
    (0x1E35, b'k'),
    (0x1E36, b'L'),
    (0x1E37, b'l'),
    (0x1E38, b'L'),
    (0x1E39, b'l'),
    (0x1E3A, b'L'),
    (0x1E3B, b'l'),
    (0x1E3C, b'L'),
    (0x1E3D, b'l'),
    (0x1E3E, b'M'),
    (0x1E3F, b'm'),
    (0x1E40, b'M'),
    (0x1E41, b'm'),
    (0x1E42, b'M'),
    (0x1E43, b'm'),
    (0x1E44, b'N'),
    (0x1E45, b'n'),
    (0x1E46, b'N'),
    (0x1E47, b'n'),
    (0x1E48, b'N'),
    (0x1E49, b'n'),
    (0x1E4A, b'N'),
    (0x1E4B, b'n'),
    (0x1E4C, b'O'),
    (0x1E4D, b'o'),
    (0x1E4E, b'O'),
    (0x1E4F, b'o'),
    (0x1E50, b'O'),
    (0x1E51, b'o'),
    (0x1E52, b'O'),
    (0x1E53, b'o'),
    (0x1E54, b'P'),
    (0x1E55, b'p'),
    (0x1E56, b'P'),
    (0x1E57, b'p'),
    (0x1E58, b'R'),
    (0x1E59, b'r'),
    (0x1E5A, b'R'),
    (0x1E5B, b'r'),
    (0x1E5C, b'R'),
    (0x1E5D, b'r'),
    (0x1E5E, b'R'),
    (0x1E5F, b'r'),
    (0x1E60, b'S'),
    (0x1E61, b's'),
    (0x1E62, b'S'),
    (0x1E63, b's'),
    (0x1E64, b'S'),
    (0x1E65, b's'),
    (0x1E66, b'S'),
    (0x1E67, b's'),
    (0x1E68, b'S'),
    (0x1E69, b's'),
    (0x1E6A, b'T'),
    (0x1E6B, b't'),
    (0x1E6C, b'T'),
    (0x1E6D, b't'),
    (0x1E6E, b'T'),
    (0x1E6F, b't'),
    (0x1E70, b'T'),
    (0x1E71, b't'),
    (0x1E72, b'U'),
    (0x1E73, b'u'),
    (0x1E74, b'U'),
    (0x1E75, b'u'),
    (0x1E76, b'U'),
    (0x1E77, b'u'),
    (0x1E78, b'U'),
    (0x1E79, b'u'),
    (0x1E7A, b'U'),
    (0x1E7B, b'u'),
    (0x1E7C, b'V'),
    (0x1E7D, b'v'),
    (0x1E7E, b'V'),
    (0x1E7F, b'v'),
    (0x1E80, b'W'),
    (0x1E81, b'w'),
    (0x1E82, b'W'),
    (0x1E83, b'w'),
    (0x1E84, b'W'),
    (0x1E85, b'w'),
    (0x1E86, b'W'),
    (0x1E87, b'w'),
    (0x1E88, b'W'),
    (0x1E89, b'w'),
    (0x1E8A, b'X'),
    (0x1E8B, b'x'),
    (0x1E8C, b'X'),
    (0x1E8D, b'x'),
    (0x1E8E, b'Y'),
    (0x1E8F, b'y'),
    (0x1E90, b'Z'),
    (0x1E91, b'z'),
    (0x1E92, b'Z'),
    (0x1E93, b'z'),
    (0x1E94, b'Z'),
    (0x1E95, b'z'),
    (0x1E96, b'h'),
    (0x1E97, b't'),
    (0x1E98, b'w'),
    (0x1E99, b'y'),
    (0x1EA0, b'A'),
    (0x1EA1, b'a'),
    (0x1EA2, b'A'),
    (0x1EA3, b'a'),
    (0x1EA4, b'A'),
    (0x1EA5, b'a'),
    (0x1EA6, b'A'),
    (0x1EA7, b'a'),
    (0x1EA8, b'A'),
    (0x1EA9, b'a'),
    (0x1EAA, b'A'),
    (0x1EAB, b'a'),
    (0x1EAC, b'A'),
    (0x1EAD, b'a'),
    (0x1EAE, b'A'),
    (0x1EAF, b'a'),
    (0x1EB0, b'A'),
    (0x1EB1, b'a'),
    (0x1EB2, b'A'),
    (0x1EB3, b'a'),
    (0x1EB4, b'A'),
    (0x1EB5, b'a'),
    (0x1EB6, b'A'),
    (0x1EB7, b'a'),
    (0x1EB8, b'E'),
    (0x1EB9, b'e'),
    (0x1EBA, b'E'),
    (0x1EBB, b'e'),
    (0x1EBC, b'E'),
    (0x1EBD, b'e'),
    (0x1EBE, b'E'),
    (0x1EBF, b'e'),
    (0x1EC0, b'E'),
    (0x1EC1, b'e'),
    (0x1EC2, b'E'),
    (0x1EC3, b'e'),
    (0x1EC4, b'E'),
    (0x1EC5, b'e'),
    (0x1EC6, b'E'),
    (0x1EC7, b'e'),
    (0x1EC8, b'I'),
    (0x1EC9, b'i'),
    (0x1ECA, b'I'),
    (0x1ECB, b'i'),
    (0x1ECC, b'O'),
    (0x1ECD, b'o'),
    (0x1ECE, b'O'),
    (0x1ECF, b'o'),
    (0x1ED0, b'O'),
    (0x1ED1, b'o'),
    (0x1ED2, b'O'),
    (0x1ED3, b'o'),
    (0x1ED4, b'O'),
    (0x1ED5, b'o'),
    (0x1ED6, b'O'),
    (0x1ED7, b'o'),
    (0x1ED8, b'O'),
    (0x1ED9, b'o'),
    (0x1EDA, b'O'),
    (0x1EDB, b'o'),
    (0x1EDC, b'O'),
    (0x1EDD, b'o'),
    (0x1EDE, b'O'),
    (0x1EDF, b'o'),
    (0x1EE0, b'O'),
    (0x1EE1, b'o'),
    (0x1EE2, b'O'),
    (0x1EE3, b'o'),
    (0x1EE4, b'U'),
    (0x1EE5, b'u'),
    (0x1EE6, b'U'),
    (0x1EE7, b'u'),
    (0x1EE8, b'U'),
    (0x1EE9, b'u'),
    (0x1EEA, b'U'),
    (0x1EEB, b'u'),
    (0x1EEC, b'U'),
    (0x1EED, b'u'),
    (0x1EEE, b'U'),
    (0x1EEF, b'u'),
    (0x1EF0, b'U'),
    (0x1EF1, b'u'),
    (0x1EF2, b'Y'),
    (0x1EF3, b'y'),
    (0x1EF4, b'Y'),
    (0x1EF5, b'y'),
    (0x1EF6, b'Y'),
    (0x1EF7, b'y'),
    (0x1EF8, b'Y'),
    (0x1EF9, b'y'),
];

type Error = String;

/// The made-over face: `source` is DejaVu Sans's regular or bold TrueType file, `advances` its row of [`REGULAR`] or
/// [`BOLD`], and `style` the face's style name ("Regular" or "Bold").
pub(crate) fn make(source: &[u8], advances: &[u16; 95], style: &str) -> Result<Vec<u8>, Error> {
    let font = Font::parse(source)?;
    let glyphs = font.glyph_count()?;
    let (mut widths, mut bearings) = font.metrics(glyphs)?;
    let chars = font.char_map()?;
    let mut target: BTreeMap<u16, u16> = BTreeMap::new();
    for (index, &advance) in advances.iter().enumerate() {
        if let Some(&glyph) = chars.get(&(32 + index as u32)) {
            target.insert(glyph, advance);
        }
    }
    for &(code, base) in ACCENTED {
        if let (Some(&glyph), Some(&advance)) = (chars.get(&code), advances.get(usize::from(base - 32))) {
            target.entry(glyph).or_insert(advance);
        }
    }
    let mut shift = vec![0_i16; usize::from(glyphs)];
    for (&glyph, &advance) in &target {
        let old = i32::from(widths[usize::from(glyph)]);
        // Half the change, rounded toward zero.
        shift[usize::from(glyph)] = i16::try_from((i32::from(advance) - old) / 2).map_err(|_| "shift")?;
        widths[usize::from(glyph)] = advance;
    }
    let (glyf, loca, long_loca, boxes) = font.moved_glyphs(glyphs, &shift)?;
    for (index, bearing) in bearings.iter_mut().enumerate() {
        *bearing = boxes[index].map_or(*bearing, |(x_min, _)| x_min);
    }
    let mut hmtx = Vec::with_capacity(usize::from(glyphs) * 4);
    for index in 0..usize::from(glyphs) {
        hmtx.extend(widths[index].to_be_bytes());
        hmtx.extend(bearings[index].to_be_bytes());
    }
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    for (tag, bytes) in font.tables() {
        // hdmx holds advances at given sizes, which no longer hold; the others are rewritten below or kept.
        if matches!(&tag, b"hdmx" | b"DSIG") {
            continue;
        }
        tables.insert(tag, bytes.to_vec());
    }
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"loca", loca);
    tables.insert(*b"hmtx", hmtx);
    let (x_min, x_max) = boxes
        .iter()
        .flatten()
        .fold((i16::MAX, i16::MIN), |(lo, hi), &(a, b)| (lo.min(a), hi.max(b)));
    let head = tables.get_mut(b"head").ok_or("no head")?;
    put_i16(head, 36, x_min)?;
    put_i16(head, 40, x_max)?;
    put_i16(head, 50, i16::from(long_loca))?;
    head.get_mut(8..12).ok_or("head")?.fill(0);
    let hhea = tables.get_mut(b"hhea").ok_or("no hhea")?;
    put_i16(hhea, 4, ASCENT)?;
    put_i16(hhea, 6, -DESCENT)?;
    put_i16(hhea, 8, 0)?;
    put_u16(hhea, 10, widths.iter().copied().max().unwrap_or(0))?;
    let min_left = bearings.iter().copied().min().unwrap_or(0);
    put_i16(hhea, 12, min_left)?;
    let (mut min_right, mut extent) = (i16::MAX, i16::MIN);
    for index in 0..usize::from(glyphs) {
        if let Some((left, right)) = boxes[index] {
            let advance = i32::from(widths[index]);
            min_right = min_right.min(i16::try_from(advance - i32::from(right)).unwrap_or(i16::MIN));
            extent = extent.max(right);
            let _ = left;
        }
    }
    put_i16(hhea, 14, min_right)?;
    put_i16(hhea, 16, extent)?;
    put_u16(hhea, 34, glyphs)?;
    let os2 = tables.get_mut(b"OS/2").ok_or("no OS/2")?;
    put_u16(os2, 74, ASCENT as u16)?;
    put_u16(os2, 76, DESCENT as u16)?;
    let name = renamed(tables.get(b"name").ok_or("no name")?, style)?;
    tables.insert(*b"name", name);
    Ok(assemble(&tables))
}

fn put_i16(table: &mut [u8], at: usize, value: i16) -> Result<(), Error> {
    table
        .get_mut(at..at + 2)
        .ok_or("short table")?
        .copy_from_slice(&value.to_be_bytes());
    Ok(())
}

fn put_u16(table: &mut [u8], at: usize, value: u16) -> Result<(), Error> {
    table
        .get_mut(at..at + 2)
        .ok_or("short table")?
        .copy_from_slice(&value.to_be_bytes());
    Ok(())
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_be_bytes(
        bytes
            .get(at..at + 2)
            .ok_or("short table")?
            .try_into()
            .map_err(|_| "u16")?,
    ))
}

fn i16_at(bytes: &[u8], at: usize) -> Result<i16, Error> {
    Ok(u16_at(bytes, at)? as i16)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_be_bytes(
        bytes
            .get(at..at + 4)
            .ok_or("short table")?
            .try_into()
            .map_err(|_| "u32")?,
    ))
}

/// A TrueType file's tables, by tag.
struct Font<'a> {
    tables: BTreeMap<[u8; 4], &'a [u8]>,
}

impl<'a> Font<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if u32_at(bytes, 0)? != 0x0001_0000 {
            return Err("not a TrueType file".into());
        }
        let count = usize::from(u16_at(bytes, 4)?);
        let mut tables = BTreeMap::new();
        for index in 0..count {
            let record = 12 + index * 16;
            let tag: [u8; 4] = bytes
                .get(record..record + 4)
                .ok_or("directory")?
                .try_into()
                .map_err(|_| "tag")?;
            let offset = u32_at(bytes, record + 8)? as usize;
            let length = u32_at(bytes, record + 12)? as usize;
            tables.insert(
                tag,
                bytes
                    .get(offset..offset + length)
                    .ok_or("table outside the file")?,
            );
        }
        Ok(Self { tables })
    }

    fn table(&self, tag: &[u8; 4]) -> Result<&'a [u8], Error> {
        self.tables
            .get(tag)
            .copied()
            .ok_or_else(|| format!("no {} table", String::from_utf8_lossy(tag)))
    }

    fn tables(&self) -> impl Iterator<Item = ([u8; 4], &'a [u8])> + '_ {
        self.tables.iter().map(|(tag, bytes)| (*tag, *bytes))
    }

    fn glyph_count(&self) -> Result<u16, Error> {
        u16_at(self.table(b"maxp")?, 4)
    }

    /// Each glyph's advance and left side bearing, the shared last advance spread over the glyphs after it.
    fn metrics(&self, glyphs: u16) -> Result<(Vec<u16>, Vec<i16>), Error> {
        let metrics = usize::from(u16_at(self.table(b"hhea")?, 34)?);
        let hmtx = self.table(b"hmtx")?;
        let (mut widths, mut bearings) = (Vec::new(), Vec::new());
        for index in 0..usize::from(glyphs) {
            if index < metrics {
                widths.push(u16_at(hmtx, index * 4)?);
                bearings.push(i16_at(hmtx, index * 4 + 2)?);
            } else {
                widths.push(*widths.last().ok_or("no metrics")?);
                bearings.push(i16_at(hmtx, metrics * 4 + (index - metrics) * 2)?);
            }
        }
        Ok((widths, bearings))
    }

    /// The Unicode characters the cmap's format 4 or 12 subtable maps, to their glyphs.
    fn char_map(&self) -> Result<BTreeMap<u32, u16>, Error> {
        let cmap = self.table(b"cmap")?;
        let count = usize::from(u16_at(cmap, 2)?);
        let mut best: Option<(u16, usize)> = None;
        for index in 0..count {
            let record = 4 + index * 8;
            let (platform, encoding) = (u16_at(cmap, record)?, u16_at(cmap, record + 2)?);
            let offset = u32_at(cmap, record + 4)? as usize;
            let format = u16_at(cmap, offset)?;
            let fit = (platform, encoding, format);
            if matches!(fit, (3, 10, 12) | (0, 4, 12)) {
                best = Some((12, offset));
                break;
            }
            if matches!(fit, (3, 1, 4) | (0, 3, 4)) && best.is_none() {
                best = Some((4, offset));
            }
        }
        let (format, at) = best.ok_or("no Unicode cmap")?;
        let mut map = BTreeMap::new();
        if format == 12 {
            let groups = u32_at(cmap, at + 12)? as usize;
            for group in 0..groups {
                let record = at + 16 + group * 12;
                let (start, end, glyph) = (
                    u32_at(cmap, record)?,
                    u32_at(cmap, record + 4)?,
                    u32_at(cmap, record + 8)?,
                );
                for code in start..=end {
                    map.insert(code, u16::try_from(glyph + (code - start)).map_err(|_| "glyph")?);
                }
            }
        } else {
            let segments = usize::from(u16_at(cmap, at + 6)?) / 2;
            let ends = at + 14;
            let starts = ends + segments * 2 + 2;
            let deltas = starts + segments * 2;
            let ranges = deltas + segments * 2;
            for segment in 0..segments {
                let (end, start) = (
                    u16_at(cmap, ends + segment * 2)?,
                    u16_at(cmap, starts + segment * 2)?,
                );
                let delta = u16_at(cmap, deltas + segment * 2)?;
                let range = u16_at(cmap, ranges + segment * 2)?;
                for code in start..=end {
                    if code == 0xFFFF {
                        break;
                    }
                    let glyph = if range == 0 {
                        code.wrapping_add(delta)
                    } else {
                        let at = ranges + segment * 2 + usize::from(range) + usize::from(code - start) * 2;
                        match u16_at(cmap, at)? {
                            0 => 0,
                            glyph => glyph.wrapping_add(delta),
                        }
                    };
                    if glyph != 0 {
                        map.insert(u32::from(code), glyph);
                    }
                }
            }
        }
        Ok(map)
    }

    /// The glyphs, each moved sideways by its `shift`: a simple glyph's points and box, a composite's own box and
    /// each component's offset by the difference to that component's own shift. The new glyf and loca, whether loca is
    /// long, and each glyph's box's x range (none for an empty glyph).
    #[allow(clippy::type_complexity)]
    fn moved_glyphs(
        &self,
        glyphs: u16,
        shift: &[i16],
    ) -> Result<(Vec<u8>, Vec<u8>, bool, Vec<Option<(i16, i16)>>), Error> {
        let glyf = self.table(b"glyf")?;
        let loca = self.table(b"loca")?;
        let long = i16_at(self.table(b"head")?, 50)? == 1;
        let offset = |index: usize| -> Result<usize, Error> {
            Ok(if long {
                u32_at(loca, index * 4)? as usize
            } else {
                usize::from(u16_at(loca, index * 2)?) * 2
            })
        };
        let mut out = Vec::with_capacity(glyf.len() + glyf.len() / 16);
        let mut offsets = Vec::with_capacity(usize::from(glyphs) + 1);
        let mut boxes = Vec::with_capacity(usize::from(glyphs));
        for index in 0..usize::from(glyphs) {
            offsets.push(out.len());
            let (start, end) = (offset(index)?, offset(index + 1)?);
            let data = glyf.get(start..end).ok_or("glyph outside glyf")?;
            if data.is_empty() {
                boxes.push(None);
                continue;
            }
            let moved = move_glyph(data, shift[index], |component| {
                shift.get(usize::from(component)).copied().unwrap_or(0)
            })?;
            boxes.push(Some((i16_at(&moved, 2)?, i16_at(&moved, 6)?)));
            out.extend(moved);
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
        offsets.push(out.len());
        let long = out.len() > 0x1_FFFE;
        let mut loca = Vec::new();
        for offset in offsets {
            if long {
                loca.extend((offset as u32).to_be_bytes());
            } else {
                loca.extend(((offset / 2) as u16).to_be_bytes());
            }
        }
        Ok((out, loca, long, boxes))
    }
}

/// One glyph moved sideways by `dx`; a composite's components each by `dx` less their own glyph's `shift`.
fn move_glyph(data: &[u8], dx: i16, shift: impl Fn(u16) -> i16) -> Result<Vec<u8>, Error> {
    let contours = i16_at(data, 0)?;
    let mut out = data.to_vec();
    let (x_min, x_max) = (i16_at(data, 2)?, i16_at(data, 6)?);
    if contours >= 0 {
        if dx == 0 {
            return Ok(out);
        }
        return move_simple(data, contours as usize, dx);
    }
    // A composite: its box moves by dx, each component's x offset by dx less the shift its own glyph already has.
    put_i16(&mut out, 2, x_min.checked_add(dx).ok_or("box")?)?;
    put_i16(&mut out, 6, x_max.checked_add(dx).ok_or("box")?)?;
    let mut moved = out[..10].to_vec();
    let mut at = 10;
    loop {
        let flags = u16_at(data, at)?;
        let component = u16_at(data, at + 2)?;
        let words = flags & 0x0001 != 0;
        let xy = flags & 0x0002 != 0;
        let (x, y, size) = if words {
            (
                i32::from(i16_at(data, at + 4)?),
                i32::from(i16_at(data, at + 6)?),
                4,
            )
        } else {
            (
                i32::from(*data.get(at + 4).ok_or("component")? as i8),
                i32::from(*data.get(at + 5).ok_or("component")? as i8),
                2,
            )
        };
        let transform = if flags & 0x0008 != 0 {
            2
        } else if flags & 0x0040 != 0 {
            4
        } else if flags & 0x0080 != 0 {
            8
        } else {
            0
        };
        let delta = if xy {
            i32::from(dx) - i32::from(shift(component))
        } else {
            0
        };
        let x = x + delta;
        let fits = (-128..=127).contains(&x) && (-128..=127).contains(&y);
        let words_now = words || (xy && !fits);
        let new_flags = if words_now { flags | 0x0001 } else { flags };
        moved.extend(new_flags.to_be_bytes());
        moved.extend(component.to_be_bytes());
        if words_now {
            moved.extend(i16::try_from(x).map_err(|_| "offset")?.to_be_bytes());
            moved.extend(i16::try_from(y).map_err(|_| "offset")?.to_be_bytes());
        } else {
            moved.push(x as i8 as u8);
            moved.push(y as i8 as u8);
        }
        let next = at + 4 + size;
        moved.extend(data.get(next..next + transform).ok_or("component")?);
        at = next + transform;
        if flags & 0x0020 == 0 {
            if flags & 0x0100 != 0 {
                let length = usize::from(u16_at(data, at)?);
                moved.extend(data.get(at..at + 2 + length).ok_or("instructions")?);
            }
            break;
        }
    }
    Ok(moved)
}

/// A simple glyph with each point's x and the box's x moved by `dx`, its flags and x coordinates encoded again; the
/// y coordinates and the instructions as they were.
fn move_simple(data: &[u8], contours: usize, dx: i16) -> Result<Vec<u8>, Error> {
    let ends = 10;
    let points = if contours == 0 {
        0
    } else {
        usize::from(u16_at(data, ends + (contours - 1) * 2)?) + 1
    };
    let instructions = ends + contours * 2;
    let length = usize::from(u16_at(data, instructions)?);
    let mut at = instructions + 2 + length;
    let mut flags = Vec::with_capacity(points);
    while flags.len() < points {
        let flag = *data.get(at).ok_or("flags")?;
        at += 1;
        flags.push(flag);
        if flag & 0x08 != 0 {
            let repeat = *data.get(at).ok_or("flags")?;
            at += 1;
            for _ in 0..repeat {
                flags.push(flag);
            }
        }
    }
    flags.truncate(points);
    let mut xs = Vec::with_capacity(points);
    let mut x = 0_i32;
    for &flag in &flags {
        if flag & 0x02 != 0 {
            let value = i32::from(*data.get(at).ok_or("x")?);
            at += 1;
            x += if flag & 0x10 != 0 { value } else { -value };
        } else if flag & 0x10 == 0 {
            x += i32::from(i16_at(data, at)?);
            at += 2;
        }
        xs.push(x);
    }
    let y_bytes = data.get(at..).ok_or("y")?;
    let mut out = data[..instructions + 2 + length].to_vec();
    let x_min = i16_at(data, 2)?.checked_add(dx).ok_or("box")?;
    let x_max = i16_at(data, 6)?.checked_add(dx).ok_or("box")?;
    put_i16(&mut out, 2, x_min)?;
    put_i16(&mut out, 6, x_max)?;
    // The x coordinates moved, as deltas: only the first changes, by dx.
    let mut new_flags = Vec::with_capacity(points);
    let mut x_data = Vec::with_capacity(points * 2);
    let mut previous = 0_i32;
    for (index, (&flag, &value)) in flags.iter().zip(&xs).enumerate() {
        let moved = value + i32::from(dx);
        let delta = moved - previous;
        previous = moved;
        let mut flag = flag & !(0x02 | 0x10 | 0x08);
        if delta == 0 && index > 0 {
            flag |= 0x10;
        } else if (-255..=255).contains(&delta) {
            flag |= 0x02;
            if delta >= 0 {
                flag |= 0x10;
            }
            x_data.push(delta.unsigned_abs() as u8);
        } else {
            x_data.extend(i16::try_from(delta).map_err(|_| "x")?.to_be_bytes());
        }
        // The y bits stay as they were (0x04 short y, 0x20 same y), so the y coordinates read as before.
        flag |= flags[index] & (0x04 | 0x20 | 0x01 | 0x40);
        new_flags.push(flag);
    }
    // The flags again, with runs folded by the repeat bit.
    let mut index = 0;
    while index < new_flags.len() {
        let flag = new_flags[index];
        let mut run = 1;
        while index + run < new_flags.len() && new_flags[index + run] == flag && run < 256 {
            run += 1;
        }
        if run > 1 {
            out.push(flag | 0x08);
            out.push((run - 1) as u8);
        } else {
            out.push(flag);
        }
        index += run;
    }
    out.extend(x_data);
    // The y coordinates follow the x ones in the source: their bytes are the source's from where its x data ends.
    out.extend(y_bytes);
    Ok(out)
}

/// The name table with the family's names: copyright (0), version (5), licence (13, 14) and sample text kept, the
/// family, style, unique, full and PostScript names (1 to 4, 6) made for [`FAMILY`], the others left out; written for
/// the Windows Unicode platform in US English.
fn renamed(name: &[u8], style: &str) -> Result<Vec<u8>, Error> {
    let count = usize::from(u16_at(name, 2)?);
    let strings = usize::from(u16_at(name, 4)?);
    let mut kept: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
    for index in 0..count {
        let record = 6 + index * 12;
        let (platform, encoding, language, id) = (
            u16_at(name, record)?,
            u16_at(name, record + 2)?,
            u16_at(name, record + 4)?,
            u16_at(name, record + 6)?,
        );
        let (length, offset) = (
            usize::from(u16_at(name, record + 8)?),
            usize::from(u16_at(name, record + 10)?),
        );
        if (platform, encoding, language) == (3, 1, 0x409) && matches!(id, 0 | 5 | 13 | 14 | 19) {
            kept.insert(
                id,
                name.get(strings + offset..strings + offset + length)
                    .ok_or("name")?
                    .to_vec(),
            );
        }
    }
    let postscript = format!("{}-{style}", FAMILY.replace(' ', ""));
    for (id, text) in [
        (1, FAMILY.to_owned()),
        (2, style.to_owned()),
        (3, format!("{FAMILY} {style}")),
        (
            4,
            if style == "Regular" {
                FAMILY.to_owned()
            } else {
                format!("{FAMILY} {style}")
            },
        ),
        (6, postscript),
    ] {
        kept.insert(id, text.encode_utf16().flat_map(u16::to_be_bytes).collect());
    }
    let mut out = Vec::new();
    out.extend(0_u16.to_be_bytes());
    out.extend((kept.len() as u16).to_be_bytes());
    out.extend((6 + kept.len() as u16 * 12).to_be_bytes());
    let mut storage: Vec<u8> = Vec::new();
    for (id, text) in &kept {
        for value in [3_u16, 1, 0x409, *id, text.len() as u16, storage.len() as u16] {
            out.extend(value.to_be_bytes());
        }
        storage.extend(text);
    }
    out.extend(storage);
    Ok(out)
}

/// The tables as a TrueType file, in tag order, each 4-byte aligned, with their checksums and the head's adjustment.
fn assemble(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    let count = tables.len() as u16;
    let mut power = 1_u16;
    let mut log = 0_u16;
    while power * 2 <= count {
        power *= 2;
        log += 1;
    }
    let mut out = Vec::new();
    out.extend(0x0001_0000_u32.to_be_bytes());
    out.extend(count.to_be_bytes());
    out.extend((power * 16).to_be_bytes());
    out.extend(log.to_be_bytes());
    out.extend((count * 16 - power * 16).to_be_bytes());
    let mut offset = 12 + usize::from(count) * 16;
    let mut body = Vec::new();
    let mut head_at = None;
    for (tag, bytes) in tables {
        out.extend(tag);
        out.extend(checksum(bytes).to_be_bytes());
        out.extend((offset as u32).to_be_bytes());
        out.extend((bytes.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_at = Some(offset);
        }
        body.extend(bytes);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + usize::from(count) * 16 + body.len();
    }
    out.extend(body);
    if let Some(at) = head_at {
        let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(checksum(&out));
        out[at + 8..at + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    out
}

/// A table's checksum: the sum of its big-endian words, the last padded with zeros.
fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0_u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// The width in whole pixels of `text` drawn with `face` at an em of `em` pixels, each glyph's advance rounded to a
/// whole pixel (51f §2.3's whole-pixel pens), the characters 32 to 126 only.
pub(crate) fn measure(face: &[u8], text: &str, em: u32) -> Result<u32, Error> {
    let font = Font::parse(face)?;
    let units = u32::from(u16_at(font.table(b"head")?, 18)?);
    let glyphs = font.glyph_count()?;
    let (widths, _) = font.metrics(glyphs)?;
    let chars = font.char_map()?;
    let mut width = 0;
    for code in text.chars() {
        let glyph = *chars.get(&u32::from(code)).ok_or("no glyph")?;
        let advance = u32::from(widths[usize::from(glyph)]);
        width += (advance * em + units / 2) / units;
    }
    Ok(width)
}
