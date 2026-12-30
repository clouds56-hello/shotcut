// p.video carries [Kr, Kb, luma black, chroma span] in 8-bit codes.
fn decode_video(xy:vec2<i32>) -> vec4<f32> {
  let dims=textureDimensions(image);
  let pos=clamp(xy,vec2<i32>(0),vec2<i32>(dims)-1);
  let y_code=textureLoad(image,pos,0).r*255.;
  // Match the system RGB conversion on the same decoder surfaces. Every
  // even coordinate lands on a chroma texel center. Odd rows and columns
  // interpolate halfway to the next one. The impulse test covers both axes.
  let coords=(vec2<f32>(pos)+1.)/vec2<f32>(dims);
  let uv_code=textureSampleLevel(chroma,linear_sampler,coords,0.).rg*255.;
  let full=p.video.z==0.;
  let y=(y_code-p.video.z)/select(219.,255.,full);
  let uv=(uv_code-128.)/p.video.w;
  let kr=p.video.x;
  let kb=p.video.y;
  let r=y+2.*(1.-kr)*uv.y;
  let b=y+2.*(1.-kb)*uv.x;
  let g=(y-kr*r-kb*b)/(1.-kr-kb);
  let rgb=clamp(vec3<f32>(r,g,b),vec3<f32>(0.),vec3<f32>(1.));
  // Match the transfer used for an imported sRGB texture.
  let linear=select(pow((rgb+0.055)/1.055,vec3<f32>(2.4)),rgb/12.92,rgb<=vec3<f32>(0.04045));
  return vec4<f32>(linear,1.);
}

fn read_video(uv:vec2<f32>) -> vec4<f32> {
  let pos=uv*vec2<f32>(textureDimensions(image))-0.5;
  let a=vec2<i32>(floor(pos));
  let t=fract(pos);
  let top=mix(decode_video(a),decode_video(a+vec2<i32>(1,0)),t.x);
  let bottom=mix(decode_video(a+vec2<i32>(0,1)),decode_video(a+1),t.x);
  return mix(top,bottom,t.y);
}

fn premul_at(xy:vec2<i32>, last:vec2<i32>) -> vec4<f32> {
  let v=textureLoad(image,clamp(xy,vec2<i32>(0),last),0);
  return vec4<f32>(v.rgb*v.a,v.a);
}

fn read_input(uv:vec2<f32>, straight:f32) -> vec4<f32> {
  if (p.video.x>0.) { return read_video(uv); }
  if (straight == 0.) {
    return textureSampleLevel(image,linear_sampler,uv,0.);
  }
  // Premultiply before interpolating a transparent edge. Otherwise hidden
  // colors in transparent pixels bleed into the visible foreground.
  let size=textureDimensions(image);
  // Interpolating a full-size quad can miss a texel center by a few
  // floating-point units on D3D and Vulkan. Do not give a transparent
  // neighbor a sliver of coverage when copying an aligned drawing.
  let raw=uv*vec2<f32>(size)-0.5;
  let center=round(raw);
  let tolerance=min(vec2<f32>(0.001),vec2<f32>(size)*2.4e-7);
  let xy=select(raw,center,abs(raw-center)<=tolerance);
  let a=vec2<i32>(floor(xy));
  let t=fract(xy);
  let last=vec2<i32>(size)-1;
  let top=mix(premul_at(a,last),premul_at(a+vec2<i32>(1,0),last),t.x);
  let bottom=mix(premul_at(a+vec2<i32>(0,1),last),premul_at(a+1,last),t.x);
  return mix(top,bottom,t.y);
}
