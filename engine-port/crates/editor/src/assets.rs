//! The meshes and sprites that maps name, as far as the editor needs to know them: their
//! size and where a ray hits them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use asciicker_sim::a3d::SPRITE_FOLDERS;
use flate2::read::GzDecoder;

use crate::math::{HEIGHT_SCALE, Matrix, Ray, dot, next_revision, transform};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub color: [u8; 3],
    /// From 128 on things can go through the faces of this vertex.
    pub alpha: u8,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub faces: Vec<[usize; 3]>,
}

impl Mesh {
    /// Read a text PLY file, port of `Mesh::Update`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines().map(str::trim_end).filter(|line| {
            let is_comment = line.strip_prefix("comment");
            !line.is_empty()
                && !is_comment.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
        });
        if lines.next()? != "ply" || lines.next()? != "format ascii 1.0" {
            return None;
        }
        let (mut vertex_count, mut face_count) = (0, 0);
        let mut properties = Vec::new();
        loop {
            let words: Vec<&str> = lines.next()?.split_whitespace().collect();
            match words[..] {
                ["element", "vertex", count] => vertex_count = count.parse().ok()?,
                ["element", "face", count] => face_count = count.parse().ok()?,
                ["property", "list", ..] if face_count > 0 => {}
                ["property", _, name] if face_count == 0 => properties.push(name),
                ["end_header"] => break,
                _ => return None,
            }
        }
        let mut mesh = Self::default();
        for line in lines.by_ref().take(vertex_count) {
            let mut vertex = Vertex {
                pos: [0.0; 3],
                color: [255; 3],
                alpha: 255,
            };
            for (word, property) in line.split_whitespace().zip(&properties) {
                let byte = || word.parse::<f64>().map_or(0, |v| v as u8);
                match *property {
                    "x" => vertex.pos[0] = word.parse().ok()?,
                    "y" => vertex.pos[1] = word.parse().ok()?,
                    "z" => vertex.pos[2] = word.parse().ok()?,
                    "red" | "diffuse_red" => vertex.color[0] = byte(),
                    "green" | "diffuse_green" => vertex.color[1] = byte(),
                    "blue" | "diffuse_blue" => vertex.color[2] = byte(),
                    "alpha" => vertex.alpha = byte(),
                    _ => {}
                }
            }
            mesh.vertices.push(vertex);
        }
        for line in lines.take(face_count) {
            let mut numbers = line
                .split_whitespace()
                .map_while(|word| word.parse::<i64>().ok());
            let count = numbers.next()?.unsigned_abs() as usize;
            let corners: Vec<usize> = numbers.take(count).map(|i| i as usize).collect();
            let is_known = corners.iter().all(|&i| i < mesh.vertices.len());
            if !(2..=4).contains(&count) || corners.len() != count || !is_known {
                return None;
            }
            for i in 2..count {
                mesh.faces.push([corners[0], corners[i - 1], corners[i]]);
            }
        }
        (!mesh.vertices.is_empty()).then_some(mesh)
    }

    pub fn triangles(&self, solid_only: bool) -> impl Iterator<Item = [&Vertex; 3]> {
        let triangles = self
            .faces
            .iter()
            .map(|face| face.map(|i| &self.vertices[i]));
        triangles
            .filter(move |corners| !solid_only || corners.iter().all(|vertex| vertex.alpha < 128))
    }

    /// Shorten the ray to its nearest hit. Returns whether there is one.
    pub fn hit(&self, tm: &Matrix, ray: &mut Ray, solid_only: bool) -> bool {
        let mut hit = false;
        for corners in self.triangles(solid_only) {
            if let Some([u, v]) = ray.triangle(corners.map(|vertex| transform(tm, vertex.pos))) {
                let weights = [1.0 - u - v, u, v];
                ray.color = std::array::from_fn(|i| {
                    let parts = corners.iter().zip(weights);
                    parts.map(|(c, w)| f64::from(c.color[i]) * w).sum::<f64>() as u8
                });
                hit = true;
            }
        }
        hit
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sprite {
    /// Length of each animation in frames.
    pub anims: Vec<usize>,
    pub angles: usize,
    /// 2 if it has pictures of its reflection as well.
    pub projections: usize,
    /// Size of a frame in cells.
    pub size: [usize; 2],
    /// Anchor of the frames: x and y in half cells from the lower left, and a height.
    pub anchor: [i32; 3],
    /// By angle and frame, from the lower left cell: the height above the ground of those
    /// that are not transparent.
    frames: Vec<Vec<Option<u8>>>,
}

impl Sprite {
    /// Read an XP file, port of the first half of `LoadSpriteLayer`.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        const CELL: usize = 10;
        const MAGENTA: [u8; 3] = [255, 0, 255];
        let mut data = Vec::new();
        GzDecoder::new(bytes).read_to_end(&mut data).ok()?;
        let number = |at: usize| {
            let bytes = data.get(at..at + 4)?.try_into().ok()?;
            usize::try_from(i32::from_le_bytes(bytes)).ok()
        };
        let (layers, width, height) = (number(4)?, number(8)?, number(12)?);
        let layer_size = width.checked_mul(height)?.checked_mul(CELL)?;
        if layers < 3 || layer_size == 0 || data.len() < 8 + layers * (layer_size + 8) {
            return None;
        }
        let cell = |layer: usize, x: usize, y: usize| -> &[u8] {
            let at = 16 + layer * (layer_size + 8) + (x * height + y) * CELL;
            &data[at..at + CELL]
        };
        let digit = |x: usize, y: usize| {
            let glyph = (x < width && y < height).then(|| cell(0, x, y)[0])?;
            char::from(glyph).to_digit(36)
        };
        let angles = digit(0, 0).filter(|&n| n > 0);
        let projections = 1 + usize::from(angles.is_some());
        let angles = angles.unwrap_or(1) as usize;
        let mut anims: Vec<usize> = (1..=16)
            .map_while(|x| digit(x, 0).filter(|&len| len > 0))
            .map(|len| len as usize)
            .collect();
        if anims.is_empty() {
            anims.push(1);
        }
        let columns: usize = anims.iter().sum();
        if width % (columns * projections) != 0 || height % angles != 0 {
            return None;
        }
        let size = [width / (columns * projections), height / angles];
        let foot = digit(0, 1).filter(|&y| y as usize <= 2 * size[1]);
        let anchor = [
            size[0] as i32,
            foot.unwrap_or(0) as i32,
            -(digit(0, 2).unwrap_or(0) as i32),
        ];
        let visible = |x: usize, y: usize| {
            let key = &cell(0, x, y)[7..10];
            let mut top = (2..layers).rev().map(|layer| cell(layer, x, y));
            // The highest layer that is not empty there.
            let top = top.find(|cell| cell[7..10] != MAGENTA)?;
            let (glyph, fg, bg) = (top[0], &top[4..7], &top[7..10]);
            let is_solid = bg != key && glyph != 219 || fg != key && glyph != 0 && glyph != 32;
            let height = match cell(1, x, y)[0] {
                digit @ b'0'..=b'9' => digit - b'0',
                letter @ b'A'..=b'Z' => letter - b'A' + 10,
                _ => 0xFF,
            };
            is_solid.then_some(height)
        };
        let frames = (0..angles * columns).map(|i| {
            let (left, top) = (i % columns * size[0], i / columns * size[1]);
            let rows = (0..size[1]).rev();
            rows.flat_map(|y| (0..size[0]).map(move |x| visible(left + x, top + y)))
                .collect()
        });
        Some(Self {
            frames: frames.collect(),
            anims,
            angles,
            projections,
            size,
            anchor,
        })
    }

    /// Around the place where it stands, with raw heights.
    pub fn bbox(&self) -> [f32; 6] {
        const ZOOM: f32 = 2.0 / 3.0;
        let cos30 = 30f64.to_radians().cos() as f32;
        let half = self.size[0] as f32 * 0.5 * ZOOM;
        let z = self.size[1] as f32 / cos30 * HEIGHT_SCALE as f32;
        let dz = self.anchor[1] as f32 * 0.5 / cos30 * HEIGHT_SCALE as f32;
        [-half, half, -half, half, -dz * ZOOM, (z - dz) * ZOOM]
    }

    /// Port of `HitSprite`: the sprite is a picture that faces the ray.
    pub fn hit(&self, pos: [f32; 3], yaw: f32, anim: i32, frame: i32, ray: &mut Ray) -> bool {
        let pos = pos.map(f64::from);
        let normal = [-ray.dir[0], -ray.dir[1], 0.0];
        let slope = dot(ray.dir, normal);
        if slope.abs() < 0.001 {
            return false;
        }
        let t = (dot(pos, normal) - dot(ray.origin, normal)) / slope;
        if ray.positive_only && t < 0.0 || t > ray.reach {
            return false;
        }
        let point = ray.at(t);

        let view = ray.dir[1].atan2(ray.dir[0]).to_degrees() - 90.0;
        let anim = usize::try_from(anim)
            .ok()
            .filter(|&anim| anim < self.anims.len());
        let anim = anim.unwrap_or(0);
        let frame = frame.max(0) as usize % self.anims[anim];
        let angle = ((f64::from(yaw) - view) * self.angles as f64 / 360.0 + 0.5).floor() as i64;
        let angle = angle.rem_euclid(self.angles as i64) as usize;
        let columns = self.frames.len() / self.angles;
        let start: usize = self.anims[..anim].iter().sum();
        let cells = &self.frames[angle * columns + start + frame];

        let [left, right, _, _, bottom, top] = self.bbox().map(f64::from);
        let (sin, cos) = view.to_radians().sin_cos();
        let along = (point[0] - pos[0]) * cos + (point[1] - pos[1]) * sin;
        let x = ((along - left) / (right - left) * self.size[0] as f64).floor();
        let y = ((point[2] - pos[2] - bottom) / (top - bottom) * self.size[1] as f64).floor();
        if x < 0.0 || y < 0.0 || x >= self.size[0] as f64 || y >= self.size[1] as f64 {
            return false;
        }
        let Some(height) = cells[x as usize + y as usize * self.size[0]] else {
            return false;
        };
        // Height of half a cell.
        let half_cell = f64::from(HEIGHT_SCALE) / (30f64.to_radians().cos() * 4.0 * 0.375);
        let height = f64::from(2 * i32::from(height) + self.anchor[2]) * 0.5 * half_cell;
        let z = f64::from(HEIGHT_SCALE / 4) + pos[2] + height;
        if ray.hit[2] >= z {
            return false;
        }
        ray.hit = [point[0], point[1], z];
        ray.reach = t;
        true
    }
}

/// The meshes and sprites of an assets folder, read when they are first asked for.
#[derive(Debug, Default)]
pub struct Library {
    root: Option<PathBuf>,
    meshes: RefCell<HashMap<String, Option<Arc<Mesh>>>>,
    sprites: RefCell<HashMap<String, Option<Arc<Sprite>>>>,
    /// Another one after the sprites had to be read again.
    pub revision: u64,
}

impl Library {
    /// `root` is the folder that has `meshes` and `sprites`.
    pub fn new(root: &Path) -> Self {
        Self {
            root: Some(root.to_path_buf()),
            ..Self::default()
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Where the file of a mesh is. Fixtures win over the others, as in C++.
    pub fn mesh_path(&self, name: &str) -> Option<PathBuf> {
        let folder = self.root.as_ref()?.join("meshes");
        let paths = [folder.join("fixtures").join(name), folder.join(name)];
        paths.into_iter().find(|path| path.is_file())
    }

    pub fn mesh(&self, name: &str) -> Option<Arc<Mesh>> {
        let mut meshes = self.meshes.borrow_mut();
        let mesh = meshes.entry(name.to_string()).or_insert_with(|| {
            let text = std::fs::read_to_string(self.mesh_path(name)?).ok()?;
            Mesh::parse(&text).map(Arc::new)
        });
        mesh.clone()
    }

    /// Where the file of a sprite is.
    pub fn sprite_path(&self, name: &str) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        let file = format!("{}.xp", name.trim_end_matches(".xp"));
        let mut paths = SPRITE_FOLDERS
            .iter()
            .map(|folder| root.join(folder).join(&file));
        paths.find(|path| path.is_file())
    }

    pub fn sprite(&self, name: &str) -> Option<Arc<Sprite>> {
        let mut sprites = self.sprites.borrow_mut();
        let sprite = sprites.entry(name.to_string()).or_insert_with(|| {
            let bytes = std::fs::read(self.sprite_path(name)?).ok()?;
            Sprite::parse(&bytes).map(Arc::new)
        });
        sprite.clone()
    }

    pub fn insert_mesh(&mut self, name: &str, mesh: Mesh) {
        let meshes = self.meshes.get_mut();
        meshes.insert(name.to_string(), Some(Arc::new(mesh)));
    }

    pub fn insert_sprite(&mut self, name: &str, sprite: Sprite) {
        let sprites = self.sprites.get_mut();
        sprites.insert(name.to_string(), Some(Arc::new(sprite)));
    }

    /// Read the files of all sprites again when they are next asked for.
    pub fn reload_sprites(&mut self) {
        self.sprites.get_mut().clear();
        self.revision = next_revision();
    }

    /// Names of the files of a kind in some folders, sorted.
    pub fn files(&self, folders: &[&str], extension: &str) -> Vec<String> {
        let folders = self
            .root
            .iter()
            .flat_map(|root| folders.iter().map(|folder| root.join(folder)));
        let entries = folders.flat_map(std::fs::read_dir);
        let mut names: Vec<String> = entries
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.ends_with(extension))
            .collect();
        names.sort();
        names.dedup();
        names
    }
}
