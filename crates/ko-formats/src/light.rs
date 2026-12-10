//! Stock scene light files (51a §6).

use std::io::{self, Read};

use crate::{
    n3shape::Transform,
    n3vmesh::{Reader, invalid, read_file},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum LightType {
    Point = 1,
    Spot = 2,
    Directional = 3,
}

#[derive(Debug, PartialEq)]
pub struct Light {
    pub transform: Transform,
    pub light_type: LightType,
    pub diffuse: [f32; 4],
    pub specular: [f32; 4],
    pub ambient: [f32; 4],
    /// The stored position. The stock client uses the transform position when updating the light.
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub range: f32,
    pub falloff: f32,
    /// Constant, linear and quadratic coefficients, in that order.
    pub attenuation: [f32; 3],
    pub inner_cone: f32,
    pub outer_cone: f32,
    pub enabled: i32,
    pub slot: i32,
}

impl Light {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_slice(&read_file(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = Reader(bytes);
        let transform = Transform::read(&mut r)?;
        if transform.oversized_name {
            return Err(invalid("light name exceeds its length limit"));
        }
        let light_type = match r.u32()? {
            1 => LightType::Point,
            2 => LightType::Spot,
            3 => LightType::Directional,
            _ => return Err(invalid("unknown stock light type")),
        };
        let light = Self {
            transform,
            light_type,
            diffuse: r.floats()?,
            specular: r.floats()?,
            ambient: r.floats()?,
            position: r.floats()?,
            direction: r.floats()?,
            range: r.floats::<1>()?[0],
            falloff: r.floats::<1>()?[0],
            attenuation: r.floats()?,
            inner_cone: r.floats::<1>()?[0],
            outer_cone: r.floats::<1>()?[0],
            enabled: r.i32()?,
            slot: r.i32()?,
        };
        if !(0..=7).contains(&light.slot) {
            return Err(invalid("stock light slot out of range"));
        }
        r.finish()?;
        Ok(light)
    }
}
