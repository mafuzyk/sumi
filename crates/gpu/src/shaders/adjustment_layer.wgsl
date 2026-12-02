// Persistent non-destructive adjustment layer compositing pass (prepended with blend.wgsl).
// Transforms the accumulated composite below (`below_tex`) in-place inside the dirty scissor rect,
// honouring opacity, all 29 blend modes, an optional layer mask (plus live stroke preview on that
// mask), and optional clipping to the base paint layer (plus its own mask). Premultiplied RGBA.

struct AdjLayerUniform {
    // 0: HSB, 1: BrightnessContrast, 2: Levels, 3: ColorBalance, 4: Grayscale, 5: Invert,
    // 6: Posterize, 7: Curves
    kind: u32,
    blend: u32,
    // bit 0: masked, bit 1: stroke_on_mask, bit 2: stroke_erases, bit 3: clipped, bit 4: clip_masked
    flags: u32,
    opacity: f32,
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    stroke_opacity: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

@group(0) @binding(0) var below_tex: texture_2d<f32>;
@group(0) @binding(1) var mask_tex: texture_2d<f32>;
@group(0) @binding(2) var stroke_tex: texture_2d<f32>;
@group(0) @binding(3) var clip_tex: texture_2d<f32>;
@group(0) @binding(4) var clip_mask_tex: texture_2d<f32>;
@group(0) @binding(5) var lut_tex: texture_2d<f32>;
@group(1) @binding(0) var<uniform> au: AdjLayerUniform;

@vertex
fn vs_adj_layer(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn adj_to_yuv(c: vec3<f32>) -> vec3<f32> {
    let y = dot(c, vec3<f32>(0.299, 0.587, 0.114));
    return vec3<f32>(y, (c.b - y) * 0.565, (c.r - y) * 0.713);
}

fn adj_from_yuv(c: vec3<f32>) -> vec3<f32> {
    let r = c.x + c.z / 0.713;
    let b = c.x + c.y / 0.565;
    let g = (c.x - 0.299 * r - 0.114 * b) / 0.587;
    return vec3<f32>(r, g, b);
}

fn adj_tones(v: f32) -> vec3<f32> {
    let s = max(1.0 - v * 2.0, 0.0);
    let h = max(v * 2.0 - 1.0, 0.0);
    return vec3<f32>(s * s, 1.0 - abs(v * 2.0 - 1.0), h * h);
}

fn adj_mask_grey(c: vec4<f32>) -> f32 {
    return clamp(dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114)), 0.0, 1.0);
}

fn apply_adjustment_rgb(rgb: vec3<f32>) -> vec3<f32> {
    switch (au.kind) {
        // 0: HSB (a.x = hue radians, a.y = saturation, a.z = brightness)
        case 0u: {
            let yuv = adj_to_yuv(rgb);
            let cs = cos(au.a.x);
            let sn = sin(au.a.x);
            let uv = vec2<f32>(yuv.y * cs - yuv.z * sn, yuv.y * sn + yuv.z * cs) * au.a.y;
            return clamp(adj_from_yuv(vec3<f32>(yuv.x + au.a.z, uv)), vec3<f32>(0.0), vec3<f32>(1.0));
        }
        // 1: Brightness / Contrast (a.x = brightness, a.y = contrast)
        case 1u: {
            let k = tan((au.a.y * 0.99 + 1.0) * 0.78539816);
            return clamp((rgb - 0.5) * k + 0.5 + au.a.x, vec3<f32>(0.0), vec3<f32>(1.0));
        }
        // 2: Levels (a.x = in_black, a.y = in_white, a.z = gamma, b.x = out_black, b.y = out_white)
        case 2u: {
            let span = max(au.a.y - au.a.x, 1e-4);
            let norm = clamp((rgb - au.a.x) / span, vec3<f32>(0.0), vec3<f32>(1.0));
            let inv_g = 1.0 / max(au.a.z, 0.05);
            let curved = pow(norm, vec3<f32>(inv_g));
            return clamp(mix(vec3<f32>(au.b.x), vec3<f32>(au.b.y), curved), vec3<f32>(0.0), vec3<f32>(1.0));
        }
        // 3: Color Balance (a = shadows, b = midtones, c = highlights)
        case 3u: {
            var shifted = vec3<f32>(0.0);
            for (var k = 0; k < 3; k++) {
                let w = adj_tones(rgb[k]);
                shifted[k] = clamp(rgb[k] + 0.7 * (w.x * au.a[k] + w.y * au.b[k] + w.z * au.c[k]), 0.0, 1.0);
            }
            let kept_y = adj_to_yuv(rgb).x;
            let moved = adj_to_yuv(shifted);
            return clamp(adj_from_yuv(vec3<f32>(kept_y, moved.y, moved.z)), vec3<f32>(0.0), vec3<f32>(1.0));
        }
        // 4: Grayscale (a.xyz = weights, a.w = amount)
        case 4u: {
            let g = clamp(dot(rgb, au.a.xyz), 0.0, 1.0);
            return mix(rgb, vec3<f32>(g), au.a.w);
        }
        // 5: Invert (a.x = amount)
        case 5u: {
            return mix(rgb, vec3<f32>(1.0) - rgb, au.a.x);
        }
        // 6: Posterize (a.x = levels >= 2)
        case 6u: {
            let steps = max(au.a.x - 1.0, 1.0);
            return clamp(floor(rgb * steps + 0.5) / steps, vec3<f32>(0.0), vec3<f32>(1.0));
        }
        // 7: Curves (256-entry lut_tex: .a is master curve, .rgb are per-channel curves)
        case 7u: {
            let r_in = i32(clamp(round(rgb.r * 255.0), 0.0, 255.0));
            let g_in = i32(clamp(round(rgb.g * 255.0), 0.0, 255.0));
            let b_in = i32(clamp(round(rgb.b * 255.0), 0.0, 255.0));
            let r1 = textureLoad(lut_tex, vec2<i32>(r_in, 0), 0).a;
            let g1 = textureLoad(lut_tex, vec2<i32>(g_in, 0), 0).a;
            let b1 = textureLoad(lut_tex, vec2<i32>(b_in, 0), 0).a;
            let r2 = textureLoad(lut_tex, vec2<i32>(i32(round(r1 * 255.0)), 0), 0).r;
            let g2 = textureLoad(lut_tex, vec2<i32>(i32(round(g1 * 255.0)), 0), 0).g;
            let b2 = textureLoad(lut_tex, vec2<i32>(i32(round(b1 * 255.0)), 0), 0).b;
            return vec3<f32>(r2, g2, b2);
        }
        default: {
            return rgb;
        }
    }
}

@fragment
fn fs_adj_layer(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(pos.xy);
    let below = textureLoad(below_tex, i, 0);
    if (below.a <= 1e-5 || au.opacity <= 0.0) {
        return below;
    }

    var factor = clamp(au.opacity, 0.0, 1.0);
    // Optional layer mask on the adjustment layer (with live stroke preview when painting on it)
    if ((au.flags & 1u) != 0u) {
        var m = textureLoad(mask_tex, i, 0);
        if ((au.flags & 2u) != 0u) {
            let st = textureLoad(stroke_tex, i, 0);
            let sa = clamp(st.a * au.stroke_opacity, 0.0, 1.0);
            if ((au.flags & 4u) != 0u) {
                // Erasing a mask reveals the layer (moves mask grey towards white)
                m = vec4<f32>(mix(m.rgb, vec3<f32>(1.0), sa), 1.0);
            } else if (sa > 0.0) {
                let sc = st.rgb / max(st.a, 1e-5);
                m = vec4<f32>(mix(m.rgb, sc, sa), 1.0);
            }
        }
        factor *= adj_mask_grey(m);
    }

    // Optional clipping to the base paint layer below
    if ((au.flags & 8u) != 0u) {
        var ca = textureLoad(clip_tex, i, 0).a;
        if ((au.flags & 16u) != 0u) {
            ca *= adj_mask_grey(textureLoad(clip_mask_tex, i, 0));
        }
        factor *= clamp(ca, 0.0, 1.0);
    }

    if (factor <= 1e-5) {
        return below;
    }

    let straight = clamp(below.rgb / below.a, vec3<f32>(0.0), vec3<f32>(1.0));
    let adjusted = apply_adjustment_rgb(straight);
    let blended = select(blend_rgb(straight, adjusted, au.blend), adjusted, au.blend == 0u);
    let out_rgb = clamp(mix(straight, blended, factor), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(out_rgb * below.a, below.a);
}
