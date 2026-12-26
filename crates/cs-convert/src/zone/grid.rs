use std::collections::BTreeMap;

use cs_formats::zone::{Arrival, CellType, Face, Grid, GridLists, Header, Zone};
use ko_formats::{
    coordinates,
    zones::{self, ExtraCollision, MainCell, SubCells},
};

use crate::plugin::FormatResult;

pub(super) struct PlacementGrid {
    pub zone: Zone,
    pub homes: Vec<Option<[u16; 2]>>,
    pub added_faces: usize,
    /// 51d §3.5 (Q-2303): the cells of type 4, a 26xx client's, converted as ordinary cells.
    pub fourth_type_cells: usize,
}

pub(super) fn convert(
    placement: &zones::Grid<MainCell>,
    extra: Option<&ExtraCollision>,
    terrain: String,
    terrain_extent: f32,
) -> FormatResult<PlacementGrid> {
    let [width, length] = placement.size.map(|size| {
        if size > 0.0 && size <= 4096.0 {
            size
        } else {
            terrain_extent
        }
    });
    let [columns, rows] = [width, length].map(|size| (size / 16.0).ceil() as usize);
    let extra_grid = extra.and_then(|extra| extra.grid.as_ref());
    let ordinary = extra.and_then(|extra| extra.ordinary_face_count).unwrap_or(0);
    let mut faces = Faces::new(&placement.vertices, ordinary);
    let mut extra_faces = extra_grid.map(|grid| Faces::new(&grid.vertices, 0));
    let mut types = Vec::with_capacity(columns * rows);
    let mut lists = Vec::new();
    let mut extra_lists = Vec::new();
    let mut homes: Vec<Option<[u16; 2]>> = Vec::new();
    let mut fourth_type_cells = 0;

    for z in 0..rows {
        for x in 0..columns {
            let stock_z = rows - 1 - z;
            let cell = cell(placement, x, stock_z);
            let extra_cell = extra_grid.and_then(|grid| self::cell(grid, x, stock_z));
            let kind = extra_cell
                .map(|cell| cell.cell_type)
                .filter(|&kind| kind != 0)
                .or_else(|| cell.map(|cell| cell.cell_type))
                .unwrap_or(0);
            let kind = match kind {
                0 => CellType::Absent,
                1 | 3 => CellType::Normal,
                4 => {
                    fourth_type_cells += 1;
                    CellType::Normal
                }
                2 => CellType::NoCamera,
                _ => return Err("unknown main cell type".into()),
            };
            types.push(kind);
            if kind == CellType::Absent {
                continue;
            }
            if let Some(cell) = cell {
                for &object in &cell.objects {
                    let object = usize::from(object);
                    if homes.len() <= object {
                        homes.resize(object + 1, None);
                    }
                    let home = [x as u16, z as u16];
                    if homes[object].replace(home).is_some() {
                        return Err("placed object has multiple home cells".into());
                    }
                }
            }
            faces.push_lists(cell.map(|cell| &cell.faces), &mut lists)?;
            if let Some(faces) = &mut extra_faces {
                faces.push_lists(extra_cell.and_then(|cell| cell.faces.as_ref()), &mut extra_lists)?;
            }
        }
    }

    let header = Header {
        grid_origin: [0.0, -16.0 * rows as f32],
        sub_cell_size: 4.0,
        sub_cells_per_cell: 4,
        cells_x: columns.try_into()?,
        cells_z: rows.try_into()?,
        map_min: [0.0, -length],
        map_max: [width, 0.0],
        ray_top: 5000.0,
        terrain,
    };
    let added = faces.added.len() + extra_faces.as_ref().map_or(0, |faces| faces.added.len());
    let arrival = if let Some(faces) = extra_faces {
        Some(Arrival {
            faces: faces.faces,
            lists: GridLists::from_lists(&types, 4, extra_lists)?,
        })
    } else {
        None
    };
    let zone = Zone {
        header,
        shapes: Vec::new(),
        objects: Vec::new(),
        object_effects: Vec::new(),
        grid: Grid {
            lists: GridLists::from_lists(&types, 4, lists)?,
            cell_types: types,
        },
        faces: faces.faces,
        arrival,
        areas: Vec::new(),
        sound_sets: Vec::new(),
        sound_areas: Vec::new(),
        lights: Vec::new(),
        flags: Vec::new(),
        birds: Vec::new(),
    };
    Ok(PlacementGrid {
        zone,
        homes,
        added_faces: added,
        fourth_type_cells,
    })
}

fn cell<C>(grid: &zones::Grid<C>, x: usize, z: usize) -> Option<&C> {
    if x >= grid.columns || z >= grid.rows {
        return None;
    }
    grid.cells.get(z * grid.columns + x)?.as_deref()
}

struct Faces<'a> {
    vertices: &'a [[f32; 3]],
    ordinary: usize,
    faces: Vec<Face>,
    added: BTreeMap<[u32; 3], u32>,
}

impl<'a> Faces<'a> {
    fn new(vertices: &'a [[f32; 3]], ordinary: usize) -> Self {
        let faces = vertices
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .map(|(index, &triangle)| Face {
                vertices: mirror(triangle),
                wall: ordinary > 0 && index >= ordinary,
                arrival: ordinary > 0 && index <= ordinary,
            })
            .collect();
        Self {
            vertices,
            ordinary,
            faces,
            added: BTreeMap::new(),
        }
    }

    fn push_lists(&mut self, source: Option<&SubCells>, dest: &mut Vec<Vec<u32>>) -> FormatResult<()> {
        for local in 0..16 {
            let stock_local = (3 - local / 4) * 4 + local % 4;
            let list = source
                .map(|cells| {
                    cells[stock_local]
                        .iter()
                        .map(|&triple| self.index(triple))
                        .collect()
                })
                .transpose()?
                .unwrap_or_default();
            dest.push(list);
        }
        Ok(())
    }

    fn index(&mut self, triple: [u32; 3]) -> FormatResult<u32> {
        let [a, b, c] = triple;
        if a.is_multiple_of(3) && b == a + 1 && c == a + 2 {
            return Ok(a / 3);
        }
        if let Some(&index) = self.added.get(&triple) {
            return Ok(index);
        }
        let vertex = |i| {
            self.vertices
                .get(i as usize)
                .copied()
                .ok_or("face vertex out of range")
        };
        let index = self.faces.len().try_into()?;
        self.faces.push(Face {
            vertices: mirror([vertex(a)?, vertex(b)?, vertex(c)?]),
            wall: self.ordinary > 0 && triple.iter().all(|&i| i as usize >= self.ordinary * 3),
            arrival: self.ordinary > 0 && triple.iter().any(|&i| i as usize <= self.ordinary * 3),
        });
        self.added.insert(triple, index);
        Ok(index)
    }
}

fn mirror(triangle: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    coordinates::triangle(triangle.map(coordinates::point))
}

#[cfg(test)]
mod tests {
    use cs_formats::texture;
    use ko_formats::{textures::dxt, zones::ObjectPlacement};

    use super::*;
    use crate::{asset::Target, verify::minimap::check_zone};

    /// A placement file (51d §3) of `size` metres with no cells, faces or objects, read by the stock reader,
    /// converted over a terrain of `terrain` metres and read back by the pinned zone format.
    fn header(size: [f32; 2], terrain: f32) -> Header {
        let mut bytes = Vec::new();
        bytes.extend([0_i32; 2].into_iter().flat_map(i32::to_le_bytes));
        bytes.extend(size.into_iter().flat_map(f32::to_le_bytes));
        let cells = size.map(|extent| (extent / 16.0).ceil() as usize);
        bytes.extend(std::iter::repeat_n(0_i32.to_le_bytes(), 3 + cells[0] * cells[1]).flatten());
        let placement = ObjectPlacement::from_slice(&bytes).unwrap();
        let terrain_id = Target::Terrain.asset_id("zones/sample.gtd").unwrap();
        let converted = convert(
            placement.grid.as_ref().unwrap(),
            None,
            terrain_id.to_string(),
            terrain,
        )
        .unwrap();
        Zone::from_slice(&converted.zone.to_bytes().unwrap())
            .unwrap()
            .header
    }

    /// The sizes of a stock A8R8G8B8 picture (51a §1) and of the texture the converter writes for it.
    fn pictures(width: u32, height: u32) -> [[u32; 2]; 2] {
        let mut bytes = Vec::new();
        bytes.extend(7_i32.to_le_bytes());
        bytes.extend(b"minimap");
        bytes.extend(b"NTF\x03");
        bytes.extend([width, height, 21, 0].into_iter().flat_map(u32::to_le_bytes));
        bytes.extend(std::iter::repeat_n(0x40_u8, (width * height * 4) as usize));
        let record = dxt::read(bytes.as_slice(), bytes.len() as u64).unwrap();
        let layout = record.levels[0].layout;
        let id = Target::Texture.asset_id("zones/minimap.dxt").unwrap();
        let asset = crate::texture::convert_dxt(id, "zones/minimap.dxt", &record).unwrap();
        let converted = texture::read(&asset.bytes).unwrap().info();
        [[layout.width, layout.height], [converted.width, converted.height]]
    }

    #[test]
    fn map_223_minimap_texels_match_the_stock_rule_at_100_points() {
        let [stock, converted] = pictures(64, 32);
        let zone = header([1024.0, 1024.0], 1024.0);
        assert_eq!(zone.map_min, [0.0, -1024.0]);
        assert_eq!(check_zone(1024.0, stock, &zone, converted), Ok(100));
        // A stored size outside the range falls back to the terrain's extent (MAP-134).
        assert_eq!(
            check_zone(1024.0, stock, &header([0.0, 0.0], 1024.0), converted),
            Ok(100)
        );

        // The stock picture covers the terrain's width (51j §11.2), whatever size the placement stores.
        let narrow = header([512.0, 1024.0], 1024.0);
        assert_eq!(
            check_zone(1024.0, stock, &narrow, converted),
            Err("MAP-223 minimap texel differs from the stock rule of 51j §11.2")
        );
        // A rectangle that is not mirrored (MAP-010) puts north at the bottom.
        let mut unmirrored = zone.clone();
        unmirrored.map_min = [0.0, 0.0];
        unmirrored.map_max = [1024.0, 1024.0];
        assert_eq!(
            check_zone(1024.0, stock, &unmirrored, converted),
            Err("MAP-223 minimap texel differs from the stock rule of 51j §11.2")
        );
        let [_, other] = pictures(32, 32);
        assert_eq!(
            check_zone(1024.0, stock, &zone, other),
            Err("MAP-223 converted minimap picture size differs from the stock picture")
        );
    }
}
