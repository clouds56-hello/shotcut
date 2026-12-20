struct Params {
  axes:vec4<f32>,
  center_opacity_straight:vec4<f32>,
  // Exposure multiplier, saturation, contrast, output conversion
  post:vec4<f32>,
  orientation:vec4<f32>,
  grid:vec4<f32>,
}

@group(0) @binding(0) var image:texture_2d<f32>;
@group(0) @binding(1) var linear_sampler:sampler;
@group(0) @binding(2) var<uniform> p:Params;
@group(0) @binding(3) var<storage,read> offsets:array<vec2<f32>>;

struct Corner {
  @builtin(position) position:vec4<f32>,
  @location(0) uv:vec2<f32>,
}

@vertex fn vertex(@builtin(vertex_index) i:u32) -> Corner {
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
  return Corner(vec4<f32>(pos,0.,1.), sample_uv);
}

fn premul_at(xy:vec2<i32>, last:vec2<i32>) -> vec4<f32> {
  let v=textureLoad(image,clamp(xy,vec2<i32>(0),last),0);
  return vec4<f32>(v.rgb*v.a,v.a);
}

fn read_input(uv:vec2<f32>) -> vec4<f32> {
  if (p.center_opacity_straight.w == 0.) {
    return textureSampleLevel(image,linear_sampler,uv,0.);
  }
  // Premultiply before interpolating a transparent edge. Otherwise hidden
  // colors in transparent pixels bleed into the visible foreground.
  let size=textureDimensions(image);
  let xy=uv*vec2<f32>(size)-0.5;
  let a=vec2<i32>(floor(xy));
  let t=fract(xy);
  let last=vec2<i32>(size)-1;
  let top=mix(premul_at(a,last),premul_at(a+vec2<i32>(1,0),last),t.x);
  let bottom=mix(premul_at(a+vec2<i32>(0,1),last),premul_at(a+1,last),t.x);
  return mix(top,bottom,t.y);
}

@fragment fn fragment(in:Corner) -> @location(0) vec4<f32> {
  let value=read_input(in.uv)*p.center_opacity_straight.z;
  if (p.post.w == 1.) {
    if (value.a<=0.) {return vec4<f32>(0.);}
    return vec4<f32>(value.rgb/value.a,value.a);
  }
  let rgb=value.rgb*p.post.x;
  let luma=dot(rgb,vec3<f32>(0.2126,0.7152,0.0722));
  let saturated=mix(vec3<f32>(luma),rgb,p.post.y);
  let pivot=0.18*value.a;
  return vec4<f32>((saturated-pivot)*p.post.z+pivot,value.a);
}
