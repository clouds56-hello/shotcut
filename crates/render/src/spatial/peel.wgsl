// The previous depth and draw order belong to the same sample. An
// opaque hit or an empty pixel closes the ray by writing a zero order.
@group(1) @binding(2) var<uniform> strip:vec4<f32>;

struct Hit {
  @builtin(position) position:vec4<f32>,
  @location(0) @interpolate(perspective,sample) world:vec3<f32>,
  @location(1) @interpolate(perspective,sample) normal:vec3<f32>,
  @location(2) @interpolate(perspective,sample) uv:vec2<f32>,
  @location(3) @interpolate(flat) order:u32,
  @location(4) @interpolate(flat) shift:vec2<f32>,
}

@vertex fn strip_vertex(
  @location(0) pos:vec3<f32>,
  @location(1) normal:vec3<f32>,
  @location(2) uv:vec2<f32>,
  @builtin(instance_index) pupil:u32,
  @builtin(vertex_index) index:u32,
) -> Hit {
  let r=stage_vertex(pos,normal,uv,pupil);
  let film=vec4<f32>(r.position.xy*strip.xy+strip.zw*r.position.w,r.position.zw);
  return Hit(film,r.world,r.normal,r.uv,p.primitive.x+index/3u,r.shift);
}

fn corner(hit:Hit)->Corner {
  return Corner(hit.position,hit.world,hit.normal,hit.uv,hit.shift);
}

fn behind(hit:Hit,coverage_sample:u32)->bool{
  let pixel=vec2<i32>(hit.position.xy);
  let order=previous_order(pixel,coverage_sample);
  let previous=previous_depth(pixel,coverage_sample);
  return order!=0u && (hit.position.z<previous ||
    (hit.position.z==previous && hit.order<order));
}

struct Layer {
  @location(0) color:vec4<f32>,
  @location(1) priority:vec4<f32>,
  @builtin(frag_depth) depth:f32,
}

fn peel(hit:Hit,front:bool)->Layer{
  let color=surface(corner(hit),front);
  let key=select(hit.order,0u,color.a>=1.);
  return Layer(color,unpack4x8unorm(key),hit.position.z);
}

@fragment fn closest(hit:Hit,@builtin(front_facing) front:bool)->Layer{
  return peel(hit,front);
}

@fragment fn farther(hit:Hit,@builtin(front_facing) front:bool,@builtin(sample_index) i:u32)->Layer{
  if (!behind(hit,i)) { discard; }
  return peel(hit,front);
}

// Deep stacks keep the remaining contribution, including any opaque
// background. Use the ordinary depth and fractional passes behind the
// final peeled sample instead of discarding the rest of the scene.
@fragment fn rear_solid(hit:Hit,@builtin(front_facing) front:bool,@builtin(sample_index) i:u32)->@location(0) vec4<f32>{
  if (!behind(hit,i)) { discard; }
  return shade(corner(hit),true,front);
}

@fragment fn rear_coverage(hit:Hit,@builtin(front_facing) front:bool,@builtin(sample_index) i:u32)->@location(0) vec4<f32>{
  if (!behind(hit,i)) { discard; }
  return shade(corner(hit),false,front);
}
