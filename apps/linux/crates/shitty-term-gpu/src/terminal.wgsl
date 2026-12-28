// Terminal widget shader. All fragment outputs are premultiplied alpha;
// the pipeline blends with One / OneMinusSrcAlpha.
//
// Instance kinds: 0 background, 1 glyph (atlas R8), 2 underline,
// 3 cursor, 4 sixel image, 5 strike/overline.

struct Uniforms {
    viewport: vec2<f32>,
    scale: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(1) @binding(0) var image_tex: texture_2d<f32>;

struct VertexInput {
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec4<f32>,
    @location(3) kind: u32,
    @location(4) style: u32,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) rect: vec4<f32>,
    @location(3) local: vec2<f32>,
    @location(4) @interpolate(flat) kind: u32,
    @location(5) @interpolate(flat) style: u32,
};

@vertex
fn vs_main(in: VertexInput, @builtin(vertex_index) vi: u32) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let local = corners[vi];
    let pos_logical = in.rect.xy + local * in.rect.zw;
    let pos_phys = pos_logical * u.scale;
    let clip = vec2<f32>(
        pos_phys.x / u.viewport.x * 2.0 - 1.0,
        1.0 - pos_phys.y / u.viewport.y * 2.0,
    );
    var out: VertexOutput;
    out.position = vec4<f32>(clip, 0.0, 1.0);
    out.color = in.color;
    out.uv = in.uv.xy + local * in.uv.zw;
    out.rect = in.rect;
    out.local = local;
    out.kind = in.kind;
    out.style = in.style;
    return out;
}

fn premul(color: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(color.rgb * color.a, color.a);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let local = in.local;
    switch in.kind {
        case 0u: {
            return premul(in.color);
        }
        case 1u: {
            let coverage = textureSample(atlas_tex, samp, in.uv).r;
            var color = in.color;
            color.a = color.a * coverage;
            return premul(color);
        }
        case 2u: {
            let bottom_px = (1.0 - local.y) * in.rect.w;
            var mask = false;
            switch in.style {
                case 1u: { mask = bottom_px < 2.0; }
                case 2u: { mask = bottom_px < 2.0 || (bottom_px >= 4.0 && bottom_px < 6.0); }
                case 3u: {
                    let wave = 0.75 + 0.12 * sin(local.x * 6.2831853 * 3.0);
                    mask = abs(local.y - wave) < 0.08;
                }
                case 4u: { mask = bottom_px < 2.0 && fract(local.x * 8.0) < 0.5; }
                case 5u: { mask = bottom_px < 2.0 && fract(local.x * 4.0) < 0.7; }
                default: { mask = false; }
            }
            if (!mask) { discard; }
            return premul(in.color);
        }
        case 3u: {
            var mask = false;
            switch in.style {
                case 1u: { mask = true; }
                case 2u: {
                    let dx = min(local.x, 1.0 - local.x) * in.rect.z;
                    let dy = min(local.y, 1.0 - local.y) * in.rect.w;
                    mask = min(dx, dy) < 1.5;
                }
                case 3u: { mask = (1.0 - local.y) * in.rect.w < 2.0; }
                case 4u: { mask = local.x * in.rect.z < 2.0; }
                default: { mask = false; }
            }
            if (!mask) { discard; }
            return premul(in.color);
        }
        case 4u: {
            let color = textureSample(image_tex, samp, in.uv);
            return premul(color);
        }
        case 5u: {
            var mask = false;
            switch in.style {
                case 0u: { mask = abs(local.y - 0.55) < 0.06; }
                case 1u: { mask = local.y < 0.10; }
                default: { mask = false; }
            }
            if (!mask) { discard; }
            return premul(in.color);
        }
        default: { discard; }
    }
}
