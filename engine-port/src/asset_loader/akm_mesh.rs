//! AKM mesh parser (ASCII PLY format).
//!
//! Parses `.akm` files exported from Blender via the `io_asciicker` addon.
//! The format is standard ASCII PLY with Asciicker-specific conventions:
//! - Vertex properties: x, y, z, r, g, b, alpha (with normals/UVs skipped)
//! - Face lines: `count v0 v1 v2 [v3]`; quads become two triangles
//! - Negative vertex count marks a face as freestyle (visible from both sides)
//! - Two-vertex faces are parsed as edges

use std::ops::Range;

use super::error::AssetError;

/// A single vertex in an AKM mesh.
#[derive(Debug, Clone)]
pub struct AkmVertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub alpha: u8,
}

/// A triangle of an AKM mesh. Polygons are split into fans of these.
#[derive(Debug, Clone)]
pub struct AkmFace {
    pub indices: [u32; 3],
    /// Visible from both sides. Marked by a negative vertex count.
    pub freestyle: bool,
}

/// A freestyle edge (2-vertex line) in an AKM mesh.
#[derive(Debug, Clone)]
pub struct AkmEdge {
    pub v0: u32,
    pub v1: u32,
}

/// Parsed AKM mesh (ASCII PLY format from Blender export).
#[derive(Debug, Clone)]
pub struct AkmMesh {
    pub vertices: Vec<AkmVertex>,
    pub faces: Vec<AkmFace>,
    pub edges: Vec<AkmEdge>,
    /// Every `FACES_PER_GROUP` faces, in order.
    pub groups: Vec<FaceGroup>,
}

/// How many faces a [`FaceGroup`] has, except for the last one.
pub const FACES_PER_GROUP: usize = 32;

/// Faces that follow each other, and what is around them.
#[derive(Debug, Clone)]
pub struct FaceGroup {
    /// Bounds of the vertices, `[min, max]` of every axis.
    pub bounds: [[f32; 2]; 3],
    /// The vertices that the faces use are in this range.
    pub vertices: Range<usize>,
}

impl AkmMesh {
    pub fn new(vertices: Vec<AkmVertex>, mut faces: Vec<AkmFace>, edges: Vec<AkmEdge>) -> Self {
        faces.shrink_to_fit(); // The list grew when quads were split.
        let group = |faces: &[AkmFace]| {
            let used = faces.iter().flat_map(|face| face.indices);
            let used = used.map(|i| i as usize).filter(|&i| i < vertices.len());
            let first = used.clone().min().unwrap_or(0);
            let end = used.clone().max().map_or(0, |last| last + 1);
            let mut bounds = [[f32::INFINITY, f32::NEG_INFINITY]; 3];
            for vertex in used.map(|i| &vertices[i]) {
                for (bounds, at) in bounds.iter_mut().zip([vertex.x, vertex.y, vertex.z]) {
                    *bounds = [bounds[0].min(at), bounds[1].max(at)];
                }
            }
            FaceGroup {
                bounds,
                vertices: first..end,
            }
        };
        let groups = faces.chunks(FACES_PER_GROUP).map(group).collect();
        Self {
            vertices,
            faces,
            edges,
            groups,
        }
    }
}

/// Property type codes for the flexible vertex property mapper.
/// Unknown properties get code 0 (skip).
const PROP_SKIP: u8 = 0;
const PROP_X: u8 = 1;
const PROP_Y: u8 = 2;
const PROP_Z: u8 = 3;
const PROP_RED: u8 = 4;
const PROP_GREEN: u8 = 5;
const PROP_BLUE: u8 = 6;
const PROP_ALPHA: u8 = 7;

/// Map a PLY vertex property name to a property code.
fn property_code(name: &str) -> u8 {
    match name {
        "x" => PROP_X,
        "y" => PROP_Y,
        "z" => PROP_Z,
        "red" | "diffuse_red" => PROP_RED,
        "green" | "diffuse_green" => PROP_GREEN,
        "blue" | "diffuse_blue" => PROP_BLUE,
        "alpha" => PROP_ALPHA,
        _ => PROP_SKIP,
    }
}

/// Parse an AKM file (ASCII PLY format).
///
/// # Errors
///
/// - `AssetError::EmptyFile` if input is empty
/// - `AssetError::NotPly` if first line is not "ply"
/// - `AssetError::UnsupportedPlyFormat` if format is not "ascii 1.0"
/// - `AssetError::Parse` for malformed data lines
pub fn parse_akm(text: &str) -> Result<AkmMesh, AssetError> {
    if text.is_empty() {
        return Err(AssetError::EmptyFile);
    }

    let mut lines = text.lines();

    // Validate "ply" header
    let first = lines.next().ok_or(AssetError::EmptyFile)?;
    if first.trim() != "ply" {
        return Err(AssetError::NotPly);
    }

    // Validate "format ascii 1.0"
    let format_line = lines
        .next()
        .ok_or(AssetError::Parse("missing format line".to_string()))?;
    if format_line.trim() != "format ascii 1.0" {
        return Err(AssetError::UnsupportedPlyFormat);
    }

    // Parse element/property declarations
    let mut prop_types: Vec<u8> = Vec::new();
    let mut num_verts: usize = 0;
    let mut num_faces: usize = 0;
    let mut current_element = ' ';

    for line in &mut lines {
        let line = line.trim();
        if line.is_empty() || line.starts_with("comment") {
            continue;
        }
        if line == "end_header" {
            break;
        }

        if let Some(rest) = line.strip_prefix("element vertex ") {
            num_verts = rest
                .trim()
                .parse()
                .map_err(|e| AssetError::Parse(format!("bad vertex count: {e}")))?;
            current_element = 'V';
        } else if let Some(rest) = line.strip_prefix("element face ") {
            num_faces = rest
                .trim()
                .parse()
                .map_err(|e| AssetError::Parse(format!("bad face count: {e}")))?;
            current_element = 'F';
        } else if let Some(rest) = line.strip_prefix("property ")
            && current_element == 'V'
        {
            // Property lines: "property <type> <name>"
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 2 {
                prop_types.push(property_code(parts[1]));
            }
        }
    }

    // Parse vertex data
    let mut vertices = Vec::with_capacity(num_verts);
    for _ in 0..num_verts {
        let line = lines.next().ok_or(AssetError::Parse(
            "unexpected end of vertex data".to_string(),
        ))?;
        let tokens: Vec<&str> = line.split_whitespace().collect();

        let mut x: f32 = 0.0;
        let mut y: f32 = 0.0;
        let mut z: f32 = 0.0;
        // Meshes without vertex colors are white.
        let mut r: u8 = 255;
        let mut g: u8 = 255;
        let mut b: u8 = 255;
        let mut alpha: u8 = 255;

        for (i, &prop) in prop_types.iter().enumerate() {
            if i >= tokens.len() {
                break;
            }
            match prop {
                PROP_X => {
                    x = tokens[i]
                        .parse()
                        .map_err(|e| AssetError::Parse(format!("bad x: {e}")))?;
                }
                PROP_Y => {
                    y = tokens[i]
                        .parse()
                        .map_err(|e| AssetError::Parse(format!("bad y: {e}")))?;
                }
                PROP_Z => {
                    z = tokens[i]
                        .parse()
                        .map_err(|e| AssetError::Parse(format!("bad z: {e}")))?;
                }
                PROP_RED => {
                    r = tokens[i]
                        .parse()
                        .map_err(|e| AssetError::Parse(format!("bad red: {e}")))?;
                }
                PROP_GREEN => {
                    g = tokens[i]
                        .parse()
                        .map_err(|e| AssetError::Parse(format!("bad green: {e}")))?;
                }
                PROP_BLUE => {
                    b = tokens[i]
                        .parse()
                        .map_err(|e| AssetError::Parse(format!("bad blue: {e}")))?;
                }
                PROP_ALPHA => {
                    alpha = tokens[i]
                        .parse()
                        .map_err(|e| AssetError::Parse(format!("bad alpha: {e}")))?;
                }
                _ => {} // PROP_SKIP: ignore normals, UVs, etc.
            }
        }

        vertices.push(AkmVertex {
            x,
            y,
            z,
            r,
            g,
            b,
            alpha,
        });
    }

    // Parse face data
    let mut faces = Vec::with_capacity(num_faces);
    let mut edges = Vec::new();

    for _ in 0..num_faces {
        let line = lines
            .next()
            .ok_or(AssetError::Parse("unexpected end of face data".to_string()))?;
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }

        let raw_count: i32 = tokens[0]
            .parse()
            .map_err(|e| AssetError::Parse(format!("bad face vertex count: {e}")))?;

        let freestyle = raw_count < 0;
        let abs_count = raw_count.unsigned_abs();

        if abs_count == 2 && tokens.len() >= 3 {
            // Edge (2-vertex line)
            let v0: u32 = tokens[1]
                .parse()
                .map_err(|e| AssetError::Parse(format!("bad edge v0: {e}")))?;
            let v1: u32 = tokens[2]
                .parse()
                .map_err(|e| AssetError::Parse(format!("bad edge v1: {e}")))?;
            edges.push(AkmEdge { v0, v1 });
        } else if abs_count >= 3 {
            let count = abs_count as usize;
            let indices: Vec<u32> = tokens
                .get(1..=count)
                .ok_or_else(|| AssetError::Parse(format!("face has fewer than {count} indices")))?
                .iter()
                .map(|token| {
                    token
                        .parse()
                        .map_err(|e| AssetError::Parse(format!("bad face index: {e}")))
                })
                .collect::<Result<_, _>>()?;
            for pair in indices[1..].windows(2) {
                faces.push(AkmFace {
                    indices: [indices[0], pair[0], pair[1]],
                    freestyle,
                });
            }
        }
    }

    Ok(AkmMesh::new(vertices, faces, edges))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_property_code_mapping() {
        assert_eq!(property_code("x"), PROP_X);
        assert_eq!(property_code("y"), PROP_Y);
        assert_eq!(property_code("z"), PROP_Z);
        assert_eq!(property_code("red"), PROP_RED);
        assert_eq!(property_code("diffuse_red"), PROP_RED);
        assert_eq!(property_code("green"), PROP_GREEN);
        assert_eq!(property_code("diffuse_green"), PROP_GREEN);
        assert_eq!(property_code("blue"), PROP_BLUE);
        assert_eq!(property_code("diffuse_blue"), PROP_BLUE);
        assert_eq!(property_code("alpha"), PROP_ALPHA);
        assert_eq!(property_code("nx"), PROP_SKIP);
        assert_eq!(property_code("s"), PROP_SKIP);
    }

    #[test]
    fn quads_become_two_triangles() {
        let text = "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\n\
            property float y\nproperty float z\nelement face 2\n\
            property list uchar uint vertex_indices\nend_header\n\
            0 0 0\n1 0 0\n1 1 0\n0 1 0\n4 0 1 2 3\n-3 0 1 2\n";
        let mesh = parse_akm(text).unwrap();
        let faces: Vec<_> = mesh
            .faces
            .iter()
            .map(|f| (f.indices, f.freestyle))
            .collect();
        assert_eq!(
            faces,
            [([0, 1, 2], false), ([0, 2, 3], false), ([0, 1, 2], true)]
        );
        let v = &mesh.vertices[0];
        assert_eq!([v.r, v.g, v.b, v.alpha], [255; 4], "no color means white");
    }

    #[test]
    fn groups_enclose_their_faces() {
        let vertex = |i: u32| AkmVertex {
            x: i as f32,
            y: -(i as f32),
            z: 1.0,
            r: 0,
            g: 0,
            b: 0,
            alpha: 255,
        };
        let count = FACES_PER_GROUP as u32;
        let faces = (0..count + 1).map(|i| AkmFace {
            indices: [i, i + 1, i + 2],
            freestyle: false,
        });
        let mesh = AkmMesh::new(
            (0..count + 3).map(vertex).collect(),
            faces.collect(),
            vec![],
        );
        let last = count as f32 + 1.0;
        let [first, second] = &mesh.groups[..] else {
            panic!("{} groups", mesh.groups.len());
        };
        assert_eq!(first.bounds, [[0.0, last], [-last, 0.0], [1.0, 1.0]]);
        assert_eq!(first.vertices, 0..count as usize + 2);
        assert_eq!(second.vertices, count as usize..count as usize + 3);
    }

    #[test]
    fn test_empty_file() {
        assert!(parse_akm("").is_err());
    }
}
