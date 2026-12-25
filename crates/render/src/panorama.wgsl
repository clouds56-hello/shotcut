// Unit rays are evaluated only inside the requested gate.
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
  bounds:vec4<f32>,
  projection:vec4<f32>,
  rows:array<vec4<f32>,18>,
}
@group(0) @binding(0) var rear:texture_2d<f32>;
@group(0) @binding(1) var front:texture_2d<f32>;
@group(0) @binding(2) var linear_filter:sampler;
@group(0) @binding(3) var<uniform> view:View;

@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
  let p=array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.))[i];
  return vec4(p,0.,1.);
}

// Inverse Panini in gate coordinates. Solve once for both sensors
// before optical calibration, rolling shutter or seam selection.
fn forward(pixel_x:f32)->f32{
  let d=view.projection.x;
  if d==0. {return 1.;}
  let u=pixel_x*view.projection.y;
  let q=u*u;
  return (1.-d*d*q)/(1.+d*sqrt(1.+(1.-d*d)*q));
}

fn direction(l:Lens,p:vec2<f32>,x:f32)->vec3<f32>{
  return normalize(x*l.axis.xyz+p.x*l.right.xyz+p.y*l.down.xyz);
}

// Invert the monotonic map from the factory lens angle to the
// refracted ray. The caller only sends directions inside the fitted cap.
fn sensor_angle(wet:vec4<f32>,d:vec3<f32>,r:f32,limit:f32)->f32{
  let angle=atan2(r,d.z);
  if wet.x==0. {
    return angle-view.gate.w*r;
  }
  var t=clamp(angle/wet.x,0.,limit);
  for(var i=0;i<6;i++){
    let s=t*t;
    let k=s*wet.y;
    let m=s*s*wet.z;
    t=clamp(t-(t*(wet.x+k+m)-angle)/(wet.x+3.*k+5.*m),0.,limit);
  }
  return t;
}

fn address(l:Lens,d:vec3<f32>,wet:vec4<f32>,limit:f32)->vec2<f32>{
  let r=length(d.xy);
  let t=sensor_angle(wet,d,r,limit);
  let s=t*t;
  let k=l.radial;
  let radius=t*(1.+s*(k.x+s*(k.y+s*(k.z+s*(k.w+s*l.extra.x)))));
  let xy=d.xy*(radius/max(r,1e-7));
  let p=l.extra.yz;
  let uv=xy+dot(xy,xy)*p+2.*dot(xy,p)*xy;
  return l.intrinsics.zw+uv*l.intrinsics.xy;
}

fn row_ray(d:vec3<f32>,row:f32,base:u32)->vec3<f32>{
  let t=clamp(row,0.,1.)*8.;
  let k=min(u32(t),7u);
  let q=normalize(mix(view.rows[base+k],view.rows[base+k+1u],t-f32(k)));
  return d+2.*cross(q.xyz,cross(q.xyz,d)+q.w*d);
}

fn readout(l:Lens,d:vec3<f32>,wet:vec4<f32>,limit:f32,base:u32)->vec3<f32>{
  // The row depends on the corrected ray. Refine once using the actual
  // sensor ordinate, independent of roll or crop in the output gate.
  let first=row_ray(d,address(l,d,wet,limit).y,base);
  return row_ray(d,address(l,first,wet,limit).y,base);
}

fn inside(uv:vec2<f32>)->bool{
  let padding=view.bounds.z;
  return all(uv>=vec2(padding)) && all(uv<=vec2(1.-padding));
}

@fragment fn fragment(@builtin(position) point:vec4<f32>)->@location(0) vec4<f32>{
  let p=point.xy-view.gate.xy;
  let x=forward(p.x);
  var a=direction(view.rear,p,x);
  var b=direction(view.front,p,x);
  if view.bounds.w>0. {
    if a.z> -0.4 {a=readout(view.rear,a,view.wet_rear,view.bounds.x,0u);}
    if b.z> -0.4 {b=readout(view.front,b,view.wet_front,view.bounds.y,9u);}
  }
  var w=0.;
  var rear_uv=vec2(0.);
  var front_uv=vec2(0.);
  if view.wet_front.x>0. {
    // Only the actual footprint of a sensor can supply a missing ray.
    // Near a corner this can extend beyond the dry 90 degree circle.
    var rear_valid=a.z>=view.wet_rear.w;
    var front_valid=b.z>=view.wet_front.w;
    if rear_valid {
      rear_uv=address(view.rear,a,view.wet_rear,view.bounds.x);
      rear_valid=inside(rear_uv);
    }
    if front_valid {
      front_uv=address(view.front,b,view.wet_front,view.bounds.y);
      front_valid=inside(front_uv);
    }
    if !rear_valid && !front_valid {return vec4(0.,0.,0.,1.);}
    w=select(0.,1.,front_valid && (!rear_valid || b.z>a.z));
  } else {
    let feather=view.gate.z;
    w=smoothstep(-feather,feather,0.5*(b.z-a.z));
    if w<1. {rear_uv=address(view.rear,a,view.wet_rear,0.);}
    if w>0. {front_uv=address(view.front,b,view.wet_front,0.);}
  }
  var color=vec3(0.);
  if w<1. {
    color=textureSampleLevel(rear,linear_filter,rear_uv,0.).rgb;
  }
  if w>0. {
    color=mix(color,textureSampleLevel(front,linear_filter,front_uv,0.).rgb,w);
  }
  return vec4(color,1.);
}
