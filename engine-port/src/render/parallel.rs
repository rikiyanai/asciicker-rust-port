//! Deterministic row-parallel helpers for the CPU pipeline.
//!
//! Every helper hands each task its own rows, so results never depend on
//! scheduling or thread count.

use bevy::tasks::{ComputeTaskPool, ParallelSliceMut, TaskPool};

fn pool() -> &'static ComputeTaskPool {
    ComputeTaskPool::get_or_init(TaskPool::default)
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

/// Like [`par_rows`], over two grids of the same shape.
pub fn par_rows2<A: Send, B: Send>(
    a: &mut [A],
    b: &mut [B],
    width: usize,
    band: usize,
    f: impl Fn(usize, &mut [A], &mut [B]) + Sync,
) {
    assert_eq!(a.len(), b.len());
    if a.is_empty() {
        return;
    }
    let chunk = width * band;
    let f = &f;
    pool().scope(|scope| {
        for (i, (a, b)) in a.chunks_mut(chunk).zip(b.chunks_mut(chunk)).enumerate() {
            scope.spawn(async move { f(i * band, a, b) });
        }
    });
}
