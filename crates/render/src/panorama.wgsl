// Unit rays are evaluated only inside the requested perspective gate.
struct Lens {
  axis:vec4<f32>,
  right:vec4<f32>,
  down:vec4<f32>,
  intrinsics:vec4<f32>,
  radial:vec4<f32>,
  extra:vec4<f32>,
}
struct View {
  gate:vec4<f32>,
  rear:Lens,
  front:Lens,
}
@group(0) @binding(0) var rear:texture_2d<f32>;
@group(0) @binding(1) var front:texture_2d<f32>;
@group(0) @binding(2) var linear_filter:sampler;
@group(0) @binding(3) var<uniform> view:View;

@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
  let p=array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.))[i];
  return vec4(p,0.,1.);
}

fn direction(l:Lens,p:vec2<f32>)->vec3<f32>{
  return normalize(l.axis.xyz+p.x*l.right.xyz+p.y*l.down.xyz);
}

fn address(l:Lens,d:vec3<f32>)->vec2<f32>{
  let r=length(d.xy);
  // Bring the two optical centers slightly toward their shared subject.
  let t=atan2(r,d.z)-view.gate.w*r;
  let s=t*t;
  let k=l.radial;
  let radius=t*(1.+s*(k.x+s*(k.y+s*(k.z+s*(k.w+s*l.extra.x)))));
  let xy=d.xy*(radius/max(r,1e-7));
  let p=l.extra.yz;
  let uv=xy+dot(xy,xy)*p+2.*dot(xy,p)*xy;
  return l.intrinsics.zw+uv*l.intrinsics.xy;
}

@fragment fn fragment(@builtin(position) point:vec4<f32>)->@location(0) vec4<f32>{
  let p=point.xy-view.gate.xy;
  let a=direction(view.rear,p);
  let b=direction(view.front,p);
  let feather=view.gate.z;
  let w=smoothstep(-feather,feather,0.5*(b.z-a.z));
  var color=vec3(0.);
  if w<1. {
    color=textureSampleLevel(rear,linear_filter,address(view.rear,a),0.).rgb;
  }
  if w>0. {
    color=mix(color,textureSampleLevel(front,linear_filter,address(view.front,b),0.).rgb,w);
  }
  return vec4(color,1.);
}
