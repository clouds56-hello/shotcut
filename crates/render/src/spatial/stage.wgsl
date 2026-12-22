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
  lamps:array<Lamp,8>,
  primitive:vec4<u32>,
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
}

@vertex fn vertex(
  @location(0) pos:vec3<f32>,
  @location(1) normal:vec3<f32>,
  @location(2) uv:vec2<f32>,
  @builtin(instance_index) sample_index:u32
) -> Corner {
  return stage_vertex(pos,normal,uv,sample_index);
}

fn stage_vertex(pos:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>,sample_index:u32)->Corner{
  let model=vec4<f32>(pos,1.);
  var film=p.clip*model;
  // Sixteen stratified pupil positions. Opposite samples cancel residual
  // parallax. No frame-dependent noise changes on pause or during seeking.
  if (p.lens.w>0.) {
    let angle=6.28318531*(f32(sample_index%8u)+0.5*f32(sample_index/8u))/8.;
    let radius=select(0.5,0.8660254,sample_index>=8u);
    let offset=radius*vec2<f32>(cos(angle),sin(angle))*p.lens.xy;
    film=vec4<f32>(film.xy+offset*(film.w-p.lens.z),film.zw);
  }
  let q=uv-0.5;
  let st=vec2<f32>(dot(p.orientation.xy,q),dot(p.orientation.zw,q))+0.5;
  let n=normalize((p.normals*vec4<f32>(normal,0.)).xyz);
  return Corner(film,(p.world*model).xyz,n,st);
}

fn light(in:Corner) -> vec3<f32> {
  if (p.flags.y>0.) {return vec3<f32>(1.);}
  let n=normalize(in.normal);
  var rgb=p.ambient.rgb;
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
    rgb+=lamp.energy.rgb*(attenuation*max(0.,dot(n,incident)));
  }
  return rgb;
}

fn shade(in:Corner, opaque:bool, front:bool) -> vec4<f32>{
  let color=surface(in,front);
  if((color.a>=1.)!=opaque){discard;}
  return color;
}

fn surface(in:Corner, front:bool)->vec4<f32>{
  if (select(p.flags.w>0.,p.flags.w<0.,front)) { discard; }
  let tex=read_input(in.uv,p.flags.x);
  let alpha=tex.a*p.tint.a;
  if(alpha<=0.){discard;}
  return vec4<f32>(tex.rgb*light(in)*p.tint.rgb*p.tint.a,alpha);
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
