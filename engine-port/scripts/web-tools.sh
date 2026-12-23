# For the scripts that build for browsers: how to get from the source to small WebAssembly.
# Needs `rustup target add wasm32-unknown-unknown`, wasm-bindgen in the version of Cargo.lock and
# wasm-opt (binaryen). WASM_BINDGEN and WASM_OPT name them if they are not in PATH, ASCIICKER the
# game for this computer if it is already built.

target=wasm32-unknown-unknown

# build_wasm BINARY OUT_DIR NAME WASM_BINDGEN_TARGET [CARGO_ARGUMENT...]
build_wasm() {
  local binary=$1 out=$2 name=$3 kind=$4
  shift 4
  local bindgen=${WASM_BINDGEN:-wasm-bindgen} wanted found
  wanted=$(grep -A1 '^name = "wasm-bindgen"' Cargo.lock | tr -d '\r' | sed -n 's/^version = "\(.*\)"/\1/p')
  found=$("$bindgen" --version | tr -d '\r')
  if [ "$found" != "wasm-bindgen $wanted" ]; then
    echo "wasm-bindgen $wanted is needed, not $found" >&2
    return 1
  fi
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C target-feature=+simd128" \
    cargo build --profile web --target $target --bin "$binary" "$@" \
    ${WEB_TARGET_DIR:+--target-dir "$WEB_TARGET_DIR"}
  "$bindgen" --target "$kind" --no-typescript --out-dir "$out" --out-name "$name" \
    "${WEB_TARGET_DIR:-target}/$target/web/$binary.wasm"
  "${WASM_OPT:-wasm-opt}" -O3 --enable-simd --enable-bulk-memory --enable-nontrapping-float-to-int \
    --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue \
    "$out/${name}_bg.wasm" -o "$out/${name}_bg.wasm"
}
