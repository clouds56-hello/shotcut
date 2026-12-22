struct Params {
  axes:vec4<f32>,
  center_opacity_straight:vec4<f32>,
  // Exposure multiplier, saturation, contrast, output conversion
  post:vec4<f32>,
  orientation:vec4<f32>,
  video:vec4<f32>,
  grid:vec4<f32>,
}

@group(0) @binding(4) var chroma:texture_2d<f32>;
@group(0) @binding(0) var image:texture_2d<f32>;
@group(0) @binding(1) var linear_sampler:sampler;
@group(0) @binding(2) var<uniform> p:Params;
@group(0) @binding(3) var<storage,read> offsets:array<vec2<f32>>;

struct Corner {
  @builtin(position) position:vec4<f32>,
  @location(0) uv:vec2<f32>,
  @location(1) @interpolate(flat) slot:u32,
}

@vertex fn vertex(@builtin(vertex_index) i:u32, @builtin(instance_index) slot:u32) -> Corner {
  let cells=vec2<u32>(p.grid.xy)-1u;
  let square=i/6u;
  let base=vec2<u32>(square%cells.x,square/cells.x);
  let index=array<u32,6>(0u,1u,2u,2u,1u,3u)[i%6u];
  let v=base+vec2<u32>(index&1u,index>>1u);
  let uv=vec2<f32>(v)/vec2<f32>(cells);
  let point=uv+offsets[v.x+v.y*(cells.x+1u)]*p.grid.z;
  let center = p.center_opacity_straight.xy;
  let pos = center + (point.x - 0.5) * p.axes.xy + (point.y - 0.5) * p.axes.zw;
  let q=uv-0.5;
  let sample_uv=vec2<f32>(dot(p.orientation.xy,q),dot(p.orientation.zw,q))+0.5;
  return Corner(vec4<f32>(pos,0.,1.), sample_uv, slot);
}

@fragment fn fragment(in:Corner) -> @location(0) vec4<f32> {
  let value=read_input(in.uv, p.center_opacity_straight.w)*p.center_opacity_straight.z;
  if (p.post.w == 1.) {
    if (value.a<=0.) {return vec4<f32>(0.);}
    return vec4<f32>(value.rgb/value.a,value.a);
  }
  // Transfer functions operate on straight color. Blending and coverage
  // are premultiplied in both spaces, including at a translucent edge.
  if (p.grid.w != 0.) {
    if (value.a <= 0.) {return vec4<f32>(0.);}
    let straight=value.rgb/value.a;
    if (p.grid.w > 0.) {
      return vec4<f32>(encode(straight)*value.a,value.a);
    }
    return vec4<f32>(decode(straight)*value.a,value.a);
  }
  let rgb=value.rgb*p.post.x;
  let luma=dot(rgb,vec3<f32>(0.2126,0.7152,0.0722));
  let saturated=mix(vec3<f32>(luma),rgb,p.post.y);
  let pivot=0.18*value.a;
  return vec4<f32>((saturated-pivot)*p.post.z+pivot,value.a);
}

@fragment fn identify(in:Corner) -> @location(0) u32 {
  let alpha=read_input(in.uv, p.center_opacity_straight.w).a*p.center_opacity_straight.z;
  // Let faint glows and barely visible edges fall through to the drawing.
  if (alpha < 0.08) { discard; }
  return in.slot;
}
