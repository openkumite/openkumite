// Triangles as the PS2's GS draws them (`gs.rs`). Colours are gamma values; alpha 1 is the GS's 128.
struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) fog: vec4<f32>,
    @location(3) @interpolate(flat) look: vec2<u32>,
}

@vertex
fn vs(@location(0) pos: vec4<f32>, @location(1) uv: vec2<f32>, @location(2) color: vec4<f32>, @location(3) fog: vec4<f32>, @location(4) look: vec4<u32>) -> Out {
    return Out(pos, uv, color, fog, look.xy);
}

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(0) var smp: sampler;

const ONE = 255.0 / 128.0;

// The pixel's colour, and its alpha (up to 2).
fn pixel(in: Out) -> vec4<f32> {
    let t = textureSample(tex, smp, in.uv);
    let f = in.look.x;
    var c = vec4(in.color.rgb, in.color.a * ONE);
    if (f & 4u) != 0u {
        let a = t.a * ONE;
        let own = (f & 8u) != 0u;
        switch f & 3u {
            case 0u: { c = vec4(t.rgb * in.color.rgb * ONE, select(c.a, a * c.a, own)); }
            case 1u: { c = vec4(t.rgb, select(c.a, a, own)); }
            case 2u: { c = vec4(t.rgb * in.color.rgb * ONE + in.color.a, select(c.a, a + c.a, own)); }
            default: { c = vec4(t.rgb * in.color.rgb * ONE + in.color.a, select(c.a, a, own)); }
        }
    }
    if (f & 16u) != 0u && c.a * 128.0 < f32(in.look.y) + 0.5 {
        discard;
    }
    return vec4(mix(min(c.rgb, vec3(1.0)), in.fog.rgb, in.fog.a), c.a);
}

// The colour as it is: the blending takes a fixed alpha, or none.
@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return pixel(in);
}

// The colour times its alpha.
@fragment
fn fs_times(in: Out) -> @location(0) vec4<f32> {
    let c = pixel(in);
    return vec4(c.rgb * c.a, c.a);
}
