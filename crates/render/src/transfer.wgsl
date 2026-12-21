// Straight linear RGB to sRGB and back. Alpha is always linear.
fn encode(v:vec3<f32>)->vec3<f32>{
  let hi=1.055*pow(max(v,vec3(0.)),vec3(1./2.4))-0.055;
  return select(hi,12.92*v,v<=vec3(0.0031308));
}
fn decode(v:vec3<f32>)->vec3<f32>{
  let hi=pow(max((v+0.055)/1.055,vec3(0.)),vec3(2.4));
  return select(hi,v/12.92,v<=vec3(0.04045));
}
