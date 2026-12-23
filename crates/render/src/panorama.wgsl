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
  wet_rear:vec4<f32>,
  wet_front:vec4<f32>,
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

// Invert the monotonic map from the factory lens angle to the
// refracted ray. The caller only sends directions inside the fitted cap.
fn sensor_angle(wet:vec4<f32>,d:vec3<f32>,r:f32)->f32{
  let angle=atan2(r,d.z);
  if wet.x==0. {
    return angle-view.gate.w*r;
  }
  var t=clamp(angle/wet.x,0.,1.57079633);
  for(var i=0;i<5;i++){
    let k=wet.y*t*t;
    t=clamp(t-(t*(wet.x+k)-angle)/(wet.x+3.*k),0.,1.57079633);
  }
  return t;
}

fn address(l:Lens,d:vec3<f32>,wet:vec4<f32>)->vec2<f32>{
  let r=length(d.xy);
  let t=sensor_angle(wet,d,r);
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
  // A missing part of the sphere stays opaque black. Never sample,
  // extrapolate or blend a sensor beyond its usable angular range.
  var w=0.;
  if view.wet_front.x>0. {
    let rear_valid=a.z>=view.wet_rear.z;
    let front_valid=b.z>=view.wet_front.z;
    if !rear_valid && !front_valid {return vec4(0.,0.,0.,1.);}
    w=select(0.,1.,front_valid && (!rear_valid || b.z>a.z));
  } else {
    let feather=view.gate.z;
    w=smoothstep(-feather,feather,0.5*(b.z-a.z));
  }
  var color=vec3(0.);
  if w<1. {
    color=textureSampleLevel(rear,linear_filter,address(view.rear,a,view.wet_rear),0.).rgb;
  }
  if w>0. {
    color=mix(color,textureSampleLevel(front,linear_filter,address(view.front,b,view.wet_front),0.).rgb,w);
  }
  return vec4(color,1.);
}
