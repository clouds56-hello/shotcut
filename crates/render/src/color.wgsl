// Composite inputs are premultiplied and linear. Work in straight RGB,
// enter the requested table space once, and restore alpha after the mix.
struct Grade {
  slope_exposure: vec4<f32>,
  offset_amount: vec4<f32>,
  power_saturation: vec4<f32>,
  tone: vec4<f32>, // contrast, pivot, LUT amount, use sRGB
  low_edge: vec4<f32>,
  scale_chart: vec4<f32>,
  output_size: vec4<f32>,
}
@group(0) @binding(0) var picture:texture_2d<f32>;
@group(0) @binding(1) var lut:texture_3d<f32>;
@group(0) @binding(2) var trilinear:sampler;
@group(0) @binding(3) var<uniform> g:Grade;

@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
  let p=array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.))[i];
  return vec4(p,0.,1.);
}

fn encode(v:vec3<f32>)->vec3<f32>{
  let hi=1.055*pow(max(v,vec3(0.)),vec3(1./2.4))-0.055;
  return select(hi,12.92*v,v<=vec3(0.0031308));
}
fn decode(v:vec3<f32>)->vec3<f32>{
  let hi=pow(max((v+0.055)/1.055,vec3(0.)),vec3(2.4));
  return select(hi,v/12.92,v<=vec3(0.04045));
}

fn correct(input:vec3<f32>)->vec3<f32>{
  let base=input*g.slope_exposure.w*g.slope_exposure.xyz+g.offset_amount.xyz;
  // Stop very bright values from overflowing power before the final mix.
  var v=sign(base)*pow(min(abs(base),vec3(65504.)),g.power_saturation.xyz);
  v=(v-g.tone.y)*g.tone.x+g.tone.y;
  let luma=dot(v,vec3(0.2126,0.7152,0.0722));
  v=mix(vec3(luma),v,g.power_saturation.w);
  if g.tone.z>0. {
    var value=v;
    if g.tone.w>0. { value=encode(v); }
    // The first and last lattice samples lie at texel centers.
    let unit=clamp((value-g.low_edge.xyz)*g.scale_chart.xyz,vec3(0.),vec3(1.));
    let edge=g.low_edge.w;
    let uvw=(unit*(edge-1.)+0.5)/edge;
    var looked=textureSampleLevel(lut,trilinear,uvw,0.).rgb;
    if g.tone.w>0. { looked=decode(looked); }
    v=mix(v,looked,g.tone.z);
  }
  return mix(input,v,g.offset_amount.w);
}

// Equal source patches on either side. Include near-black separation,
// skin and sky tones, a neutral ramp and a sweep through the cube interior.
fn chart(uv:vec2<f32>)->vec3<f32>{
  let x=fract(uv.x*2.);
  let y=uv.y;
  if y<0.56 {
    let hue=clamp(abs(fract(x+vec3(0.,2./3.,1./3.))*6.-3.)-1.,vec3(0.),vec3(1.));
    return mix(vec3(1.),hue,min(1.,y*3.8))*(1.-0.85*smoothstep(0.29,0.56,y));
  }
  if y<0.75 {
    return vec3(x);
  }
  if y<0.85 {
    return vec3(floor(x*12.)/11.);
  }
  let chips=array<vec3<f32>,8>(
    vec3(0.12,0.16,0.23),vec3(0.30,0.51,0.73),vec3(0.87,0.94,0.98),vec3(0.23,0.46,0.36),
    vec3(0.34,0.20,0.16),vec3(0.68,0.44,0.32),vec3(0.91,0.70,0.56),vec3(1.00,0.82,0.42));
  return chips[min(u32(x*8.),7u)];
}

@fragment fn fragment(@builtin(position) xy:vec4<f32>)->@location(0) vec4<f32>{
  if g.scale_chart.w>0. {
    let uv=xy.xy/g.output_size.xy;
    let v=decode(chart(uv));
    if uv.x<0.5 { return vec4(v,1.); }
    return vec4(clamp(correct(v),vec3(-65504.),vec3(65504.)),1.);
  }
  let sample=textureLoad(picture,vec2<i32>(xy.xy),0);
  if sample.a<=0. { return vec4(0.); }
  let result=correct(sample.rgb/sample.a)*sample.a;
  return vec4(clamp(result,vec3(-65504.),vec3(65504.)),sample.a);
}
