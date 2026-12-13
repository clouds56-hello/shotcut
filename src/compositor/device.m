// Synchronous, one instance per render worker. The caller owns all byte spans.
// Keep the cache bounded to two sources, three intermediate surfaces, one
// destination and one LUT per grade. No application or window is required.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

typedef struct {
  uint32_t width, height;
  const uint8_t *bytes;
} Input;

typedef struct {
  float rows[8][4];
} LayerParams;

typedef struct {
  Input inputs[2];
  LayerParams layers[3];
  float transition[4];
  uint32_t width, height, hasGlobal, hasSecond;
} Draw;

_Static_assert(sizeof(Input) == 16 && sizeof(LayerParams) == 128 && sizeof(Draw) == 448,
               "Keep device.m and metal.rs layouts synchronized.");

@interface ClipMetal : NSObject {
@public
  id<MTLDevice> device;
  id<MTLCommandQueue> queue;
  id<MTLComputePipelineState> layer;
  id<MTLComputePipelineState> transition;
  id<MTLTexture> images[6];
  id<MTLTexture> cubes[3];
  id<MTLTexture> dummy;
}
@end
@implementation ClipMetal
@end

static int fail(char *error, size_t cap, NSString *message) {
  snprintf(error, cap, "%s", message.UTF8String ?: "Unknown Metal error.");
  return 0;
}

static MTLStorageMode cpuVisible(id<MTLDevice> device) {
  return device.hasUnifiedMemory ? MTLStorageModeShared : MTLStorageModeManaged;
}

static id<MTLTexture> makeCube(ClipMetal *gpu, NSUInteger size) {
  MTLTextureDescriptor *desc = [MTLTextureDescriptor new];
  desc.textureType = MTLTextureType3D;
  desc.pixelFormat = MTLPixelFormatRGBA32Float;
  desc.width = desc.height = size;
  desc.depth = size;
  desc.usage = MTLTextureUsageShaderRead;
  desc.storageMode = cpuVisible(gpu->device);
  return [gpu->device newTextureWithDescriptor:desc];
}

static id<MTLComputePipelineState> pipeline(ClipMetal *gpu, id<MTLLibrary> library,
                                           NSString *name, NSError **error) {
  id<MTLFunction> function = [library newFunctionWithName:name];
  if (!function) return nil;
  return [gpu->device newComputePipelineStateWithFunction:function error:error];
}

void *clip_metal_create(const uint8_t *source, size_t length, char *error, size_t cap) {
  @autoreleasepool {
    @try {
      ClipMetal *gpu = [ClipMetal new];
      gpu->device = MTLCreateSystemDefaultDevice();
      if (!gpu->device) {
        fail(error, cap, @"No Metal device is available.");
        return NULL;
      }
      gpu->queue = [gpu->device newCommandQueue];
      gpu->dummy = makeCube(gpu, 1);
      if (!gpu->queue || !gpu->dummy) {
        fail(error, cap, @"Could not initialize Metal textures and command queue.");
        return NULL;
      }
      NSString *code = [[NSString alloc] initWithBytes:source length:length encoding:NSUTF8StringEncoding];
      NSError *reason = nil;
      id<MTLLibrary> library = [gpu->device newLibraryWithSource:code options:nil error:&reason];
      if (!library || !(gpu->layer = pipeline(gpu, library, @"renderLayer", &reason))
                   || !(gpu->transition = pipeline(gpu, library, @"blendLayers", &reason))) {
        fail(error, cap, reason.localizedDescription ?: @"Metal kernel unavailable.");
        return NULL;
      }
      return (__bridge_retained void *)gpu;
    } @catch (NSException *ex) {
      fail(error, cap, ex.reason);
      return NULL;
    }
  }
}

void clip_metal_destroy(void *handle) {
  @autoreleasepool {
    ClipMetal *gpu = (__bridge_transfer ClipMetal *)handle;
    (void)gpu;
  }
}

int clip_metal_upload(void *handle, size_t slot, size_t size, const float *rgba,
                      char *error, size_t cap) {
  @autoreleasepool {
    @try {
      ClipMetal *gpu = (__bridge ClipMetal *)handle;
      if (slot >= 3 || size < 2 || size > 65) return fail(error, cap, @"Invalid 3D table.");
      id<MTLTexture> table = makeCube(gpu, size);
      if (!table) return fail(error, cap, @"Could not allocate a Metal LUT.");
      [table replaceRegion:MTLRegionMake3D(0, 0, 0, size, size, size) mipmapLevel:0 slice:0
         withBytes:rgba bytesPerRow:16 * size bytesPerImage:16 * size * size];
      gpu->cubes[slot] = table;
      return 1;
    } @catch (NSException *ex) {
      return fail(error, cap, ex.reason);
    }
  }
}

enum Surface { First, Second, LayerA, LayerB, Blend, Output };

static id<MTLTexture> surface(ClipMetal *gpu, enum Surface slot, NSUInteger w, NSUInteger h) {
  id<MTLTexture> texture = gpu->images[slot];
  if (texture && texture.width == w && texture.height == h) return texture;
  BOOL scratch = slot >= LayerA && slot <= Blend;
  MTLPixelFormat format = scratch ? MTLPixelFormatRGBA16Float : MTLPixelFormatBGRA8Unorm;
  MTLTextureDescriptor *desc = [MTLTextureDescriptor
    texture2DDescriptorWithPixelFormat:format width:w height:h mipmapped:NO];
  desc.storageMode = scratch ? MTLStorageModePrivate : cpuVisible(gpu->device);
  desc.usage = MTLTextureUsageShaderRead;
  if (slot >= LayerA) desc.usage |= MTLTextureUsageShaderWrite;
  gpu->images[slot] = [gpu->device newTextureWithDescriptor:desc];
  return gpu->images[slot];
}

static BOOL encode(id<MTLCommandBuffer> buffer, id<MTLComputePipelineState> pipeline,
                   id<MTLTexture> first, id<MTLTexture> second, id<MTLTexture> dest,
                   const void *uniforms, NSUInteger length) {
  id<MTLComputeCommandEncoder> encoder = [buffer computeCommandEncoder];
  if (!encoder) return NO;
  [encoder setComputePipelineState:pipeline];
  [encoder setTexture:first atIndex:0];
  [encoder setTexture:second atIndex:1];
  [encoder setTexture:dest atIndex:2];
  [encoder setBytes:uniforms length:length atIndex:0];
  NSUInteger w = pipeline.threadExecutionWidth;
  NSUInteger h = MIN(pipeline.maxTotalThreadsPerThreadgroup / w, 8);
  MTLSize groups = MTLSizeMake((dest.width + w - 1) / w, (dest.height + h - 1) / h, 1);
  [encoder dispatchThreadgroups:groups threadsPerThreadgroup:MTLSizeMake(w, h, 1)];
  [encoder endEncoding];
  return YES;
}

static int render(ClipMetal *gpu, const Draw *draw, uint8_t *pixels, char *error, size_t cap) {
  NSUInteger w = draw->width, h = draw->height;
  id<MTLCommandBuffer> command = [gpu->queue commandBuffer];
  id<MTLTexture> output = surface(gpu, Output, w, h);
  if (!command || !output) return fail(error, cap, @"Could not allocate the Metal output.");
  id<MTLTexture> layers[2];
  for (int i = 0; i < (draw->hasSecond ? 2 : 1); ++i) {
    Input frame = draw->inputs[i];
    id<MTLTexture> source = surface(gpu, i ? Second : First, frame.width, frame.height);
    layers[i] = (draw->hasGlobal || draw->hasSecond)
      ? surface(gpu, i ? LayerB : LayerA, w, h) : output;
    if (!source || !layers[i]) return fail(error, cap, @"Could not allocate a Metal layer.");
    [source replaceRegion:MTLRegionMake2D(0, 0, frame.width, frame.height)
      mipmapLevel:0 withBytes:frame.bytes bytesPerRow:frame.width * 4];
    if (!encode(command, gpu->layer, source, gpu->cubes[i] ?: gpu->dummy, layers[i],
                &draw->layers[i], sizeof(LayerParams))) {
      return fail(error, cap, @"Could not encode a Metal layer.");
    }
  }
  id<MTLTexture> merged = layers[0];
  if (draw->hasSecond) {
    merged = draw->hasGlobal ? surface(gpu, Blend, w, h) : output;
    if (!merged || !encode(command, gpu->transition, layers[0], layers[1], merged,
                           draw->transition, sizeof(draw->transition))) {
      return fail(error, cap, @"Could not encode the transition.");
    }
  }
  if (draw->hasGlobal &&
      !encode(command, gpu->layer, merged, gpu->cubes[2] ?: gpu->dummy, output,
              &draw->layers[2], sizeof(LayerParams))) {
    return fail(error, cap, @"Could not encode the global look.");
  }
  if (output.storageMode == MTLStorageModeManaged) {
    id<MTLBlitCommandEncoder> blit = [command blitCommandEncoder];
    if (!blit) return fail(error, cap, @"Could not synchronize the Metal output.");
    [blit synchronizeResource:output];
    [blit endEncoding];
  }
  [command commit];
  [command waitUntilCompleted];
  if (command.status != MTLCommandBufferStatusCompleted) {
    return fail(error, cap, command.error.localizedDescription ?: @"Metal render failed.");
  }
  [output getBytes:pixels bytesPerRow:4 * w fromRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0];
  return 1;
}

int clip_metal_draw(void *handle, const Draw *draw, uint8_t *pixels, char *error, size_t cap) {
  @autoreleasepool {
    @try {
      return render((__bridge ClipMetal *)handle, draw, pixels, error, cap);
    } @catch (NSException *ex) {
      return fail(error, cap, ex.reason);
    }
  }
}
