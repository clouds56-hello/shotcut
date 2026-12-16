#include <metal_stdlib>
using namespace metal;

struct LayerParams {
  float4 basis;     // Output-local to source 2x2 matrix, row-major
  float4 camera;    // Source center, inverse aspect-fit scale
  float4 color;     // Stops, temperature, tint, contrast
  float4 tones;     // Highlights, shadows, saturation, LUT strength
  float4 filters;   // Grain, glow, vignette, sharpen
  float4 domain;    // LUT domain minimum and time seed
  float4 invRange;  // LUT reciprocal range, pass (0 final, 1 framing, 2 pre-look, 3 look)
  float4 guide;     // Framing: source x, top, bottom, enabled. Program: opacity in x.
};

constexpr sampler linearClamp(coord::normalized, address::clamp_to_edge, filter::linear);
constant float3 lumaWeights = float3(0.2126f, 0.7152f, 0.0722f);

float3 lookup(texture3d<float, access::read> lut, float3 v) {
  // Explicit trilinear interpolation works with unfiltered float32 textures
  // on both discrete and integrated GPUs. The red index varies fastest.
  uint last = lut.get_width() - 1;
  float3 pos = saturate(v) * float(last);
  uint3 lo = min(uint3(pos), uint3(last - 1));
  uint3 hi = lo + 1;
  float3 t = pos - float3(lo);
  float3 z0 = mix(
    mix(lut.read(lo).rgb, lut.read(uint3(hi.x, lo.yz)).rgb, t.x),
    mix(lut.read(uint3(lo.x, hi.y, lo.z)).rgb, lut.read(uint3(hi.xy, lo.z)).rgb, t.x), t.y);
  float3 z1 = mix(
    mix(lut.read(uint3(lo.xy, hi.z)).rgb, lut.read(uint3(hi.x, lo.y, hi.z)).rgb, t.x),
    mix(lut.read(uint3(lo.x, hi.yz)).rgb, lut.read(hi).rgb, t.x), t.y);
  return mix(z0, z1, t.z);
}

float noise(uint2 pixel, uint seed) {
  uint h = pixel.x * 1597334677u ^ pixel.y * 3812015801u ^ seed * 2798796415u;
  h ^= h >> 16;
  h *= 0x7feb352du;
  h ^= h >> 15;
  h *= 0x846ca68bu;
  h ^= h >> 16;
  return float(h & 0xffffu) / 65535.0f - 0.5f;
}

float3 grade(float3 rgb, constant LayerParams &p, texture3d<float, access::read> lut,
             float2 local, uint2 pixel) {
  // Treat the decoded SDR frame as display-referred with an approximate
  // gamma of 2.2. Neutral controls leave each channel untouched.
  float3 balance = p.color.y * float3(0.23f, 0.0f, -0.23f)
                 + p.color.z * float3(0.09f, -0.14f, 0.09f);
  rgb *= exp2(p.color.x / 2.2f + balance);
  float y = dot(rgb, lumaWeights);
  float lift = p.tones.y * (1.0f - smoothstep(0.08f, 0.65f, y));
  float gain = p.tones.x * smoothstep(0.35f, 0.92f, y);
  rgb += 0.22f * (lift + gain);
  rgb = (rgb - 0.45f) * exp2(p.color.w) + 0.45f;
  rgb = mix(float3(dot(rgb, lumaWeights)), rgb, 1.0f + p.tones.z);
  if (p.tones.w > 0.0f) {
    float3 coord = (rgb - p.domain.xyz) * p.invRange.xyz;
    rgb = mix(rgb, lookup(lut, coord), p.tones.w);
  }
  float2 r = (local - 0.5f) * 2.0f;
  rgb *= 1.0f - 0.78f * p.filters.z * smoothstep(0.17f, 2.0f, dot(r,r));
  if (p.filters.x > 0.0f) {
    float strength = 0.10f * p.filters.x;
    rgb += strength * noise(pixel, uint(p.domain.w));
  }
  return saturate(rgb);
}

float lineOpacity(float distance, float halfWidth) {
  return 1.0f - smoothstep(halfWidth - 0.5f, halfWidth + 0.5f, distance);
}

float3 showFraming(float3 rgb, float2 source, float2 size, constant LayerParams &p) {
  // Invert the exact sampling matrix used by the program view, including
  // off-center rotation. Distances are measured in displayed pixels.
  float2 shown = size / p.camera.zw;
  float4 m = p.basis;
  float2 d = source - p.camera.xy;
  float det = m.x * m.w - m.y * m.z;
  float2 frame = float2(m.w * d.x - m.y * d.y, m.x * d.y - m.z * d.x) / det + 0.5f;
  float2 extent = shown * sqrt(det);
  float2 edge = min(frame, 1.0f - frame) * extent;
  float distance = min(edge.x, edge.y);
  float scale = clamp(min(size.x, size.y) / 630.0f, 1.0f, 3.0f);
  rgb *= mix(0.29f, 1.0f, smoothstep(-0.5f, 0.5f, distance));
  if (distance >= 0.0f) {
    float2 thirds = abs(min(frame, 1.0f - frame) - 1.0f / 3.0f) * extent;
    float grid = min(thirds.x, thirds.y);
    rgb *= 1.0f - 0.35f * lineOpacity(grid, 1.05f * scale);
    rgb = mix(rgb, float3(1.0f), 0.61f * lineOpacity(grid, 0.45f * scale));
  }
  rgb *= 1.0f - 0.78f * lineOpacity(abs(distance), 2.1f * scale);
  rgb = mix(rgb, float3(0.13f, 0.99f, 0.82f), lineOpacity(abs(distance), 1.15f * scale));
  if (p.guide.w > 0.0f) {
    float2 center = float2(p.guide.x, (p.guide.y + p.guide.z) * 0.5f);
    float2 a = abs((source - center) * shown);
    float radius = 0.5f * (p.guide.z - p.guide.y) * shown.y;
    float stem = length(float2(a.x, max(a.y - radius, 0.0f)));
    float cap = length(float2(max(a.x - 5.0f * scale, 0.0f), a.y - radius));
    float marker = min(min(stem, cap), length(a) - 2.2f * scale);
    rgb *= 1.0f - 0.75f * lineOpacity(marker, 1.9f * scale);
    rgb = mix(rgb, float3(1.0f, 0.72f, 0.12f), lineOpacity(marker, 0.9f * scale));
  }
  return rgb;
}

float3 neighborhood(texture2d<float> image, float2 uv, float2 radius) {
  return 0.25f * (
    image.sample(linearClamp, uv + radius).rgb +
    image.sample(linearClamp, uv - radius).rgb +
    image.sample(linearClamp, uv + float2(radius.x, -radius.y)).rgb +
    image.sample(linearClamp, uv + float2(-radius.x, radius.y)).rgb);
}

kernel void renderLayer(texture2d<float> image [[texture(0)]],
                        texture3d<float, access::read> lut [[texture(1)]],
                        texture2d<float, access::write> dest [[texture(2)]],
                        constant LayerParams &p [[buffer(0)]],
                        uint2 pixel [[thread_position_in_grid]]) {
  if (pixel.x >= dest.get_width() || pixel.y >= dest.get_height()) return;
  float2 size = float2(dest.get_width(), dest.get_height());
  float2 local = ((float2(pixel) + 0.5f) / size - 0.5f) * p.camera.zw;
  // Keep the bars black even with a global lift or LUT. Alpha represents
  // coverage only in intermediate surfaces, never in the delivered frame.
  bool look = p.invRange.w == 3.0f;
  if (any(abs(local) > 0.5f) || (look && image.read(pixel).a == 0.0f)) {
    float coverage = p.invRange.w == 2.0f ? 0.0f : 1.0f;
    dest.write(float4(0.0f, 0.0f, 0.0f, coverage), pixel);
    return;
  }
  bool framing = p.invRange.w == 1.0f;
  float2 uv = framing ? local + 0.5f :
    p.camera.xy + float2(dot(p.basis.xy, local), dot(p.basis.zw, local));
  float2 spacing = 1.0f / float2(image.get_width(), image.get_height());
  float scale = framing ? 1.0f : sqrt(p.basis.x * p.basis.w - p.basis.y * p.basis.z);
  float2 footprint = p.camera.zw * scale / size;
  float3 rgb = footprint.x > 1.5f * spacing.x
    ? neighborhood(image, uv, footprint * 0.25f)
    : image.sample(linearClamp, uv).rgb;
  if (framing) {
    rgb = showFraming(rgb, uv, size, p);
  } else {
    if (p.filters.w > 0.0f) {
      float3 blur = neighborhood(image, uv, max(spacing, footprint));
      rgb = saturate(rgb + (rgb - blur) * p.filters.w * 0.85f);
    }
    if (p.filters.y > 0.0f) {
      float2 radius = footprint * size.y * 0.009f;
      float3 halo = 0.55f * neighborhood(image, uv, radius * 0.55f)
                  + 0.30f * neighborhood(image, uv, radius)
                  + 0.15f * neighborhood(image, uv, radius * 1.8f);
      float bloom = smoothstep(0.37f, 0.95f, dot(halo, lumaWeights)) * p.filters.y;
      rgb += (1.0f - rgb) * halo * bloom * 0.70f;
    }
    rgb = grade(rgb, p, lut, local + 0.5f, pixel) * p.guide.x;
    // A fully faded input is matte during a subsequent look pass.
    if (p.invRange.w == 2.0f && p.guide.x == 0.0f) {
      dest.write(float4(0.0f), pixel);
      return;
    }
  }
  dest.write(float4(rgb, 1.0f), pixel);
}

kernel void blendLayers(texture2d<float> a [[texture(0)]],
                        texture2d<float> b [[texture(1)]],
                        texture2d<float, access::write> dest [[texture(2)]],
                        constant float4 &transition [[buffer(0)]],
                        uint2 pixel [[thread_position_in_grid]]) {
  if (pixel.x >= dest.get_width() || pixel.y >= dest.get_height()) return;
  float2 size = float2(dest.get_width(), dest.get_height());
  float2 uv = (float2(pixel) + 0.5f) / size;
  uint mode = uint(transition.x);
  float t = transition.y;
  float4 rgba;
  if (mode == 0 || t == 0.0f || t == 1.0f) {
    rgba = t < 0.5f ? a.read(pixel) : b.read(pixel);
  } else if (mode == 1) {
    rgba = mix(a.read(pixel), b.read(pixel), t);
  } else if (mode == 2) {
    rgba = t < 0.5f ? a.read(pixel) : b.read(pixel);
    rgba.rgb *= abs(1.0f - 2.0f * t);
  } else if (mode == 3) {
    // Slide the sources past a shared seam. Integrate horizontal motion over
    // the shutter interval, with a shorter trail as the camera slows down.
    float travel = smoothstep(0.0f, 1.0f, t);
    float trail = 0.070f * 4.0f * t * (1.0f - t);
    rgba = float4(0);
    for (int i = -7; i <= 7; ++i) {
      float x = uv.x + travel + trail * float(i) / 7.0f;
      rgba += x < 1.0f ? a.sample(linearClamp, float2(x, uv.y))
                        : b.sample(linearClamp, float2(x - 1.0f, uv.y));
    }
    rgba /= 15.0f;
  } else {
    // Golden-angle disk. Radius is in screen pixels so the blur stays round.
    float2 step = (0.022f * size.y * 4.0f * t * (1.0f - t)) / size;
    float2 dir = float2(1.0f, 0.0f);
    rgba = float4(0);
    for (int i = 0; i < 20; ++i) {
      float2 q = uv + dir * sqrt(float(i) / 20.0f) * step;
      rgba += mix(a.sample(linearClamp, q), b.sample(linearClamp, q), t);
      dir = float2(-0.737369f * dir.x - 0.675490f * dir.y,
                    0.675490f * dir.x - 0.737369f * dir.y);
    }
    rgba /= 20.0f;
  }
  dest.write(rgba, pixel);
}
