@group(0) @binding(0) var image:texture_2d<f32>;

@vertex fn vertex(@builtin(vertex_index) i:u32) -> @builtin(position) vec4<f32>{
  let xy=array<vec2<f32>,3>(vec2<f32>(-1.,-1.),vec2<f32>(3.,-1.),vec2<f32>(-1.,3.));
  return vec4<f32>(xy[i],0.,1.);
}

@fragment fn fragment(@builtin(position) p:vec4<f32>) -> @location(0) vec4<f32>{
  return textureLoad(image,vec2<i32>(p.xy),0)/16.;
}
