@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
  let xy=array<vec2<f32>,3>(vec2<f32>(-1.,-1.),vec2<f32>(3.,-1.),vec2<f32>(-1.,3.));
  return vec4<f32>(xy[i],0.,1.);
}

// Input and destination still have independent coverage samples here.
@fragment fn accumulate(@builtin(position) p:vec4<f32>,@builtin(sample_index) i:u32)->@location(0) vec4<f32>{
  return load_color(vec2<i32>(p.xy),i);
}

// Each strip starts at a multiple of the scratch image height. Only
// the last one can be shorter than the scratch image.
@fragment fn resolve_strip(@builtin(position) p:vec4<f32>)->@location(0) vec4<f32>{
  let xy=vec2<i32>(i32(p.x),i32(p.y)%i32(textureDimensions(image).y));
  var total=vec4<f32>(0.);
  for(var i=0u;i<COUNT;i++) {
    total+=load_color(xy,i);
  }
  return total/f32(COUNT);
}
