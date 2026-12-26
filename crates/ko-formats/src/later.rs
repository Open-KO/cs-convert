//! Later clients' encryption (Q-1846): version 7 textures (51a §1.11, CONV-015) and the table container used from
//! 1861 on (51g §1.5).
//!
//! Nothing here ships a key. The texture key is derived from a string found in the user's own client program at
//! conversion time; only the SHA-256 of the derived key is held here, to recognise it. The table container's
//! constants are those 51g §1.5 states.

use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::textures::dxt;

/// SHA-256 of the 16-byte texture key (51a §1.11): what CONV-015's scan looks for. Not the key.
pub const TEXTURE_KEY_CHECK: [u8; 32] =
    hex32("73200c4b2b93f189e2293b843c2f5e26aeda36df343762c0eae18a63a439f71c");

/// The shortest and longest printable runs CONV-015 considers.
const RUN_BYTES: std::ops::RangeInclusive<usize> = 8..=64;

/// A derived RC4 key for version 7 textures.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TextureKey([u8; 16]);

impl std::fmt::Debug for TextureKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the key.
        f.write_str("TextureKey(..)")
    }
}

impl TextureKey {
    /// The first 16 bytes of the SHA-1 of `string`: CryptoAPI's `CryptDeriveKey(CALG_RC4, 128-bit)` over a
    /// `CALG_SHA1` hash, with no salt (51a §1.11).
    pub fn derive(string: &[u8]) -> Self {
        let digest = Sha1::digest(string);
        let mut key = [0; 16];
        key.copy_from_slice(&digest[..16]);
        Self(key)
    }

    pub fn check_value(&self) -> [u8; 32] {
        Sha256::digest(self.0).into()
    }

    /// CONV-015: the key derived from a printable ASCII run of `program` whose check value is `check`.
    pub fn find(program: &[u8], check: &[u8; 32]) -> Option<Self> {
        program
            .split(|byte| !(0x20..0x7f).contains(byte))
            .filter(|run| RUN_BYTES.contains(&run.len()))
            .map(Self::derive)
            .find(|key| key.check_value() == *check)
    }

    fn keystream(&self, len: usize) -> Vec<u8> {
        let mut state: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut j = 0u8;
        for i in 0..256 {
            j = j.wrapping_add(state[i]).wrapping_add(self.0[i % 16]);
            state.swap(i, usize::from(j));
        }
        let (mut i, mut j) = (0u8, 0u8);
        (0..len)
            .map(|_| {
                i = i.wrapping_add(1);
                j = j.wrapping_add(state[usize::from(i)]);
                state.swap(usize::from(i), usize::from(j));
                state[usize::from(state[usize::from(i)].wrapping_add(state[usize::from(j)]))]
            })
            .collect()
    }
}

/// Whether `bytes` start like a version 7 texture (51a §1.2 header, version byte 7).
pub fn is_texture_v7(bytes: &[u8]) -> bool {
    signature_at(bytes).is_some_and(|at| bytes.get(at..at + 4) == Some(b"NTF\x07"))
}

/// Offset of the `NTF` signature after the common header, as the stock loader reads it.
fn signature_at(bytes: &[u8]) -> Option<usize> {
    let length = i32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    Some(
        4 + if (1..256).contains(&length) {
            length as usize
        } else {
            0
        },
    )
}

/// Bytes of 51a §1.4's extra 256 × 256 image.
const EXTRA_IMAGE_BYTES: usize = 256 * 256 * 2;

/// A version 7 texture rewritten as version 3: the main levels decrypted, one RC4 unit per pixel row
/// (uncompressed formats) or per level (block-compressed formats), the keystream restarted for each unit. The
/// fallback copy and the extra image are left as stored (51a §1.11: not needed, and skipped by every reader). A
/// version 7 file usually omits the extra image that version 3 requires; the rewrite then appends an empty one,
/// which no reader looks at, so the result is a well-formed version 3 file.
pub fn decrypt_texture(bytes: &[u8], key: &TextureKey) -> Result<Vec<u8>, dxt::Error> {
    if !is_texture_v7(bytes) {
        return Err(dxt::Error::Invalid("not a version 7 texture"));
    }
    let at = signature_at(bytes).ok_or(dxt::Error::Invalid("truncated header"))?;
    let mut out = bytes.to_vec();
    out[at + 3] = 3;
    let record = match dxt::read(out.as_slice(), out.len() as u64) {
        Ok(record) => record,
        Err(error) => {
            if !omits_extra_image(&out, at) {
                return Err(error);
            }
            out.resize(out.len() + EXTRA_IMAGE_BYTES, 0);
            dxt::read(out.as_slice(), out.len() as u64)?
        }
    };
    let block_compressed = record.format.fallback_format().is_some();
    let mut offset = at + 4 + 16;
    for level in &record.levels {
        let layout = level.layout;
        let unit = if block_compressed {
            layout.byte_len
        } else {
            layout.byte_len / layout.height as usize
        };
        let stream = key.keystream(unit);
        for chunk in out[offset..offset + layout.byte_len].chunks_mut(unit) {
            for (byte, k) in chunk.iter_mut().zip(&stream) {
                *byte ^= k;
            }
        }
        offset += layout.byte_len;
    }
    Ok(out)
}

/// Files that embed whole textures one after another (51a's records inside 51c's tile sets, colour maps and light
/// maps): the extensions whose version 7 textures `decrypt_embedded` rewrites.
pub const EMBEDDING_EXTENSIONS: [&str; 3] = ["gtt", "tct", "tlt"];

/// A file that embeds textures, with each embedded version 7 texture rewritten in place as version 3 (51a §1.11);
/// `None` when it embeds none. An embedded texture is recognised by its header: a name length of 0, or of 1 to 255
/// with that many bytes before the signature, then `NTF` and version 7, then a record that reads to its end. One
/// that does not read as version 3 (an extra image left out, which in place cannot be supplied) is left as stored.
pub fn decrypt_embedded(bytes: &[u8], key: &TextureKey) -> Option<Vec<u8>> {
    let mut out: Option<Vec<u8>> = None;
    let mut from = 0;
    while let Some(found) = bytes[from..].windows(4).position(|window| window == b"NTF\x07") {
        let signature = from + found;
        from = signature + 4;
        let Some(start) = embedded_start(bytes, signature) else {
            continue;
        };
        let copy = out.get_or_insert_with(|| bytes.to_vec());
        copy[signature + 3] = 3;
        let mut rest = &copy[start..];
        let Ok(record) = dxt::read_prefix(&mut rest) else {
            copy[signature + 3] = 7;
            continue;
        };
        let block_compressed = record.format.fallback_format().is_some();
        let mut offset = signature + 4 + 16;
        for level in &record.levels {
            let layout = level.layout;
            let unit = if block_compressed {
                layout.byte_len
            } else {
                layout.byte_len / layout.height as usize
            };
            let stream = key.keystream(unit);
            for chunk in copy[offset..offset + layout.byte_len].chunks_mut(unit) {
                for (byte, k) in chunk.iter_mut().zip(&stream) {
                    *byte ^= k;
                }
            }
            offset += layout.byte_len;
        }
    }
    out.filter(|copy| copy.as_slice() != bytes)
}

/// The start of the texture whose signature is at `signature`: its name length field.
fn embedded_start(bytes: &[u8], signature: usize) -> Option<usize> {
    let length_at = |start: usize| {
        bytes
            .get(start..start + 4)
            .map(|b| i32::from_le_bytes(b.try_into().expect("four")))
    };
    if signature >= 4 && length_at(signature - 4) == Some(0) {
        return Some(signature - 4);
    }
    (1..256usize).find_map(|length| {
        let start = signature.checked_sub(4 + length)?;
        (length_at(start) == Some(length as i32)).then_some(start)
    })
}

/// Whether 51a §1.4 calls for the extra image here (no mips, and at least 1024 wide for block-compressed formats or
/// 512 for the others), so a file without it may be missing just that.
fn omits_extra_image(bytes: &[u8], at: usize) -> bool {
    let field = |n: usize| {
        bytes
            .get(at + 4 + 4 * n..at + 8 + 4 * n)
            .map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")))
    };
    let (Some(width), Some(format), Some(mips)) = (field(0), field(2), field(3)) else {
        return false;
    };
    let block_compressed = format.to_le_bytes().starts_with(b"DXT");
    mips == 0 && width >= if block_compressed { 1024 } else { 512 }
}

/// The later table container's 16-byte magic (51g §1.5).
pub const TABLE_MAGIC: [u8; 16] = [
    0x4c, 0x26, 0x43, 0x7f, 0x80, 0xf1, 0x57, 0x98, 0x79, 0xfc, 0xaf, 0x26, 0x86, 0xd6, 0x20, 0x8e,
];
/// Bytes before the column count in a magic-framed table's plain form; not interpreted (51g §1.5).
pub const TABLE_HEADER: usize = 5;

const TABLE_KEY: &[u8] = b"8sgpV&22dsdLg3k";
/// The four 56-bit derivation states (C||D, most significant bit first).
const TABLE_STATES: [u64; 4] = [
    0b10100000010100110100110111011000001001011100001110010110,
    0b10101100000111101001111010000001101010001100001100000000,
    0b10001111101000110010010110000000111000101000100011111100,
    0b01101000010100011001010111000100111011011111100010011100,
];

/// Whether `bytes` carry the later table container's magic.
pub fn is_table_container(bytes: &[u8]) -> bool {
    bytes.starts_with(&TABLE_MAGIC)
}

/// The plain bytes of a magic-framed table: the DES-variant blocks deciphered, cut to the plain length, then the
/// later stream layer removed. The result starts with the 5-byte header (51g §1.5).
pub fn unwrap_table(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    if !is_table_container(bytes) || bytes.len() < 20 {
        return Err("no later table container");
    }
    let size = u32::from_be_bytes(bytes[16..20].try_into().expect("four bytes")) as usize;
    let body = &bytes[20..];
    if !body.len().is_multiple_of(8) || size > body.len() || body.len() - size > 7 {
        return Err("later table container length does not fit its body");
    }
    let keys = des::table_subkeys();
    let mut plain = Vec::with_capacity(body.len());
    for block in body.as_chunks::<8>().0 {
        let block = u64::from_be_bytes(*block);
        plain.extend_from_slice(&des::decrypt(block, &keys).to_be_bytes());
    }
    plain.truncate(size);
    Ok(later_stream(&plain))
}

/// The later stream layer (51g §1.5; 1.2's autokey stream with seed 0x0418, multiplier 0x8041, increment 0x1804).
/// Tables of 1705, and a few of later clients, carry it alone with no magic and no header.
pub fn later_stream(bytes: &[u8]) -> Vec<u8> {
    let mut key = 0x0418_u16;
    bytes
        .iter()
        .map(|&stored| {
            let plain = stored ^ (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(stored))
                .wrapping_mul(0x8041)
                .wrapping_add(0x1804);
            plain
        })
        .collect()
}

/// The inverse of `later_stream`, for synthetic fixtures.
pub fn later_stream_encode(plain: &[u8]) -> Vec<u8> {
    let mut key = 0x0418_u16;
    plain
        .iter()
        .map(|&byte| {
            let stored = byte ^ (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(stored))
                .wrapping_mul(0x8041)
                .wrapping_add(0x1804);
            stored
        })
        .collect()
}

/// The inverse of `unwrap_table`, for synthetic fixtures: zero padding to a whole block.
pub fn wrap_table(plain: &[u8]) -> Vec<u8> {
    let mut data = later_stream_encode(plain);
    data.resize(data.len().div_ceil(8) * 8, 0);
    let keys = des::table_subkeys();
    let mut out = TABLE_MAGIC.to_vec();
    out.extend_from_slice(&(plain.len() as u32).to_be_bytes());
    for block in data.as_chunks::<8>().0 {
        let block = u64::from_be_bytes(*block);
        out.extend_from_slice(&des::encrypt(block, &keys).to_be_bytes());
    }
    out
}

/// DES's 16 Feistel rounds without the initial and final permutations, with subkeys from 51g §1.5's derivation.
/// The tables (P, PC-2, the shift schedule and the S-boxes) are FIPS 46-3's.
mod des {
    use super::{TABLE_KEY, TABLE_STATES};

    const P: [u8; 32] = [
        16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30,
        6, 22, 11, 4, 25,
    ];
    const PC2: [u8; 48] = [
        14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41, 52, 31,
        37, 47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
    ];
    const SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
    const SBOXES: [[u8; 64]; 8] = [
        [
            14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11,
            9, 5, 3, 8, 4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9, 1, 7, 5,
            11, 3, 14, 10, 0, 6, 13,
        ],
        [
            15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1, 10, 6,
            9, 11, 5, 0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3, 15, 4, 2, 11, 6,
            7, 12, 0, 5, 14, 9,
        ],
        [
            10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12,
            11, 15, 1, 13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6, 9, 8, 7, 4, 15,
            14, 3, 11, 5, 2, 12,
        ],
        [
            7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1,
            10, 14, 9, 10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10, 1, 13, 8, 9, 4,
            5, 11, 12, 7, 2, 14,
        ],
        [
            2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10,
            3, 9, 8, 6, 4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1, 14, 2, 13, 6,
            15, 0, 9, 10, 4, 5, 3,
        ],
        [
            12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0,
            11, 3, 8, 9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9, 5, 15, 10, 11,
            14, 1, 7, 6, 0, 8, 13,
        ],
        [
            4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2,
            15, 8, 6, 1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4, 10, 7, 9, 5,
            0, 15, 14, 2, 3, 12,
        ],
        [
            13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0,
            14, 9, 2, 7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10, 8, 13, 15,
            12, 9, 0, 3, 5, 6, 11,
        ],
    ];

    pub(super) type Subkeys = [[u8; 8]; 16];

    /// For each S-box, its 6-bit input to its 4-bit output already placed by P; built once.
    fn sp() -> &'static [[u32; 64]; 8] {
        static TABLES: std::sync::OnceLock<[[u32; 64]; 8]> = std::sync::OnceLock::new();
        TABLES.get_or_init(build_sp)
    }

    fn build_sp() -> [[u32; 64]; 8] {
        let mut tables = [[0; 64]; 8];
        for (box_index, values) in SBOXES.iter().enumerate() {
            for six in 0..64usize {
                let nibble = u32::from(values[(((six >> 5) << 1) | (six & 1)) * 16 + ((six >> 1) & 15)]);
                let spread = nibble << (28 - 4 * box_index);
                tables[box_index][six] = (0..32)
                    .filter(|&i| (spread >> (32 - u32::from(P[i]))) & 1 == 1)
                    .map(|i| 1u32 << (31 - i))
                    .sum();
            }
        }
        tables
    }

    /// PC-2 subkeys, as eight 6-bit groups each, from a 56-bit C||D state.
    fn schedule(cd: u64) -> Subkeys {
        let (mut c, mut d) = (cd >> 28, cd & 0x0fff_ffff);
        let mut keys = [[0; 8]; 16];
        for (round, &shift) in SHIFTS.iter().enumerate() {
            c = ((c << shift) | (c >> (28 - shift))) & 0x0fff_ffff;
            d = ((d << shift) | (d >> (28 - shift))) & 0x0fff_ffff;
            let both = (c << 28) | d;
            let key = PC2.iter().fold(0u64, |key, &bit| {
                (key << 1) | ((both >> (56 - u32::from(bit))) & 1)
            });
            for (group, slot) in keys[round].iter_mut().enumerate() {
                *slot = ((key >> (42 - 6 * group)) & 63) as u8;
            }
        }
        keys
    }

    fn f(sp: &[[u32; 64]; 8], r: u32, key: &[u8; 8]) -> u32 {
        // E: R rotated so each group's six bits sit together.
        let wide = (u64::from(r & 1) << 33) | (u64::from(r) << 1) | u64::from(r >> 31);
        (0..8).fold(0, |out, g| {
            out | sp[g][(((wide >> (28 - 4 * g)) & 63) as u8 ^ key[g]) as usize]
        })
    }

    /// Sixteen rounds; the last does not swap, so deciphering is this with the subkeys reversed.
    fn rounds(block: u64, keys: &Subkeys, reverse: bool) -> u64 {
        let sp = sp();
        let (mut left, mut right) = ((block >> 32) as u32, block as u32);
        let key = |round: usize| &keys[if reverse { 15 - round } else { round }];
        for round in 0..15 {
            (left, right) = (right, left ^ f(sp, right, key(round)));
        }
        ((u64::from(left ^ f(sp, right, key(15)))) << 32) | u64::from(right)
    }

    pub(super) fn encrypt(block: u64, keys: &Subkeys) -> u64 {
        rounds(block, keys, false)
    }

    pub(super) fn decrypt(block: u64, keys: &Subkeys) -> u64 {
        rounds(block, keys, true)
    }

    /// Four rounds of folding eight key-string bytes into a 64-bit state and enciphering it under one derivation
    /// state's subkeys; the state's first 56 bits are then C||D. A finished string contributes zeros.
    pub(super) fn table_subkeys() -> Subkeys {
        let (mut state, mut at) = (0u64, 0usize);
        for strength in TABLE_STATES {
            for k in 0..8 {
                let byte = TABLE_KEY.get(at).copied().unwrap_or(0);
                if byte != 0 {
                    at += 1;
                }
                state ^= u64::from(byte) << (56 - 8 * k);
            }
            state = encrypt(state, &schedule(strength));
        }
        schedule(state >> 8)
    }

    #[cfg(test)]
    mod tests {
        /// FIPS 46-3's worked example, with the standard IP, FP and PC-1 added around these rounds.
        #[test]
        fn the_rounds_match_the_fips_example_once_ip_and_fp_are_added() {
            const IP: [u8; 64] = [
                58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6,
                64, 56, 48, 40, 32, 24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3,
                61, 53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
            ];
            const PC1: [u8; 56] = [
                57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3,
                60, 52, 44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37,
                29, 21, 13, 5, 28, 20, 12, 4,
            ];
            let permute = |value: u64, table: &[u8], width: u32| {
                table.iter().fold(0u64, |out, &bit| {
                    (out << 1) | ((value >> (width - u32::from(bit))) & 1)
                })
            };
            let mut fp = [0u8; 64];
            for (i, &bit) in IP.iter().enumerate() {
                fp[usize::from(bit) - 1] = i as u8 + 1;
            }
            let key = 0x1334_5779_9bbc_dff1_u64;
            let keys = super::schedule(permute(key, &PC1, 64));
            let plain = 0x0123_4567_89ab_cdef_u64;
            let cipher = permute(super::encrypt(permute(plain, &IP, 64), &keys), &fp, 64);
            assert_eq!(cipher, 0x85e8_1354_0f0a_b405);
            let back = permute(super::decrypt(permute(cipher, &IP, 64), &keys), &fp, 64);
            assert_eq!(back, plain);
        }
    }
}

const fn hex32(text: &str) -> [u8; 32] {
    let bytes = text.as_bytes();
    let mut out = [0; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = (nibble(bytes[2 * i]) << 4) | nibble(bytes[2 * i + 1]);
        i += 1;
    }
    out
}

const fn nibble(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => panic!("not a lower-case hex digit"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic NTF version 7 texture: `format` code, size, mips, with its main levels encrypted under `key`.
    fn texture(
        key: &TextureKey,
        format: u32,
        w: u32,
        h: u32,
        mips: bool,
        plain_levels: &[Vec<u8>],
        tail: usize,
    ) -> Vec<u8> {
        let mut out = 4i32.to_le_bytes().to_vec();
        out.extend_from_slice(b"synt");
        out.extend_from_slice(b"NTF\x07");
        for value in [w, h, format, u32::from(mips)] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        let block = format.to_le_bytes().starts_with(b"DXT");
        let (mut lw, mut lh) = (w, h);
        for level in plain_levels {
            let unit = if block {
                level.len()
            } else {
                level.len() / lh as usize
            };
            let stream = key.keystream(unit);
            for chunk in level.chunks(unit) {
                out.extend(chunk.iter().zip(&stream).map(|(b, k)| b ^ k));
            }
            (lw, lh) = (lw / 2, lh / 2);
        }
        let _ = lw;
        out.extend(std::iter::repeat_n(0xa5, tail));
        out
    }

    #[test]
    fn a_key_is_found_only_by_its_check_value() {
        let key = TextureKey::derive(b"synthetic texture passphrase");
        let check = key.check_value();
        let program =
            b"\x00\x01MZ junk\x00synthetic texture passphrase\x00short\x00another printable run here\x00";
        assert_eq!(TextureKey::find(program, &check), Some(key));
        assert_eq!(
            TextureKey::find(b"\x00nothing to see here at all\x00", &check),
            None
        );
        assert_ne!(check, TEXTURE_KEY_CHECK);
    }

    #[test]
    fn rows_of_an_uncompressed_texture_each_restart_the_stream() {
        let key = TextureKey::derive(b"synthetic texture passphrase");
        let (w, h) = (8u32, 4u32);
        let level: Vec<u8> = (0..w * h * 4).map(|i| i as u8).collect();
        let bytes = texture(&key, 21, w, h, false, std::slice::from_ref(&level), 0);
        assert!(is_texture_v7(&bytes));
        let plain = decrypt_texture(&bytes, &key).unwrap();
        let record = dxt::read(plain.as_slice(), plain.len() as u64).unwrap();
        assert_eq!(record.version, 3);
        assert_eq!(record.levels[0].bytes, level);
    }

    #[test]
    fn each_level_of_a_block_texture_is_one_unit_and_the_fallback_is_kept() {
        let key = TextureKey::derive(b"synthetic texture passphrase");
        let format = u32::from_le_bytes(*b"DXT1");
        let levels: Vec<Vec<u8>> = [(8u32, 8u32), (4, 4)]
            .iter()
            .map(|&(w, h)| (0..(w / 4) * (h / 4) * 8).map(|i| i as u8 ^ 0x3c).collect())
            .collect();
        // The 16-bit fallback copy of every level but the first: 4 × 4 × 2 bytes.
        let bytes = texture(&key, format, 8, 8, true, &levels, 4 * 4 * 2);
        let plain = decrypt_texture(&bytes, &key).unwrap();
        let record = dxt::read(plain.as_slice(), plain.len() as u64).unwrap();
        assert_eq!(
            record.levels.iter().map(|l| l.bytes.clone()).collect::<Vec<_>>(),
            levels
        );
        assert!(plain.ends_with(&[0xa5; 32]));
    }

    #[test]
    fn a_missing_extra_image_is_supplied_empty() {
        let key = TextureKey::derive(b"synthetic texture passphrase");
        let level: Vec<u8> = (0..512u32 * 2 * 2).map(|i| (i % 251) as u8).collect();
        // 512 × 2 in a 2-byte format without mips: version 3 would carry the extra image; this file does not.
        let bytes = texture(&key, 26, 512, 2, false, std::slice::from_ref(&level), 0);
        let plain = decrypt_texture(&bytes, &key).unwrap();
        let record = dxt::read(plain.as_slice(), plain.len() as u64).unwrap();
        assert_eq!(record.levels[0].bytes, level);
        assert!(record.extra.is_some());
        assert_eq!(plain.len(), bytes.len() + EXTRA_IMAGE_BYTES);
    }

    #[test]
    fn embedded_textures_are_decrypted_in_place() {
        let key = TextureKey::derive(b"synthetic texture passphrase");
        let level: Vec<u8> = (0..4 * 4 * 4).map(|i| i as u8).collect();
        let mut v3 = 0i32.to_le_bytes().to_vec();
        v3.extend_from_slice(b"NTF\x03");
        for value in [4u32, 4, 21, 0] {
            v3.extend_from_slice(&value.to_le_bytes());
        }
        v3.extend_from_slice(&level);
        let mut stored = v3.clone();
        stored[7] = 7;
        let encrypted = decrypt_texture(&stored, &key).unwrap();
        let mut v7 = encrypted;
        v7[7] = 7;
        let mut file = b"head".to_vec();
        file.extend_from_slice(&v7);
        file.extend_from_slice(&v3);
        file.extend_from_slice(&v7);
        let mut expected = b"head".to_vec();
        expected.extend_from_slice(&v3);
        expected.extend_from_slice(&v3);
        expected.extend_from_slice(&v3);
        assert_eq!(decrypt_embedded(&file, &key), Some(expected));
        assert_eq!(decrypt_embedded(&v3, &key), None);
    }

    #[test]
    fn a_colour_map_of_version_7_textures_reads_once_decrypted() {
        assert!(EMBEDDING_EXTENSIONS.contains(&"tct"));
        let key = TextureKey::derive(b"synthetic texture passphrase");
        let mut v3 = 0i32.to_le_bytes().to_vec();
        v3.extend_from_slice(b"NTF\x03");
        for value in [4u32, 4, 21, 0] {
            v3.extend_from_slice(&value.to_le_bytes());
        }
        v3.extend((0..4 * 4 * 4).map(|i| i as u8));
        let mut stored = v3.clone();
        stored[7] = 7;
        let mut v7 = decrypt_texture(&stored, &key).unwrap();
        v7[7] = 7;
        assert!(crate::terrain::tct::read(&v7.repeat(4)).is_err());
        let plain = decrypt_embedded(&v7.repeat(4), &key).unwrap();
        assert_eq!(plain, v3.repeat(4));
        assert_eq!(crate::terrain::tct::read(&plain).unwrap().records.len(), 4);
    }

    #[test]
    fn a_wrong_key_does_not_give_the_plain_pixels() {
        let key = TextureKey::derive(b"synthetic texture passphrase");
        let level: Vec<u8> = vec![7; 4 * 4 * 4];
        let bytes = texture(&key, 21, 4, 4, false, std::slice::from_ref(&level), 0);
        let plain = decrypt_texture(&bytes, &TextureKey::derive(b"another passphrase")).unwrap();
        assert_ne!(
            dxt::read(plain.as_slice(), plain.len() as u64).unwrap().levels[0].bytes,
            level
        );
        assert!(
            decrypt_texture(&plain, &key).is_err(),
            "a version 3 texture is not decrypted again"
        );
    }

    /// CONV-015: no file of this repository holds the texture key's string.
    #[test]
    fn no_tracked_file_yields_the_texture_key() {
        fn walk(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                let name = entry.file_name();
                if name == ".git" || name == "target" {
                    continue;
                }
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    walk(&path, found);
                } else if kind.is_file() {
                    let bytes = std::fs::read(&path).unwrap();
                    if TextureKey::find(&bytes, &TEXTURE_KEY_CHECK).is_some() {
                        found.push(path);
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut found = Vec::new();
        walk(&root, &mut found);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn the_table_container_round_trips_and_refuses_bad_lengths() {
        let plain: Vec<u8> = (0..37u8).collect();
        let wrapped = wrap_table(&plain);
        assert!(is_table_container(&wrapped));
        assert_eq!(unwrap_table(&wrapped).unwrap(), plain);
        let mut bad = wrapped.clone();
        bad[16..20].copy_from_slice(&1000u32.to_be_bytes());
        assert!(unwrap_table(&bad).is_err());
        assert!(unwrap_table(&wrapped[..wrapped.len() - 3]).is_err());
        assert_eq!(later_stream(&later_stream_encode(&plain)), plain);
    }
}
