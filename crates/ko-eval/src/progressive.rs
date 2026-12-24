//! 51a §4.3 progressive stepping over stock indices in stock winding.

#[derive(Clone, Copy, Debug)]
pub struct Record {
    pub indices_delta: usize,
    pub vertices_delta: usize,
    pub positions_start: usize,
    pub positions_count: usize,
    pub collapse_target: u16,
    pub must_continue: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct LodEntry {
    pub distance: f32,
    pub vertices: i32,
}

/// Data as loaded by the stock reader, including its full lowest-detail index array.
pub struct Mesh<'a> {
    pub min_vertices: usize,
    pub min_indices: usize,
    pub indices: &'a [u16],
    pub records: &'a [Record],
    pub positions: &'a [usize],
    pub lod: &'a [LodEntry],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DistanceTarget {
    Everything,
    Count(i64),
    Unchanged,
}

impl Mesh<'_> {
    /// Select a vertex target according to 51a §4.3.
    pub fn distance_target(&self, distance: f32) -> DistanceTarget {
        let Some((first, rest)) = self.lod.split_first() else {
            return DistanceTarget::Everything;
        };
        if distance < first.distance {
            return DistanceTarget::Count(i64::from(first.vertices));
        }
        let last = rest.last().unwrap_or(first);
        if distance > last.distance {
            return DistanceTarget::Count(i64::from(last.vertices));
        }
        for (lower, upper) in self.lod.iter().zip(rest) {
            if distance < upper.distance {
                let delta = (i64::from(upper.vertices) - i64::from(lower.vertices)) as f32;
                // Compute the interval position in f32 before scaling the signed count difference.
                let position = (distance - lower.distance) / (upper.distance - lower.distance);
                let scaled_delta = position * delta;
                return DistanceTarget::Count(i64::from(lower.vertices) + scaled_delta as i64);
            }
        }
        DistanceTarget::Unchanged
    }
}

pub struct State<'a> {
    mesh: &'a Mesh<'a>,
    indices: Vec<u16>,
    active_vertices: usize,
    active_indices: usize,
    cursor: usize,
}

type Result<T> = std::result::Result<T, &'static str>;

impl<'a> State<'a> {
    pub fn lowest(mesh: &'a Mesh<'a>) -> Result<Self> {
        if mesh.min_indices > mesh.indices.len() {
            return Err("lowest detail exceeds the index array");
        }
        Ok(Self {
            mesh,
            indices: mesh.indices.to_vec(),
            active_vertices: mesh.min_vertices,
            active_indices: mesh.min_indices,
            cursor: 0,
        })
    }

    pub fn vertex_count(&self) -> usize {
        self.active_vertices
    }

    pub fn active_indices(&self) -> &[u16] {
        &self.indices[..self.active_indices]
    }

    pub fn refine(&mut self) -> Result<bool> {
        let Some(record) = self.mesh.records.get(self.cursor) else {
            return Ok(false);
        };
        let vertices = self
            .active_vertices
            .checked_add(record.vertices_delta)
            .ok_or("refinement overflows the vertex count")?;
        let indices = self
            .active_indices
            .checked_add(record.indices_delta)
            .filter(|&count| count <= self.indices.len())
            .ok_or("refinement exceeds the index array")?;
        if record.positions_count != 0 {
            let newest = vertices
                .checked_sub(1)
                .and_then(|vertex| u16::try_from(vertex).ok())
                .ok_or("new vertex does not fit the index array")?;
            self.rewrite(record, newest)?;
        }
        self.active_vertices = vertices;
        self.active_indices = indices;
        self.cursor += 1;
        Ok(true)
    }

    pub fn coarsen(&mut self) -> Result<bool> {
        let Some(previous) = self.cursor.checked_sub(1) else {
            return Ok(false);
        };
        let record = &self.mesh.records[previous];
        let indices = self
            .active_indices
            .checked_sub(record.indices_delta)
            .ok_or("coarsening underflows the index count")?;
        let vertices = self
            .active_vertices
            .checked_sub(record.vertices_delta)
            .ok_or("coarsening underflows the vertex count")?;
        self.rewrite(record, record.collapse_target)?;
        self.active_indices = indices;
        self.active_vertices = vertices;
        self.cursor = previous;
        Ok(true)
    }

    fn rewrite(&mut self, record: &Record, value: u16) -> Result<()> {
        let end = record
            .positions_start
            .checked_add(record.positions_count)
            .ok_or("rewrite range overflows")?;
        let positions = self
            .mesh
            .positions
            .get(record.positions_start..end)
            .ok_or("rewrite range exceeds the position list")?;
        if positions.iter().any(|&position| position >= self.indices.len()) {
            return Err("rewrite position exceeds the index array");
        }
        for &position in positions {
            self.indices[position] = value;
        }
        Ok(())
    }

    pub fn go_to(&mut self, target: i64) -> Result<()> {
        let target = i128::from(target);
        let active = |state: &Self| state.active_vertices as i128;
        if active(self) == target {
            return Ok(());
        }
        if target > active(self) {
            while active(self) < target {
                let Some(next) = self.mesh.records.get(self.cursor) else {
                    break;
                };
                if target - active(self) < next.vertices_delta as i128 {
                    break;
                }
                self.refine()?;
            }
        } else {
            while active(self) > target && self.coarsen()? {}
        }
        while self
            .mesh
            .records
            .get(self.cursor)
            .is_some_and(|next| next.must_continue)
        {
            self.refine()?;
        }
        Ok(())
    }

    pub fn set_distance(&mut self, distance: f32) -> Result<()> {
        match self.mesh.distance_target(distance) {
            DistanceTarget::Everything => while self.refine()? {},
            DistanceTarget::Count(target) => return self.go_to(target),
            DistanceTarget::Unchanged => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(
        vertices_delta: usize,
        indices_delta: usize,
        positions: [usize; 2],
        must_continue: bool,
    ) -> Record {
        let [positions_start, positions_count] = positions;
        Record {
            indices_delta,
            vertices_delta,
            positions_start,
            positions_count,
            collapse_target: 0,
            must_continue,
        }
    }

    fn mesh<'a>(
        indices: &'a [u16],
        records: &'a [Record],
        positions: &'a [usize],
        lod: &'a [LodEntry],
    ) -> Mesh<'a> {
        Mesh {
            min_vertices: 0,
            min_indices: 0,
            indices,
            records,
            positions,
            lod,
        }
    }

    const LOD: [LodEntry; 2] = [
        LodEntry {
            distance: 10.0,
            vertices: 100,
        },
        LodEntry {
            distance: 20.0,
            vertices: 50,
        },
    ];

    #[test]
    fn a_distance_picks_a_vertex_target() {
        let empty = mesh(&[], &[], &[], &[]);
        assert_eq!(empty.distance_target(5.0), DistanceTarget::Everything);
        let two = mesh(&[], &[], &[], &LOD);
        for (distance, target) in [
            (0.0, DistanceTarget::Count(100)),
            (10.0, DistanceTarget::Count(100)),
            // 100 + trunc(-50 × 2.5 / 10) = 100 - 12.
            (12.5, DistanceTarget::Count(88)),
            (15.0, DistanceTarget::Count(75)),
            (20.0, DistanceTarget::Unchanged),
            (25.0, DistanceTarget::Count(50)),
        ] {
            assert_eq!(two.distance_target(distance), target, "{distance}");
        }
        let one = mesh(&[], &[], &[], &LOD[..1]);
        assert_eq!(one.distance_target(5.0), DistanceTarget::Count(100));
        assert_eq!(one.distance_target(10.0), DistanceTarget::Unchanged);
        assert_eq!(one.distance_target(11.0), DistanceTarget::Count(100));
    }

    #[test]
    fn the_lowest_detail_must_fit_the_index_array() {
        let indices = [0, 0, 0];
        let mut fits = mesh(&indices, &[], &[], &[]);
        fits.min_indices = 3;
        assert_eq!(
            State::lowest(&fits).map(|state| state.active_indices().len()),
            Ok(3)
        );
        fits.min_indices = 4;
        assert!(State::lowest(&fits).is_err());
    }

    /// A refinement points its positions at the newest vertex, V − 1; coarsening points them back.
    #[test]
    fn refining_and_coarsening_rewrite_the_listed_positions() {
        let indices = [0; 6];
        let records = [record(2, 3, [0, 2], false), record(1, 0, [2, 0], false)];
        let positions = [4, 5];
        let lowest = Mesh {
            min_vertices: 1,
            min_indices: 3,
            ..mesh(&indices, &records, &positions, &[])
        };
        let mut state = State::lowest(&lowest).unwrap();
        assert_eq!(
            (state.vertex_count(), state.active_indices()),
            (1, &[0, 0, 0][..])
        );
        assert_eq!(state.refine(), Ok(true));
        assert_eq!(
            (state.vertex_count(), state.active_indices()),
            (3, &[0, 0, 0, 0, 2, 2][..])
        );
        assert_eq!(state.refine(), Ok(true));
        assert_eq!(
            (state.vertex_count(), state.active_indices()),
            (4, &[0, 0, 0, 0, 2, 2][..])
        );
        assert_eq!(state.refine(), Ok(false));
        assert_eq!(state.coarsen(), Ok(true));
        assert_eq!(state.coarsen(), Ok(true));
        assert_eq!(
            (state.vertex_count(), state.active_indices()),
            (1, &[0, 0, 0][..])
        );
        assert_eq!(state.indices, [0; 6]);
        assert_eq!(state.coarsen(), Ok(false));
        // A position past the index array is refused.
        let outside = [4, 6];
        let bad = Mesh {
            min_vertices: 1,
            min_indices: 3,
            ..mesh(&indices, &records, &outside, &[])
        };
        assert!(State::lowest(&bad).unwrap().refine().is_err());
    }

    /// 51a 4.3: never overshoot when refining, stop at the target when coarsening, then follow must_continue.
    #[test]
    fn going_to_a_vertex_count() {
        let indices = [0; 9];
        let records = [
            record(2, 3, [0, 0], false),
            record(2, 3, [0, 0], false),
            record(1, 3, [0, 0], false),
        ];
        let plain = mesh(&indices, &records, &[], &[]);
        let mut state = State::lowest(&plain).unwrap();
        state.go_to(1).unwrap();
        assert_eq!(state.vertex_count(), 0);
        state.go_to(3).unwrap();
        assert_eq!(state.vertex_count(), 2);
        state.go_to(9).unwrap();
        assert_eq!(state.vertex_count(), 5);
        state.go_to(4).unwrap();
        assert_eq!((state.vertex_count(), state.cursor), (4, 2));
        state.go_to(-3).unwrap();
        assert_eq!(state.vertex_count(), 0);

        // A record that adds no vertices is not taken once the target is reached.
        let flat = [record(2, 3, [0, 0], false), record(0, 3, [0, 0], false)];
        let flat_mesh = mesh(&indices, &flat, &[], &[]);
        let mut state = State::lowest(&flat_mesh).unwrap();
        state.go_to(2).unwrap();
        assert_eq!((state.vertex_count(), state.active_indices().len()), (2, 3));

        // must_continue carries the refinement on, after a refinement or a coarsening.
        let chained = [
            record(2, 3, [0, 0], false),
            record(1, 3, [0, 0], true),
            record(1, 3, [0, 0], false),
        ];
        let chained_mesh = mesh(&indices, &chained, &[], &[]);
        let mut state = State::lowest(&chained_mesh).unwrap();
        state.go_to(2).unwrap();
        assert_eq!(state.vertex_count(), 3);
        state.go_to(4).unwrap();
        state.go_to(2).unwrap();
        assert_eq!(state.vertex_count(), 3);
    }

    #[test]
    fn a_distance_sets_the_detail() {
        let indices = [0; 9];
        let records = [record(50, 3, [0, 0], false), record(50, 3, [0, 0], false)];
        let lod = [
            LodEntry {
                distance: 10.0,
                vertices: 100,
            },
            LodEntry {
                distance: 20.0,
                vertices: 0,
            },
        ];
        let near = mesh(&indices, &records, &[], &lod);
        let mut state = State::lowest(&near).unwrap();
        state.set_distance(5.0).unwrap();
        assert_eq!(state.vertex_count(), 100);
        state.set_distance(15.0).unwrap();
        assert_eq!(state.vertex_count(), 50);
        state.set_distance(20.0).unwrap();
        assert_eq!(state.vertex_count(), 50);
        let everything = mesh(&indices, &records, &[], &[]);
        let mut state = State::lowest(&everything).unwrap();
        state.set_distance(1e9).unwrap();
        assert_eq!(state.vertex_count(), 100);
    }
}
