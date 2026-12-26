struct Lamp {
  // A point stores its half-intensity radius in W. A direction stores zero.
  source:vec4<f32>,
  energy:vec4<f32>,
}

struct Params {
  world:mat4x4<f32>,
  normals:mat4x4<f32>,
  clip:mat4x4<f32>,
  tint:vec4<f32>,
  orientation:vec4<f32>,
  video:vec4<f32>,
  // Straight alpha, unlit, number of lights, visible faces.
  flags:vec4<f32>,
  lens:vec4<f32>,
  ambient:vec4<f32>,
  // An eye position has w=1. A parallel viewing direction has w=0.
  eye:vec4<f32>,
  // Linear reflectance and a Blinn–Phong exponent, zero for diffuse.
  specular:vec4<f32>,
  lamps:array<Lamp,8>,
  primitive:vec2<u32>,
  pixel:vec2<f32>,
}

@group(0) @binding(3) var chroma:texture_2d<f32>;
@group(0) @binding(0) var image:texture_2d<f32>;
@group(0) @binding(1) var linear_sampler:sampler;
@group(0) @binding(2) var<uniform> p:Params;

struct Corner {
  @builtin(position) position:vec4<f32>,
  @location(0) world:vec3<f32>,
  @location(1) normal:vec3<f32>,
  @location(2) uv:vec2<f32>,
  @location(3) @interpolate(flat) shift:vec2<f32>,
}

@vertex fn vertex(
  @location(0) pos:vec3<f32>,
  @location(1) normal:vec3<f32>,
  @location(2) uv:vec2<f32>,
  @builtin(instance_index) sample_index:u32
) -> Corner {
  return stage_vertex(pos,normal,uv,sample_index);
}

// One sample per 4x4 cell and per 1/16 interval along each axis.
// Pair the cells with the two pupil rings in a fixed, non-angular order
// so defocus cannot systematically cancel a pixel offset on one axis.
const footprint=array<vec2<f32>,16>(
  vec2(15.,-5.), vec2(5.,7.), vec2(1.,13.), vec2(-1.,-3.),
  vec2(11.,-11.), vec2(-11.,-7.), vec2(-15.,9.), vec2(-13.,1.),
  vec2(-5.,-9.), vec2(-9.,-15.), vec2(-3.,5.), vec2(13.,3.),
  vec2(-7.,11.), vec2(3.,-13.), vec2(7.,-1.), vec2(9.,15.)
);

fn stage_vertex(pos:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>,sample_index:u32)->Corner{
  let model=vec4<f32>(pos,1.);
  var film=p.clip*model;
  var shift=vec2<f32>(0.);
  // Sixteen stratified pupil positions. Opposite samples cancel residual
  // parallax. No frame-dependent noise changes on pause or during seeking.
  if (p.lens.w>0.) {
    let angle=6.28318531*(f32(sample_index%8u)+0.5*f32(sample_index/8u))/8.;
    let radius=select(0.5,0.8660254,sample_index>=8u);
    let offset=radius*vec2<f32>(cos(angle),sin(angle))*p.lens.xy;
    // Pupil displacement vanishes at focus. The pixel area stays finite.
    shift=footprint[sample_index]/32.;
    film=vec4<f32>(film.xy+offset*(film.w-p.lens.z)+shift*p.pixel*film.w,film.zw);
  }
  let q=uv-0.5;
  let st=vec2<f32>(dot(p.orientation.xy,q),dot(p.orientation.zw,q))+0.5;
  let n=normalize((p.normals*vec4<f32>(normal,0.)).xyz);
  return Corner(film,(p.world*model).xyz,n,st,shift);
}

fn light(in:Corner,tex:vec4<f32>) -> vec3<f32> {
  if (p.flags.y>0.) {return tex.rgb*p.tint.rgb;}
  let n=normalize(in.normal);
  var rgb=p.ambient.rgb;
  var highlight=vec3<f32>(0.);
  var view=vec3<f32>(0.);
  if(p.specular.w>0.) {
    let to_eye=p.eye.xyz-in.world*p.eye.w;
    view=to_eye*inverseSqrt(max(1e-12,dot(to_eye,to_eye)));
  }
  for(var i=0u;i<u32(p.flags.z);i++) {
    let lamp=p.lamps[i];
    var incident=lamp.source.xyz;
    var attenuation=1.;
    if (lamp.source.w>0.) {
      let v=lamp.source.xyz-in.world;
      let dist2=dot(v,v);
      incident=v*inverseSqrt(max(1e-12,dist2));
      attenuation=1./(1.+dist2/(lamp.source.w*lamp.source.w));
    }
    let cosine=max(0.,dot(n,incident));
    let energy=lamp.energy.rgb*(attenuation*cosine);
    // The fourth component selects diffuse (-1), both (0) or specular (+1).
    if(lamp.energy.w<=0.) {rgb+=energy;}
    if(lamp.energy.w>=0. && p.specular.w>0. && cosine>0. && dot(n,view)>0.) {
      let sum=incident+view;
      let halfway=sum*inverseSqrt(max(1e-12,dot(sum,sum)));
      let alignment=clamp(dot(n,halfway),0.,1.);
      highlight+=energy*pow(alignment,p.specular.w);
    }
  }
  // The texture has premultiplied RGB. Highlights share its coverage
  // while retaining their own color on dark or tinted surfaces.
  return tex.rgb*rgb*p.tint.rgb + highlight*p.specular.rgb*tex.a;
}

fn shade(in:Corner, opaque:bool, front:bool) -> vec4<f32>{
  let color=surface(in,front);
  if((color.a>=1.)!=opaque){discard;}
  return color;
}

fn surface(in:Corner, front:bool)->vec4<f32>{
  var uv=in.uv;
  if (p.lens.w>0.) {
    // Like MSAA, retain the pixel-center texture lookup for coverage
    // samples. Bilinear filtering already reconstructs magnified texels.
    // At higher densities keep subpixel UVs along each minified axis.
    let size=vec2<f32>(textureDimensions(image));
    let dx=dpdx(in.uv);
    let dy=dpdy(in.uv);
    let span=vec2(length(dx*size),length(dy*size));
    let center=in.shift*(1.-smoothstep(vec2(1.),vec2(2.),span));
    uv+=dx*center.x-dy*center.y;
  }
  if (select(p.flags.w>0.,p.flags.w<0.,front)) { discard; }
  let tex=read_input(uv,p.flags.x);
  let alpha=tex.a*p.tint.a;
  if(alpha<=0.){discard;}
  return vec4<f32>(light(in,tex)*p.tint.a,alpha);
}

@fragment fn solid(in:Corner, @builtin(front_facing) front:bool) -> @location(0) vec4<f32>{
  return shade(in,true,front);
}

@fragment fn coverage(in:Corner, @builtin(front_facing) front:bool) -> @location(0) vec4<f32>{
  return shade(in,false,front);
}

@fragment fn identify(in:Corner, @builtin(front_facing) front:bool) -> @location(0) u32 {
  if(surface(in,front).a<0.08){discard;}
  return p.primitive.y;
}
