// Geometry is evaluated in oriented pixel coordinates before tone mapping.
// All uniforms are plain vec4s so host and WGSL offsets agree across backends.
struct Settings {
    dims: vec4<f32>,    // source width, height, output width, height
    window: vec4<f32>,  // trimmed extent and origin
    orient: vec4<f32>,  // oriented half extents, straighten zoom, turns
    rotate: vec4<f32>,  // cos, sin, vibrance protection, first output row
    gains: vec4<f32>,   // white balance and exposure, contrast
    tone: vec4<f32>,    // highlights, shadows, whites, blacks
    color: vec4<f32>,   // saturation, vibrance, radial red and blue shifts
    perspective: vec4<f32>,
    radial: vec4<f32>,   // inverse radius squared, distortion, autofit, vignette
}
@group(0) @binding(0) var source: texture_2d<u32>;
@group(0) @binding(1) var<uniform> p: Settings;
@group(0) @binding(2) var<storage, read> gamma_lut: array<u32>;
@group(0) @binding(3) var<storage, read_write> dst: array<vec2<u32>>;

fn row(x: i32, xx: i32, y: i32, dx: f32) -> vec3<f32> {
    let a = vec3<f32>(textureLoad(source, vec2<i32>(x, y), 0).rgb);
    let b = vec3<f32>(textureLoad(source, vec2<i32>(xx, y), 0).rgb);
    return a * (1.0 - dx) + b * dx;
}

fn bilinear(pos: vec2<f32>) -> vec3<f32> {
    let xy = clamp(pos + p.dims.xy * 0.5 - 0.5, vec2<f32>(0.0), p.dims.xy - 1.0);
    let a = vec2<i32>(xy);
    let b = min(a + vec2<i32>(1), vec2<i32>(p.dims.xy) - vec2<i32>(1));
    let f = fract(xy);
    return row(a.x, b.x, a.y, f.x) * (1.0 - f.y)
        + row(a.x, b.x, b.y, f.x) * f.y;
}

@compute @workgroup_size(8, 8)
fn develop(@builtin(global_invocation_id) id: vec3<u32>) {
    let pixel = id.xy + vec2<u32>(0u, u32(p.rotate.w));
    if any(pixel >= vec2<u32>(p.dims.zw)) { return; }
    let local = ((vec2<f32>(pixel) + 0.5) / p.dims.zw * p.window.xy
        + p.window.zw - p.orient.xy) / p.orient.z;
    let uv = local / (p.perspective.z + dot(p.perspective.xy, local / p.orient.xy));
    let q = vec2<f32>(p.rotate.x * uv.x + p.rotate.y * uv.y,
                      p.rotate.x * uv.y - p.rotate.y * uv.x);
    var pos = q;
    switch u32(p.orient.w) {
        case 1u: { pos = vec2<f32>(q.y, -q.x); }
        case 2u: { pos = -q; }
        case 3u: { pos = vec2<f32>(-q.y, q.x); }
        default: {}
    }
    let scale = (1.0 + p.radial.y * (dot(pos,pos) * p.radial.x)) * p.radial.z;
    pos *= scale;
    let shading = 1.0 + p.radial.w * (dot(pos,pos) * p.radial.x);
    var raw = bilinear(pos);
    if p.color.z != 0.0 { raw.r = bilinear(pos * (1.0 + p.color.z)).r; }
    if p.color.w != 0.0 { raw.b = bilinear(pos * (1.0 + p.color.w)).b; }
    let rgb = raw * p.gains.rgb * shading / 65535.0;
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let hi = clamp(luma, 0.0, 1.0);
    let lo = 1.0 - hi;
    let gain = max(0.0, 1.0 + p.tone.x * hi + p.tone.y * lo * lo * lo + p.tone.z * hi * hi);
    let spread = min(1.0, max(max(rgb.r,rgb.g),rgb.b) - min(min(rgb.r,rgb.g),rgb.b));
    let protect = p.rotate.z > 0.0 && p.color.y > 0.0;
    let warm_share = p.rotate.z * clamp(select((rgb.r-rgb.b)*6.0, 1.4*(rgb.r-rgb.b)/(spread+0.002),protect),0.0,1.0);
    let shadow_weight = select(1.0,clamp(luma*20.0,0.0,1.0),protect);
    let sat = p.color.x * (1.0 + (1.0-warm_share) * shadow_weight * p.color.y * (1.0 - spread));
    let v = ((luma + (rgb - luma) * sat) * gain - 0.18) * p.gains.w + 0.18 + p.tone.w * lo * lo;
    let ix = vec3<u32>(floor(clamp(v, vec3<f32>(0.0),vec3<f32>(1.0)) * 65535.0 + 0.5));
    var code=vec3<u32>(gamma_lut[ix.r],gamma_lut[ix.g],gamma_lut[ix.b]);
    if warm_share > 0.0 {
        let c=vec3<f32>(code)/65535.0;
        let y=dot(c,vec3<f32>(0.2126,0.7152,0.0722));
        let range=max(max(c.r,c.g),c.b)-min(min(c.r,c.g),c.b);
        let weight=(1.0-range)*(1.0-range);
        let adjusted=y+(c-y)*max(0.0,1.0+warm_share*p.color.y*weight*select(1.0,0.5,protect));
        code=vec3<u32>(floor(clamp(adjusted,vec3<f32>(0.0),vec3<f32>(1.0))*65535.0+0.5));
    }
    dst[id.y * u32(p.dims.z) + id.x] = vec2<u32>(
        code.r | (code.g << 16u), code.b);
}
