//! Deterministic row-parallel helpers for the CPU pipeline.
//!
//! Every helper hands each task its own rows, so results never depend on
//! scheduling or thread count.

use std::ops::Range;
use std::sync::Mutex;

use bevy::app::{TaskPoolOptions, TaskPoolPlugin};
use bevy::tasks::{ComputeTaskPool, ParallelSliceMut, TaskPool, available_parallelism};

/// Threads for everything that draws: with the calling one, as many as the processor runs at
/// once. Bevy would reserve half of them for loading, which is idle while the game is played.
pub fn task_pools() -> TaskPoolPlugin {
    let mut task_pool_options = TaskPoolOptions::default();
    task_pool_options.compute.min_threads = available_parallelism().saturating_sub(1).max(1);
    TaskPoolPlugin { task_pool_options }
}

fn pool() -> &'static ComputeTaskPool {
    ComputeTaskPool::get_or_init(TaskPool::default)
}

/// Whether two ranges have something in common.
#[inline(always)]
pub fn overlap(a: &Range<i32>, b: &Range<i32>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Height of the bands that `rows` rows are split into: at least `min`, but enough bands to share
/// the work evenly.
pub fn band_rows(rows: usize, min: usize) -> usize {
    rows.div_ceil(32).max(min)
}

/// Run `f` on every item. Threads take the items one by one, and the calling thread helps, so
/// a late or busy thread holds nothing up.
pub fn par_each<T: Send>(items: &mut [T], f: impl Fn(&mut T) + Sync) {
    let helpers = pool().thread_num().min(items.len().saturating_sub(1));
    let queue = Mutex::new(items.iter_mut());
    let work = || {
        loop {
            let item = queue.lock().unwrap().next();
            let Some(item) = item else { return };
            f(item);
        }
    };
    let work = &work;
    pool().scope(|scope| {
        for _ in 0..helpers {
            scope.spawn(async move { work() });
        }
        work();
    });
}

/// Fill `out` (row-major, `width` wide) with `f(x, y)`.
pub fn par_fill_cells<T: Send>(out: &mut [T], width: usize, f: impl Fn(usize, usize) -> T + Sync) {
    par_rows(out, width, 4, |first_row, rows| {
        for (i, cell) in rows.iter_mut().enumerate() {
            *cell = f(i % width, first_row + i / width);
        }
    });
}

/// Run `f(first_row, rows)` on bands of `band` rows of `out`.
pub fn par_rows<T: Send>(
    mut out: &mut [T],
    width: usize,
    band: usize,
    f: impl Fn(usize, &mut [T]) + Sync,
) {
    if out.is_empty() {
        return;
    }
    out.par_chunk_map_mut(pool(), width * band, |chunk, rows| f(chunk * band, rows));
}
