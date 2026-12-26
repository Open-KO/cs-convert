//! Stock rigid attachments and their embedded effect meshes (51b §5).

use std::io::Read;

use super::{CharacterError, Result, binary::Cursor, read_bytes};
use crate::meshes::{material::Material, n3pmesh::ProgressiveMesh};

#[derive(Debug, PartialEq)]
pub struct Trail {
    pub argb: u32,
    pub point_a: f32,
    pub point_b: f32,
}

/// 51b §5.7 (Q-2315): one placement of a later plug's tail, as 5.2's own joint, offset, orientation and scale.
#[derive(Debug, PartialEq)]
pub struct Placement {
    pub joint: i32,
    pub position: [f32; 3],
    pub matrix: [[f32; 4]; 4],
    pub scale: [f32; 3],
}

impl Placement {
    /// A placeholder: joint 0 at the origin, the identity matrix and scale 1.
    pub fn is_placeholder(&self) -> bool {
        const IDENTITY: [[f32; 4]; 4] = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        self.joint == 0 && self.position == [0.0; 3] && self.matrix == IDENTITY && self.scale == [1.0; 3]
    }
}

/// 51b §5.7 (Q-2315): the tail the later clients' plugs hold after everything of 5.2 and 5.4. It is read and checked;
/// only the plug's own placement is used.
#[derive(Debug, PartialEq)]
pub struct Tail {
    /// 1, 2 or 3.
    pub version: i32,
    /// The six words after the version, 0 in every stock file.
    pub reserved: [i32; 6],
    /// Version 2 and later: eight placements, the first repeating the plug's own.
    pub placements: Vec<Placement>,
    /// Version 3: the byte before the second set (1 in the only stock file), and the set.
    pub second_set: Option<(u8, Vec<Placement>)>,
}

impl Tail {
    /// Placements other than the plug's own that are not placeholders, the second set's included.
    pub fn has_alternatives(&self) -> bool {
        self.placements
            .iter()
            .skip(1)
            .any(|placement| !placement.is_placeholder())
            || self.second_set.as_ref().is_some_and(|(_, set)| !set.is_empty())
    }
}

/// 51b §5.7: the placements of the tail's version 2.
pub const TAIL_PLACEMENTS: usize = 8;
/// 51b §5.7: the most placements in version 3's second set.
pub const TAIL_SET_MAX: usize = 64;

#[derive(Debug, PartialEq)]
pub struct Plug {
    pub name: String,
    pub kind: u32,
    pub joint: i32,
    pub offset: [f32; 3],
    pub orientation: [[f32; 4]; 4],
    pub scale: [f32; 3],
    pub material: Material,
    pub mesh: String,
    pub texture: String,
    pub trail_steps: Option<i32>,
    pub trail: Option<Trail>,
    pub effect_mesh: Option<ProgressiveMesh>,
    /// 51b §5.7 (Q-2315): a later client's tail.
    pub tail: Option<Tail>,
}

impl Plug {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&read_bytes(reader)?)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut input = Cursor::new(bytes)?;
        let mut plug = Self {
            name: input.name()?,
            kind: input.u32()?,
            joint: input.i32()?,
            offset: input.floats()?,
            orientation: [input.floats()?, input.floats()?, input.floats()?, input.floats()?],
            scale: input.floats()?,
            material: input.material()?,
            mesh: input.path()?,
            texture: input.path()?,
            trail_steps: None,
            trail: None,
            effect_mesh: None,
            tail: None,
        };
        if input.remaining().is_empty() {
            return Ok(plug);
        }
        let steps = input.i32()?;
        plug.trail_steps = Some(steps);
        if steps > 0 {
            let argb = input.u32()?;
            let [point_a, point_b] = input.floats()?;
            plug.trail = Some(Trail {
                argb,
                point_a,
                point_b,
            });
        }
        if !input.remaining().is_empty() && input.i32()? != 0 {
            // 51b §5.7: a later plug's tail may follow the effect mesh.
            let (mesh, rest) = ProgressiveMesh::from_prefix(input.remaining())?;
            input.take(input.remaining().len() - rest)?;
            plug.effect_mesh = Some(mesh);
        }
        if !input.remaining().is_empty() {
            plug.tail = Some(read_tail(&mut input)?);
        }
        input.finish()?;
        Ok(plug)
    }
}

fn read_tail(input: &mut Cursor<'_>) -> Result<Tail> {
    let version = input.i32()?;
    if !(1..=3).contains(&version) {
        return Err(CharacterError::Invalid("unknown plug tail version"));
    }
    let mut reserved = [0; 6];
    for word in &mut reserved {
        *word = input.i32()?;
    }
    let placements = if version >= 2 {
        read_placements(input, TAIL_PLACEMENTS)?
    } else {
        Vec::new()
    };
    let second_set = if version == 3 {
        let flag = input.take(1)?[0];
        let count = input.i32()?;
        let count = usize::try_from(count)
            .ok()
            .filter(|count| *count <= TAIL_SET_MAX)
            .ok_or(CharacterError::Invalid("plug tail placement count out of range"))?;
        Some((flag, read_placements(input, count)?))
    } else {
        None
    };
    Ok(Tail {
        version,
        reserved,
        placements,
        second_set,
    })
}

fn read_placements(input: &mut Cursor<'_>, count: usize) -> Result<Vec<Placement>> {
    (0..count)
        .map(|_| {
            Ok(Placement {
                joint: input.i32()?,
                position: input.floats()?,
                matrix: [input.floats()?, input.floats()?, input.floats()?, input.floats()?],
                scale: input.floats()?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = i32>) {
        for value in values {
            bytes.extend(value.to_le_bytes());
        }
    }

    fn floats(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
        for value in values {
            bytes.extend(value.to_le_bytes());
        }
    }

    /// A plug of 51b §5.2 on joint 12 with a trail and no effect mesh: the tail, when any, follows the 0 flag.
    fn plug(tail: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, [4]);
        bytes.extend(b"grip");
        words(&mut bytes, [0, 12]);
        floats(&mut bytes, [0.5, 0.25, -1.0]);
        for row in 0..4 {
            floats(
                &mut bytes,
                (0..4).map(|column| if row == column { 1.0 } else { 0.0 }),
            );
        }
        floats(&mut bytes, [0.72; 3]);
        bytes.extend([0; Material::BYTE_LEN]);
        words(&mut bytes, [0, 0]);
        words(&mut bytes, [3]);
        bytes.extend(0xAB12_3456_u32.to_le_bytes());
        floats(&mut bytes, [1.25, 0.25]);
        words(&mut bytes, [0]);
        bytes.extend(tail);
        bytes
    }

    fn placement(bytes: &mut Vec<u8>, joint: i32, x: f32, scale: f32) {
        words(bytes, [joint]);
        floats(bytes, [x, 0.0, 0.0]);
        for row in 0..4 {
            floats(bytes, (0..4).map(|column| if row == column { 1.0 } else { 0.0 }));
        }
        floats(bytes, [scale; 3]);
    }

    fn tail(version: i32, own: (i32, f32), others: i32, set: Option<(u8, i32)>) -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, [version, 0, 0, 0, 0, 0, 0]);
        if version >= 2 {
            placement(&mut bytes, own.0, own.1, 0.72);
            for index in 0..7 {
                if others == 0 {
                    placement(&mut bytes, 0, 0.0, 1.0);
                } else {
                    placement(&mut bytes, others, 0.01 * index as f32, 0.72);
                }
            }
        }
        if let Some((flag, count)) = set {
            bytes.push(flag);
            words(&mut bytes, [count]);
            for index in 0..count.max(0) {
                placement(&mut bytes, 7, 0.02 * index as f32, -0.72);
            }
        }
        bytes
    }

    #[test]
    fn q_2315_a_plug_without_a_tail_reads_as_before() {
        assert_eq!(Plug::from_slice(&plug(&[])).unwrap().tail, None);
    }

    #[test]
    fn q_2315_the_three_tail_versions_read() {
        let one = Plug::from_slice(&plug(&tail(1, (0, 0.0), 0, None))).unwrap();
        let one = one.tail.unwrap();
        assert_eq!((one.version, one.reserved, one.placements.len()), (1, [0; 6], 0));
        assert!(!one.has_alternatives());

        let two = Plug::from_slice(&plug(&tail(2, (12, 0.5), 7, None))).unwrap();
        assert_eq!(two.joint, 12);
        let two = two.tail.unwrap();
        assert_eq!(two.placements.len(), TAIL_PLACEMENTS);
        assert_eq!(two.placements[0].joint, 12);
        assert_eq!(two.placements[0].position, [0.5, 0.0, 0.0]);
        assert!(two.placements[1..].iter().all(|placement| placement.joint == 7));
        assert!(two.has_alternatives());
        assert_eq!(two.second_set, None);

        let three = Plug::from_slice(&plug(&tail(3, (12, 0.5), 7, Some((1, 4)))))
            .unwrap()
            .tail
            .unwrap();
        let (flag, set) = three.second_set.unwrap();
        assert_eq!((flag, set.len()), (1, 4));
        assert_eq!(set[3].scale, [-0.72; 3]);
    }

    #[test]
    fn q_2315_placeholders_are_not_alternatives() {
        let tail = Plug::from_slice(&plug(&tail(2, (12, 0.5), 0, None)))
            .unwrap()
            .tail
            .unwrap();
        assert!(tail.placements[1..].iter().all(Placement::is_placeholder));
        assert!(!tail.placements[0].is_placeholder());
        assert!(!tail.has_alternatives());
    }

    #[test]
    fn q_2315_a_tail_is_checked() {
        let refused = |bytes: Vec<u8>| Plug::from_slice(&plug(&bytes)).unwrap_err().to_string();
        assert!(refused(tail(4, (0, 0.0), 0, None)).contains("unknown plug tail version"));
        assert!(refused(tail(0, (0, 0.0), 0, None)).contains("unknown plug tail version"));
        assert!(refused(tail(3, (12, 0.5), 7, Some((1, 65)))).contains("placement count out of range"));
        assert!(refused(tail(3, (12, 0.5), 7, Some((1, -1)))).contains("placement count out of range"));
        // 64 placements is the most a second set holds.
        assert!(Plug::from_slice(&plug(&tail(3, (12, 0.5), 7, Some((1, 64))))).is_ok());
        let mut short = tail(2, (12, 0.5), 7, None);
        short.pop();
        assert!(refused(short).contains("truncated"));
        let mut long = tail(1, (0, 0.0), 0, None);
        long.push(0);
        assert!(refused(long).contains("trailing character bytes"));
        let mut infinite = tail(2, (12, 0.5), 7, None);
        let at = 28 + 4;
        infinite[at..at + 4].copy_from_slice(&f32::INFINITY.to_le_bytes());
        assert!(refused(infinite).contains("non-finite"));
    }
}
