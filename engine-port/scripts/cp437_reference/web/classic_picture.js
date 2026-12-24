// The page of the C++ runtime draws from tuples of 48 bytes per cell, which only the renderer
// writes that the Classic game does not have; without them its picture stays black. This makes
// them from the cells of the Classic game: colours, character.
{
  const STRIDE = 48;
  let tuples = 0;
  let room = 0;
  Module._GetFinalGlyphTupleStrideV1 = () => STRIDE;
  Module._GetFinalGlyphTuplesV1 = () => {
    const count = ak_width * ak_height;
    if (count > room) {
      if (tuples) Module._free(tuples);
      tuples = Module._malloc(count * STRIDE);
      room = count;
      Module.HEAPU8.fill(0, tuples, tuples + count * STRIDE);
    }
    const heap = Module.HEAPU8;
    for (let i = 0; i < count; i++) {
      const cell = ak_prev_mem + i * 4;
      const tuple = tuples + i * STRIDE;
      heap[tuple + 18] = heap[cell];
      heap[tuple + 19] = heap[cell + 1];
      heap[tuple + 4] = heap[cell + 2];
    }
    return tuples;
  };
}
