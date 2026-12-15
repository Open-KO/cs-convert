//! Framed clip tables of the later clients (51b §5.6, "Later clip tables"): from 1861 on, nearly every `.n3anim` outside
//! the packs is a u32 clip count, then per clip a u32 frame length and one frame of the later table container's block
//! cipher (51g §1.5; the block stage only, no stream). 51b §5.6's frame (Q-1873): the 16 bytes of 51g §1.5's magic, a
//! big-endian u32 plain length, then whole 8-byte blocks of that container's block cipher, opened by the block stage
//! alone; the plain record is the first `plain length` bytes. The plain record holds a u16 and a u32 (read and
//! dropped), the eleven fields of 51b §3.2's clip record in its order (start, end, fps, plug-trace start and end,
//! sound 0 and 1, blend seconds, blend flags, strike 0 and 1), then an i32 name length and the name.
//!
//! The block stage is written here from 51g §1.5's text alone: each 8-byte block, read as a big-endian `u64`, is
//! deciphered on its own by DES's 16 rounds without the initial and final permutations (the last round does not swap,
//! so deciphering is enciphering with the subkeys in reverse). E, P, PC-2, the shift schedule and the S-boxes are
//! FIPS 46-3's; the subkeys come from the key string and the four 56-bit values 51g §1.5 states, not from PC-1.

use std::{io, sync::OnceLock};

use crate::{
    character_binary::{Fields, invalid},
    n3anim::Clip,
};

/// 51g §1.5, step 1: the magic a frame starts with (51b §5.6's frame, Q-1873).
pub const FRAME_MAGIC: [u8; 16] = [
    0x4c, 0x26, 0x43, 0x7f, 0x80, 0xf1, 0x57, 0x98, 0x79, 0xfc, 0xaf, 0x26, 0x86, 0xd6, 0x20, 0x8e,
];

/// 51g §1.5: the key string folded into the subkey state, eight bytes at a time (past its end, zeros).
const KEY_STRING: &[u8] = b"8sgpV&22dsdLg3k";

/// 51g §1.5: the four 56-bit C‖D values whose subkeys encipher the state, in order.
const STATE_KEYS: [u64; 4] = [
    0b10100000010100110100110111011000001001011100001110010110,
    0b10101100000111101001111010000001101010001100001100000000,
    0b10001111101000110010010110000000111000101000100011111100,
    0b01101000010100011001010111000100111011011111100010011100,
];

/// FIPS 46-3: the expansion E (32 bits to 48), bit 1 the most significant.
const E: [u8; 48] = [
    32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17, 16, 17, 18, 19, 20,
    21, 20, 21, 22, 23, 24, 25, 24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1,
];

/// FIPS 46-3: the permutation P of the S-boxes' 32 output bits.
const P: [u8; 32] = [
    16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30, 6,
    22, 11, 4, 25,
];

/// FIPS 46-3: the permuted choice 2 (C‖D, 56 bits, to a 48-bit subkey).
const PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41, 52, 31, 37,
    47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];

/// FIPS 46-3: the left shifts of C and D before each round's subkey.
const SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];

/// FIPS 46-3: the eight S-boxes, each four rows of sixteen.
const S: [[u8; 64]; 8] = [
    [
        14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11, 9, 5,
        3, 8, 4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9, 1, 7, 5, 11, 3, 14,
        10, 0, 6, 13,
    ],
    [
        15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1, 10, 6, 9,
        11, 5, 0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3, 15, 4, 2, 11, 6, 7, 12,
        0, 5, 14, 9,
    ],
    [
        10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12, 11,
        15, 1, 13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6, 9, 8, 7, 4, 15, 14, 3,
        11, 5, 2, 12,
    ],
    [
        7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1, 10,
        14, 9, 10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10, 1, 13, 8, 9, 4, 5, 11,
        12, 7, 2, 14,
    ],
    [
        2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10, 3, 9,
        8, 6, 4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1, 14, 2, 13, 6, 15, 0, 9,
        10, 4, 5, 3,
    ],
    [
        12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0, 11,
        3, 8, 9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9, 5, 15, 10, 11, 14, 1, 7,
        6, 0, 8, 13,
    ],
    [
        4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2, 15,
        8, 6, 1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4, 10, 7, 9, 5, 0, 15,
        14, 2, 3, 12,
    ],
    [
        13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0, 14,
        9, 2, 7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10, 8, 13, 15, 12, 9, 0,
        3, 5, 6, 11,
    ],
];

/// The bits of `input` (`width` bits wide, bit 1 its most significant) that `table` names, in its order.
fn permute(input: u64, width: u32, table: &[u8]) -> u64 {
    table.iter().fold(0, |output, &bit| {
        (output << 1) | ((input >> (width - u32::from(bit))) & 1)
    })
}

/// The 16 round subkeys (48 bits each) that PC-2 gives from a 56-bit C‖D value under the shift schedule.
fn subkeys(cd: u64) -> [u64; 16] {
    const MASK: u64 = (1 << 28) - 1;
    let rotate = |half: u64, by: u32| ((half << by) | (half >> (28 - by))) & MASK;
    let (mut c, mut d) = ((cd >> 28) & MASK, cd & MASK);
    let mut keys = [0; 16];
    for (key, shift) in keys.iter_mut().zip(SHIFTS) {
        c = rotate(c, shift);
        d = rotate(d, shift);
        *key = permute((c << 28) | d, 56, &PC2);
    }
    keys
}

/// The round function f(R, K).
fn feistel(right: u32, key: u64) -> u32 {
    let mixed = permute(u64::from(right), 32, &E) ^ key;
    let substituted = S.iter().enumerate().fold(0u64, |output, (index, sbox)| {
        let six = (mixed >> (42 - 6 * index)) & 0x3f;
        let row = ((six >> 4) & 0b10) | (six & 1);
        let column = (six >> 1) & 0xf;
        (output << 4) | u64::from(sbox[(row * 16 + column) as usize])
    });
    permute(substituted, 32, &P) as u32
}

/// DES's 16 rounds without the initial and final permutations, the last without the swap, under `keys` in order.
fn rounds(block: u64, keys: &[u64; 16]) -> u64 {
    let (mut left, mut right) = ((block >> 32) as u32, block as u32);
    for key in keys {
        (left, right) = (right, left ^ feistel(right, *key));
    }
    (u64::from(right) << 32) | u64::from(left)
}

/// 51g §1.5: the table subkeys. A 64-bit state starts at 0; four times the next eight bytes of the key string are
/// XORed into it (most significant byte first) and it is enciphered under the subkeys of the next stated C‖D value;
/// PC-2 then gives the table subkeys from the state's top 56 bits.
fn table_keys() -> &'static [u64; 16] {
    static KEYS: OnceLock<[u64; 16]> = OnceLock::new();
    KEYS.get_or_init(|| {
        let mut state = 0u64;
        for (round, cd) in STATE_KEYS.iter().enumerate() {
            let mut bytes = [0u8; 8];
            for (offset, byte) in bytes.iter_mut().enumerate() {
                *byte = KEY_STRING.get(round * 8 + offset).copied().unwrap_or(0);
            }
            state ^= u64::from_be_bytes(bytes);
            state = rounds(state, &subkeys(*cd));
        }
        subkeys(state >> 8)
    })
}

/// 51g §1.5, step 2: deciphers whole 8-byte blocks, each read as a big-endian `u64`; a trailing part block is an
/// error.
pub fn decipher_blocks(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut keys = *table_keys();
    keys.reverse();
    blocks(bytes, &keys)
}

/// The inverse of [`decipher_blocks`], for synthetic fixtures: enciphers whole 8-byte blocks.
pub fn encipher_blocks(bytes: &[u8]) -> io::Result<Vec<u8>> {
    blocks(bytes, table_keys())
}

fn blocks(bytes: &[u8], keys: &[u64; 16]) -> io::Result<Vec<u8>> {
    if !bytes.len().is_multiple_of(8) {
        return Err(invalid("a ciphered frame is not whole 8-byte blocks"));
    }
    Ok(bytes
        .as_chunks::<8>()
        .0
        .iter()
        .flat_map(|block| rounds(u64::from_be_bytes(*block), keys).to_be_bytes())
        .collect())
}

/// The plain bytes a frame holds before its name: a u16 and a u32, the eleven clip fields and the name length.
const FRAME_HEAD: usize = 2 + 4 + 11 * 4 + 4;

/// A frame's bytes before its blocks: the magic and the plain length.
const FRAME_PREFIX: usize = 16 + 4;

/// 51b §5.6's frame (Q-1873; 51g §1.5, steps 1 and 2): the 16-byte magic, a big-endian u32 plain length, then whole
/// 8-byte blocks opened by the block stage alone; the plain record is the first `plain length` bytes of what they
/// open to, so the blocks must hold that many.
fn unframe(frame: &[u8]) -> io::Result<Vec<u8>> {
    let (magic, rest) = frame
        .split_first_chunk::<16>()
        .ok_or_else(|| invalid("a clip frame is shorter than its magic"))?;
    if *magic != FRAME_MAGIC {
        return Err(invalid("a clip frame does not start with the magic"));
    }
    let (length, blocks) = rest
        .split_first_chunk::<4>()
        .ok_or_else(|| invalid("a clip frame has no plain length"))?;
    let length = u32::from_be_bytes(*length) as usize;
    if length > blocks.len() {
        return Err(invalid("a clip frame's blocks do not hold its plain length"));
    }
    let mut plain = decipher_blocks(blocks)?;
    plain.truncate(length);
    Ok(plain)
}

/// Reads a framed clip table (51b §5.6): its clips, or why it is not one. Each frame must hold the fields and exactly
/// its name, and the file must end with the last frame.
pub fn read_framed(bytes: &[u8], max_name: usize) -> io::Result<Vec<Clip>> {
    let mut fields = Fields(bytes);
    let count = fields.u32()? as usize;
    if count > fields.0.len() / (4 + FRAME_PREFIX + FRAME_HEAD) {
        return Err(invalid("truncated framed clip table"));
    }
    let mut clips = Vec::new();
    clips.try_reserve_exact(count).map_err(io::Error::other)?;
    for _ in 0..count {
        let length = fields.u32()? as usize;
        let plain = unframe(fields.take(length)?)?;
        let mut frame = Fields(&plain);
        frame.take(2 + 4)?;
        let [
            start,
            end,
            rate,
            trail_start,
            trail_end,
            sound0,
            sound1,
            blend_time,
        ] = frame.floats()?;
        let blend_flags = frame.i32()?;
        let hit = frame.floats()?;
        let name = frame.string(max_name)?;
        frame.finish()?;
        clips.push(Clip {
            unused: 0,
            start,
            end,
            rate,
            trail: [trail_start, trail_end],
            sound: [sound0, sound1],
            blend_time,
            blend_flags,
            hit,
            name,
        });
    }
    fields.finish()?;
    Ok(clips)
}

/// Writes clips as a framed clip table (51b §5.6), for synthetic fixtures: the u16 and u32 each frame drops are 0,
/// the name is written as its bytes, and each frame's plain bytes are padded with zeros to whole blocks.
pub fn write_framed(clips: &[Clip]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(clips.len() as u32).to_le_bytes());
    for clip in clips {
        let mut frame = vec![0u8; 6];
        for value in [
            clip.start,
            clip.end,
            clip.rate,
            clip.trail[0],
            clip.trail[1],
            clip.sound[0],
            clip.sound[1],
            clip.blend_time,
        ] {
            frame.extend_from_slice(&value.to_le_bytes());
        }
        frame.extend_from_slice(&clip.blend_flags.to_le_bytes());
        for value in clip.hit {
            frame.extend_from_slice(&value.to_le_bytes());
        }
        frame.extend_from_slice(&(clip.name.len() as i32).to_le_bytes());
        frame.extend_from_slice(clip.name.as_bytes());
        let length = frame.len() as u32;
        frame.resize(frame.len().next_multiple_of(8), 0);
        let ciphered = encipher_blocks(&frame).expect("whole blocks");
        out.extend_from_slice(&((FRAME_PREFIX + ciphered.len()) as u32).to_le_bytes());
        out.extend_from_slice(&FRAME_MAGIC);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(&ciphered);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FIPS 46-3: the initial permutation and its inverse, and PC-1, which 51g §1.5's rounds leave out; here only to
    /// check the rounds against the standard's worked example.
    const IP: [u8; 64] = [
        58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6, 64, 56,
        48, 40, 32, 24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61, 53, 45, 37,
        29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
    ];
    const FP: [u8; 64] = [
        40, 8, 48, 16, 56, 24, 64, 32, 39, 7, 47, 15, 55, 23, 63, 31, 38, 6, 46, 14, 54, 22, 62, 30, 37, 5,
        45, 13, 53, 21, 61, 29, 36, 4, 44, 12, 52, 20, 60, 28, 35, 3, 43, 11, 51, 19, 59, 27, 34, 2, 42, 10,
        50, 18, 58, 26, 33, 1, 41, 9, 49, 17, 57, 25,
    ];
    const PC1: [u8; 56] = [
        57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60, 52,
        44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29, 21, 13, 5,
        28, 20, 12, 4,
    ];

    /// 51g §1.5's check: FIPS 46-3's worked example holds for these rounds once IP, FP and PC-1 are added.
    #[test]
    fn fips_46_3_worked_example_holds_with_ip_fp_and_pc1() {
        let keys = subkeys(permute(0x1334_5779_9bbc_dff1, 64, &PC1));
        let cipher = permute(rounds(permute(0x0123_4567_89ab_cdef, 64, &IP), &keys), 64, &FP);
        assert_eq!(cipher, 0x85e8_1354_0f0a_b405);
        let mut reversed = keys;
        reversed.reverse();
        assert_eq!(
            permute(rounds(permute(cipher, 64, &IP), &reversed), 64, &FP),
            0x0123_4567_89ab_cdef
        );
    }

    #[test]
    fn the_stated_values_are_56_bits() {
        assert!(STATE_KEYS.iter().all(|value| *value < 1 << 56));
        assert_eq!(KEY_STRING.len(), 15);
    }

    fn clip(name: &str, start: f32) -> Clip {
        Clip {
            unused: 0,
            start,
            end: start + 20.0,
            rate: 30.0,
            trail: [start + 2.0, start + 8.0],
            sound: [start + 1.0, 0.0],
            blend_time: 0.25,
            blend_flags: 1,
            hit: [start + 5.0, -1.0],
            name: name.into(),
        }
    }

    /// 51b §5.6: a framed clip table, built here (enciphered, then framed), reads back clip for clip; its frames are
    /// not the plain bytes.
    #[test]
    fn a_framed_clip_table_reads_back() {
        let clips = vec![
            clip("idle", 0.0),
            clip("an attack named at length", 40.0),
            clip("", 90.0),
        ];
        let bytes = write_framed(&clips);
        assert!(!bytes.windows(4).any(|window| window == b"idle"));
        assert_eq!(read_framed(&bytes, 64).unwrap(), clips);
        // A frame cut short, or a byte more at the end, is no framed table.
        assert!(read_framed(&bytes[..bytes.len() - 1], 64).is_err());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(read_framed(&longer, 64).is_err());
    }

    /// The block stage is the later table container's: a wrapped table deciphers here, cut to its plain length and
    /// put through the later stream, to what the container's reader gives.
    #[test]
    fn the_block_stage_is_the_table_containers() {
        assert_eq!(FRAME_MAGIC, crate::later::TABLE_MAGIC);
        let plain: Vec<u8> = (0..=250).collect();
        let wrapped = crate::later::wrap_table(&plain);
        let length = u32::from_be_bytes(wrapped[16..20].try_into().unwrap()) as usize;
        let mut blocks = decipher_blocks(&wrapped[20..]).unwrap();
        blocks.truncate(length);
        assert_eq!(
            crate::later::later_stream(&blocks),
            crate::later::unwrap_table(&wrapped).unwrap()
        );
    }

    /// 51b §5.6's frame (Q-1873): the magic, a big-endian plain length, whole blocks; the plain record is the first
    /// `plain length` bytes, whatever whole blocks follow. A length the blocks do not hold, a part block, a wrong magic
    /// or a little-endian length is no frame.
    #[test]
    fn a_frame_is_the_magic_a_big_endian_length_and_whole_blocks() {
        let plain: Vec<u8> = (0..21).collect();
        let mut padded = plain.clone();
        padded.resize(40, 0xEE);
        let frame = |magic: [u8; 16], length: [u8; 4], blocks: &[u8]| {
            let mut frame = magic.to_vec();
            frame.extend(length);
            frame.extend(blocks);
            frame
        };
        let blocks = encipher_blocks(&padded).unwrap();
        let length = (plain.len() as u32).to_be_bytes();
        assert_eq!(unframe(&frame(FRAME_MAGIC, length, &blocks)).unwrap(), plain);
        assert_eq!(
            unframe(&frame(FRAME_MAGIC, length, &blocks[..24])).unwrap(),
            plain
        );
        assert!(unframe(&frame(FRAME_MAGIC, length, &blocks[..16])).is_err());
        assert!(unframe(&frame(FRAME_MAGIC, length, &blocks[..30])).is_err());
        assert!(unframe(&frame([0; 16], length, &blocks)).is_err());
        assert!(unframe(&frame(FRAME_MAGIC, (plain.len() as u32).to_le_bytes(), &blocks)).is_err());
    }

    #[test]
    fn blocks_round_trip_and_a_part_block_is_refused() {
        let plain: Vec<u8> = (0..64).collect();
        let ciphered = encipher_blocks(&plain).unwrap();
        assert_ne!(ciphered, plain);
        assert_eq!(decipher_blocks(&ciphered).unwrap(), plain);
        assert!(decipher_blocks(&plain[..12]).is_err());
    }
}
