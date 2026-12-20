// Both textures have already passed through their own camera, post stack
// and aspect fit. Interpolate all four premultiplied linear channels.
@group(0) @binding(0) var outgoing:texture_2d<f32>;
@group(0) @binding(1) var incoming:texture_2d<f32>;
@group(0) @binding(2) var<uniform> blend:vec4<f32>;

@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
  let p=array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.))[i];
  return vec4(p,0.,1.);
}

@fragment fn fragment(@builtin(position) point:vec4<f32>)->@location(0) vec4<f32>{
  let xy=vec2<i32>(point.xy);
  let axis=blend.yz;
  var weight=blend.x;
  if any(axis!=vec2(0.)){
    let uv=point.xy/vec2<f32>(textureDimensions(incoming));
    let distance=dot(uv-0.5,axis)+0.5;
    let feather=blend.w;
    if feather>0. {
      // Let the whole feather enter and leave the frame.
      let edge=weight*(1.+feather);
      weight=1.-smoothstep(edge-feather,edge,distance);
    } else {
      weight=select(0.,1.,distance<weight);
    }
  }
  return mix(textureLoad(outgoing,xy,0),textureLoad(incoming,xy,0),weight);
}
