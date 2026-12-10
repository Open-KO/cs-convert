use std::io;

use crate::{
    n3shape::{Track, Transform},
    n3vmesh::{Reader, invalid},
    text::decode_cp949,
};

pub(super) const MAX_FILE: usize = 64 * 1024 * 1024;

pub(super) fn reader(bytes: &[u8]) -> io::Result<Reader<'_>> {
    if bytes.len() > MAX_FILE {
        return Err(invalid("zone file exceeds the reader size limit"));
    }
    Ok(Reader(bytes))
}

pub(super) fn field<T, const SIZE: usize>(
    r: &mut Reader<'_>,
    decode: impl FnOnce([u8; SIZE]) -> T,
) -> io::Result<T> {
    let mut bytes = [0; SIZE];
    bytes.copy_from_slice(r.items(1, SIZE)?);
    Ok(decode(bytes))
}

pub(super) fn records<T>(
    r: &mut Reader<'_>,
    count: usize,
    minimum: usize,
    mut read: impl FnMut(&mut Reader<'_>) -> io::Result<T>,
) -> io::Result<Vec<T>> {
    if count > r.0.len() / minimum {
        return Err(invalid("zone record count exceeds remaining input"));
    }
    // The on-disk minimum may be much smaller than T. Grow only as records decode.
    (0..count).map(|_| read(r)).collect()
}

pub(super) fn fixed_text(r: &mut Reader<'_>, len: usize) -> io::Result<String> {
    let bytes = r.items(len, 1)?;
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    decode_cp949(&bytes[..end])
        .map(|s| s.into_owned())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(super) fn transform(r: &mut Reader<'_>) -> io::Result<Transform> {
    let (name, oversized_name) = r.object_name()?;
    Ok(Transform {
        name,
        oversized_name,
        position: r.floats()?,
        rotation: r.floats()?,
        scale: r.floats()?,
        position_track: track(r, 0)?,
        rotation_track: track(r, 1)?,
        scale_track: track(r, 0)?,
    })
}

// The 51a transform is also embedded independently of standalone shapes.
fn track<const N: usize>(r: &mut Reader<'_>, kind: u32) -> io::Result<Option<Track<N>>> {
    let count = r.i32()?;
    if count <= 0 {
        return Ok(None);
    }
    if r.u32()? != kind {
        return Err(invalid("unexpected key kind in zone transform"));
    }
    let [keys_per_second] = r.floats()?;
    if keys_per_second <= 0.0 {
        return Err(invalid("zone key rate must be positive"));
    }
    Ok(Some(Track {
        keys_per_second,
        keys: r.floats_array(count as usize)?,
    }))
}
