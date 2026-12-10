//! The minimap picture (51j §11.2).

/// The texel (column, row) of a `picture` of that many texels under the stock point (x, z). The picture covers
/// the whole terrain, a square of `terrain_width` metres, and is drawn north-up: +x is right and +z is up.
/// `None` when the point is off the terrain.
pub fn texel(terrain_width: f64, picture: [u32; 2], [x, z]: [f64; 2]) -> Option<[u32; 2]> {
    let [u, v] = [x / terrain_width, 1.0 - z / terrain_width];
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return None;
    }
    let [columns, rows] = picture;
    let index = |t: f64, size: u32| ((t * f64::from(size)) as u32).min(size.saturating_sub(1));
    Some([index(u, columns), index(v, rows)])
}

#[cfg(test)]
mod tests {
    use super::texel;

    #[test]
    fn minimap_51j_11_2_picture_covers_the_terrain_north_up() {
        // The south-west corner of the terrain is the picture's bottom-left texel.
        assert_eq!(texel(4096.0, [256, 128], [0.0, 0.0]), Some([0, 127]));
        assert_eq!(texel(4096.0, [256, 128], [4096.0, 4096.0]), Some([255, 0]));
        assert_eq!(texel(4096.0, [256, 128], [1024.0, 3072.0]), Some([64, 32]));
        assert_eq!(texel(4096.0, [256, 128], [1023.9, 3072.1]), Some([63, 31]));
        assert_eq!(texel(4096.0, [256, 128], [-0.1, 8.0]), None);
        assert_eq!(texel(4096.0, [256, 128], [8.0, 4096.1]), None);
    }
}
