//! Synthetic bundles for tests (51e §1.2–1.7 and §1.11): one part in slot 0 of a bundle of any version the readers
//! read, each field at a fixed value, each unsettled field at `unsettled`.

/// A bundle of one part, written field by field in 51e's order for its versions.
#[derive(Clone, Debug)]
pub struct SyntheticBundle {
    pub version: i32,
    /// Stored life (the bundle's and the part's).
    pub life: f32,
    /// 1 particle, 2 billboard, 3 mesh, 4 ground board.
    pub kind: u8,
    pub type_version: u8,
    pub common_version: u8,
    /// Bundle version 5's `long_life`.
    pub long_life: bool,
    /// Particle version 9's `thin_near` and `thin_far`.
    pub thin: [f32; 2],
    /// Particle version 11's and billboard version 9's `later_grid` (Q-1895).
    pub grid: [u32; 3],
    /// The value every unsettled number holds (a name field holds `"fx/x"` when it is not 0).
    pub unsettled: u8,
    /// Bytes after the last field.
    pub tail: Vec<u8>,
}

impl SyntheticBundle {
    /// A bundle of `version` with one part of `kind` at `type_version`, common version 2, nothing unsettled set and
    /// the grid 1, 1, 1.
    pub fn new(version: i32, kind: u8, type_version: u8) -> Self {
        Self {
            version,
            life: 12.0,
            kind,
            type_version,
            common_version: 2,
            long_life: false,
            thin: [0.0; 2],
            grid: [1, 1, 1],
            unsettled: 0,
            tail: Vec::new(),
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut b = Bytes::default();
        b.i32(self.version);
        b.f32s(&[self.life, 3.0]);
        b.u8(0);
        let slots = if self.version == 0 { 8 } else { 26 };
        b.i32(i32::from(self.kind));
        b.f32s(&[0.5]);
        self.part(&mut b);
        for _ in 1..slots {
            b.i32(0);
        }
        let v = self.version;
        if v >= 2 {
            b.u8(0);
        }
        if v >= 3 {
            b.u8(0);
            b.f32s(&[0.0]);
        }
        if v >= 4 {
            b.u32(u32::from(self.unsettled));
            b.u8(self.unsettled);
        }
        if v >= 5 {
            b.u8(u8::from(self.long_life));
        }
        if v >= 6 {
            b.u8(self.unsettled);
        }
        b.0.extend(&self.tail);
        b.0
    }

    fn name(&self) -> &'static str {
        if self.unsettled == 0 { "" } else { "fx/x" }
    }

    fn part(&self, b: &mut Bytes) {
        let (cv, tv) = (self.common_version, self.type_version);
        b.u8(tv);
        b.u8(cv);
        b.f32s(&[self.life]);
        if cv >= 3 {
            b.f32s(&[0.0, 0.0]);
        }
        b.u8(self.kind);
        b.f32s(&[0.0; 9]);
        b.u8(0);
        b.f32s(&[0.0; 3]);
        b.i32(1);
        b.f32s(&[30.0]);
        b.name("fx/frame");
        if cv < 2 {
            b.i32(1);
        }
        b.u32(5);
        b.u32(2);
        b.f32s(&[0.0, 0.0]);
        if cv >= 2 {
            b.u32(0xc7);
        }
        if cv >= 4 {
            b.name(self.name());
        }
        let n = self.unsettled;
        match self.kind {
            1 => {
                b.i32(8);
                b.f32s(if tv < 4 { &[0.5][..] } else { &[0.5, 1.0][..] });
                b.f32s(&[1.0, 2.0]);
                b.f32s(&[0.0; 6]);
                b.f32s(&[0.25]);
                b.i32(1);
                b.u32(1);
                b.f32s(&[30.0]);
                b.f32s(&[0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
                b.u8(0);
                b.u8(0);
                if tv >= 5 {
                    b.f32s(&[0.0; 3]);
                }
                if tv >= 6 {
                    b.u8(0);
                }
                if tv >= 7 {
                    b.u8(0);
                }
                if tv >= 8 {
                    b.u8(n);
                    b.u32(u32::from(n));
                    b.u32(0);
                    b.u32(0);
                }
                if tv >= 9 {
                    b.f32s(&self.thin);
                }
                if tv >= 10 {
                    b.u32(u32::from(n));
                    b.u8(n);
                }
                if tv >= 11 {
                    self.grid.iter().for_each(|&value| b.u32(value));
                }
            }
            2 => {
                b.i32(1);
                b.f32s(&[1.0, 2.0]);
                b.u8(1);
                b.f32s(&[0.0]);
                if tv >= 3 {
                    b.u8(0);
                }
                if tv >= 4 {
                    b.f32s(&[0.0; 4]);
                }
                if tv >= 5 {
                    let mut identity = [0.0; 16];
                    for i in 0..4 {
                        identity[i * 5] = 1.0;
                    }
                    b.f32s(&identity);
                }
                if tv >= 6 {
                    b.u8(0);
                }
                if tv >= 7 {
                    b.u8(0);
                }
                if tv >= 8 {
                    b.u8(n);
                    b.u32(u32::from(n));
                    b.u32(0);
                    b.u32(0);
                }
                if tv >= 9 {
                    self.grid.iter().for_each(|&value| b.u32(value));
                }
            }
            3 => {
                b.name("fx/object/shape.n3shape");
                b.u8(0);
                b.f32s(&[0.0; 5]);
                if tv >= 2 {
                    b.u8(0);
                }
                if tv >= 3 {
                    b.f32s(&[0.0; 3]);
                }
                if tv >= 4 {
                    b.f32s(&[30.0]);
                }
                if tv >= 5 {
                    b.f32s(&[1.0; 3]);
                }
                for at in 6..=8 {
                    if tv >= at {
                        b.u8(0);
                    }
                }
                if tv >= 9 {
                    b.name(self.name());
                }
            }
            _ => {
                b.f32s(&[1.0; 4]);
                b.u8(1);
                if tv >= 1 {
                    b.f32s(&[0.0]);
                }
                if tv >= 2 {
                    b.u8(0);
                }
                if tv >= 3 {
                    b.u8(n);
                }
            }
        }
    }
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    fn i32(&mut self, value: i32) {
        self.0.extend(value.to_le_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.0.extend(value.to_le_bytes());
    }

    fn f32s(&mut self, values: &[f32]) {
        self.0.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }

    fn name(&mut self, name: &str) {
        let mut field = [0; 260];
        field[..name.len()].copy_from_slice(name.as_bytes());
        self.0.extend(field);
    }
}
