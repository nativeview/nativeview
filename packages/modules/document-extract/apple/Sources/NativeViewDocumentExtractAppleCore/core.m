#import "nv/document_extract/apple/core.h"

#if !__has_feature(objc_arc)
#error "core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <TargetConditionals.h>
#if !TARGET_OS_WATCH
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <PDFKit/PDFKit.h>
#import <Vision/Vision.h>

#include <math.h>
#include <stdlib.h>
#include <string.h>

/* Minimum non-whitespace character count before a PDF page is considered to have usable
 * embedded text rather than being a scanned image page. */
static const NSUInteger kNvMinEmbeddedCharsPerPage = 16u;
/* Target DPI when rasterizing a scanned PDF page for Vision OCR (72 pt = 1 inch). */
static const CGFloat kNvOcrRasterScale = (CGFloat)(200.0 / 72.0);
/* Cap rasterized page dimensions to bound per-page bitmap memory (~27 MiB max RGBA). */
static const size_t kNvMaxRasterDimension = 2600u;

static void nv_deliver_nsstring(
    NSString * _Nullable text,
    nv_document_extract_apple_text_cb on_text,
    void *ctx) {
  static const uint8_t kEmpty = 0u;
  if (text == nil || text.length == 0u) {
    on_text(ctx, &kEmpty, 0u);
    return;
  }
  NSData *utf8 = [text dataUsingEncoding:NSUTF8StringEncoding];
  if (utf8 == nil || utf8.length == 0u || utf8.bytes == NULL) {
    on_text(ctx, &kEmpty, 0u);
    return;
  }
  on_text(ctx, (const uint8_t *)utf8.bytes, (size_t)utf8.length);
}

static NSArray<NSString *> *nv_parse_languages(
    const uint8_t * _Nullable csv,
    size_t csv_len) {
  if (csv == NULL || csv_len == 0u) {
    return @[];
  }
  NSString *raw = [[NSString alloc] initWithBytes:csv
                                           length:(NSUInteger)csv_len
                                         encoding:NSUTF8StringEncoding];
  if (raw == nil || raw.length == 0u) {
    return @[];
  }
  NSMutableArray<NSString *> *langs = [NSMutableArray array];
  NSCharacterSet *ws = [NSCharacterSet whitespaceAndNewlineCharacterSet];
  for (NSString *part in [raw componentsSeparatedByString:@","]) {
    NSString *trimmed = [part stringByTrimmingCharactersInSet:ws];
    if (trimmed.length > 0u) {
      [langs addObject:trimmed];
    }
  }
  return langs;
}

static NSUInteger nv_count_non_whitespace(NSString * _Nullable s) {
  if (s == nil || s.length == 0u) {
    return 0u;
  }
  NSCharacterSet *ws = [NSCharacterSet whitespaceAndNewlineCharacterSet];
  NSUInteger count = 0u;
  const NSUInteger len = s.length;
  for (NSUInteger i = 0u; i < len; ++i) {
    unichar ch = [s characterAtIndex:i];
    if (![ws characterIsMember:ch]) {
      count += 1u;
    }
  }
  return count;
}

static VNRequestTextRecognitionLevel nv_select_recognition_level(void)
    API_AVAILABLE(macos(10.15), ios(13.0)) {
#if TARGET_OS_IPHONE
  return VNRequestTextRecognitionLevelAccurate;
#else
  /* On macOS, `VNRequestTextRecognitionLevelAccurate` compiles an E5 graph through the
   * system `aned` XPC daemon (`_ANEDaemonConnection compileModel:withReply:`) while holding
   * Vision's process-wide serial `VNCRImageReaderDetector` queue; if `aned` is wedged or
   * unavailable in headless/CLI sessions, every Vision call in the process deadlocks.
   * `VNRequestTextRecognitionLevelFast` runs in-process with `usesLanguageCorrection = YES`
   * and `recognitionLanguages` in ~200 ms; callers can opt into `Accurate` via
   * `NV_DOCUMENT_EXTRACT_APPLE_ACCURATE=1`. */
  const char *env = getenv("NV_DOCUMENT_EXTRACT_APPLE_ACCURATE");
  if (env != NULL && strcmp(env, "1") == 0) {
    return VNRequestTextRecognitionLevelAccurate;
  }
  return VNRequestTextRecognitionLevelFast;
#endif
}

static NSString * _Nullable nv_recognize_cgimage_sync(
    CGImageRef cg_image,
    CGImagePropertyOrientation orientation,
    NSArray<NSString *> * _Nullable languages,
    VNRequestTextRecognitionLevel level,
    NSError * _Nullable __autoreleasing *out_error) API_AVAILABLE(macos(10.15), ios(13.0)) {
  VNRecognizeTextRequest *request = [[VNRecognizeTextRequest alloc] init];
  request.recognitionLevel = level;
  request.usesLanguageCorrection = YES;
  if (languages != nil && languages.count > 0u) {
    request.recognitionLanguages = languages;
  }

  VNImageRequestHandler *handler =
      [[VNImageRequestHandler alloc] initWithCGImage:cg_image
                                         orientation:orientation
                                             options:@{}];
  NSError *err = nil;
  BOOL ok = [handler performRequests:@[request] error:&err];
  if (!ok) {
    if (out_error != NULL) {
      *out_error = err;
    }
    return nil;
  }

  NSMutableArray<NSString *> *lines = [NSMutableArray array];
  for (VNRecognizedTextObservation *obs in request.results) {
    NSArray<VNRecognizedText *> *candidates = [obs topCandidates:1u];
    VNRecognizedText *best = candidates.firstObject;
    if (best != nil && best.string.length > 0u) {
      [lines addObject:best.string];
    }
  }
  return [lines componentsJoinedByString:@"\n"];
}

static int32_t nv_recognize_cgimage(
    CGImageRef cg_image,
    CGImagePropertyOrientation orientation,
    NSArray<NSString *> *languages,
    NSString * _Nullable __autoreleasing *out_text) {
  if (@available(macOS 10.15, iOS 13.0, *)) {
    const VNRequestTextRecognitionLevel level = nv_select_recognition_level();
    NSError *err = nil;
    NSString *text = nv_recognize_cgimage_sync(cg_image, orientation, languages, level, &err);
    if (text == nil && languages.count > 0u) {
      /* Retry without caller language hints if a tag is unsupported on this OS version. */
      err = nil;
      text = nv_recognize_cgimage_sync(cg_image, orientation, nil, level, &err);
    }
    if (text == nil) {
      return NV_DOCUMENT_EXTRACT_APPLE_INTERNAL_ERROR;
    }
    if (out_text != NULL) {
      *out_text = text;
    }
    return NV_DOCUMENT_EXTRACT_APPLE_OK;
  }
  return NV_DOCUMENT_EXTRACT_APPLE_UNSUPPORTED;
}

static CGImageRef _Nullable nv_rasterize_pdf_page(PDFPage *page) {
  CGRect bounds = [page boundsForBox:kPDFDisplayBoxMediaBox];
  if (!isfinite(bounds.size.width) || !isfinite(bounds.size.height) ||
      bounds.size.width <= 0.0 || bounds.size.height <= 0.0) {
    return NULL;
  }

  CGFloat scale = kNvOcrRasterScale;
  CGFloat max_dim = fmax(bounds.size.width * scale, bounds.size.height * scale);
  if (max_dim > (CGFloat)kNvMaxRasterDimension) {
    scale *= ((CGFloat)kNvMaxRasterDimension / max_dim);
  }
  size_t pixel_w = (size_t)ceil(bounds.size.width * scale);
  size_t pixel_h = (size_t)ceil(bounds.size.height * scale);
  if (pixel_w == 0u || pixel_h == 0u) {
    return NULL;
  }
  if (pixel_w > kNvMaxRasterDimension) pixel_w = kNvMaxRasterDimension;
  if (pixel_h > kNvMaxRasterDimension) pixel_h = kNvMaxRasterDimension;

  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  if (cs == NULL) {
    return NULL;
  }

  CGBitmapInfo bitmap_info =
      (CGBitmapInfo)kCGImageAlphaPremultipliedLast | (CGBitmapInfo)kCGBitmapByteOrder32Big;
  CGContextRef cg_ctx = CGBitmapContextCreate(
      NULL,
      pixel_w,
      pixel_h,
      8u,
      0u,
      cs,
      bitmap_info);
  CGColorSpaceRelease(cs);
  if (cg_ctx == NULL) {
    return NULL;
  }

  /* Paint opaque white canvas so transparent PDF pages have crisp contrast for Vision OCR. */
  CGContextSetRGBFillColor(cg_ctx, 1.0, 1.0, 1.0, 1.0);
  CGContextFillRect(cg_ctx, CGRectMake(0.0, 0.0, (CGFloat)pixel_w, (CGFloat)pixel_h));

  CGContextSaveGState(cg_ctx);
  CGContextScaleCTM(cg_ctx, scale, scale);
  CGContextTranslateCTM(cg_ctx, -bounds.origin.x, -bounds.origin.y);
  if (@available(macOS 10.12, iOS 11.0, *)) {
    [page drawWithBox:kPDFDisplayBoxMediaBox toContext:cg_ctx];
  }
  CGContextRestoreGState(cg_ctx);

  CGImageRef img = CGBitmapContextCreateImage(cg_ctx);
  CGContextRelease(cg_ctx);
  return img;
}
#endif

int32_t nv_document_extract_apple_pdf(
    const uint8_t *data,
    size_t data_len,
    const uint8_t *languages_csv,
    size_t languages_len,
    uint8_t enable_ocr,
    size_t max_output_chars,
    nv_document_extract_apple_text_cb on_text,
    void *ctx,
    uint32_t *out_page_count,
    uint8_t *out_used_ocr) {
  if (out_page_count != NULL) *out_page_count = 0u;
  if (out_used_ocr != NULL) *out_used_ocr = 0u;
  if (data == NULL || data_len == 0u || on_text == NULL) {
    return NV_DOCUMENT_EXTRACT_APPLE_INVALID_ARG;
  }

#if TARGET_OS_WATCH
  (void)languages_csv;
  (void)languages_len;
  (void)enable_ocr;
  (void)max_output_chars;
  (void)ctx;
  return NV_DOCUMENT_EXTRACT_APPLE_UNSUPPORTED;
#else
  @autoreleasepool {
    NSData *ns_data = [NSData dataWithBytes:data length:(NSUInteger)data_len];
    PDFDocument *doc = [[PDFDocument alloc] initWithData:ns_data];
    if (doc == nil) {
      return NV_DOCUMENT_EXTRACT_APPLE_MALFORMED;
    }

    const NSUInteger page_count = doc.pageCount;
    if (out_page_count != NULL) {
      *out_page_count = (page_count > (NSUInteger)UINT32_MAX) ? UINT32_MAX : (uint32_t)page_count;
    }

    NSArray<NSString *> *languages = nv_parse_languages(languages_csv, languages_len);
    NSMutableString *combined = [NSMutableString string];
    uint8_t used_ocr = 0u;
    NSCharacterSet *ws = [NSCharacterSet whitespaceAndNewlineCharacterSet];

    for (NSUInteger i = 0u; i < page_count; ++i) {
      if (max_output_chars > 0u && combined.length > max_output_chars) {
        break;
      }
      @autoreleasepool {
        PDFPage *page = [doc pageAtIndex:i];
        if (page == nil) {
          continue;
        }
        NSString *embedded = page.string;
        NSString *trimmed_embedded =
            (embedded != nil) ? [embedded stringByTrimmingCharactersInSet:ws] : @"";
        NSString *page_text = trimmed_embedded;

        if (enable_ocr != 0u &&
            nv_count_non_whitespace(trimmed_embedded) < kNvMinEmbeddedCharsPerPage) {
          CGImageRef cg_img = nv_rasterize_pdf_page(page);
          if (cg_img != NULL) {
            NSString *ocr_text = nil;
            int32_t ocr_rc = nv_recognize_cgimage(
                cg_img,
                kCGImagePropertyOrientationUp,
                languages,
                &ocr_text);
            CGImageRelease(cg_img);
            if (ocr_rc == NV_DOCUMENT_EXTRACT_APPLE_OK && ocr_text != nil) {
              NSString *trimmed_ocr = [ocr_text stringByTrimmingCharactersInSet:ws];
              if (trimmed_ocr.length > trimmed_embedded.length) {
                page_text = trimmed_ocr;
                used_ocr = 1u;
              }
            }
          }
        }

        if (page_text.length > 0u) {
          if (combined.length > 0u) {
            [combined appendString:@"\n\n"];
          }
          [combined appendString:page_text];
        }
      }
    }

    if (out_used_ocr != NULL) {
      *out_used_ocr = used_ocr;
    }
    nv_deliver_nsstring(combined, on_text, ctx);
    return NV_DOCUMENT_EXTRACT_APPLE_OK;
  }
#endif
}

int32_t nv_document_extract_apple_image(
    const uint8_t *data,
    size_t data_len,
    const uint8_t *languages_csv,
    size_t languages_len,
    nv_document_extract_apple_text_cb on_text,
    void *ctx) {
  if (data == NULL || data_len == 0u || on_text == NULL) {
    return NV_DOCUMENT_EXTRACT_APPLE_INVALID_ARG;
  }

#if TARGET_OS_WATCH
  (void)languages_csv;
  (void)languages_len;
  (void)ctx;
  return NV_DOCUMENT_EXTRACT_APPLE_UNSUPPORTED;
#else
  @autoreleasepool {
    CFDataRef cf_data = CFDataCreate(kCFAllocatorDefault, data, (CFIndex)data_len);
    if (cf_data == NULL) {
      return NV_DOCUMENT_EXTRACT_APPLE_INTERNAL_ERROR;
    }
    CGImageSourceRef source = CGImageSourceCreateWithData(cf_data, NULL);
    CFRelease(cf_data);
    if (source == NULL) {
      return NV_DOCUMENT_EXTRACT_APPLE_MALFORMED;
    }

    CGImagePropertyOrientation orientation = kCGImagePropertyOrientationUp;
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(source, 0u, NULL);
    if (props != NULL) {
      CFTypeRef orient_val = CFDictionaryGetValue(props, kCGImagePropertyOrientation);
      if (orient_val != NULL && CFGetTypeID(orient_val) == CFNumberGetTypeID()) {
        int32_t raw_orient = 1;
        if (CFNumberGetValue((CFNumberRef)orient_val, kCFNumberSInt32Type, &raw_orient) &&
            raw_orient >= 1 && raw_orient <= 8) {
          orientation = (CGImagePropertyOrientation)raw_orient;
        }
      }
      CFRelease(props);
    }

    CGImageRef cg_img = CGImageSourceCreateImageAtIndex(source, 0u, NULL);
    CFRelease(source);
    if (cg_img == NULL) {
      return NV_DOCUMENT_EXTRACT_APPLE_MALFORMED;
    }

    NSArray<NSString *> *languages = nv_parse_languages(languages_csv, languages_len);
    NSString *ocr_text = nil;
    int32_t rc = nv_recognize_cgimage(cg_img, orientation, languages, &ocr_text);
    CGImageRelease(cg_img);
    if (rc != NV_DOCUMENT_EXTRACT_APPLE_OK) {
      return rc;
    }

    nv_deliver_nsstring(ocr_text, on_text, ctx);
    return NV_DOCUMENT_EXTRACT_APPLE_OK;
  }
#endif
}
