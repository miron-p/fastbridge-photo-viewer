@group(0) @binding(0) var<storage, read> pixels: array<u32>;
@group(0) @binding(1) var<storage, read_write> result: array<u32>;
@group(0) @binding(2) var<uniform> params: vec4<u32>;

@compute @workgroup_size(8,8)
fn expose(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.yz;
    let gain = bitcast<f32>(params.x);
    if any(id.xy >= size) { return; }
    let rgba = unpack4x8unorm(pixels[id.y * params.w + id.x]);
    let linear = pow(rgba.rgb, vec3<f32>(2.2));
    let rgb = pow(clamp(linear * gain, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0/2.2));
    result[id.y * params.w + id.x] = pack4x8unorm(vec4<f32>(rgb, 1.0));
}

