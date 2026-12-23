// Vision receives local perspective views. Every rectangle returned to Rust
// has normalized coordinates in the full picture, with top-left origin.
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Vision/Vision.h>

typedef struct {
  float x, y, width, height, score;
} RVBody;

static BOOL detect_crop(CGImageRef image, CGRect rect, RVBody *out,
                        int capacity, int *count, char *message) {
  @autoreleasepool {
    CGImageRef crop = CGImageCreateWithImageInRect(image, rect);
    if (!crop) {
      snprintf(message, 512, "Could not crop a tracking sample");
      return NO;
    }
    VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:crop options:@{}];
    CGImageRelease(crop);
    VNDetectHumanRectanglesRequest *request = [VNDetectHumanRectanglesRequest new];
    request.upperBodyOnly = NO;
    NSError *error = nil;
    if (![handler performRequests:@[request] error:&error]) {
      snprintf(message, 512, "%s", error.localizedDescription.UTF8String ?: "Person detection failed");
      return NO;
    }
    CGFloat width = CGImageGetWidth(image), height = CGImageGetHeight(image);
    for (VNHumanObservation *person in request.results) {
      if (*count == capacity) break;
      CGRect b = person.boundingBox;
      if (CGRectIsEmpty(b) || person.confidence < 0.28) continue;
      // A neighbouring tile sees bodies clipped by the current tile.
      if (rect.size.width < width &&
          ((rect.origin.x > 0 && CGRectGetMinX(b) < 0.01) ||
           (CGRectGetMaxX(rect) < width && CGRectGetMaxX(b) > 0.99) ||
           CGRectGetMinY(b) < 0.01 || CGRectGetMaxY(b) > 0.99)) continue;
      out[(*count)++] = (RVBody){
        (rect.origin.x + CGRectGetMidX(b) * rect.size.width) / width,
        (rect.origin.y + (1 - CGRectGetMidY(b)) * rect.size.height) / height,
        b.size.width * rect.size.width / width, b.size.height * rect.size.height / height,
        person.confidence
      };
    }
    return YES;
  }
}

int rv_detect_people(const unsigned char *rgba, int width, int height, int detail,
                     RVBody *out, int capacity, char *message) {
  @autoreleasepool {
    if (@available(macOS 12.0, *)) {
      NSData *bytes = [NSData dataWithBytes:rgba length:(size_t)width * height * 4];
      CGDataProviderRef data = CGDataProviderCreateWithCFData((__bridge CFDataRef)bytes);
      CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
      CGImageRef image = CGImageCreate(width, height, 8, 32, width * 4, space,
          kCGImageAlphaLast | kCGBitmapByteOrder32Big, data, NULL, false, kCGRenderingIntentDefault);
      CGDataProviderRelease(data);
      CGColorSpaceRelease(space);
      if (!image) {
        snprintf(message, 512, "Could not create a tracking sample");
        return -1;
      }
      int count = 0;
      @try {
        if (!detect_crop(image, CGRectMake(0,0,width,height), out,capacity,&count,message)) return -1;
        // A leaning rider can be missed at one scale. Two overlapping
        // crops keep the center visible without admitting clipped bodies.
        if (detail < 0) {
          for (int i = 1; i <= 2; ++i) {
            CGRect rect = CGRectMake(i*width/6, height/5, width/2, height/2);
            if (!detect_crop(image, rect, out,capacity,&count,message)) return -1;
          }
          return count;
        }
        // Distant people can occupy only a few percent of the picture.
        for (int i = 0; i < 3; ++i) {
          CGRect rect = CGRectMake(i*width/4, height/6, width/2, height/2);
          if (!detect_crop(image, rect, out,capacity,&count,message)) return -1;
        }
        if (detail > 0) {
          // A skier farther down the slope may be only twenty pixels tall.
          for (int i = 0; i < 7; ++i) {
            CGRect rect = CGRectMake(i*width/8, height*5/16, width/4, height/4);
            if (!detect_crop(image, rect, out,capacity,&count,message)) return -1;
          }
        }
      } @catch (NSException *exception) {
        snprintf(message, 512, "%s", exception.reason.UTF8String ?: "Person detection failed");
        return -1;
      } @finally {
        CGImageRelease(image);
      }
      return count;
    }
    snprintf(message, 512, "Person detection requires macOS 12 or newer");
    return -1;
  }
}
