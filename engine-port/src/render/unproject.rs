//! From the picture back to the map. Port of `UnprojectCoords2D` and `UnprojectCoords3D`.

use super::camera::GameCamera;
use super::math::mat4_mul_vec4;
use super::sample_buffer::SampleBuffer;
use crate::asset_loader::constants::HEIGHT_CELLS;

impl SampleBuffer {
    /// The highest of the four samples of a cell. `None` outside the picture.
    pub fn height_at_cell(&self, cell: [i32; 2]) -> Option<f32> {
        let [x, y] = cell.map(|v| usize::try_from(v).ok());
        let [width, height] = [self.width, self.height].map(|v| v as usize);
        let (x, y) = (2 + 2 * x?, 2 + 2 * y?);
        if x + 2 >= width || y + 2 >= height {
            return None;
        }
        let samples = [[x, y], [x + 1, y], [x, y + 1], [x + 1, y + 1]];
        let heights = samples.map(|[x, y]| self.samples[y * width + x].height);
        heights.into_iter().reduce(f32::max)
    }
}

impl GameCamera {
    /// Where something is that the picture shows in a cell at a raw height, as
    /// [`SampleBuffer::height_at_cell`] tells it.
    pub fn unproject_seen(&self, cell: [i32; 2], height: f32) -> Option<[f32; 3]> {
        if self.perspective {
            return self.unproject_cell(cell, (height + 0.5).floor());
        }
        Some(self.unproject_flat(cell.map(|v| (2 * v + 2) as f64), height))
    }

    /// The point of a raw height on the line that a cell shows. A perspective camera may have
    /// it behind itself. `None` if the line never comes to other heights.
    pub fn unproject_cell(&self, cell: [i32; 2], height: f32) -> Option<[f32; 3]> {
        if !self.perspective {
            return Some(self.unproject_flat(cell.map(|v| (2 * v + 1) as f64), height));
        }
        // `project_point` for a known sample: two linear equations for x and y.
        let [dir, eye] = [self.view_dir, self.view_pos].map(|v| v.map(f64::from));
        let eye_distance = eye[0] * dir[0] + eye[1] * dir[1];
        let row = |i: usize| {
            let middle = self.view_ofs[i] as f64;
            let aside = (2 * cell[i] + 2) as f64 - middle;
            let z = [0.0, self.mul[5]][i] * height as f64;
            [
                self.mul[i] - aside * dir[0],
                self.mul[2 + i] - aside * dir[1],
                middle - aside * eye_distance - z - self.add[i],
            ]
        };
        let [a, b] = [row(0), row(1)];
        let determinant = a[0] * b[1] - a[1] * b[0];
        if determinant <= 0.0 {
            return None;
        }
        let x = (a[2] * b[1] - a[1] * b[2]) / determinant;
        let y = (a[0] * b[2] - a[2] * b[0]) / determinant;
        Some(in_map([x, y, height as f64]))
    }

    fn unproject_flat(&self, [x, y]: [f64; 2], height: f32) -> [f32; 3] {
        let [x, y, z, _] = mat4_mul_vec4(&self.inv_tm, [x, y, height as f64, 1.0]);
        in_map([x, y, z])
    }
}

fn in_map([x, y, z]: [f64; 3]) -> [f32; 3] {
    let cells = HEIGHT_CELLS as f64;
    [x / cells, y / cells, z].map(|v| v as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unprojected_cells_are_projected_back() {
        for (perspective, yaw) in [(false, 45.0), (false, 200.0), (true, 45.0), (true, 200.0)] {
            let mut camera = GameCamera {
                pos: [100.0, -20.0, 300.0],
                yaw,
                perspective,
                ..Default::default()
            };
            camera.update(164.0, 124.0);
            for cell in [[0, 0], [40, 30], [79, 59]] {
                let point = camera.unproject_cell(cell, 250.0).expect("in front");
                let back = camera.project_to_cell(point).expect("in front");
                // As in C++, the flat picture is one sample, half a cell, beside it.
                let aside = if perspective { 0 } else { 1 };
                assert!(
                    (0..2).all(|i| (back[i] - cell[i]).abs() <= aside),
                    "{perspective} {yaw}: {cell:?} became {back:?}"
                );
            }
        }
    }
}
