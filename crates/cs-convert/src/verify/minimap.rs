//! MAP-223: the minimap picture's texel under terrain points, by HUD-151 and by the stock rule of 51j §11.2.

use std::collections::BTreeMap;

use cs_formats::{
    texture,
    zone::{Header, Zone},
};
use ko_eval::{minimap as reference, terrain::CELL_SIZE};
use ko_formats::{
    textures::dxt,
    zones::{ZonesTable, read_bytes},
};
use serde::Deserialize;

use super::{Package, Verification};
use crate::{index::ClientIndex, plugin::FormatResult, sky::ZONES_TABLE, terrain};

pub(super) const CONVERTED_TABLE: &str = "tables/zones.toml";
const SAMPLES: u32 = 100;
const KEY: &str = "MAP-223 minimap sample points";

#[derive(Deserialize)]
struct Rows {
    row: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    id: u32,
    zone: String,
    minimap: Option<String>,
}

/// Every converted zone row with a minimap picture, against its stock row's terrain and picture.
pub(super) fn check(index: &ClientIndex, package: &Package, result: &mut Verification) {
    let outcome = (|| -> FormatResult<Option<usize>> {
        let rows: Rows = toml::from_slice(&package.read_id(CONVERTED_TABLE)?)?;
        let stock = ZonesTable::from_slice(&read_bytes(index.open(ZONES_TABLE)?)?)?;
        let mut points = None;
        let mut widths = BTreeMap::new();
        for row in &rows.row {
            let Some(minimap) = &row.minimap else { continue };
            let stock = stock
                .rows
                .iter()
                .find(|stock| stock.full_zone_id == row.id)
                .ok_or_else(|| format!("zone {}: no stock row", row.id))?;
            let terrain = index
                .lookup(&stock.terrain_file)
                .ok_or_else(|| format!("zone {}: stock terrain missing", row.id))?
                .key();
            let width = match widths.get(terrain) {
                Some(&width) => width,
                None => {
                    let samples = terrain::read_stock(index.open(terrain)?)?
                        .data
                        .ok_or_else(|| format!("zone {}: stock terrain unavailable", row.id))?
                        .samples_per_side;
                    // 51c: samples are 4 m apart, so the terrain is a square of (samples − 1) × 4 metres.
                    let width = samples.saturating_sub(1) as f32 * CELL_SIZE;
                    widths.insert(terrain, width);
                    width
                }
            };
            let file = index.open(stock.minimap_file.trim_end_matches(' '))?;
            let len = file.metadata()?.len();
            let stock_picture = dxt::read(file, len)?
                .levels
                .first()
                .map(|level| [level.layout.width, level.layout.height])
                .ok_or_else(|| format!("zone {}: stock minimap picture is empty", row.id))?;
            let picture = package.read_id(minimap)?;
            let picture = texture::read(&picture)?.info();
            let zone = Zone::from_slice(&package.read_id(&row.zone)?)?;
            let count = check_zone(
                width,
                stock_picture,
                &zone.header,
                [picture.width, picture.height],
            )
            .map_err(|reason| format!("zone {}: {reason}", row.id))?;
            *points.get_or_insert(0) += count;
        }
        Ok(points)
    })();
    match outcome {
        // A conversion without minimap pictures has nothing to check.
        Ok(None) => {}
        Ok(Some(points)) => result.record(KEY, Ok(points)),
        Err(error) => result.record(KEY, Err(error)),
    }
}

/// HUD-151: the picture covers the rectangle `map_min`–`map_max` with x to the right and z downward.
fn texel(header: &Header, picture: [u32; 2], point: [f64; 2]) -> Option<[u32; 2]> {
    let mut texel = [0; 2];
    for axis in 0..2 {
        let [min, max] = [header.map_min[axis], header.map_max[axis]].map(f64::from);
        let t = (point[axis] - min) / (max - min);
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        let size = picture[axis];
        texel[axis] = ((t * f64::from(size)) as u32).min(size.saturating_sub(1));
    }
    Some(texel)
}

/// MAP-223 for one zone: 100 points of the stock terrain of `terrain_width` metres. The stock rule (51j §11.2)
/// picks a texel of the stock picture for each; HUD-151 must pick the same texel of the converted picture for
/// the mirrored point (MAP-010). Returns the number of points compared.
pub(crate) fn check_zone(
    terrain_width: f32,
    stock_picture: [u32; 2],
    header: &Header,
    picture: [u32; 2],
) -> Result<usize, &'static str> {
    if picture != stock_picture {
        return Err("MAP-223 converted minimap picture size differs from the stock picture");
    }
    // A fixed seed; the half step keeps every point off the texel edges of a picture of any size.
    let mut seed = 0x51ed_270b_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(seed >> 8) + 0.5) / 16_777_216.0 * f64::from(terrain_width)
    };
    for _ in 0..SAMPLES {
        let [x, z] = [next(), next()];
        let expected = reference::texel(f64::from(terrain_width), stock_picture, [x, z])
            .ok_or("MAP-223 invalid sample")?;
        // MAP-010: the converted point is the stock point with z negated.
        if texel(header, picture, [x, -z]) != Some(expected) {
            return Err("MAP-223 minimap texel differs from the stock rule of 51j §11.2");
        }
    }
    Ok(SAMPLES as usize)
}
