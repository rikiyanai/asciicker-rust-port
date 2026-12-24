// ASCII glyph compositing shader.
//
// Uses the Mage Core 4-texture approach:
//   t_fore  - foreground color per cell (Rgba8Unorm)
//   t_back  - background color per cell (Rgba8Unorm)
//   t_text  - number of the glyph per cell (R channel = low byte, G = high byte)
//   t_font  - rows of 16 glyphs: code page 437, then the extended glyphs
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
}

@group(1) @binding(0) var<uniform> uniforms: Uniforms;

/// The target encodes what is written to it as sRGB, but the colors are encoded already.
fn decode(color: vec3<f32>) -> vec3<f32> {
    let dark = color / 12.92;
    let bright = pow((color + 0.055) / 1.055, vec3<f32>(2.4));
    return select(bright, dark, color <= vec3<f32>(0.04045));
}

@fragment
fn fragment(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // Pixel center adjustment (Bevy positions are at pixel center, offset by 0.5)
    let p = vec2<i32>(pos.xy - 0.5) - vec2<i32>(uniforms.origin);

    let fw = i32(uniforms.font_width);
    let fh = i32(uniforms.font_height);

    // Cell coordinates (which ASCII cell this pixel belongs to)
    // Y-flip: the CPU rasterizer's sample buffer uses y-up convention
    // (matching C++ render.cpp), but WebGPU screen has y=0 at top.
    // Flip the grid lookup so higher world-z appears higher on screen.
    let grid = vec2<i32>(textureDimensions(t_fore));
    if any(p < vec2<i32>(0)) || any(p >= grid * vec2<i32>(fw, fh)) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let cp = vec2<i32>(p.x / fw, grid.y - 1 - p.y / fh);

    // Local pixel coordinates within the cell
    let lp = vec2<i32>(p.x % fw, p.y % fh);

    // Load cell data from the per-cell textures
    let fore = textureLoad(t_fore, cp, 0);
    let back = textureLoad(t_back, cp, 0);
    let text = textureLoad(t_text, cp, 0);

    let c = i32(text.r * 255.0 + 0.5) + 256 * i32(text.g * 255.0 + 0.5);

    // Font atlas lookup: 16 glyphs in a row
    let fx = c % 16;
    let fy = c / 16;
    let lx = fx * fw + lp.x;
    let ly = fy * fh + lp.y;

    // Sample the font atlas at the computed coordinates
    let font_pixel = textureLoad(t_font, vec2<i32>(lx, ly), 0);

    // How much of the pixel the glyph covers. The font itself only has zero and one.
    let color = mix(back, fore, font_pixel.r);
    return vec4<f32>(decode(color.rgb), color.a);
}
