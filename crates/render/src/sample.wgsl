fn premul_at(xy:vec2<i32>, last:vec2<i32>) -> vec4<f32> {
  let v=textureLoad(image,clamp(xy,vec2<i32>(0),last),0);
  return vec4<f32>(v.rgb*v.a,v.a);
}

fn read_input(uv:vec2<f32>, straight:f32) -> vec4<f32> {
  if (straight == 0.) {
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
