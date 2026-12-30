// Composite inputs are premultiplied and linear. Work in straight RGB,
// enter the requested table space once, and restore alpha after the mix.
struct Grade {
  slope_glow: vec4<f32>,
  offset_amount: vec4<f32>,
  power_saturation: vec4<f32>,
  tone: vec4<f32>, // contrast, pivot, LUT amount, use sRGB
  low_edge: vec4<f32>,
  scale_chart: vec4<f32>,
  output_size: vec4<f32>, // width, height, display controls, grain seed
  gains: vec4<f32>, // exposure and white balance, sharpen
  tones: vec4<f32>, // shadows, highlights, vignette, grain
}
@group(0) @binding(0) var picture:texture_2d<f32>;
@group(0) @binding(1) var lut:texture_3d<f32>;
@group(0) @binding(2) var trilinear:sampler;
@group(0) @binding(3) var<uniform> g:Grade;

@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
  let p=array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.))[i];
  return vec4(p,0.,1.);
}

fn working(v:vec3<f32>)->vec3<f32>{
  if g.output_size.z > 0. { return encode(v); }
  return v;
}

// Gather premultiplied taps before dividing by coverage. Hidden RGB must
// never brighten an opaque edge. The radius follows the output height.
fn neighborhood(uv:vec2<f32>,r:vec2<f32>)->vec4<f32>{
  let q=vec2(r.x,-r.y);
  return 0.25*(
    textureSampleLevel(picture,trilinear,uv+r,0.)+
    textureSampleLevel(picture,trilinear,uv-r,0.)+
    textureSampleLevel(picture,trilinear,uv+q,0.)+
    textureSampleLevel(picture,trilinear,uv-q,0.));
}

fn bloom(v:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
  let r=0.009*g.output_size.y/g.output_size.xy;
  let taps=0.55*neighborhood(uv,0.55*r)
          +0.30*neighborhood(uv,r)
          +0.15*neighborhood(uv,1.8*r);
  if taps.a<=0. { return v; }
  let halo=clamp(working(taps.rgb/taps.a),vec3(0.),vec3(1.));
  let luma=dot(halo,vec3(0.2126,0.7152,0.0722));
  return v+max(vec3(1.)-v,vec3(0.))*halo*(0.70*g.slope_glow.w*smoothstep(0.37,0.95,luma));
}

fn noise(pixel:vec2<u32>)->f32{
  var h=pixel.x*1597334677u ^ pixel.y*3812015801u ^ u32(g.output_size.w)*2798796415u;
  h^=h>>16u;
  h*=0x7feb352du;
  h^=h>>15u;
  h*=0x846ca68bu;
  h^=h>>16u;
  return f32(h&0xffffu)/65535.-0.5;
}

fn correct(input:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
  var rgb=working(input);
  if g.gains.w>0. && g.scale_chart.w==0. {
    let near=neighborhood(uv,1./g.output_size.xy);
    if near.a>0. { rgb+=0.85*g.gains.w*(rgb-working(near.rgb/near.a)); }
  }
  if g.slope_glow.w>0. && g.scale_chart.w==0. { rgb=bloom(rgb,uv); }
  rgb*=g.gains.xyz;
  let light=dot(rgb,vec3(0.2126,0.7152,0.0722));
  let lift=g.tones.x*(1.-smoothstep(0.08,0.65,light));
  let highlight=g.tones.y*smoothstep(0.35,0.92,light);
  rgb+=vec3(0.22*(lift+highlight));
  let base=rgb*g.slope_glow.xyz+g.offset_amount.xyz;
  // Stop very bright values from overflowing power before the final mix.
  var v=sign(base)*pow(min(abs(base),vec3(65504.)),g.power_saturation.xyz);
  v=(v-g.tone.y)*g.tone.x+g.tone.y;
  let luma=dot(v,vec3(0.2126,0.7152,0.0722));
  v=mix(vec3(luma),v,g.power_saturation.w);
  if g.output_size.z>0. { v=decode(clamp(v,vec3(0.),vec3(1.))); }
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
  if g.tones.z>0. && g.scale_chart.w==0. {
    let r=uv*2.-1.;
    v*=1.-0.78*g.tones.z*smoothstep(0.17,2.,dot(r,r));
  }
  if g.tones.w>0. && g.scale_chart.w==0. {
    // One luminance perturbation in display space. Fade at the endpoints
    // to keep neutral black and white stable without clipping HDR values.
    let code=encode(v);
    let lightness=dot(code,vec3(0.2126,0.7152,0.0722));
    let weight=smoothstep(0.,0.12,min(lightness,1.-lightness));
    v=decode(code+vec3(weight*0.1*g.tones.w*noise(vec2<u32>(uv*g.output_size.xy))));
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
    return vec4(clamp(correct(v,uv),vec3(-65504.),vec3(65504.)),1.);
  }
  let sample=textureLoad(picture,vec2<i32>(xy.xy),0);
  if sample.a<=0. { return vec4(0.); }
  let result=correct(sample.rgb/sample.a,xy.xy/g.output_size.xy)*sample.a;
  return vec4(clamp(result,vec3(-65504.),vec3(65504.)),sample.a);
}
