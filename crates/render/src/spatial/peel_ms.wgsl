@group(1) @binding(0) var prior_z:texture_depth_multisampled_2d;
@group(1) @binding(1) var prior_order:texture_multisampled_2d<f32>;
fn previous_order(pixel:vec2<i32>, i:u32)->u32{
  return pack4x8unorm(textureLoad(prior_order,pixel,i32(i)));
}
fn previous_depth(pixel:vec2<i32>, i:u32)->f32{
  return textureLoad(prior_z,pixel,i32(i));
}
