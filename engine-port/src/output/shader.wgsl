// ASCII glyph compositing shader.
//
// Uses the Mage Core 4-texture approach:
//   t_fore  - foreground color per cell (Rgba8Unorm)
//   t_back  - background color per cell (Rgba8Unorm)
//   t_text  - number of the glyph per cell (R channel = low byte, G = high byte)
//   t_font  - rows of 16 glyphs: code page 437, then the extended glyphs
//
// The first three have two pictures, one above the other: that of the grid, and the ground without
// anything that moves. Their spare channels tell how the cells of the first one move by less than a
// cell, see `render/glide.rs`:
//   t_fore.a       - 0 for the ground, half for what moves by itself, 1 for the interface
//   t_back.a       - 1 if one of the cells around it moves by itself
//   t_text.b and a - how far to the right and up, from -1 to 1 cell
//
// The vertex stage is provided by Bevy's built-in fullscreen vertex shader.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

// Texture bindings (group 0)
@group(0) @binding(0) var t_fore: texture_2d<f32>;
@group(0) @binding(1) var t_back: texture_2d<f32>;
@group(0) @binding(2) var t_text: texture_2d<f32>;
@group(0) @binding(3) var t_font: texture_2d<f32>;

// Uniform bindings (group 1)
struct Uniforms {
    font_width: u32,
    font_height: u32,
    origin: vec2<u32>,
    // The way of the ground, as `Shift`.
    cells: vec2<f32>,
    growth: f32,
    slope: f32,
    center: vec2<f32>,
    is_gliding: u32,
    unused: u32,
}

@group(1) @binding(0) var<uniform> uniforms: Uniforms;

/// The target encodes what is written to it as sRGB, but the colors are encoded already.
fn decode(color: vec3<f32>) -> vec3<f32> {
    let dark = color / 12.92;
    let bright = pow((color + 0.055) / 1.055, vec3<f32>(2.4));
    return select(bright, dark, color <= vec3<f32>(0.04045));
}

fn to_pixels(cells: vec2<f32>) -> vec2<i32> {
    return vec2<i32>(floor(cells * vec2<f32>(vec2<u32>(uniforms.font_width, uniforms.font_height)) + 0.5));
}

/// How many pixels a cell of the ground moves to the right and up.
fn ground_shift(cell: vec2<i32>) -> vec2<i32> {
    let way = vec2<f32>(cell) + 0.5 - uniforms.center;
    let nearness = clamp(1.0 - way.y * uniforms.slope, 0.0, 2.0);
    return to_pixels((uniforms.cells + way * uniforms.growth) * nearness);
}

/// Rounds down, also below zero.
fn cell_at(pixel: vec2<i32>, font: vec2<i32>) -> vec2<i32> {
    return vec2<i32>(floor((vec2<f32>(pixel) + 0.5) / vec2<f32>(font)));
}

/// The color of a pixel of a cell, counted from its lower left corner. `cell` is in the textures.
fn glyph_color(cell: vec2<i32>, at: vec2<i32>, font: vec2<i32>) -> vec4<f32> {
    let fore = textureLoad(t_fore, cell, 0);
    let back = textureLoad(t_back, cell, 0);
    let text = textureLoad(t_text, cell, 0);
    let c = i32(text.r * 255.0 + 0.5) + 256 * i32(text.g * 255.0 + 0.5);

    // Font atlas lookup: 16 glyphs in a row, the upper row first
    let place = vec2<i32>(c % 16, c / 16) * font + vec2<i32>(at.x, font.y - 1 - at.y);
    // How much of the pixel the glyph covers. The font itself only has zero and one.
    let color = mix(back.rgb, fore.rgb, textureLoad(t_font, place, 0).r);
    return vec4<f32>(decode(color), 1.0);
}

@fragment
fn fragment(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // Pixel center adjustment (Bevy positions are at pixel center, offset by 0.5)
    let p = vec2<i32>(pos.xy - 0.5) - vec2<i32>(uniforms.origin);

    let font = vec2<i32>(i32(uniforms.font_width), i32(uniforms.font_height));
    let grid = vec2<i32>(textureDimensions(t_fore)) / vec2<i32>(1, 2);
    if any(p < vec2<i32>(0)) || any(p >= grid * font) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    // Y-flip: the CPU rasterizer's sample buffer uses y-up convention
    // (matching C++ render.cpp), but WebGPU screen has y=0 at top.
    let pixel = vec2<i32>(p.x, grid.y * font.y - 1 - p.y);

    // The cell this pixel belongs to if nothing moves
    let own = pixel / font;
    if uniforms.is_gliding == 0u || textureLoad(t_fore, own, 0).a > 0.75 {
        return glyph_color(own, pixel - own * font, font);
    }

    if textureLoad(t_back, own, 0).a > 0.5 {
        for (var i = 0; i < 9; i++) {
            let cell = own + vec2<i32>(i % 3, i / 3) - 1;
            if any(cell < vec2<i32>(0)) || any(cell >= grid) {
                continue;
            }
            let layer = textureLoad(t_fore, cell, 0).a;
            if layer < 0.25 || layer > 0.75 {
                continue;
            }
            let moved = textureLoad(t_text, cell, 0).ba * (255.0 / 127.0) - 1.0;
            let at = pixel - cell * font - to_pixels(moved);
            if all(at >= vec2<i32>(0)) && all(at < font) {
                return glyph_color(cell, at, font);
            }
        }
    }

    // With perspective not all cells of the ground move alike. Between two of them the edge of one
    // goes on.
    let cell = cell_at(pixel - ground_shift(own), font);
    let at = clamp(pixel - cell * font - ground_shift(cell), vec2<i32>(0), font - 1);
    let seen = clamp(cell, vec2<i32>(0), grid - 1);
    return glyph_color(seen + vec2<i32>(0, grid.y), at, font);
}
