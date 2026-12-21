// Both textures have already passed through their own camera, post stack
// and aspect fit. Inputs and output carry premultiplied linear RGB.
@group(0) @binding(0) var outgoing:texture_2d<f32>;
@group(0) @binding(1) var incoming:texture_2d<f32>;
@group(0) @binding(2) var<uniform> blend:vec4<f32>;

@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
  let p=array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.))[i];
  return vec4(p,0.,1.);
}

fn display(p:vec4<f32>)->vec4<f32>{
  if p.a<=0. { return vec4(0.); }
  return vec4(encode(p.rgb/p.a)*p.a,p.a);
}

@fragment fn fragment(@builtin(position) point:vec4<f32>)->@location(0) vec4<f32>{
  let xy=vec2<i32>(point.xy);
  let axis=blend.yz;
  var weight=blend.x;
  let a=textureLoad(outgoing,xy,0);
  let b=textureLoad(incoming,xy,0);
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
  } else if blend.w>0. && weight>0. && weight<1. {
    let c=mix(display(a),display(b),weight);
    if c.a<=0. { return vec4(0.); }
    return vec4(decode(c.rgb/c.a)*c.a,c.a);
  }
  return mix(a,b,weight);
}
