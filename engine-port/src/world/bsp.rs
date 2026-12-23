//! Bounding volume tree over the instances of a map.
//!
//! Port of `SplitBSP` and `Query` (C++ `world_internal.h`). Where two meshes are equally
//! near, or a character touches several, the first one counts, so the tree and the order
//! of its traversal are those of C++.

use super::instance::{Bbox, InstanceId};
use crate::asset_loader::constants::HEIGHT_SCALE;

#[derive(Debug, Clone)]
pub enum BspNode {
    Node {
        children: Box<[BspNode; 2]>,
        bbox: Bbox32,
    },
    Leaf {
        instances: Vec<InstanceId>,
        bbox: Bbox32,
    },
    Inst {
        instance: InstanceId,
        bbox: Bbox32,
    },
}

/// Like [`Bbox`], with the precision of C++.
pub type Bbox32 = [f32; 6];

/// An instance to build the tree of.
#[derive(Debug, Clone, Copy)]
pub struct BspItem {
    pub id: InstanceId,
    pub bbox: Bbox32,
}

impl BspNode {
    fn bbox(&self) -> &Bbox32 {
        match self {
            Self::Node { bbox, .. } | Self::Leaf { bbox, .. } | Self::Inst { bbox, .. } => bbox,
        }
    }
}

fn union(a: &Bbox32, b: &Bbox32) -> Bbox32 {
    std::array::from_fn(|i| match i % 2 {
        0 => a[i].min(b[i]),
        _ => a[i].max(b[i]),
    })
}

/// Half the surface of a box in world units, times `HEIGHT_SCALE`.
fn surface(bbox: &Bbox32) -> f32 {
    let [x, y, z] = [0, 2, 4].map(|i| bbox[i + 1] - bbox[i]);
    x * y * HEIGHT_SCALE as f32 + y * z + z * x
}

fn sort(items: &mut [BspItem], axis: usize) {
    let middle = |item: &BspItem| item.bbox[2 * axis] + item.bbox[2 * axis + 1];
    items.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
}

/// Build the tree of `items`, which must not be empty.
pub fn build_bsp(items: &mut [BspItem]) -> BspNode {
    let count = items.len();
    if let [item] = *items {
        return BspNode::Inst {
            instance: item.id,
            bbox: item.bbox,
        };
    }

    let mut best: Option<(f32, usize, usize)> = None;
    let mut whole = 0.0;
    let mut below = vec![0.0; count];
    for axis in 0..3 {
        sort(items, axis);
        let mut bbox = items[0].bbox;
        for (item, area) in items.iter().zip(&mut below) {
            bbox = union(&bbox, &item.bbox);
            *area = surface(&bbox);
        }
        whole = below[count - 1];
        let mut bbox = items[count - 1].bbox;
        for i in (1..count).rev() {
            bbox = union(&bbox, &items[i].bbox);
            let cost = below[i - 1] * i as f32 + surface(&bbox) * (count - i) as f32;
            if best.is_none_or(|(best_cost, ..)| cost < best_cost) {
                best = Some((cost, axis, i));
            }
        }
    }

    match best {
        Some((cost, axis, split)) if cost + whole * 2.0 <= whole * count as f32 => {
            sort(items, axis);
            let (low, high) = items.split_at_mut(split);
            let children = Box::new([build_bsp(low), build_bsp(high)]);
            let bbox = union(children[0].bbox(), children[1].bbox());
            BspNode::Node { children, bbox }
        }
        _ => BspNode::Leaf {
            instances: items.iter().map(|item| item.id).collect(),
            bbox: items
                .iter()
                .map(|item| item.bbox)
                .reduce(|a, b| union(&a, &b))
                .expect("a tree has items"),
        },
    }
}

/// Call `visit` for the instances in nodes that are not outside one of `planes`.
/// The instances themselves still have to be tested, except where none are left to test.
pub fn query_world_frustum(
    node: &BspNode,
    planes: &[[f64; 4]],
    visit: &mut impl FnMut(InstanceId),
) {
    let Some(planes) = planes_through(node.bbox(), planes) else {
        return;
    };
    match node {
        BspNode::Node { children, .. } => {
            for child in children.iter() {
                query_world_frustum(child, &planes, visit);
            }
        }
        BspNode::Leaf { instances, .. } => instances.iter().for_each(|&id| visit(id)),
        BspNode::Inst { instance, .. } => visit(*instance),
    }
}

/// The planes that cut the box, or `None` if it is outside one of them.
fn planes_through(bbox: &Bbox32, planes: &[[f64; 4]]) -> Option<Vec<[f64; 4]>> {
    let mut cutting = Vec::new();
    for plane in planes {
        // Distance of the nearest and of the farthest corner.
        let [mut low, mut high] = [plane[3]; 2];
        for axis in 0..3 {
            let ends = [0, 1].map(|end| plane[axis] * bbox[2 * axis + end] as f64);
            low += ends[0].min(ends[1]);
            high += ends[0].max(ends[1]);
        }
        if high <= 0.0 {
            return None;
        }
        if low <= 0.0 {
            cutting.push(*plane);
        }
    }
    Some(cutting)
}

/// Where a ray enters the box, as a multiple of its direction, if before `max_dist`.
pub fn ray_intersects_bbox(
    bbox: &Bbox,
    origin: [f64; 3],
    inv_dir: [f64; 3],
    max_dist: f64,
) -> Option<f64> {
    let mut tmin = 0.0f64;
    let mut tmax = max_dist;

    for i in 0..3 {
        let t1 = (bbox[i * 2] - origin[i]) * inv_dir[i];
        let t2 = (bbox[i * 2 + 1] - origin[i]) * inv_dir[i];

        tmin = tmin.max(t1.min(t2));
        tmax = tmax.min(t1.max(t2));
    }

    if tmax >= tmin && tmin < max_dist {
        Some(tmin)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(count: usize) -> Vec<BspItem> {
        (0..count)
            .map(|i| {
                let x = i as f32 * 10.0;
                BspItem {
                    id: InstanceId(i),
                    bbox: [x - 1.0, x + 1.0, -1.0, 1.0, -1.0, 1.0],
                }
            })
            .collect()
    }

    fn query(root: &BspNode, planes: &[[f64; 4]]) -> Vec<usize> {
        let mut found = Vec::new();
        query_world_frustum(root, planes, &mut |id| found.push(id.0));
        found
    }

    #[test]
    fn one_instance_is_its_own_tree() {
        let root = build_bsp(&mut row(1));
        assert!(matches!(
            root,
            BspNode::Inst {
                instance: InstanceId(0),
                ..
            }
        ));
    }

    #[test]
    fn instances_far_apart_are_split_and_found_in_order() {
        let mut items = row(10);
        items.reverse();
        let root = build_bsp(&mut items);
        assert!(matches!(root, BspNode::Node { .. }));
        assert_eq!(query(&root, &[]), (0..10).collect::<Vec<_>>());
    }

    #[test]
    fn instances_in_the_same_place_share_a_leaf() {
        let mut items = [row(1)[0]; 5];
        let root = build_bsp(&mut items);
        assert!(matches!(root, BspNode::Leaf { instances, .. } if instances.len() == 5));
    }

    #[test]
    fn nodes_outside_a_plane_are_skipped() {
        let root = build_bsp(&mut row(64));
        let found = query(&root, &[[1.0, 0.0, 0.0, -315.0]]); // x >= 315
        assert!((32..64).all(|i| found.contains(&i)), "{found:?}");
        assert!(found.len() < 48, "{found:?}");
    }
}
