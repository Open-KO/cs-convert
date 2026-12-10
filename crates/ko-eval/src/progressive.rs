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
