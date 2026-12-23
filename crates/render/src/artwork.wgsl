// Four upper bounds let an empty region use four zeroes. Express the
// left and top edges as distances from the far sides of the picture.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage,read_write> edges: array<atomic<u32>,4>;

@compute @workgroup_size(16,16)
fn measure(@builtin(local_invocation_id) pos: vec3<u32>,
           @builtin(workgroup_id) group: vec3<u32>) {
  let size = textureDimensions(picture);
  let origin = group.xy * 64u + pos.xy;
  var extent = vec4<u32>(0u);
  for (var y = 0u; y < 64u; y += 16u) {
    for (var x = 0u; x < 64u; x += 16u) {
      let p = origin + vec2<u32>(x, y);
      if all(p < size) && textureLoad(picture, p, 0).a > 0. {
        extent = max(extent, vec4<u32>(size - p, p + 1u));
      }
    }
  }
  if extent.z > 0u {
    atomicMax(&edges[0], extent.x);
    atomicMax(&edges[1], extent.y);
    atomicMax(&edges[2], extent.z);
    atomicMax(&edges[3], extent.w);
  }
}
