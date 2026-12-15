//! Let ImageIO assemble tiled HEIF and apply the camera's orientation
//! before either the browser or the timeline sees any pixels.
use super::{CGImage, Frame, NonNull, Path, autoreleasepool, file_url, render_frame};
use objc2_core_foundation::{CFRetained, CFType};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use std::ffi::c_void;

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
  static kCGImageSourceCreateThumbnailFromImageAlways: &'static NSString;
  static kCGImageSourceCreateThumbnailWithTransform: &'static NSString;
  static kCGImageSourceThumbnailMaxPixelSize: &'static NSString;
  fn CGImageSourceCreateWithURL(url: *const c_void, options: *const c_void) -> *mut CFType;
  fn CGImageSourceCreateThumbnailAtIndex(
    source: *const CFType,
    index: usize,
    options: *const c_void,
  ) -> *mut CGImage;
}

pub(crate) fn photo(path: &Path, edge: u32) -> Option<Frame> {
  autoreleasepool(|_| {
    let url = file_url(path).ok()?;
    // NSURL, NSString and NSDictionary are toll-free bridged with their
    // CF counterparts. Each Create call transfers a +1 reference and
    // the borrowed URL and options live through their synchronous calls.
    unsafe {
      let source = CFRetained::from_raw(NonNull::new(CGImageSourceCreateWithURL(
        std::ptr::from_ref(&*url).cast(),
        std::ptr::null(),
      ))?);
      let yes = NSNumber::numberWithBool(true);
      let size = NSNumber::numberWithUnsignedInt(edge);
      let options = NSDictionary::<NSString, NSNumber>::from_slices(
        &[
          kCGImageSourceCreateThumbnailFromImageAlways,
          kCGImageSourceCreateThumbnailWithTransform,
          kCGImageSourceThumbnailMaxPixelSize,
        ],
        &[&*yes, &*yes, &*size],
      );
      let image = CFRetained::from_raw(NonNull::new(CGImageSourceCreateThumbnailAtIndex(
        &*source,
        0,
        std::ptr::from_ref(&*options).cast(),
      ))?);
      render_frame(&image, (edge, edge))
    }
  })
}
