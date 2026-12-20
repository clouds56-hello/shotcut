// Blur all linear premultiplied channels. Both directions operate on a
// single scale and clamp at its outermost texels.
@group(0) @binding(0) var source:texture_2d<f32>;
@group(0) @binding(1) var linear_sampler:sampler;
@group(0) @binding(2) var<uniform> params:array<vec4<f32>,17>;

@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
  let p=array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.))[i];
  return vec4(p,0.,1.);
}

@fragment fn fragment(@builtin(position) point:vec4<f32>)->@location(0) vec4<f32>{
  let size=vec2<f32>(textureDimensions(source));
  let base=point.xy/size;
  let axis=params[0].xy/size;
  var value=textureSampleLevel(source,linear_sampler,base,0.);
  for(var i=1u;i<=u32(params[0].w);i+=1u){
    let tap=params[i];
    let offset=axis*tap.x;
    let before=textureSampleLevel(source,linear_sampler,base-offset,0.);
    let after=textureSampleLevel(source,linear_sampler,base+offset,0.);
    value+=(before+after)*tap.y;
  }
  return value*params[0].z;
}
