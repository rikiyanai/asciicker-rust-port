// The part of an Emscripten module that the map editor of Numabe uses, around the renderer of the
// port. scripts/build-web-classic.sh puts this after the code of wasm-bindgen, in one function.
const Module = (globalThis.Module ??= {});
Module.print ??= (text) => console.log(text);
Module.printErr ??= (text) => console.warn(text);

Module.cwrap = (name, _result, types = []) => {
  const call = wasm_bindgen[name];
  if (!call) throw new Error(`there is no function ${name}`);
  return (...values) =>
    call(...types.map((type, i) => (type === "string" ? String(values[i] ?? "") : Number(values[i]))));
};
Module.ccall = (name, result, types, values) => Module.cwrap(name, result, types)(...values);

Module.FS = {
  mkdir() {},
  mkdirTree() {},
  writeFile(path, content) {
    const bytes = typeof content === "string" ? new TextEncoder().encode(content) : content;
    wasm_bindgen.writeFile(path, new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength));
  },
};

(async () => {
  const load = async (name) => {
    const answer = await fetch(Module.locateFile?.(name, "") ?? name);
    if (!answer.ok) throw new Error(`${name}: ${answer.status} ${answer.statusText}`);
    return answer.arrayBuffer();
  };
  const [code, pack] = await Promise.all([
    Module.wasmBinary ?? load("index.wasm"),
    Module.getPreloadedPackage?.("index.data", 0) ?? load("index.data"),
  ]);
  const { memory } = await wasm_bindgen({ module_or_path: code });
  Object.defineProperty(Module, "HEAPU8", { get: () => new Uint8Array(memory.buffer) });
  wasm_bindgen.addPack(new Uint8Array(pack));
  Module.onRuntimeInitialized?.();
})().catch((error) => {
  Module.printErr(String(error));
  Module.onAbort?.(error);
});
