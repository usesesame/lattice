struct Viewport {
    size: vec2<f32>,
    origin: vec2<f32>,
}

struct GradientStop {
    premul_color: vec4<f32>,
    stop_pos: vec4<f32>,
}

struct ClipShape {
    rect: vec4<f32>,
    radii: vec4<f32>,
    inv0: vec4<f32>,
    inv1: vec4<f32>,
}

struct Primitive {
    meta0: vec4<u32>,
    meta1: vec4<u32>,
    quad: vec4<f32>,
    rect: vec4<f32>,
    radii: vec4<f32>,
    aux_rect: vec4<f32>,
    aux_radii: vec4<f32>,
    extra: vec4<f32>,
    inv0: vec4<f32>,
    inv1: vec4<f32>,
    color0: vec4<f32>,
    color1: vec4<f32>,
    color2: vec4<f32>,
    color3: vec4<f32>,
}

const KIND_FILL: u32 = 0u;
const KIND_LINEAR_GRADIENT: u32 = 1u;
const KIND_BORDER: u32 = 2u;
const KIND_SHADOW: u32 = 3u;
const KIND_MASK: u32 = 4u;
const KIND_PICTURE: u32 = 5u;

const FLAG_IDENTITY: u32 = 1u;
const FLAG_SHADOW_INSET: u32 = 2u;
const FLAG_BORDER_UNIFORM: u32 = 4u;

const SQRT_2: f32 = 1.41421356;

@group(0) @binding(0) var<uniform> viewport: Viewport;
@group(0) @binding(1) var<storage, read> primitives: array<Primitive>;
@group(0) @binding(2) var<storage, read> gradient_stops: array<GradientStop>;
@group(0) @binding(3) var<storage, read> clip_shapes: array<ClipShape>;
@group(0) @binding(4) var atlas_tex: texture_2d<f32>;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) instance_idx: u32,
}

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> VertexOut {
    let prim = primitives[instance_index];
    var corner = vec2<f32>(prim.quad.x, prim.quad.y);
    switch vertex_index {
        case 0u: {
            corner = vec2<f32>(prim.quad.x, prim.quad.y);
        }
        case 1u: {
            corner = vec2<f32>(prim.quad.z, prim.quad.y);
        }
        case 2u: {
            corner = vec2<f32>(prim.quad.x, prim.quad.w);
        }
        case 3u: {
            corner = vec2<f32>(prim.quad.z, prim.quad.y);
        }
        case 4u: {
            corner = vec2<f32>(prim.quad.z, prim.quad.w);
        }
        default: {
            corner = vec2<f32>(prim.quad.x, prim.quad.w);
        }
    }
    let ndc_x = ((corner.x - viewport.origin.x) / viewport.size.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - ((corner.y - viewport.origin.y) / viewport.size.y) * 2.0;
    var out: VertexOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.instance_idx = instance_index;
    return out;
}

fn rounded_distance(rect: vec4<f32>, r: vec4<f32>, px: f32, py: f32) -> f32 {
    let x0 = rect.x;
    let y0 = rect.y;
    let w = rect.z;
    let h = rect.w;
    let hx = w * 0.5;
    let hy = h * 0.5;
    let dx = px - (x0 + hx);
    let dy = py - (y0 + hy);
    let min_h = min(hx, hy);
    if (r.x <= min_h && r.y <= min_h && r.z <= min_h && r.w <= min_h) {
        var k = r.x;
        if (dx >= 0.0 && dy < 0.0) {
            k = r.y;
        } else if (dx >= 0.0 && dy >= 0.0) {
            k = r.z;
        } else if (dx < 0.0 && dy >= 0.0) {
            k = r.w;
        }
        k = min(min(k, max(hx, 0.0)), max(hy, 0.0));
        let qx = abs(dx) - hx + k;
        let qy = abs(dy) - hy + k;
        let outside = length(vec2<f32>(max(qx, 0.0), max(qy, 0.0)));
        let inside = min(max(qx, qy), 0.0);
        return outside + inside - k;
    }
    let x1 = x0 + w;
    let y1 = y0 + h;
    let ox = max(x0 - px, px - x1);
    let oy = max(y0 - py, py - y1);
    var d = max(ox, oy);
    if (ox > 0.0 && oy > 0.0) {
        d = length(vec2<f32>(ox, oy));
    }
    if (r.x > 0.0 && px < x0 + r.x && py < y0 + r.x) {
        d = max(d, length(vec2<f32>(px - (x0 + r.x), py - (y0 + r.x))) - r.x);
    }
    if (r.y > 0.0 && px > x1 - r.y && py < y0 + r.y) {
        d = max(d, length(vec2<f32>(px - (x1 - r.y), py - (y0 + r.y))) - r.y);
    }
    if (r.z > 0.0 && px > x1 - r.z && py > y1 - r.z) {
        d = max(d, length(vec2<f32>(px - (x1 - r.z), py - (y1 - r.z))) - r.z);
    }
    if (r.w > 0.0 && px < x0 + r.w && py > y1 - r.w) {
        d = max(d, length(vec2<f32>(px - (x0 + r.w), py - (y1 - r.w))) - r.w);
    }
    return d;
}

fn axis_span(pos: f32, start: f32, len: f32, step: f32) -> f32 {
    let abs_step = abs(step);
    if (abs_step <= 1e-12) {
        return select(0.0, 1.0, pos >= start && pos <= start + len);
    }
    let left = (start - pos) / abs_step;
    let right = (start + len - pos) / abs_step;
    return max(min(right, 0.5) - max(left, -0.5), 0.0);
}

fn shape_coverage(
    rect: vec4<f32>,
    r: vec4<f32>,
    lx: f32,
    ly: f32,
    inv0: vec4<f32>,
    inv1: vec4<f32>,
    is_identity: bool,
) -> f32 {
    if (rect.z <= 0.0 || rect.w <= 0.0) {
        return 0.0;
    }
    if (is_identity || (inv0.x == 1.0 && inv0.y == 0.0 && inv1.x == 0.0 && inv1.y == 1.0)) {
        return clamp(0.5 - rounded_distance(rect, r, lx, ly), 0.0, 1.0);
    }
    let a = inv0.x;
    let c = inv0.y;
    let b = inv1.x;
    let d = inv1.y;
    if (b == 0.0 && c == 0.0 && r.x == 0.0 && r.y == 0.0 && r.z == 0.0 && r.w == 0.0) {
        return axis_span(lx, rect.x, rect.z, a) * axis_span(ly, rect.y, rect.w, d);
    }
    let reach = 0.5 * (abs(a) + abs(b) + abs(c) + abs(d));
    let dist = rounded_distance(rect, r, lx, ly);
    if (abs(dist) > reach) {
        return select(0.0, 1.0, dist < 0.0);
    }
    var inside = 0u;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let u = (f32(i) - 1.5) * 0.25;
        for (var j = 0u; j < 4u; j = j + 1u) {
            let v = (f32(j) - 1.5) * 0.25;
            let sx = lx + a * u + c * v;
            let sy = ly + b * u + d * v;
            if (rounded_distance(rect, r, sx, sy) <= 0.0) {
                inside = inside + 1u;
            }
        }
    }
    return f32(inside) / 16.0;
}

fn erf_approx(x: f32) -> f32 {
    let ax = abs(x);
    if (ax > 6.0) {
        return select(-1.0, 1.0, x >= 0.0);
    }
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let y = 1.0
        - (((((1.0614054 * t - 1.4531521) * t) + 1.4214138) * t - 0.28449674) * t
            + 0.2548296)
            * t
            * exp(-ax * ax);
    return select(-y, y, x >= 0.0);
}

fn premul(color: vec4<f32>, cov: f32) -> vec4<f32> {
    let a = color.a * cov;
    return vec4<f32>(color.rgb * a, a);
}

fn gradient_at(offset: u32, count: u32, t: f32) -> vec4<f32> {
    let first = gradient_stops[offset];
    if (count <= 1u || t <= first.stop_pos.x) {
        return first.premul_color;
    }
    let last = gradient_stops[offset + count - 1u];
    if (t >= last.stop_pos.x) {
        return last.premul_color;
    }
    var lo = 0u;
    var hi = count - 1u;
    while (lo + 1u < hi) {
        let mid = (lo + hi) >> 1u;
        if (t <= gradient_stops[offset + mid].stop_pos.x) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let a = gradient_stops[offset + lo];
    let b = gradient_stops[offset + hi];
    let span = b.stop_pos.x - a.stop_pos.x;
    if (span <= 0.0) {
        return b.premul_color;
    }
    let k = clamp((t - a.stop_pos.x) / span, 0.0, 1.0);
    return mix(a.premul_color, b.premul_color, k);
}

fn eval_clips(offset: u32, count: u32, px: f32, py: f32) -> f32 {
    var cov = 1.0;
    for (var i = 0u; i < count; i = i + 1u) {
        let clip = clip_shapes[offset + i];
        let is_id = clip.inv0.w > 0.5;
        let lx = select(clip.inv0.x * px + clip.inv0.y * py + clip.inv0.z, px, is_id);
        let ly = select(clip.inv1.x * px + clip.inv1.y * py + clip.inv1.z, py, is_id);
        cov = cov * shape_coverage(clip.rect, clip.radii, lx, ly, clip.inv0, clip.inv1, is_id);
        if (cov <= 0.0) {
            return 0.0;
        }
    }
    return cov;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let prim = primitives[in.instance_idx];
    let px = in.pos.x + viewport.origin.x;
    let py = in.pos.y + viewport.origin.y;
    let clip_cov = eval_clips(prim.meta0.z, prim.meta0.w, px, py);
    if (clip_cov <= 0.0) {
        discard;
    }

    let kind = prim.meta0.x;
    if (kind == KIND_MASK || kind == KIND_PICTURE) {
        let ix = i32(floor(px - prim.rect.x));
        let iy = i32(floor(py - prim.rect.y));
        let mw = i32(prim.rect.z);
        let mh = i32(prim.rect.w);
        if (ix < 0 || iy < 0 || ix >= mw || iy >= mh) {
            discard;
        }
        let texel = vec2<i32>(i32(prim.aux_rect.x) + ix, i32(prim.aux_rect.y) + iy);
        let cov = textureLoad(atlas_tex, texel, 0).r;
        if (kind == KIND_PICTURE) {
            let color = vec4<f32>(
                cov,
                textureLoad(atlas_tex, texel + vec2<i32>(mw, 0), 0).r,
                textureLoad(atlas_tex, texel + vec2<i32>(0, mh), 0).r,
                textureLoad(atlas_tex, texel + vec2<i32>(mw, mh), 0).r,
            );
            return color * clip_cov;
        }
        if (cov <= 0.0) {
            discard;
        }
        return premul(prim.color0, cov * clip_cov);
    }

    let flags = prim.meta0.y;
    let is_id = (flags & FLAG_IDENTITY) != 0u;
    let lx = select(prim.inv0.x * px + prim.inv0.y * py + prim.inv0.z, px, is_id);
    let ly = select(prim.inv1.x * px + prim.inv1.y * py + prim.inv1.z, py, is_id);

    if (kind == KIND_FILL) {
        let cov = shape_coverage(prim.rect, prim.radii, lx, ly, prim.inv0, prim.inv1, is_id);
        if (cov <= 0.0) {
            discard;
        }
        return premul(prim.color0, cov * clip_cov);
    }

    if (kind == KIND_LINEAR_GRADIENT) {
        let cov = shape_coverage(prim.rect, prim.radii, lx, ly, prim.inv0, prim.inv1, is_id);
        if (cov <= 0.0) {
            discard;
        }
        let cx = prim.aux_rect.x;
        let cy = prim.aux_rect.y;
        let dx = prim.aux_rect.z;
        let dy = prim.aux_rect.w;
        let len = max(prim.aux_radii.x, 1e-3);
        var t = ((lx - cx) * dx + (ly - cy) * dy) / len + 0.5;
        if prim.aux_radii.y > 0.0 {
            let gx = lx - cx;
            let gy = cy - ly;
            if (gx == 0.0 && gy == 0.0) {
                t = fract(-prim.aux_radii.z);
            } else {
                t = fract(atan2(gx, gy) / 6.28318530718 - prim.aux_radii.z);
            }
        }
        let color = gradient_at(prim.meta1.x, prim.meta1.y, t);
        return color * (cov * clip_cov);
    }

    if (kind == KIND_BORDER) {
        let outer_cov = shape_coverage(prim.rect, prim.radii, lx, ly, prim.inv0, prim.inv1, is_id);
        let inner_cov = shape_coverage(prim.aux_rect, prim.aux_radii, lx, ly, prim.inv0, prim.inv1, is_id);
        let ring = outer_cov * (1.0 - inner_cov);
        if (ring <= 0.0) {
            discard;
        }
        var color = prim.color0;
        if ((flags & FLAG_BORDER_UNIFORM) == 0u) {
            let d0 = (ly - prim.rect.y) / max(prim.extra.x, 1e-3);
            let d1 = (prim.rect.x + prim.rect.z - lx) / max(prim.extra.y, 1e-3);
            let d2 = (prim.rect.y + prim.rect.w - ly) / max(prim.extra.z, 1e-3);
            let d3 = (lx - prim.rect.x) / max(prim.extra.w, 1e-3);
            var best_d = 3.4028234e38;
            var has_best = false;
            if (prim.extra.x > 0.0) {
                best_d = d0;
                color = prim.color0;
                has_best = true;
            }
            if (prim.extra.y > 0.0 && (!has_best || d1 < best_d)) {
                best_d = d1;
                color = prim.color1;
                has_best = true;
            }
            if (prim.extra.z > 0.0 && (!has_best || d2 < best_d)) {
                best_d = d2;
                color = prim.color2;
                has_best = true;
            }
            if (prim.extra.w > 0.0 && (!has_best || d3 < best_d)) {
                color = prim.color3;
            }
        }
        return premul(color, ring * clip_cov);
    }

    if (kind == KIND_SHADOW) {
        let sigma = prim.extra.x;
        var soft = 0.0;
        if (prim.rect.z > 0.0 && prim.rect.w > 0.0) {
            if (sigma < 0.01) {
                soft = shape_coverage(prim.rect, prim.radii, lx, ly, prim.inv0, prim.inv1, is_id);
            } else {
                let d = rounded_distance(prim.rect, prim.radii, lx, ly);
                soft = 0.5 * (1.0 - erf_approx(d / (sigma * SQRT_2)));
            }
        }
        let clip_c = shape_coverage(prim.aux_rect, prim.aux_radii, lx, ly, prim.inv0, prim.inv1, is_id);
        let inset = (flags & FLAG_SHADOW_INSET) != 0u;
        let c = select(soft * (1.0 - clip_c), (1.0 - soft) * clip_c, inset);
        if (c <= 0.001) {
            discard;
        }
        return premul(prim.color0, c * clip_cov);
    }

    discard;
}
