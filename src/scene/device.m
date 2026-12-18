// Per-renderer textures and pipelines. Each call owns its input spans until
// the last GPU command completes. All color textures are premultiplied BGRA.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <MetalPerformanceShaders/MetalPerformanceShaders.h>
#import <CoreText/CoreText.h>
#import <Accelerate/Accelerate.h>

// Compositing uses premultiplied BGRA. GPUI samples a straight-alpha
// sprite, so convert only the isolated input just before presentation.
int plane_straight_alpha(uint8_t *pixels, size_t length, uint32_t width, uint32_t height) {
  size_t stride = (size_t)width * 4;
  if (!pixels || !stride || !height || length / stride != height || length % stride) return 0;
  vImage_Buffer image = { pixels, height, width, stride };
  return vImageUnpremultiplyData_RGBA8888(&image, &image, kvImageNoFlags) == kvImageNoError;
}

// Keep the matte view independent of the color image. This loop also
// runs during playback, where an extra round trip to Metal costs a frame.
void plane_matte(const uint8_t *restrict bgra, uint8_t *restrict mask, size_t pixels) {
  for (size_t i = 0; i < pixels; i++) {
    uint8_t a = bgra[4 * i + 3];
    mask[4 * i] = mask[4 * i + 1] = mask[4 * i + 2] = a;
    mask[4 * i + 3] = 255;
  }
}

typedef struct {
  float rows[10][4];
  const uint8_t *bgra;
  uint32_t width, height, stride, minify, mode;
  float sigma;
} Plane;
_Static_assert(sizeof(Plane)==192, "Check the Rust Plane layout.");

@interface PlaneMixer : NSObject {
@public
  id<MTLDevice> gpu;
  id<MTLCommandQueue> queue;
  id<MTLRenderPipelineState> pipelines[4];
  id<MTLTexture> output;
  NSMutableArray<id<MTLTexture>> *uploads;
}
@end
@implementation PlaneMixer
@end

static id<MTLTexture> texture(PlaneMixer *m, uint32_t w, uint32_t h,
                              MTLTextureUsage usage, BOOL mipmapped) {
  MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
    width:w height:h mipmapped:mipmapped];
  d.usage = usage;
  d.storageMode = m->gpu.hasUnifiedMemory ? MTLStorageModeShared : MTLStorageModeManaged;
  return [m->gpu newTextureWithDescriptor:d];
}

void *plane_create(const uint8_t *src, size_t length, uint32_t w, uint32_t h) {
  @autoreleasepool {
    @try {
      PlaneMixer *m = [PlaneMixer new];
      m->gpu = MTLCreateSystemDefaultDevice();
      m->queue = [m->gpu newCommandQueue];
      m->uploads = [NSMutableArray array];
      m->output = texture(m,w,h,MTLTextureUsageRenderTarget,NO);
      NSString *code = [[NSString alloc] initWithBytes:src length:length encoding:NSUTF8StringEncoding];
      NSError *error = nil;
      id<MTLLibrary> lib = [m->gpu newLibraryWithSource:code options:nil error:&error];
      if (!lib || !m->output || !m->queue) {
        if (error) NSLog(@"Scene pipeline: %@",error.localizedDescription);
        return NULL;
      }
      for (int i=0;i<4;i++) {
        MTLRenderPipelineDescriptor *p = [MTLRenderPipelineDescriptor new];
        p.vertexFunction = [lib newFunctionWithName:@"plane_vertex"];
        p.fragmentFunction = [lib newFunctionWithName:@"plane_fragment"];
        MTLRenderPipelineColorAttachmentDescriptor *c = p.colorAttachments[0];
        c.pixelFormat = MTLPixelFormatBGRA8Unorm;
        c.blendingEnabled = YES;
        c.sourceAlphaBlendFactor = MTLBlendFactorOne;
        c.destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
        c.sourceRGBBlendFactor = i==3 ? MTLBlendFactorDestinationColor : MTLBlendFactorOne;
        c.destinationRGBBlendFactor = i==1 ? MTLBlendFactorOneMinusSourceColor :
          i==2 ? MTLBlendFactorOne : MTLBlendFactorOneMinusSourceAlpha;
        m->pipelines[i] = [m->gpu newRenderPipelineStateWithDescriptor:p error:nil];
        if (!m->pipelines[i]) return NULL;
      }
      return (__bridge_retained void *)m;
    } @catch(NSException *ex) { return NULL; }
  }
}

void plane_release(void *handle) {
  @autoreleasepool { PlaneMixer *m = (__bridge_transfer PlaneMixer *)handle; (void)m; }
}

int plane_draw(void *handle, const Plane *layers, size_t count, int transparent, uint8_t *dest, size_t capacity) {
  @autoreleasepool {
    @try {
      PlaneMixer *m = (__bridge PlaneMixer *)handle;
      const size_t w=m->output.width, h=m->output.height;
      if (capacity != w*h*4 || count>49) return 0;
      id<MTLCommandBuffer> commands = [m->queue commandBuffer];
      NSMutableArray<id<MTLTexture>> *frames = [NSMutableArray arrayWithCapacity:count];
      while (m->uploads.count > count) [m->uploads removeLastObject];
      for (size_t i=0;i<count;i++) {
        const Plane *p=&layers[i];
        if (!p->width || !p->height || p->stride < (size_t)p->width*4 || p->mode>3 || !p->bgra) return 0;
        BOOL blurSource = p->sigma>.25f && p->width>1 && p->height>1;
        BOOL minify = p->minify != 0;
        BOOL mipmapped = minify && !blurSource;
        id<MTLTexture> t = i<m->uploads.count ? m->uploads[i] : nil;
        if (t.width!=p->width || t.height!=p->height || (t.mipmapLevelCount>1)!=mipmapped) {
          t = texture(m,p->width,p->height,MTLTextureUsageShaderRead,mipmapped);
          if (!t) return 0;
          m->uploads[i]=t;
        }
        [t replaceRegion:MTLRegionMake2D(0,0,p->width,p->height) mipmapLevel:0
          withBytes:p->bgra bytesPerRow:p->stride];
        if (blurSource) {
          id<MTLTexture> blurred = texture(m,p->width,p->height,MTLTextureUsageShaderRead|MTLTextureUsageShaderWrite,minify);
          if (!blurred) return 0;
          MPSImageGaussianBlur *blur = [[MPSImageGaussianBlur alloc] initWithDevice:m->gpu sigma:p->sigma];
          // Match the motion renderer and plane sampler. Black padding would
          // attenuate even a fully opaque source along all four frame edges.
          blur.edgeMode = MPSImageEdgeModeClamp;
          [blur encodeToCommandBuffer:commands sourceTexture:t destinationTexture:blurred];
          t = blurred;
        }
        [frames addObject:t];
      }
      // Full-size video planes skip this pass. Mips of defocused planes
      // must be generated from the blur output, after the source upload.
      id<MTLBlitCommandEncoder> downsample = nil;
      for (id<MTLTexture> frame in frames) {
        if (frame.mipmapLevelCount<=1) continue;
        if (!downsample) downsample = [commands blitCommandEncoder];
        if (!downsample) return 0;
        [downsample generateMipmapsForTexture:frame];
      }
      [downsample endEncoding];
      MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
      pass.colorAttachments[0].texture = m->output;
      pass.colorAttachments[0].loadAction = MTLLoadActionClear;
      pass.colorAttachments[0].clearColor = MTLClearColorMake(0,0,0,transparent ? 0 : 1);
      pass.colorAttachments[0].storeAction = MTLStoreActionStore;
      id<MTLRenderCommandEncoder> enc = [commands renderCommandEncoderWithDescriptor:pass];
      if (!enc) return 0;
      for (size_t i=0;i<count;i++) {
        const Plane *p=&layers[i];
        [enc setRenderPipelineState:m->pipelines[p->mode]];
        [enc setVertexBytes:p->rows length:sizeof(p->rows) atIndex:0];
        [enc setFragmentBytes:p->rows length:sizeof(p->rows) atIndex:0];
        [enc setFragmentTexture:frames[i] atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4];
      }
      [enc endEncoding];
      if (!m->gpu.hasUnifiedMemory) {
        id<MTLBlitCommandEncoder> sync = [commands blitCommandEncoder];
        [sync synchronizeResource:m->output];
        [sync endEncoding];
      }
      [commands commit];
      [commands waitUntilCompleted];
      if (commands.status != MTLCommandBufferStatusCompleted) return 0;
      [m->output getBytes:dest bytesPerRow:w*4 fromRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0];
      return 1;
    } @catch(NSException *ex) { return 0; }
  }
}

// CoreText can rasterize multilingual titles on a worker without a window.
// Draw complete lines on a transparent surface, preserving antialiasing.
int plane_text(const char *text, const char *font, float size, const float *rgba,
               uint8_t *dest, uint32_t w, uint32_t h) {
  @autoreleasepool {
    @try {
      NSString *label=[NSString stringWithUTF8String:text];
      NSString *name=[NSString stringWithUTF8String:font];
      if (!label || !name) return 0;
      CTFontRef face=CTFontCreateWithName((__bridge CFStringRef)name,size,NULL);
      if (!face) return 0;
      CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
      CGContextRef ctx=CGBitmapContextCreate(dest,w,h,8,w*4,space,
        kCGImageAlphaPremultipliedFirst|kCGBitmapByteOrder32Little);
      CGFloat values[]={rgba[0],rgba[1],rgba[2],rgba[3]};
      CGColorRef color=CGColorCreate(space,values);
      CGColorSpaceRelease(space);
      if (!ctx || !color) {
        if (ctx) CGContextRelease(ctx);
        if (color) CGColorRelease(color);
        CFRelease(face);
        return 0;
      }
      NSDictionary *attrs=@{(__bridge NSString *)kCTFontAttributeName:(__bridge id)face,
        (__bridge NSString *)kCTForegroundColorAttributeName:(__bridge id)color};
      NSArray *lines=[label componentsSeparatedByString:@"\n"];
      CGFloat pitch=size*1.22;
      CGFloat y=(h+pitch*(lines.count-1)-CTFontGetAscent(face)+CTFontGetDescent(face))/2;
      for (NSString *s in lines) {
        NSAttributedString *content=[[NSAttributedString alloc] initWithString:s attributes:attrs];
        CTLineRef line=CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)content);
        CGFloat length=CTLineGetTypographicBounds(line,NULL,NULL,NULL);
        CGContextSetTextPosition(ctx,(w-length)/2,y);
        CTLineDraw(line,ctx);
        CFRelease(line);
        y-=pitch;
      }
      CGContextRelease(ctx);
      CFRelease(face);
      CGColorRelease(color);
      return 1;
    } @catch(NSException *ex) { return 0; }
  }
}
