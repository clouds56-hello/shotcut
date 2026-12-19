#import <Metal/Metal.h>

// Resolve coverage once after all the layers have blended. A narrow shape
// can touch several samples even when it misses the center of every pixel.
// Keep these samples in tile memory where available.
static id<MTLTexture> coverageTarget(id<MTLDevice> gpu, id<MTLTexture> output) {
  if (![gpu supportsTextureSampleCount:4]) return output;
  MTLTextureDescriptor *d = [MTLTextureDescriptor
    texture2DDescriptorWithPixelFormat:output.pixelFormat
    width:output.width height:output.height mipmapped:NO];
  d.textureType = MTLTextureType2DMultisample;
  d.sampleCount = 4;
  d.usage = MTLTextureUsageRenderTarget;
  d.storageMode = MTLStorageModePrivate;
  if (@available(macOS 11.0, *)) {
    if ([gpu supportsFamily:MTLGPUFamilyApple1]) d.storageMode = MTLStorageModeMemoryless;
  }
  return [gpu newTextureWithDescriptor:d];
}

static MTLRenderPassDescriptor *colorPass(id<MTLTexture> output, id<MTLTexture> coverage,
                                          double alpha) {
  MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
  MTLRenderPassColorAttachmentDescriptor *color = pass.colorAttachments[0];
  color.texture = coverage;
  if (coverage.sampleCount > 1) {
    color.resolveTexture = output;
    color.storeAction = MTLStoreActionMultisampleResolve;
  } else {
    color.storeAction = MTLStoreActionStore;
  }
  color.loadAction = MTLLoadActionClear;
  color.clearColor = MTLClearColorMake(0, 0, 0, alpha);
  return pass;
}
