//! The things in a map while it is edited, port of `world_internal.h`, `world_instance.cpp`
//! and `world_editor_ops.cpp`.
//!
//! The order in which C++ saves them comes from its tree of boxes, which changes a little with
//! every edit and is built anew at times. So this is the same tree.

use std::collections::VecDeque;

use asciicker_sim::a3d::Instance;

use crate::assets::Library;
use crate::math::{HEIGHT_SCALE, Ray, next_revision, transform};

pub const VISIBLE: i32 = 0x1;
/// Put it in the tree.
pub const USE_TREE: i32 = 0x2;
/// Not saved.
pub const VOLATILE: i32 = 0x4;

/// Edge of the box of an item.
const ITEM_SIZE: f32 = 5.0;

/// `[x0, x1, y0, y1, z0, z1]`
pub type Bbox = [f32; 6];

/// Names an instance for as long as the document lives, also while it is deleted but can be
/// undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstId(pub u32);

/// Where an instance is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Deleted,
    /// In the list of those outside of the tree.
    Flat,
    Root,
    Node(usize),
}

#[derive(Debug, Clone)]
struct Slot {
    data: Instance,
    bbox: Bbox,
    place: Place,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Child {
    None,
    Node(usize),
    Inst(InstId),
}

#[derive(Debug, Clone)]
struct Node {
    bbox: Bbox,
    /// Leaves have only a list. Other nodes get one when their children are taken.
    is_leaf: bool,
    children: [Child; 2],
    list: VecDeque<InstId>,
}

#[derive(Debug, Clone)]
pub struct World {
    slots: Vec<Slot>,
    flat: VecDeque<InstId>,
    nodes: Vec<Node>,
    root: Child,
    /// Another one after each change, for those who draw it.
    pub revision: u64,
}

impl Default for World {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            flat: VecDeque::new(),
            nodes: Vec::new(),
            root: Child::None,
            revision: next_revision(),
        }
    }
}

impl World {
    pub fn get(&self, id: InstId) -> &Instance {
        &self.slots[id.0 as usize].data
    }

    pub fn bbox(&self, id: InstId) -> Bbox {
        self.slots[id.0 as usize].bbox
    }

    pub fn contains(&self, id: InstId) -> bool {
        let slot = self.slots.get(id.0 as usize);
        slot.is_some_and(|slot| slot.place != Place::Deleted)
    }

    /// Put something new at the end of the list of those outside of the tree.
    pub fn add(&mut self, data: Instance, library: &Library) -> InstId {
        let id = InstId(self.slots.len() as u32);
        let bbox = box_of(&data, library);
        self.slots.push(Slot {
            data,
            bbox,
            place: Place::Flat,
        });
        self.flat.push_back(id);
        self.revision = next_revision();
        id
    }

    /// Take it out. [`Self::restore`] puts it back.
    pub fn delete(&mut self, id: InstId) {
        self.detach(id);
        self.flat.retain(|&other| other != id);
        self.slots[id.0 as usize].place = Place::Deleted;
        self.revision = next_revision();
    }

    pub fn restore(&mut self, id: InstId, library: &Library) {
        self.flat.push_front(id);
        self.slots[id.0 as usize].place = Place::Flat;
        self.attach(id, library);
        self.revision = next_revision();
    }

    /// Change an instance. Returns what it was.
    pub fn replace(&mut self, id: InstId, data: Instance, library: &Library) -> Instance {
        self.detach(id);
        let old = std::mem::replace(&mut self.slots[id.0 as usize].data, data);
        self.attach(id, library);
        self.revision = next_revision();
        old
    }

    /// Change flags or numbers that do not move it.
    pub fn data_mut(&mut self, id: InstId) -> &mut Instance {
        self.revision = next_revision();
        &mut self.slots[id.0 as usize].data
    }

    /// All instances in the order of a saved file.
    pub fn saved_order(&self) -> Vec<InstId> {
        let mut ids: Vec<InstId> = self.flat.iter().copied().collect();
        self.collect(self.root, &mut ids);
        ids
    }

    /// All instances in the order in which C++ numbers them: first the tree.
    pub fn listed_order(&self) -> Vec<InstId> {
        let mut ids = Vec::new();
        self.collect(self.root, &mut ids);
        ids.extend(self.flat.iter().copied());
        ids
    }

    fn collect(&self, child: Child, ids: &mut Vec<InstId>) {
        match child {
            Child::None => {}
            Child::Inst(id) => ids.push(id),
            Child::Node(index) => {
                let node = &self.nodes[index];
                self.collect(node.children[0], ids);
                self.collect(node.children[1], ids);
                ids.extend(&node.list);
            }
        }
    }

    /// Move it from the tree to the front of the list outside of it.
    fn detach(&mut self, id: InstId) {
        match self.slots[id.0 as usize].place {
            Place::Deleted | Place::Flat => return,
            Place::Root => self.root = Child::None,
            Place::Node(index) => {
                let node = &mut self.nodes[index];
                match node.children.iter_mut().find(|c| **c == Child::Inst(id)) {
                    Some(child) => *child = Child::None,
                    None => node.list.retain(|&other| other != id),
                }
            }
        }
        self.flat.push_front(id);
        self.slots[id.0 as usize].place = Place::Flat;
    }

    /// Move it from the list into the tree if it fits in there.
    fn attach(&mut self, id: InstId, library: &Library) {
        let slot = &mut self.slots[id.0 as usize];
        slot.bbox = box_of(&slot.data, library);
        let bbox = slot.bbox;
        if slot.place != Place::Flat {
            return;
        }
        if let Some(node) = self.insert(self.root, id, &bbox) {
            self.flat.retain(|&other| other != id);
            self.slots[id.0 as usize].place = Place::Node(node);
        }
    }

    /// The node that took the instance. Unlike C++ this never uses both children for one.
    fn insert(&mut self, at: Child, id: InstId, bbox: &Bbox) -> Option<usize> {
        let Child::Node(index) = at else {
            return None;
        };
        let outer = &self.nodes[index].bbox;
        let fits =
            (0..3).all(|i| outer[2 * i] <= bbox[2 * i] && outer[2 * i + 1] >= bbox[2 * i + 1]);
        if !fits {
            return None;
        }
        if !self.nodes[index].is_leaf {
            for child in self.nodes[index].children {
                if let Some(node) = self.insert(child, id, bbox) {
                    return Some(node);
                }
            }
            let mut children = self.nodes[index].children.iter_mut();
            if let Some(empty) = children.find(|child| **child == Child::None) {
                *empty = Child::Inst(id);
                return Some(index);
            }
        }
        self.nodes[index].list.push_front(id);
        Some(index)
    }

    /// Build the tree anew. With `boxes`, also measure everything again.
    pub fn rebuild(&mut self, boxes: Option<&Library>) {
        let mut all = self.saved_order();
        self.nodes.clear();
        self.root = Child::None;
        if let Some(library) = boxes {
            for &id in &all {
                let slot = &mut self.slots[id.0 as usize];
                if matches!(slot.data, Instance::Mesh { .. }) {
                    slot.bbox = box_of(&slot.data, library);
                }
            }
        }
        self.flat.clear();
        all.retain(|&id| {
            let in_tree = flags(self.get(id)) & USE_TREE != 0;
            if !in_tree {
                self.flat.push_back(id);
                self.slots[id.0 as usize].place = Place::Flat;
            }
            in_tree
        });
        if !all.is_empty() {
            self.root = self.split(&mut all);
            if let Child::Inst(id) = self.root {
                self.slots[id.0 as usize].place = Place::Root;
            }
        }
        self.revision = next_revision();
    }

    fn sort(&self, ids: &mut [InstId], axis: usize) {
        let middle = |id: InstId| self.bbox(id)[2 * axis] + self.bbox(id)[2 * axis + 1];
        ids.sort_by(|&a, &b| middle(a).total_cmp(&middle(b)));
    }

    fn split(&mut self, ids: &mut [InstId]) -> Child {
        let count = ids.len();
        if let [id] = *ids {
            return Child::Inst(id);
        }
        let mut best: Option<(f32, usize, usize)> = None;
        let mut below = vec![0.0; count];
        let mut whole = 0.0;
        for axis in 0..3 {
            self.sort(ids, axis);
            let mut bbox = self.bbox(ids[0]);
            for (&id, area) in ids.iter().zip(&mut below) {
                bbox = union(&bbox, &self.bbox(id));
                *area = surface(&bbox);
            }
            whole = below[count - 1];
            let mut bbox = self.bbox(ids[count - 1]);
            for i in (1..count).rev() {
                bbox = union(&bbox, &self.bbox(ids[i]));
                let cost = below[i - 1] * i as f32 + surface(&bbox) * (count - i) as f32;
                if best.is_none_or(|(best_cost, ..)| cost < best_cost || best_cost < 0.0) {
                    best = Some((cost, axis, i));
                }
            }
        }
        let boxes = ids.iter().map(|&id| self.bbox(id));
        let bbox = boxes.reduce(|a, b| union(&a, &b)).expect("not empty");
        let index = self.nodes.len();
        self.nodes.push(Node {
            bbox,
            is_leaf: true,
            children: [Child::None; 2],
            list: VecDeque::new(),
        });
        match best {
            Some((cost, axis, at)) if cost + whole * 2.0 <= whole * count as f32 => {
                self.sort(ids, axis);
                let (low, high) = ids.split_at_mut(at);
                let children = [self.split(low), self.split(high)];
                for child in children {
                    if let Child::Inst(id) = child {
                        self.slots[id.0 as usize].place = Place::Node(index);
                    }
                }
                self.nodes[index].is_leaf = false;
                self.nodes[index].children = children;
            }
            _ => {
                for &id in &*ids {
                    self.slots[id.0 as usize].place = Place::Node(index);
                }
                self.nodes[index].list = ids.iter().copied().collect();
            }
        }
        Child::Node(index)
    }

    /// The nearest visible thing in the tree on a ray, which is shortened to end there.
    pub fn hit(&self, ray: &mut Ray, filter: HitFilter, library: &Library) -> Option<InstId> {
        let mut found = None;
        self.hit_in(self.root, ray, filter, library, &mut found);
        found
    }

    fn hit_in(
        &self,
        child: Child,
        ray: &mut Ray,
        filter: HitFilter,
        library: &Library,
        found: &mut Option<InstId>,
    ) {
        match child {
            Child::None => {}
            Child::Inst(id) => self.hit_one(id, ray, filter, library, found),
            Child::Node(index) => {
                let node = &self.nodes[index];
                if ray.meets_box(node.bbox.map(f64::from)) {
                    for child in node.children {
                        self.hit_in(child, ray, filter, library, found);
                    }
                    for &id in &node.list {
                        self.hit_one(id, ray, filter, library, found);
                    }
                }
            }
        }
    }

    fn hit_one(
        &self,
        id: InstId,
        ray: &mut Ray,
        filter: HitFilter,
        library: &Library,
        found: &mut Option<InstId>,
    ) {
        let slot = &self.slots[id.0 as usize];
        let bbox = slot.bbox.map(f64::from);
        if flags(&slot.data) & VISIBLE == 0 || !ray.meets_box(bbox) {
            return;
        }
        let hit = match &slot.data {
            Instance::Mesh { mesh_id, tm, .. } => {
                let mesh = library.mesh(mesh_id);
                mesh.is_some_and(|mesh| mesh.hit(tm, ray, filter.solid_only))
            }
            _ if filter.meshes_only => false,
            Instance::Sprite {
                sprite_name,
                pos,
                yaw,
                anim,
                frame,
                ..
            } => {
                let sprite = library.sprite(sprite_name);
                sprite.is_some_and(|sprite| sprite.hit(*pos, *yaw, *anim, *frame, ray))
            }
            Instance::Item { .. } => match ray.box_range(bbox, 0.0) {
                Some([from, to]) => {
                    let from = if ray.positive_only {
                        from.max(0.0)
                    } else {
                        from
                    };
                    // C++ lets an item in front of which there is something else win.
                    let nearer = from <= to && from <= ray.reach;
                    if nearer {
                        ray.reach = from;
                        ray.hit = ray.at(from);
                    }
                    nearer
                }
                None => false,
            },
        };
        if hit {
            *found = Some(id);
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct HitFilter {
    /// Leave out faces that things can go through.
    pub solid_only: bool,
    pub meshes_only: bool,
}

pub fn flags(data: &Instance) -> i32 {
    let (Instance::Mesh { flags, .. }
    | Instance::Sprite { flags, .. }
    | Instance::Item { flags, .. }) = data;
    *flags
}

pub fn story_id(data: &Instance) -> i32 {
    let (Instance::Mesh { story_id, .. }
    | Instance::Sprite { story_id, .. }
    | Instance::Item { story_id, .. }) = data;
    *story_id
}

/// Where it stands, with raw height.
pub fn position(data: &Instance) -> [f64; 3] {
    match data {
        Instance::Mesh { tm, .. } => [tm[12], tm[13], tm[14]],
        Instance::Sprite { pos, .. } | Instance::Item { pos, .. } => pos.map(f64::from),
    }
}

/// The same thing somewhere else.
pub fn moved(mut data: Instance, by: [f64; 3]) -> Instance {
    match &mut data {
        Instance::Mesh { tm, .. } => {
            for (value, by) in tm[12..15].iter_mut().zip(by) {
                *value += by;
            }
        }
        Instance::Sprite { pos, .. } | Instance::Item { pos, .. } => {
            for (value, by) in pos.iter_mut().zip(by) {
                *value += by as f32;
            }
        }
    }
    data
}

fn box_of(data: &Instance, library: &Library) -> Bbox {
    match data {
        Instance::Mesh { mesh_id, tm, .. } => {
            let point = |v: [f32; 3]| {
                let [x, y, z] = transform(tm, v).map(|v| v as f32);
                [x, x, y, y, z, z]
            };
            let mesh = library.mesh(mesh_id);
            let vertices = mesh.iter().flat_map(|mesh| &mesh.vertices);
            vertices
                .map(|vertex| point(vertex.pos))
                .reduce(|a, b| union(&a, &b))
                .unwrap_or_else(|| point([0.0; 3]))
        }
        Instance::Sprite {
            sprite_name, pos, ..
        } => {
            let extent = library.sprite(sprite_name).map_or([0.0; 6], |s| s.bbox());
            std::array::from_fn(|i| extent[i] + pos[i / 2])
        }
        Instance::Item { pos: [x, y, z], .. } => {
            let half = ITEM_SIZE / 2.0;
            [x - half, x + half, y - half, y + half, *z, z + half]
        }
    }
}

pub fn union(a: &Bbox, b: &Bbox) -> Bbox {
    std::array::from_fn(|i| match i % 2 {
        0 => a[i].min(b[i]),
        _ => a[i].max(b[i]),
    })
}

fn surface(bbox: &Bbox) -> f32 {
    let [x, y, z] = [0, 2, 4].map(|i| bbox[i + 1] - bbox[i]);
    x * y * HEIGHT_SCALE as f32 + y * z + z * x
}
