#include <metal_stdlib>
using namespace metal;

// Keep these rows aligned with scene::gpu::Uniforms.
struct Uniforms {
  float4 corners[4];
  float4 uv;
  float4 crop;
  float4 mask;
  float4 edge;    // mask kind, feather, invert, generator
  float4 tone;    // opacity, exposure, saturation, glow
  float4 paint;
};
struct Varying {
  float4 position [[position]];
  float2 local [[center_perspective]];
};
vertex Varying plane_vertex(uint i [[vertex_id]], constant Uniforms &u [[buffer(0)]]) {
  // A contained picture may end inside its plane. Clip in local space so
  // its edges receive the same coverage as the outer projected quad.
  float2 corner = float2(i & 1, i >> 1);
  float2 extent = mix(u.crop.xy, u.crop.zw, corner);
  float2 p = saturate((extent - u.uv.xy) / u.uv.zw);
  float4 top = mix(u.corners[0], u.corners[1], p.x);
  float4 bottom = mix(u.corners[2], u.corners[3], p.x);
  return {mix(top, bottom, p.y), p};
}

fragment float4 plane_fragment(Varying in [[stage_in]], texture2d<float> tex [[texture(0)]],
                               constant Uniforms &u [[buffer(0)]]) {
  constexpr sampler smp(coord::normalized, filter::linear, address::clamp_to_edge,
                        mip_filter::linear, max_anisotropy(4));
  float2 point = in.local;
  float2 uv = u.uv.xy + point*u.uv.zw;
  // A partially covered pixel may be centered just outside the crop.
  // Measure the projected footprint before clamping any color taps.
  gradient2d footprint(dfdx(uv), dfdy(uv));
  uv = clamp(uv, u.crop.xy, u.crop.zw);
  float coverage = u.tone.x;
  if (u.edge.x > 0) {
    float2 q = abs((point-u.mask.xy)/(u.mask.zw-u.mask.xy)*2-1);
    float d = u.edge.x > 1 ? length(q) : max(q.x,q.y);
    float mask = 1 - smoothstep(1-max(u.edge.y, 0.0001f),1.f,d);
    coverage *= u.edge.z > 0 ? 1-mask : mask;
  }
  float4 pixel;
  if (u.edge.w > 0) {
    pixel = float4(u.paint.rgb,1) * u.paint.a;
    if (u.edge.w > 1) {
      float radius = length(2*uv-1);
      pixel *= exp(-3.8f*radius*radius) * (1-smoothstep(.8f,1.f,radius));
    }
  } else {
    pixel = tex.sample(smp,uv,footprint);
    if (u.tone.w > 0) {
      float2 step = float2(1.f/tex.get_width(),1.f/tex.get_height());
      float4 glow = 0;
      for (int y=-1;y<=1;y++) for (int x=-1;x<=1;x++) {
        float4 neighbor = tex.sample(smp,clamp(uv+float2(x,y)*step*3,u.crop.xy,u.crop.zw),footprint);
        glow += neighbor*smoothstep(.15f,.78f,max(max(neighbor.r,neighbor.g),neighbor.b));
      }
      glow = saturate(glow*(u.tone.w/9));
      pixel += glow*(1-pixel);
    }
  }
  pixel.rgb = mix(float3(dot(pixel.rgb,float3(.2126,.7152,.0722))),pixel.rgb,u.tone.z)*exp2(u.tone.y);
  pixel.rgb = clamp(pixel.rgb,0.f,pixel.a);
  return pixel*coverage;
}
