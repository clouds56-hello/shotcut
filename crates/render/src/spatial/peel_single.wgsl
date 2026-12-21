@group(1) @binding(0) var prior_z:texture_depth_2d;
@group(1) @binding(1) var prior_order:texture_2d<f32>;
fn previous_order(pixel:vec2<i32>, i:u32)->u32{
  return pack4x8unorm(textureLoad(prior_order,pixel,0));
}
fn previous_depth(pixel:vec2<i32>, i:u32)->f32{
  return textureLoad(prior_z,pixel,0);
}
