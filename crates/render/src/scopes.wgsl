// Measure the movie signal. Composite premultiplied linear RGB over
// black exactly as the recorder does. Count excursions before clipping.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>,1033>;
var<workgroup> tile: array<atomic<u32>,1033>;

fn count(index: u32) {
  atomicAdd(&tile[index], 1u);
}

fn observe(pixel: vec4<f32>) {
  let low = pixel.rgb < vec3(0.);
  let high = pixel.rgb > vec3(1.);
  if any(low) {
    count(1024u);
    if low.r {count(1025u);}
    if low.g {count(1026u);}
    if low.b {count(1027u);}
  }
  if any(high) {
    count(1028u);
    if high.r {count(1029u);}
    if high.g {count(1030u);}
    if high.b {count(1031u);}
  }
  if pixel.a <= 0. {count(1032u);}
  let linear = clamp(pixel.rgb, vec3(0.), vec3(1.));
  let rgb = select(1.055*pow(linear,vec3(1./2.4))-0.055,
                   12.92*linear, linear<=vec3(0.0031308));
  let y = dot(rgb,vec3(0.2126,0.7152,0.0722));
  let code = vec4<u32>(clamp(vec4(rgb,y)*255.+0.5,vec4(0.),vec4(255.)));
  count(code.r);
  count(256u+code.g);
  count(512u+code.b);
  count(768u+code.a);
}

// Workgroup storage is zero-initialized. Each block reduces 64x64 pixels
// locally, avoiding global contention on uniform skies or solid titles.
@compute @workgroup_size(16,16)
fn measure(@builtin(local_invocation_id) pos:vec3<u32>,
           @builtin(local_invocation_index) index:u32,
           @builtin(workgroup_id) group:vec3<u32>) {
  let origin = group.xy*64u+pos.xy;
  let size = textureDimensions(picture);
  for (var y=0u; y<64u; y+=16u) {
    for (var x=0u; x<64u; x+=16u) {
      let p = origin+vec2(x,y);
      if all(p<size) {observe(textureLoad(picture,p,0));}
    }
  }
  workgroupBarrier();
  for (var i=index; i<1033u; i+=256u) {
    let n = atomicLoad(&tile[i]);
    if n>0u {atomicAdd(&bins[i],n);}
  }
}
