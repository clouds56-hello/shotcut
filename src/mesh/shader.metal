#include <metal_stdlib>
using namespace metal;

struct Corner {
  float4 position [[position]];
  // Derivatives for mip selection must stay stable across shared triangle
  // edges and one-pixel pick scissors. Only coverage is multisampled.
  float2 uv [[center_perspective]];
  float3 edge;
};

vertex Corner mesh_vertex(uint index [[vertex_id]], const device float4 *vertices [[buffer(0)]]) {
  float4 p = vertices[index];
  Corner result;
  result.position = float4(2*p.x-1, 1-2*p.y, 0, 1);
  result.uv = p.zw;
  result.edge = float3(0);
  result.edge[index % 3] = 1;
  return result;
}

constexpr sampler art_filter(coord::normalized, address::clamp_to_edge, filter::linear,
                             mip_filter::linear, max_anisotropy(4));

// The selected part writes its own alpha into both the red and alpha
// channels. Each higher part attenuates red only, at the same samples.
fragment float4 mesh_matte(Corner in [[stage_in]], texture2d<float> art [[texture(0)]],
                            constant float *params [[buffer(0)]]) {
  return float4(art.sample(art_filter, in.uv).a * params[0]);
}

fragment float4 mesh_fragment(Corner in [[stage_in]], texture2d<float> art [[texture(0)]],
                              constant float *params [[buffer(0)]]) {
  float4 color = art.sample(art_filter, in.uv) * params[0];
  // The atlas is premultiplied. Even a bright light cannot add color outside its matte.
  color.rgb = min(color.rgb * float3(params[2], params[3], params[4]), float3(color.a));
  if (params[1] > 0) {
    float3 w = in.edge / max(fwidth(in.edge), float3(0.00001));
    float wire = 1 - smoothstep(0.05, 0.88, min(w.x, min(w.y, w.z)));
    // Keep a faint outline around transparent margins so overlapping
    // sprite rectangles do not obscure the artwork.
    float alpha = wire * params[1] * mix(.11, 1., smoothstep(.01, .28, color.a));
    color = color * (1 - alpha) + float4(.22, .98, .84, 1) * alpha;
  }
  return color;
}
