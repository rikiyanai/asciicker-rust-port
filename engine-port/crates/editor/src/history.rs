//! Undo and redo, port of `urdo.cpp`.
//!
//! Steps are in groups, which can be in groups. One can undo a whole group or go into it and
//! undo what is in there one by one; `depth` says how deep to go in.

use asciicker_sim::a3d::{Instance, MinimapMarker};
use asciicker_sim::map_data::{EnemyGenerator, PlayerStart};

use crate::document::Content;
use crate::materials::{Material, PaletteColors};
use crate::terrain::{Heights, PatchId, Visuals};
use crate::world::InstId;

/// The diagonals of a patch and those around it.
type Diagonals = Vec<(PatchId, u16)>;

/// Something that was changed, with what it takes to change it back. Doing so turns it into
/// the step that changes it once more.
#[derive(Debug, Clone)]
pub enum Step {
    Group(Vec<Step>),
    Patch {
        id: PatchId,
        exists: bool,
        diagonals: Diagonals,
    },
    Heights {
        id: PatchId,
        heights: Box<Heights>,
        diagonals: Diagonals,
    },
    Visuals {
        id: PatchId,
        visuals: Box<Visuals>,
    },
    Diagonal {
        id: PatchId,
        diag: u16,
    },
    Instance {
        id: InstId,
        exists: bool,
    },
    InstanceData {
        id: InstId,
        data: Box<Instance>,
    },
    Material {
        index: usize,
        material: Box<Material>,
    },
    Palette {
        index: usize,
        colors: Box<PaletteColors>,
    },
    Generators(Vec<EnemyGenerator>),
    Markers(Vec<MinimapMarker>),
    Start(Option<PlayerStart>),
    /// Moves all patches back by this many.
    Move {
        x: i32,
        y: i32,
    },
}

impl Step {
    fn swap(&mut self, content: &mut Content, redo: bool) {
        match self {
            Self::Group(steps) if redo => {
                for step in steps {
                    step.swap(content, redo);
                }
            }
            Self::Group(steps) => {
                for step in steps.iter_mut().rev() {
                    step.swap(content, redo);
                }
            }
            Self::Patch {
                id,
                exists,
                diagonals,
            } => {
                if *exists {
                    content.terrain.detach(*id);
                } else {
                    content.terrain.attach(*id);
                }
                *exists = !*exists;
                swap_diagonals(diagonals, content);
            }
            Self::Heights {
                id,
                heights,
                diagonals,
            } => {
                std::mem::swap(&mut content.terrain.patch_mut(*id).height, heights);
                swap_diagonals(diagonals, content);
            }
            Self::Visuals { id, visuals } => {
                std::mem::swap(&mut content.terrain.patch_mut(*id).visual, visuals);
            }
            Self::Diagonal { id, diag } => {
                std::mem::swap(&mut content.terrain.patch_mut(*id).diag, diag);
            }
            Self::Instance { id, exists } => {
                if *exists {
                    content.world.delete(*id);
                } else {
                    content.world.restore(*id, &content.library);
                }
                *exists = !*exists;
            }
            Self::InstanceData { id, data } => {
                let new = std::mem::replace(&mut **data, content.world.get(*id).clone());
                content.world.replace(*id, new, &content.library);
            }
            Self::Material { index, material } => {
                std::mem::swap(&mut content.materials[*index], material);
            }
            Self::Palette { index, colors } => {
                std::mem::swap(&mut content.palettes[*index].colors, colors);
            }
            Self::Generators(generators) => {
                std::mem::swap(&mut content.generators, generators);
            }
            Self::Markers(markers) => std::mem::swap(&mut content.markers, markers),
            Self::Start(start) => std::mem::swap(&mut content.start, start),
            Self::Move { x, y } => {
                content.terrain.translate(*x, *y);
                (*x, *y) = (-*x, -*y);
            }
        }
    }

    fn bytes(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Group(steps) => steps.iter().map(Self::bytes).sum(),
                Self::Patch { diagonals, .. } => size_of_val(&diagonals[..]),
                Self::Heights { diagonals, .. } => {
                    size_of::<Heights>() + size_of_val(&diagonals[..])
                }
                Self::Visuals { .. } => size_of::<Visuals>(),
                Self::InstanceData { .. } => size_of::<Instance>(),
                Self::Material { .. } => size_of::<Material>(),
                Self::Palette { .. } => size_of::<PaletteColors>(),
                Self::Generators(generators) => size_of_val(&generators[..]),
                Self::Markers(markers) => size_of_val(&markers[..]),
                _ => 0,
            }
    }
}

fn swap_diagonals(diagonals: &mut Diagonals, content: &mut Content) {
    for (id, diag) in diagonals {
        std::mem::swap(&mut content.terrain.patch_mut(*id).diag, diag);
    }
}

/// Steps in order. Those before `done` can be undone, the others redone.
#[derive(Debug, Clone, Default)]
struct Level {
    steps: Vec<Step>,
    done: usize,
    /// Where the group of the next deeper level goes back to. It is left out of `steps`.
    inner: usize,
}

#[derive(Debug, Clone)]
pub struct History {
    /// The first one is always there. The others are groups that are open, or that undo or redo
    /// went into.
    levels: Vec<Level>,
    open: usize,
}

impl Default for History {
    fn default() -> Self {
        Self {
            levels: vec![Level::default()],
            open: 0,
        }
    }
}

impl History {
    fn top(&mut self) -> &mut Level {
        self.levels.last_mut().expect("there is always one level")
    }

    pub fn push(&mut self, step: Step) {
        if self.open == 0 {
            self.forget_redo();
        }
        let level = self.top();
        level.steps.truncate(level.done);
        level.steps.push(step);
        level.done += 1;
    }

    pub fn open_group(&mut self) {
        if self.open == 0 {
            self.forget_redo();
        }
        self.open += 1;
        let level = self.top();
        level.inner = level.steps.len();
        self.levels.push(Level::default());
    }

    /// Groups without steps disappear.
    pub fn close_group(&mut self) {
        assert!(self.open > 0, "no group is open");
        self.open -= 1;
        self.leave(true);
    }

    pub fn is_open(&self) -> bool {
        self.open > 0
    }

    /// Put the deepest level back as a group into the one above, done or undone.
    fn leave(&mut self, done: bool) {
        let level = self.levels.pop().expect("a level to leave");
        let outer = self.top();
        outer.done = outer.inner;
        if !level.steps.is_empty() {
            outer.steps.insert(outer.inner, Step::Group(level.steps));
            outer.done += usize::from(done);
        }
    }

    /// Go into the group at `index`.
    fn enter(&mut self, index: usize, done: bool) {
        let level = self.top();
        let Step::Group(steps) = level.steps.remove(index) else {
            unreachable!("only groups are entered");
        };
        level.inner = index;
        level.done = index;
        let done = if done { steps.len() } else { 0 };
        self.levels.push(Level {
            steps,
            done,
            inner: 0,
        });
    }

    /// Something new was done, so what was undone is lost. Groups that undo went into end there.
    fn forget_redo(&mut self) {
        loop {
            let level = self.top();
            level.steps.truncate(level.done);
            if self.levels.len() == 1 {
                return;
            }
            self.leave(true);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn can_undo(&self) -> bool {
        self.open == 0 && self.levels.iter().any(|level| level.done > 0)
    }

    pub fn can_redo(&self) -> bool {
        self.open == 0
            && self
                .levels
                .iter()
                .any(|level| level.done < level.steps.len())
    }

    /// Memory taken by all steps.
    pub fn bytes(&self) -> usize {
        let steps = self.levels.iter().flat_map(|level| &level.steps);
        steps.map(Step::bytes).sum()
    }

    /// Undo the last step, going at most `depth` groups deep to find it. Is there a group
    /// deeper than that in which something was undone, the rest of it is undone as well.
    pub fn undo(&mut self, depth: usize, content: &mut Content) {
        assert!(self.open == 0, "a group is open");
        while self.top().done == 0 && self.levels.len() > 1 {
            self.leave(false);
        }
        while self.levels.len() <= depth {
            let level = self.top();
            match level.done.checked_sub(1) {
                Some(last) if matches!(level.steps[last], Step::Group(_)) => self.enter(last, true),
                _ => break,
            }
        }
        if self.levels.len() <= depth + 1 {
            let level = self.top();
            if level.done > 0 {
                level.done -= 1;
                level.steps[level.done].swap(content, false);
            }
            return;
        }
        while self.levels.len() > depth + 1 {
            let level = self.top();
            for step in level.steps[..level.done].iter_mut().rev() {
                step.swap(content, false);
            }
            self.leave(false);
        }
    }

    pub fn redo(&mut self, depth: usize, content: &mut Content) {
        assert!(self.open == 0, "a group is open");
        while self.top().done == self.top().steps.len() && self.levels.len() > 1 {
            self.leave(true);
        }
        while self.levels.len() <= depth {
            let level = self.top();
            match level.steps.get(level.done) {
                Some(Step::Group(_)) => {
                    let next = level.done;
                    self.enter(next, false);
                }
                _ => break,
            }
        }
        if self.levels.len() <= depth + 1 {
            let level = self.top();
            if let Some(step) = level.steps.get_mut(level.done) {
                step.swap(content, true);
                level.done += 1;
            }
            return;
        }
        while self.levels.len() > depth + 1 {
            let level = self.top();
            for step in &mut level.steps[level.done..] {
                // C++ undoes groups in here instead.
                step.swap(content, true);
            }
            self.leave(true);
        }
    }
}
