struct BlitParams {
    dst_size: vec2<f32>,
    dst_origin: vec2<f32>,
    layer_rect: vec4<f32>,
    opacity: vec4<f32>,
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
    let src = textureLoad(layer_tex, vec2<i32>(ix, iy), 0);
    return src * params.opacity.x;
}
