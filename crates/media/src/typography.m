#import <CoreText/CoreText.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

// Layout is measured in the title asset's pixel space. The destination is a
// zeroed coverage mask. Tinting it in Rust keeps straight alpha all the way
// to the normal still-image sampling path.
typedef struct {
  double font_size;
  double line_height;
  double tracking;
  double align;
  uint32_t width;
  uint32_t height;
} RVTitle;

int rv_title_mask(const char *text, const char *font, const RVTitle *style, uint8_t *mask) {
  @autoreleasepool {
    CGContextRef context = NULL;
    @try {
      NSString *label = [NSString stringWithUTF8String:text];
      NSString *name = [NSString stringWithUTF8String:font];
      NSArray<NSString *> *rows = [label componentsSeparatedByString:@"\n"];
      if (!label || !name || rows.count > 64) return -2;
      id face = CFBridgingRelease(CTFontCreateWithName((__bridge CFStringRef)name,style->font_size,NULL));
      if (!face) return -1;
      CTFontRef base = (__bridge CTFontRef)face;
      NSString *matched = CFBridgingRelease(CTFontCopyPostScriptName(base));
      if (![matched isEqualToString:name]) return -1;

      NSMutableDictionary *attributes = [@{
        (__bridge NSString *)kCTFontAttributeName:face,
        (__bridge NSString *)kCTForegroundColorFromContextAttributeName:@YES
      } mutableCopy];
      if (style->tracking != 0.) {
        attributes[(__bridge NSString *)kCTKernAttributeName] = @(style->tracking);
      }
      NSMutableArray *lines = [NSMutableArray arrayWithCapacity:rows.count];
      CGRect bounds[64];
      CGFloat pitch = style->font_size*style->line_height;
      CGFloat top = CTFontGetAscent(base);
      CGFloat bottom = -CTFontGetDescent(base)-pitch*(rows.count-1);
      CGFloat width = 0.;
      for (NSUInteger i=0; i<rows.count; ++i) {
        NSAttributedString *s = [[NSAttributedString alloc] initWithString:rows[i] attributes:attributes];
        id line = CFBridgingRelease(CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)s));
        if (!line) return -2;
        [lines addObject:line];
        CGRect ink = CTLineGetBoundsWithOptions((__bridge CTLineRef)line,kCTLineBoundsUseGlyphPathBounds);
        if (CGRectIsNull(ink)) ink = CGRectZero;
        bounds[i] = ink;
        width = MAX(width,CGRectGetWidth(ink));
        top = MAX(top,CGRectGetMaxY(ink)-i*pitch);
        bottom = MIN(bottom,CGRectGetMinY(ink)-i*pitch);
      }
      if (!(top>bottom && width>0.)) return -2;
      // Fit all rows together. Hinted stems can extend beyond the vector
      // path, especially when aligning fallback fonts to either side.
      CGFloat w = style->width;
      CGFloat h = style->height;
      CGFloat padding = MIN(2.5,MIN(w,h)*0.25);
      CGFloat scale = MIN(1.,MIN((w-2.*padding)/width,(h-2.*padding)/(top-bottom)));
      context = CGBitmapContextCreate(mask,style->width,style->height,8,style->width,NULL,kCGImageAlphaOnly);
      if (!context) return -3;
      CGContextSetShouldSmoothFonts(context,false);
      CGContextSetShouldAntialias(context,true);
      CGContextSetGrayFillColor(context,1.,1.);
      CGContextSetTextMatrix(context,CGAffineTransformIdentity);
      CGContextScaleCTM(context,scale,scale);
      for (NSUInteger i=0; i<lines.count; ++i) {
        CGFloat length = CGRectGetWidth(bounds[i]);
        CGFloat left = (padding+style->align*(w-2.*padding-length*scale))/scale;
        CGFloat baseline = h/(2.*scale)-(top+bottom)*0.5-i*pitch;
        CGContextSetTextPosition(context,left-CGRectGetMinX(bounds[i]),baseline);
        CTLineDraw((__bridge CTLineRef)lines[i],context);
      }
      return 1;
    } @catch(NSException *ex) {
      return -2;
    } @finally {
      if (context) CGContextRelease(context);
    }
  }
}
