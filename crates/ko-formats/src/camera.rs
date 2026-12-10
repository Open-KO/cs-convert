//! Stock camera paths (51a §7).

use std::io::{self, Read};

use crate::{
    n3shape::Track,
    n3vmesh::{Reader, invalid, read_file},
};

#[derive(Debug, PartialEq)]
pub struct Camera {
    pub name: String,
    /// Transform position, also the static camera eye.
    pub eye: [f32; 3],
    pub rotation: [f32; 4],
    /// Transform scale, used by the stock camera as its up vector.
    pub up: [f32; 3],
    pub eye_track: Option<Track<3>>,
    pub rotation_track: Option<RotationTrack>,
    pub scale_track: Option<Track<3>>,
    pub look_at: [f32; 3],
    pub lens: Lens,
    pub cached: CachedCamera,
    pub fog_enabled: i32,
    pub fog_color: u32,
}

#[derive(Debug, PartialEq)]
pub enum RotationTrack {
    LookAt(Track<3>),
    Quaternion(Track<4>),
}

#[derive(Debug, PartialEq)]
pub struct Lens {
    pub field_of_view: f32,
    pub near_plane: f32,
    pub far_plane: f32,
}

/// Cached state. The stock client rebuilds this from the transform and lens.
#[derive(Debug, PartialEq)]
pub struct CachedCamera {
    pub eye: [f32; 3],
    pub look_at: [f32; 3],
    pub up: [f32; 3],
    pub aspect: f32,
    pub viewport: Viewport,
    pub view: [f32; 16],
    pub inverse_view: [f32; 16],
    pub projection: [f32; 16],
    pub frustum: [f32; 24],
}

#[derive(Debug, PartialEq)]
pub struct Viewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub min_depth: f32,
    pub max_depth: f32,
}

impl Camera {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_slice(&read_file(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = Reader(bytes);
        let name = r.string(255)?;
        let eye = r.floats()?;
        let rotation = r.floats()?;
        let up = r.floats()?;
        let eye_track = Track::read(&mut r, 0)?;
        let rotation_track = read_rotation_track(&mut r)?;
        let scale_track = Track::read(&mut r, 0)?;
        let look_at = r.floats()?;
        if r.0.len() == 10_616 + 8 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "legacy camera block has no specified layout",
            ));
        }
        let cached_eye = r.floats()?;
        let cached_look_at = r.floats()?;
        let cached_up = r.floats()?;
        let [field_of_view, aspect, near_plane, far_plane] = r.floats()?;
        let viewport = Viewport {
            x: r.u32()?,
            y: r.u32()?,
            width: r.u32()?,
            height: r.u32()?,
            min_depth: r.floats::<1>()?[0],
            max_depth: r.floats::<1>()?[0],
        };
        let cached = CachedCamera {
            eye: cached_eye,
            look_at: cached_look_at,
            up: cached_up,
            aspect,
            viewport,
            view: r.floats()?,
            inverse_view: r.floats()?,
            projection: r.floats()?,
            frustum: r.floats()?,
        };
        let fog_enabled = r.i32()?;
        let fog_color = r.u32()?;
        r.finish()?;
        Ok(Self {
            name,
            eye,
            rotation,
            up,
            eye_track,
            rotation_track,
            scale_track,
            look_at,
            lens: Lens {
                field_of_view,
                near_plane,
                far_plane,
            },
            cached,
            fog_enabled,
            fog_color,
        })
    }
}

fn read_rotation_track(r: &mut Reader<'_>) -> io::Result<Option<RotationTrack>> {
    let mut header = Reader(r.0);
    if header.i32()? <= 0 {
        r.0 = header.0;
        return Ok(None);
    }
    match header.u32()? {
        0 => Ok(Track::read(r, 0)?.map(RotationTrack::LookAt)),
        1 => Ok(Track::read(r, 1)?.map(RotationTrack::Quaternion)),
        _ => Err(invalid("invalid camera rotation track kind")),
    }
}
