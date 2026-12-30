// Compile while bytes arrive. The old loader held every chunk, a Blob and
// the joined bytes at the same time, right before starting the game.
export async function readGameFile(response, size, progress, wasm = false, onBytes, decodedSize = wasm) {
  let received = 0;
  let percent = 0;
  const count = chunk => {
    received += chunk.byteLength;
    onBytes?.();
    const next = size ? Math.min(99, Math.floor(received * 100 / size)) : 0;
    if (next > percent) {
      percent = next;
      progress(percent / 100);
    }
  };
  let result;
  const canCount = response.body && typeof TransformStream !== "undefined";
  const counted = () => response.body.pipeThrough(new TransformStream({
    transform(chunk, controller) {
      count(chunk);
      controller.enqueue(chunk);
    },
  }));
  if (wasm && canCount && WebAssembly.compileStreaming) {
    result = await WebAssembly.compileStreaming(new Response(counted(), {
      headers: { "Content-Type": "application/wasm" },
    }));
  } else if (response.body && Number.isSafeInteger(size) && size > 0 &&
             size <= 128 * 1024 * 1024 && (decodedSize || !response.headers.has("Content-Encoding"))) {
    const bytes = new Uint8Array(size);
    const reader = response.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (received + value.length > size) {
        await reader.cancel();
        throw new Error("Game download exceeds the expected size");
      }
      bytes.set(value, received);
      count(value);
    }
    if (received !== size) throw new Error("Incomplete game download");
    result = bytes;
  } else {
    // Chunked transfers and compressed packs have no reliable decoded length.
    size = 0;
    const body = canCount && onBytes ? new Response(counted()) : response;
    result = new Uint8Array(await body.arrayBuffer());
  }
  progress(1);
  return result;
}
