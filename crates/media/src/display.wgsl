@group(0) @binding(0) var picture:texture_2d<f32>;

@vertex fn fullscreen(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32> {
  return vec4<f32>(f32(i&1u)*4.-1.,f32(i>>1u)*4.-1.,0.,1.);
}

fn rgb(xy:vec2<i32>)->vec3<f32>{
  // The monitor and video file have an opaque black backing.
  let linear=clamp(textureLoad(picture,xy,0).rgb,vec3<f32>(0.),vec3<f32>(1.));
  return select(1.055*pow(linear,vec3<f32>(1./2.4))-.055,12.92*linear,linear<=vec3<f32>(.0031308));
}

fn y(c:vec3<f32>)->f32 {return dot(c,vec3<f32>(.299,.587,.114));}

@fragment fn luma(@builtin(position) p:vec4<f32>)->@location(0) f32 {
  return y(rgb(vec2<i32>(p.xy)));
}

@fragment fn chroma(@builtin(position) p:vec4<f32>)->@location(0) vec2<f32>{
  let xy=vec2<i32>(p.xy)*2;
  let c=(rgb(xy)+rgb(xy+vec2<i32>(1,0))+rgb(xy+vec2<i32>(0,1))+rgb(xy+1))*.25;
  let v=y(c);
  return vec2<f32>((c.b-v)/1.772+.5,(c.r-v)/1.402+.5);
}

@fragment fn movie(@builtin(position) p:vec4<f32>)->@location(0) vec4<f32>{
  // The BGRA render target performs its own sRGB encoding.
  return vec4<f32>(textureLoad(picture,vec2<i32>(p.xy),0).rgb,1.);
}
