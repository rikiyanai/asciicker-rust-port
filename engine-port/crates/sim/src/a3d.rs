//! The A3D map format, versions 0 to 6, read and written without loss.
//!
//! A file has a header, terrain patches, 256 materials, the instances of the world,
//! (from version 4) the start of the player, enemy generators and minimap markers. Files
//! may end before the generators or before the markers. All numbers are little-endian.
//! Like C++, a map with damaged generators or markers is read without them.
//!
//! Port of the loaders in `terrain.cpp`, `world_serialization_a3d.cpp`, `enemygen.cpp` and
//! `world_minimap_markers.cpp`, with the limits of the `numabe` engine. Unlike C++ it also
//! reads items of versions before 3, which name items by their old numbers.

use thiserror::Error;

pub const VISUAL_CELLS: usize = 8;
pub const HEIGHT_CELLS: usize = 4;
/// Newest version of the world section.
pub const MAX_VERSION: u32 = 6;

const MAGIC: [u8; 4] = *b"AS3D";
const HEADER_SIZE: usize = 16;
const PATCH_SIZE: usize = 188;
const MATERIALS: usize = 256;
const MATERIAL_SECTION_SIZE: usize = MATERIALS * 4 * 16 * 8;
const GENERATOR_SIZE: usize = 44;
/// Of a marker without name and label.
const MARKER_SIZE: usize = 20;
/// Of an item of version 0.
const MIN_INSTANCE_SIZE: usize = 32;

const MAX_PATCHES: usize = 1_000_000;
const MAX_INSTANCES: usize = 1_000_000;
const MAX_PATCH_COORDINATE: i32 = 1 << 24;
const MAX_NAME: usize = 255;
const MAX_MARKER_TEXT: usize = 1024;
/// Enemies of one generator.
const MAX_ALIVE: i32 = 7;

const SPRITE_TAG: i32 = -1;
const ITEM_TAG: i32 = -2;

#[derive(Debug, Error, PartialEq)]
pub enum A3dError {
    #[error("not an A3D map")]
    BadHeader,
    #[error("the map ends early, at byte {0}")]
    EndsEarly(usize),
    #[error("unknown geometry {0}")]
    UnknownGeometry(u32),
    #[error("patch {0} is too far away")]
    PatchTooFar(usize),
    #[error("impossible number of {what}: {count}")]
    BadCount { what: &'static str, count: i64 },
    #[error("version {0} is newer than this program")]
    NewerVersion(u32),
    #[error("unknown kind of instance: {0}")]
    UnknownInstance(i32),
    #[error("bad name at byte {0}")]
    BadName(usize),
    #[error("bad mesh name {0:?}")]
    BadMeshName(String),
    #[error("bad value at byte {0}")]
    BadValue(usize),
    #[error("version {0} can not hold everything in this map")]
    NotRepresentable(u32),
}

type Result<T> = std::result::Result<T, A3dError>;

/// Shape of the world.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Geometry {
    #[default]
    Flat,
    Spherical,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TerrainPatch {
    /// Position in patches of 8 x 8 world units.
    pub x: i32,
    pub y: i32,
    /// Material of each visual cell.
    pub visual: [[u16; VISUAL_CELLS]; VISUAL_CELLS],
    /// Raw heights, 16 to a world unit.
    pub height: [[u16; HEIGHT_CELLS + 1]; HEIGHT_CELLS + 1],
    /// Bit x + 4y tells which diagonal splits a height cell.
    pub diag: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MatCell {
    pub fg: [u8; 3],
    pub gl: u8,
    pub bg: [u8; 3],
    pub flags: u8,
}

/// The cells of a material by elevation and shade.
pub type MaterialCells = [[MatCell; 16]; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemId {
    /// Versions before 3: an index in the original table of items.
    Old(i32),
    /// Maps converted from older versions have the old index as `id`, below 100.
    Definition { id: i32, style: i32, kind: i32 },
}

impl ItemId {
    /// Its definition in the catalog of today, if there is one like it.
    pub fn definition(self) -> Option<u16> {
        match self {
            Self::Old(number)
            | Self::Definition {
                id: number @ ..100, ..
            } => match number {
                3 | 4 | 6 | 7 => Some(409), // swords and sabers
                9 => Some(417),             // crossbow
                15 | 16 => Some(410),       // helmets
                17 | 18 => Some(402),       // shields
                19 | 20 => Some(411),       // armors
                _ => None,
            },
            Self::Definition { id, .. } => id.try_into().ok(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Instance {
    Mesh {
        mesh_id: String,
        inst_name: String,
        /// Column-major, with raw heights.
        tm: [f64; 16],
        flags: i32,
        story_id: i32,
        /// Material of the `numabe` engine, and whether it differs from that of the mesh.
        material_key: (u8, bool),
        /// 0 before version 6.
        uid: u64,
    },
    Sprite {
        sprite_name: String,
        pos: [f32; 3],
        yaw: f32,
        anim: i32,
        frame: i32,
        reps: [i32; 4],
        flags: i32,
        story_id: i32,
    },
    Item {
        item: ItemId,
        count: i32,
        pos: [f32; 3],
        yaw: f32,
        flags: i32,
        story_id: i32,
    },
}

/// Material key of meshes without one.
pub const DEFAULT_MATERIAL_KEY: (u8, bool) = (200, false);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerStart {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub dir: f32,
}

/// A place where enemies appear and come back after their death.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnemyGenerator {
    pub pos: [f32; 3],
    pub alive_max: i32,
    /// They come back after 2^n seconds. `sandbox_20x20.a3d` has 1000 and 2000 here.
    pub revive_min: i32,
    pub revive_max: i32,
    /// Chances from 0 to 10, or more for always.
    pub armor: i32,
    pub helmet: i32,
    pub shield: i32,
    pub sword: i32,
    pub crossbow: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MinimapMarker {
    pub name: String,
    pub label: String,
    pub pos: [f32; 2],
    pub fg: u8,
    pub glyph: u8,
    /// 0 custom, 1 building, 2 region.
    pub kind: u8,
}

/// Everything in a map file.
#[derive(Debug, Clone, PartialEq)]
pub struct Map {
    pub geometry: Geometry,
    pub patches: Vec<TerrainPatch>,
    pub materials: Vec<MaterialCells>,
    /// Of the world section, see [`MAX_VERSION`].
    pub version: u32,
    pub instances: Vec<Instance>,
    pub start: Option<PlayerStart>,
    /// `None` if the file ends before them or they are damaged.
    pub generators: Option<Vec<EnemyGenerator>>,
    /// `None` if the file ends before them or they are damaged.
    pub markers: Option<Vec<MinimapMarker>>,
    /// The end of the file, from the first section that is damaged.
    pub unread: Vec<u8>,
}

impl Map {
    pub fn read(data: &[u8]) -> Result<Self> {
        let mut reader = Reader { data, at: 0 };
        let (geometry, patches) = reader.terrain()?;
        let materials = reader.materials()?;
        let world = reader.world()?;
        Ok(Self {
            geometry,
            patches,
            materials,
            version: world.version,
            instances: world.instances,
            start: world.start,
            generators: world.generators,
            markers: world.markers,
            unread: world.unread,
        })
    }

    /// The file with this map. Fails rather than write a map that would be read differently.
    pub fn write(&self) -> Result<Vec<u8>> {
        let size = HEADER_SIZE + self.patches.len() * PATCH_SIZE + MATERIAL_SECTION_SIZE;
        let mut writer = Writer(Vec::with_capacity(size + self.instances.len() * 256));
        writer.map(self);
        match Self::read(&writer.0) {
            Ok(copy) if copy == *self => Ok(writer.0),
            Ok(_) => Err(A3dError::NotRepresentable(self.version)),
            Err(error) => Err(error),
        }
    }
}

/// The part of a map after the materials.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldSection {
    pub version: u32,
    pub instances: Vec<Instance>,
    pub start: Option<PlayerStart>,
    pub generators: Option<Vec<EnemyGenerator>>,
    pub markers: Option<Vec<MinimapMarker>>,
    pub unread: Vec<u8>,
}

/// Read the terrain at the start of `data`. Also returns its size.
pub fn read_terrain(data: &[u8]) -> Result<(Vec<TerrainPatch>, usize)> {
    let mut reader = Reader { data, at: 0 };
    let (_, patches) = reader.terrain()?;
    Ok((patches, reader.at))
}

/// Read the materials at the start of `data`. Also returns their size.
pub fn read_materials(data: &[u8]) -> Result<(Vec<MaterialCells>, usize)> {
    let mut reader = Reader { data, at: 0 };
    Ok((reader.materials()?, reader.at))
}

/// Read the world, which goes on to the end of `data`.
pub fn read_world(data: &[u8]) -> Result<WorldSection> {
    Reader { data, at: 0 }.world()
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn remaining(&self) -> usize {
        self.data.len() - self.at
    }

    fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        if len > self.remaining() {
            return Err(A3dError::EndsEarly(self.data.len()));
        }
        let bytes = &self.data[self.at..self.at + len];
        self.at += len;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.bytes(N)?.try_into().expect("length was checked"))
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    fn f32(&mut self) -> Result<f32> {
        let at = self.at;
        let value = f32::from_le_bytes(self.array()?);
        value
            .is_finite()
            .then_some(value)
            .ok_or(A3dError::BadValue(at))
    }

    fn f64(&mut self) -> Result<f64> {
        let at = self.at;
        let value = f64::from_le_bytes(self.array()?);
        value
            .is_finite()
            .then_some(value)
            .ok_or(A3dError::BadValue(at))
    }

    fn many<T: Copy + Default, const N: usize>(
        &mut self,
        mut read: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<[T; N]> {
        let mut values = [T::default(); N];
        for value in &mut values {
            *value = read(self)?;
        }
        Ok(values)
    }

    /// An integer from 0 to `max`.
    fn small(&mut self, max: i32) -> Result<i32> {
        let at = self.at;
        let value = self.i32()?;
        (0..=max)
            .contains(&value)
            .then_some(value)
            .ok_or(A3dError::BadValue(at))
    }

    fn flag(&mut self) -> Result<bool> {
        Ok(self.small(1)? == 1)
    }

    /// A number of records of at least `size` bytes, which must fit in the file.
    fn count(&mut self, what: &'static str, size: usize, max: usize) -> Result<usize> {
        let count = self.i32()?;
        match usize::try_from(count) {
            Ok(n) if n <= max && n <= self.remaining() / size => Ok(n),
            _ => Err(A3dError::BadCount {
                what,
                count: count.into(),
            }),
        }
    }

    fn text(&mut self, len: i32, max: usize) -> Result<String> {
        let at = self.at;
        let bad_name = |_| A3dError::BadName(at);
        let len = usize::try_from(len).map_err(bad_name)?;
        if len > max {
            return Err(A3dError::BadName(at));
        }
        let text = String::from_utf8(self.bytes(len)?.to_vec());
        let text = text.map_err(|_| A3dError::BadName(at))?;
        if text.contains('\0') {
            Err(A3dError::BadName(at))
        } else {
            Ok(text)
        }
    }

    fn sized_text(&mut self, max: usize) -> Result<String> {
        let len = self.i32()?;
        self.text(len, max)
    }

    fn terrain(&mut self) -> Result<(Geometry, Vec<TerrainPatch>)> {
        if self.array()? != MAGIC || self.u32()? as usize != HEADER_SIZE {
            return Err(A3dError::BadHeader);
        }
        let count = self.i32()?;
        let geometry = match self.u32()? {
            0 => Geometry::Flat,
            1 => Geometry::Spherical,
            other => return Err(A3dError::UnknownGeometry(other)),
        };
        let max = MAX_PATCHES.min(self.remaining() / PATCH_SIZE);
        let count =
            usize::try_from(count)
                .ok()
                .filter(|&n| n <= max)
                .ok_or(A3dError::BadCount {
                    what: "patches",
                    count: count.into(),
                })?;
        let patches = (0..count).map(|i| self.patch(i)).collect::<Result<_>>()?;
        Ok((geometry, patches))
    }

    fn patch(&mut self, index: usize) -> Result<TerrainPatch> {
        let (x, y) = (self.i32()?, self.i32()?);
        let range = -MAX_PATCH_COORDINATE..=MAX_PATCH_COORDINATE;
        if !range.contains(&x) || !range.contains(&y) {
            return Err(A3dError::PatchTooFar(index));
        }
        Ok(TerrainPatch {
            x,
            y,
            visual: self.many(|r| r.many(Self::u16))?,
            height: self.many(|r| r.many(Self::u16))?,
            diag: self.u16()?,
        })
    }

    fn materials(&mut self) -> Result<Vec<MaterialCells>> {
        let cell = |r: &mut Self| {
            let [r0, g0, b0, gl, r1, g1, b1, flags] = r.array()?;
            Ok(MatCell {
                fg: [r0, g0, b0],
                gl,
                bg: [r1, g1, b1],
                flags,
            })
        };
        (0..MATERIALS)
            .map(|_| self.many(|r| r.many(cell)))
            .collect()
    }

    fn world(&mut self) -> Result<WorldSection> {
        // Files of version 0 start with the number of instances, others with -version.
        let mut version = 0;
        if let Some(bytes) = self.data[self.at..].first_chunk() {
            let first = i32::from_le_bytes(*bytes);
            if first < 0 {
                version = first.unsigned_abs();
                self.at += 4;
            }
        }
        if version > MAX_VERSION {
            return Err(A3dError::NewerVersion(version));
        }
        let count = self.count("instances", MIN_INSTANCE_SIZE, MAX_INSTANCES)?;
        let instances = (0..count)
            .map(|_| self.instance(version))
            .collect::<Result<_>>()?;
        let start = if version >= 4 && self.flag()? {
            Some(PlayerStart {
                pos: self.many(Self::f32)?,
                yaw: self.f32()?,
                dir: self.f32()?,
            })
        } else {
            None
        };
        let generators = self.unless_damaged(Self::generators);
        let markers = generators
            .as_ref()
            .and_then(|_| self.unless_damaged(Self::markers));
        let unread = self.data[self.at..].to_vec();
        Ok(WorldSection {
            version,
            instances,
            start,
            generators,
            markers,
            unread,
        })
    }

    /// Stays where it is if `read` fails.
    fn unless_damaged<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Option<T> {
        let start = self.at;
        read(self).inspect_err(|_| self.at = start).ok()
    }

    fn story_id(&mut self, version: u32) -> Result<i32> {
        if version >= 1 { self.i32() } else { Ok(-1) }
    }

    fn instance(&mut self, version: u32) -> Result<Instance> {
        match self.i32()? {
            len @ 0.. => Ok(Instance::Mesh {
                mesh_id: self.mesh_name(len)?,
                inst_name: self.sized_text(MAX_NAME)?,
                tm: self.many(Self::f64)?,
                flags: self.i32()?,
                story_id: self.story_id(version)?,
                material_key: if version >= 5 {
                    (self.small(255)? as u8, self.flag()?)
                } else {
                    DEFAULT_MATERIAL_KEY
                },
                uid: if version >= 6 {
                    u64::from_le_bytes(self.array()?)
                } else {
                    0
                },
            }),
            SPRITE_TAG => Ok(Instance::Sprite {
                sprite_name: self.sized_text(MAX_NAME)?,
                pos: self.many(Self::f32)?,
                yaw: self.f32()?,
                anim: self.i32()?,
                frame: self.i32()?,
                reps: self.many(Self::i32)?,
                flags: self.i32()?,
                story_id: self.story_id(version)?,
            }),
            ITEM_TAG => Ok(Instance::Item {
                item: if version >= 3 {
                    let max = u16::MAX.into();
                    let (id, style, kind) = (self.small(max)?, self.small(max)?, self.small(max)?);
                    ItemId::Definition { id, style, kind }
                } else {
                    ItemId::Old(self.i32()?)
                },
                count: self.small(1_000_000)?,
                pos: self.many(Self::f32)?,
                yaw: self.f32()?,
                flags: self.i32()?,
                story_id: self.story_id(version)?,
            }),
            tag => Err(A3dError::UnknownInstance(tag)),
        }
    }

    /// Mesh names become part of a path, so they must not lead elsewhere.
    fn mesh_name(&mut self, len: i32) -> Result<String> {
        let name = self.text(len, MAX_NAME)?;
        // Old maps name the files the meshes were made from.
        let stem = name.strip_suffix(".ply").or(name.strip_suffix(".akm"));
        match stem {
            Some(stem)
                if !stem.is_empty() && !stem.contains(['/', '\\', ':']) && !name.contains("..") =>
            {
                Ok(format!("{stem}.akm"))
            }
            _ => Err(A3dError::BadMeshName(name)),
        }
    }

    fn generators(&mut self) -> Result<Vec<EnemyGenerator>> {
        let count = self.count("enemy generators", GENERATOR_SIZE, usize::MAX)?;
        let generator = |_| {
            Ok(EnemyGenerator {
                pos: self.many(Self::f32)?,
                alive_max: self.small(MAX_ALIVE)?,
                revive_min: self.i32()?,
                revive_max: self.i32()?,
                armor: self.i32()?,
                helmet: self.i32()?,
                shield: self.i32()?,
                sword: self.i32()?,
                crossbow: self.i32()?,
            })
        };
        (0..count).map(generator).collect()
    }

    fn markers(&mut self) -> Result<Vec<MinimapMarker>> {
        let count = self.count("minimap markers", MARKER_SIZE, usize::MAX)?;
        let marker = |_| {
            let name = self.sized_text(MAX_MARKER_TEXT)?;
            let label = self.sized_text(MAX_MARKER_TEXT)?;
            let pos = self.many(Self::f32)?;
            let at = self.at;
            let [fg, glyph, kind, reserved] = self.array()?;
            if reserved != 0 {
                return Err(A3dError::BadValue(at));
            }
            Ok(MinimapMarker {
                name,
                label,
                pos,
                fg,
                glyph,
                kind,
            })
        };
        (0..count).map(marker).collect()
    }
}

struct Writer(Vec<u8>);

impl Writer {
    fn i32s(&mut self, values: &[i32]) {
        self.0.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    }

    fn f32s(&mut self, values: &[f32]) {
        self.0.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    }

    fn u16s(&mut self, values: &[u16]) {
        self.0.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    }

    /// Lengths that do not fit are too long to be read again, which `Map::write` checks.
    fn len(&mut self, len: usize) {
        self.i32s(&[i32::try_from(len).unwrap_or(i32::MAX)]);
    }

    fn text(&mut self, text: &str) {
        self.len(text.len());
        self.0.extend_from_slice(text.as_bytes());
    }

    fn map(&mut self, map: &Map) {
        self.0.extend_from_slice(&MAGIC);
        self.len(HEADER_SIZE);
        self.len(map.patches.len());
        self.i32s(&[match map.geometry {
            Geometry::Flat => 0,
            Geometry::Spherical => 1,
        }]);
        for patch in &map.patches {
            self.i32s(&[patch.x, patch.y]);
            self.u16s(patch.visual.as_flattened());
            self.u16s(patch.height.as_flattened());
            self.u16s(&[patch.diag]);
        }
        for cell in map.materials.iter().flatten().flatten() {
            self.0.extend_from_slice(&cell.fg);
            self.0.push(cell.gl);
            self.0.extend_from_slice(&cell.bg);
            self.0.push(cell.flags);
        }

        let version = map.version as i32;
        if version > 0 {
            self.i32s(&[-version]);
        }
        self.len(map.instances.len());
        for instance in &map.instances {
            self.instance(instance, version);
        }
        if version >= 4 {
            self.i32s(&[map.start.is_some().into()]);
            if let Some(PlayerStart {
                pos: [x, y, z],
                yaw,
                dir,
            }) = map.start
            {
                self.f32s(&[x, y, z, yaw, dir]);
            }
        }
        if let Some(generators) = &map.generators {
            self.len(generators.len());
            for g in generators {
                self.f32s(&g.pos);
                self.i32s(&[g.alive_max, g.revive_min, g.revive_max]);
                self.i32s(&[g.armor, g.helmet, g.shield, g.sword, g.crossbow]);
            }
        }
        if let Some(markers) = &map.markers {
            self.len(markers.len());
            for marker in markers {
                self.text(&marker.name);
                self.text(&marker.label);
                self.f32s(&marker.pos);
                self.0
                    .extend_from_slice(&[marker.fg, marker.glyph, marker.kind, 0]);
            }
        }
        self.0.extend_from_slice(&map.unread);
    }

    fn instance(&mut self, instance: &Instance, version: i32) {
        let (flags, story_id) = match instance {
            Instance::Mesh {
                mesh_id,
                inst_name,
                tm,
                flags,
                story_id,
                ..
            } => {
                self.text(mesh_id);
                self.text(inst_name);
                self.0.extend(tm.iter().flat_map(|v| v.to_le_bytes()));
                (*flags, *story_id)
            }
            Instance::Sprite {
                sprite_name,
                pos,
                yaw,
                anim,
                frame,
                reps,
                flags,
                story_id,
            } => {
                self.i32s(&[SPRITE_TAG]);
                self.text(sprite_name);
                self.f32s(pos);
                self.f32s(&[*yaw]);
                self.i32s(&[*anim, *frame]);
                self.i32s(reps);
                (*flags, *story_id)
            }
            Instance::Item {
                item,
                count,
                pos,
                yaw,
                flags,
                story_id,
            } => {
                self.i32s(&[ITEM_TAG]);
                match *item {
                    ItemId::Old(number) => self.i32s(&[number]),
                    ItemId::Definition { id, style, kind } => self.i32s(&[id, style, kind]),
                }
                self.i32s(&[*count]);
                self.f32s(pos);
                self.f32s(&[*yaw]);
                (*flags, *story_id)
            }
        };
        self.i32s(&[flags]);
        if version >= 1 {
            self.i32s(&[story_id]);
        }
        if let Instance::Mesh {
            material_key: (key, is_override),
            uid,
            ..
        } = instance
        {
            if version >= 5 {
                self.i32s(&[(*key).into(), (*is_override).into()]);
            }
            if version >= 6 {
                self.0.extend_from_slice(&uid.to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASTLE: &str = "castle.akm";

    fn mesh(name: &str) -> Instance {
        let mut tm = [0.0; 16];
        for i in 0..4 {
            tm[i * 5] = 1.0;
        }
        Instance::Mesh {
            mesh_id: name.into(),
            inst_name: "home".into(),
            tm,
            flags: 3,
            story_id: -1,
            material_key: DEFAULT_MATERIAL_KEY,
            uid: 0,
        }
    }

    fn item(item: ItemId) -> Instance {
        Instance::Item {
            item,
            count: 2,
            pos: [1.0, 2.0, 3.0],
            yaw: 45.0,
            flags: 3,
            story_id: -1,
        }
    }

    /// A small map with everything that `version` can hold.
    fn map(version: u32) -> Map {
        let number = if version >= 3 {
            ItemId::Definition {
                id: 409,
                style: 500,
                kind: 603,
            }
        } else {
            ItemId::Old(7)
        };
        let mut castle = mesh(CASTLE);
        if let Instance::Mesh {
            material_key,
            uid,
            story_id,
            ..
        } = &mut castle
        {
            if version >= 1 {
                *story_id = 12;
            }
            if version >= 5 {
                *material_key = (17, true);
            }
            if version >= 6 {
                *uid = 0x0123_4567_89ab_cdef;
            }
        }
        let sprite = Instance::Sprite {
            sprite_name: "fire.xp".into(),
            pos: [4.0, 5.0, 6.0],
            yaw: -10.0,
            anim: 1,
            frame: 2,
            reps: [3, 4, 5, 6],
            flags: 1,
            story_id: -1,
        };
        let patch = TerrainPatch {
            x: -3,
            y: 4,
            visual: std::array::from_fn(|v| std::array::from_fn(|u| (8 * v + u) as u16)),
            height: std::array::from_fn(|y| std::array::from_fn(|x| (1000 + 5 * y + x) as u16)),
            diag: 0xa5c3,
        };
        let cell = MatCell {
            fg: [1, 2, 3],
            gl: b'#',
            bg: [4, 5, 6],
            flags: 7,
        };
        Map {
            geometry: Geometry::Spherical,
            patches: vec![patch],
            materials: vec![[[cell; 16]; 4]; MATERIALS],
            version,
            instances: vec![castle, sprite, item(number)],
            start: (version >= 4).then_some(PlayerStart {
                pos: [7.0, 8.0, 9.0],
                yaw: 45.0,
                dir: 90.0,
            }),
            generators: Some(vec![EnemyGenerator {
                pos: [1.0, 2.0, 3.0],
                alive_max: 3,
                revive_min: 4,
                revive_max: 5,
                armor: 6,
                helmet: 7,
                shield: 8,
                sword: 9,
                crossbow: 10,
            }]),
            markers: Some(vec![MinimapMarker {
                name: "library".into(),
                label: "LIB".into(),
                pos: [10.0, 20.0],
                fg: 7,
                glyph: b'L',
                kind: 1,
            }]),
            unread: Vec::new(),
        }
    }

    fn without_ends(version: u32) -> Map {
        Map {
            generators: None,
            markers: None,
            ..map(version)
        }
    }

    /// Where the world section of these maps starts.
    const WORLD: usize = HEADER_SIZE + PATCH_SIZE + MATERIAL_SECTION_SIZE;

    fn with_i32(mut bytes: Vec<u8>, at: usize, value: i32) -> Vec<u8> {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        bytes
    }

    #[test]
    fn every_version_is_read_as_it_was_written() {
        for version in 0..=MAX_VERSION {
            for map in [map(version), without_ends(version)] {
                let bytes = map.write().expect("write");
                assert_eq!(Map::read(&bytes).as_ref(), Ok(&map), "version {version}");
            }
        }
    }

    #[test]
    fn files_cut_in_the_instances_are_refused() {
        let bytes = without_ends(6).write().unwrap();
        for len in WORLD - 100..bytes.len() {
            assert!(Map::read(&bytes[..len]).is_err(), "{len} bytes");
        }
    }

    #[test]
    fn damaged_generators_and_markers_are_left_out_but_kept_in_the_file() {
        let whole = map(6);
        let bytes = whole.write().unwrap();
        let markers = 4 + MARKER_SIZE + "library".len() + "LIB".len();
        let start_of_markers = bytes.len() - markers;
        let start_of_generators = start_of_markers - 4 - GENERATOR_SIZE;
        for len in start_of_generators..bytes.len() {
            let map = Map::read(&bytes[..len]).expect("cut map");
            assert_eq!(
                map.generators.is_some(),
                len >= start_of_markers,
                "{len} bytes"
            );
            assert_eq!(map.markers, None, "{len} bytes");
            assert_eq!(map.write().as_deref(), Ok(&bytes[..len]));
        }

        let longer = Map {
            unread: vec![1, 2, 3],
            ..whole
        };
        assert_eq!(Map::read(&longer.write().unwrap()), Ok(longer));
    }

    #[test]
    fn old_items_become_those_of_today() {
        let converted = |id| ItemId::Definition {
            id,
            style: 1,
            kind: 0,
        };
        assert_eq!(ItemId::Old(9).definition(), Some(417));
        assert_eq!(converted(9).definition(), Some(417));
        assert_eq!(ItemId::Old(28).definition(), None, "an apple");
        assert_eq!(converted(402).definition(), Some(402));
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = without_ends(4).write().unwrap();
        let tag = WORLD + 8;
        let tm = tag + 4 + CASTLE.len() + 4 + "home".len();
        let read = |bytes: Vec<u8>| Map::read(&bytes).unwrap_err();

        assert_eq!(read(with_i32(good.clone(), 0, 0)), A3dError::BadHeader);
        assert_eq!(read(with_i32(good.clone(), 4, 20)), A3dError::BadHeader);
        assert_eq!(
            read(with_i32(good.clone(), 12, 2)),
            A3dError::UnknownGeometry(2)
        );
        assert_eq!(
            read(with_i32(good.clone(), 16, 1 << 25)),
            A3dError::PatchTooFar(0)
        );
        for count in [-1, i32::MAX] {
            let patches = A3dError::BadCount {
                what: "patches",
                count: count.into(),
            };
            assert_eq!(read(with_i32(good.clone(), 8, count)), patches);
            let instances = A3dError::BadCount {
                what: "instances",
                count: count.into(),
            };
            assert_eq!(read(with_i32(good.clone(), WORLD + 4, count)), instances);
        }
        assert_eq!(
            read(with_i32(good.clone(), WORLD, -7)),
            A3dError::NewerVersion(7)
        );
        assert_eq!(
            read(with_i32(good.clone(), WORLD, i32::MIN)),
            A3dError::NewerVersion(1 << 31)
        );
        assert_eq!(
            read(with_i32(good.clone(), tag, -3)),
            A3dError::UnknownInstance(-3)
        );
        assert_eq!(
            read(with_i32(good.clone(), tag, 256)),
            A3dError::BadName(tag + 4)
        );
        // The upper half of a double: not a number.
        assert_eq!(
            read(with_i32(good.clone(), tm + 4, 0x7ff8_0000)),
            A3dError::BadValue(tm)
        );
    }

    #[test]
    fn mesh_names_stay_in_the_mesh_folder() {
        let named = |name: &str| {
            Map {
                instances: vec![mesh(name)],
                ..map(4)
            }
            .write()
        };
        for name in [
            "", ".akm", "a.txt", "../a.akm", "a/b.akm", "a\\b.akm", "c:a.akm", "a..akm",
        ] {
            assert_eq!(named(name), Err(A3dError::BadMeshName(name.into())));
        }
        assert!(named("a.akm").is_ok());
    }

    #[test]
    fn meshes_named_after_ply_files_are_akm_files() {
        let mut bytes = Map {
            instances: vec![mesh("tree.akm")],
            ..map(1)
        }
        .write()
        .unwrap();
        let name = WORLD + 12;
        bytes[name + 5..name + 8].copy_from_slice(b"ply");
        assert_eq!(Map::read(&bytes).unwrap().instances, [mesh("tree.akm")]);
    }

    #[test]
    fn maps_that_do_not_fit_their_version_are_not_written() {
        let start = Map {
            version: 3,
            ..map(4)
        };
        assert_eq!(start.write(), Err(A3dError::NotRepresentable(3)));
        let key = Map {
            version: 4,
            ..without_ends(5)
        };
        assert_eq!(key.write(), Err(A3dError::NotRepresentable(4)));
        let markers_only = Map {
            generators: None,
            ..map(4)
        };
        assert_eq!(markers_only.write(), Err(A3dError::NotRepresentable(4)));
    }
}
