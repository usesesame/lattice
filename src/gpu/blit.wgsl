struct Clip {
    rect: vec4<f32>,
    radii: vec4<f32>,
    inv0: vec4<f32>,
    inv1: vec4<f32>,
}

struct BlitParams {
    dst_size: vec2<f32>,
    dst_origin: vec2<f32>,
    layer_rect: vec4<f32>,
    opacity: vec4<f32>,
    u: vec4<f32>,
    v: vec4<f32>,
    stops: array<vec4<f32>, 16>,
    weights: array<vec4<f32>, 25>,
    clips: array<Clip, 64>,
}

@group(0) @binding(0) var<uniform> params: BlitParams;
@group(0) @binding(1) var layer_tex: texture_2d<f32>;

struct BlitOut {
    @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_blit(@builtin(vertex_index) vertex_index: u32) -> BlitOut {
    let x0 = params.layer_rect.x;
    let y0 = params.layer_rect.y;
    let x1 = x0 + params.layer_rect.z;
    let y1 = y0 + params.layer_rect.w;
    var corner = vec2<f32>(x0, y0);
    switch vertex_index {
        case 0u: {
            corner = vec2<f32>(x0, y0);
        }
        case 1u: {
            corner = vec2<f32>(x1, y0);
        }
        case 2u: {
            corner = vec2<f32>(x0, y1);
        }
        case 3u: {
            corner = vec2<f32>(x1, y0);
        }
        case 4u: {
            corner = vec2<f32>(x1, y1);
        }
        default: {
            corner = vec2<f32>(x0, y1);
        }
    }
    let ndc_x = ((corner.x - params.dst_origin.x) / params.dst_size.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - ((corner.y - params.dst_origin.y) / params.dst_size.y) * 2.0;
    var out: BlitOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    return out;
}

fn mirror(p: i32, size: i32) -> i32 {
    let n = 2 * size;
    let q = ((p % n) + n) % n;
    return min(q, n - 1 - q);
}

fn inside(c: Clip, p: vec3<f32>) -> bool {
    let q = vec2<f32>(dot(c.inv0.xyz, p), dot(c.inv1.xyz, p)) - c.rect.xy;
    let size = c.rect.zw;
    if any(q < vec2<f32>(0.0)) || any(q > size) { return false; }
    for (var i = 0u; i < 4u; i++) {
        let r = c.radii[i];
        let x = select(q.x, size.x - q.x, i == 1u || i == 2u);
        let y = select(q.y, size.y - q.y, i >= 2u);
        if x < r && y < r && length(vec2<f32>(x - r, y - r)) > r { return false; }
    }
    return true;
}

@fragment
fn fs_blit(in: BlitOut) -> @location(0) vec4<f32> {
    let px = in.pos.x + params.dst_origin.x;
    let py = in.pos.y + params.dst_origin.y;
    let ix = i32(floor(px - params.layer_rect.x));
    let iy = i32(floor(py - params.layer_rect.y));
    let lw = i32(params.layer_rect.z);
    let lh = i32(params.layer_rect.w);
    if (ix < 0 || iy < 0 || ix >= lw || iy >= lh) {
        discard;
    }
    if params.opacity.w > 0.0 {
        for (var k = 0u; k < u32(params.u.w); k++) {
            if !inside(params.clips[k], vec3<f32>(px, py, 1.0)) { discard; }
        }
        let offset = vec2<i32>(params.u.xy);
        var color = vec4<f32>(0.0);
        let radius = i32(params.u.z) - 1;
        for (var i = -radius; i <= radius; i++) {
            let j = u32(abs(i));
            var pos = vec2<i32>(ix, iy);
            if params.opacity.w == 1.0 {
                pos.x = mirror(ix + i, lw);
            } else {
                pos.y = mirror(iy + i, lh);
            }
            color += textureLoad(layer_tex, pos + offset, 0) * params.weights[j / 4u][j % 4u];
        }
        return color;
    }
    let src = textureLoad(layer_tex, vec2<i32>(ix, iy), 0);
    var alpha = params.opacity.x;
    let count = u32(params.opacity.z);
    if count > 0u {
        let p = vec3<f32>(px, py, 1.0);
        let u = dot(p, params.u.xyz);
        let v = dot(p, params.v.xyz);
        if u < 0.0 || v < 0.0 || u >= 1.0 || v >= 1.0 { discard; }
        let t = 0.5 + (u - 0.5) * params.u.w + (v - 0.5) * params.v.w;
        var a = params.stops[0].xy;
        for (var i = 1u; i < count; i++) {
            let b = params.stops[i].xy;
            if t < b.x {
                if t > a.x { a.y = mix(a.y, b.y, (t - a.x) / (b.x - a.x)); }
                break;
            }
            a = b;
        }
        alpha *= a.y;
    }
    return vec4<f32>(min(src.rgb * params.opacity.y, vec3<f32>(src.a)), src.a) * alpha;
}
