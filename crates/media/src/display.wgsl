@group(0) @binding(0) var picture:texture_2d<f32>;

@vertex fn fullscreen(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32> {
  return vec4<f32>(f32(i&1u)*4.-1.,f32(i>>1u)*4.-1.,0.,1.);
}

fn rgb(xy:vec2<i32>,checker:bool)->vec3<f32>{
  let pixel=textureLoad(picture,xy,0);
  let step=max(8,i32(textureDimensions(picture).x)/60);
  let odd=((xy.x/step+xy.y/step)%2)==1;
  let grey=select(vec3<f32>(.062,.066,.078),vec3<f32>(.087,.094,.110),odd);
  let backing=select(vec3<f32>(0.),grey,checker);
  let linear=clamp(pixel.rgb+(1.-pixel.a)*backing,vec3<f32>(0.),vec3<f32>(1.));
  return select(1.055*pow(linear,vec3<f32>(1./2.4))-.055,12.92*linear,linear<=vec3<f32>(.0031308));
}

fn y(c:vec3<f32>)->f32 {return dot(c,vec3<f32>(.299,.587,.114));}

@fragment fn luma(@builtin(position) p:vec4<f32>)->@location(0) f32 {
  return y(rgb(vec2<i32>(p.xy),false));
}

@fragment fn inspected_luma(@builtin(position) p:vec4<f32>)->@location(0) f32{
  return y(rgb(vec2<i32>(p.xy),true));
}

fn uv(p:vec4<f32>,checker:bool)->vec2<f32>{
  let xy=vec2<i32>(p.xy)*2;
  let c=(rgb(xy,checker)+rgb(xy+vec2<i32>(1,0),checker)+rgb(xy+vec2<i32>(0,1),checker)+rgb(xy+1,checker))*.25;
  let v=y(c);
  return vec2<f32>((c.b-v)/1.772+.5,(c.r-v)/1.402+.5);
}

@fragment fn chroma(@builtin(position) p:vec4<f32>)->@location(0) vec2<f32>{return uv(p,false);}

@fragment fn inspected_chroma(@builtin(position) p:vec4<f32>)->@location(0) vec2<f32>{return uv(p,true);}

@fragment fn movie(@builtin(position) p:vec4<f32>)->@location(0) vec4<f32>{
  // The BGRA render target performs its own sRGB encoding.
  return vec4<f32>(textureLoad(picture,vec2<i32>(p.xy),0).rgb,1.);
}
