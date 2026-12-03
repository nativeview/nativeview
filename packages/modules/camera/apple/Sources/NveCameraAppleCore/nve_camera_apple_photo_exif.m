/* Photo EXIF metadata extraction, orientation-preserving EXIF stripping, and deterministic
 * paired `RAW+JPEG` output path resolution for `NveCameraAppleCore`. */
#import "nve_camera_apple_internal.h"

#import <ImageIO/ImageIO.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint16_t nve_exif_orientation_to_deg(int exif_orient) {
  switch (exif_orient) {
    case 3:
    case 4:
      return 180u;
    case 5:
    case 6:
      return 90u;
    case 7:
    case 8:
      return 270u;
    default:
      return 0u;
  }
}

static NSNumber* nve_read_orientation_prop(NSDictionary* props) {
  if (props == nil) return nil;
  NSNumber* orient = props[(__bridge NSString*)kCGImagePropertyOrientation];
  if ([orient isKindOfClass:[NSNumber class]]) return orient;
  NSDictionary* tiff = props[(__bridge NSString*)kCGImagePropertyTIFFDictionary];
  if ([tiff isKindOfClass:[NSDictionary class]]) {
    NSNumber* tiffOrient = tiff[(__bridge NSString*)kCGImagePropertyTIFFOrientation];
    if ([tiffOrient isKindOfClass:[NSNumber class]]) return tiffOrient;
  }
  return nil;
}

void nve_cam_apple_extract_photo_exif_ns(NSData* data, NveCameraApplePhotoExif* out) {
  memset(out, 0, sizeof(*out));
  if (data == nil || data.length == 0u) return;
  CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
  if (src == NULL) return;
  NSDictionary* props =
      (__bridge_transfer NSDictionary*)CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
  if (props != nil) {
    NSNumber* pw = props[(__bridge NSString*)kCGImagePropertyPixelWidth];
    NSNumber* ph = props[(__bridge NSString*)kCGImagePropertyPixelHeight];
    if (pw != nil && ph != nil) {
      out->width = pw.unsignedIntValue;
      out->height = ph.unsignedIntValue;
    }
    NSNumber* orient = nve_read_orientation_prop(props);
    if (orient != nil && orient.intValue >= 1 && orient.intValue <= 8) {
      out->has_orientation = true;
      out->orientation_deg = nve_exif_orientation_to_deg(orient.intValue);
    }
    NSDictionary* exif = props[(__bridge NSString*)kCGImagePropertyExifDictionary];
    if ([exif isKindOfClass:[NSDictionary class]]) {
      id isoRatings = exif[(__bridge NSString*)kCGImagePropertyExifISOSpeedRatings];
      if ([isoRatings isKindOfClass:[NSArray class]] && [(NSArray*)isoRatings count] > 0u) {
        NSNumber* firstIso = ((NSArray*)isoRatings)[0];
        if ([firstIso isKindOfClass:[NSNumber class]]) out->iso = firstIso.floatValue;
      } else if ([isoRatings isKindOfClass:[NSNumber class]]) {
        out->iso = ((NSNumber*)isoRatings).floatValue;
      }
      NSNumber* expSec = exif[(__bridge NSString*)kCGImagePropertyExifExposureTime];
      if ([expSec isKindOfClass:[NSNumber class]] && isfinite(expSec.doubleValue) &&
          expSec.doubleValue > 0.0 && expSec.doubleValue < 3600.0) {
        out->exposure_duration_ns = (uint64_t)llround(expSec.doubleValue * 1e9);
      }
      NSNumber* fnum = exif[(__bridge NSString*)kCGImagePropertyExifFNumber];
      if ([fnum isKindOfClass:[NSNumber class]]) out->aperture_f_number = fnum.floatValue;
      NSNumber* focal = exif[(__bridge NSString*)kCGImagePropertyExifFocalLength];
      if ([focal isKindOfClass:[NSNumber class]]) out->focal_length_mm = focal.floatValue;
    }
  }
  CFRelease(src);
}

NSData* nve_cam_apple_sanitize_photo_data_ns(
    NSData* data, bool preserve_exif, bool strip_hdr_gain_map, uint8_t quality) {
  if (data == nil || data.length == 0u || (preserve_exif && !strip_hdr_gain_map)) {
    return data;
  }
  CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
  if (src == NULL) return data;

  CFDictionaryRef gainInfo = NULL;
  if (@available(macOS 11.0, iOS 14.1, *)) {
    gainInfo = CGImageSourceCopyAuxiliaryDataInfoAtIndex(
        src, 0, kCGImageAuxiliaryDataTypeHDRGainMap);
  }
  /* Fast path: when EXIF is kept and no HDR gain map is present, return original bytes verbatim
   * without decoding or re-encoding. */
  if (preserve_exif && gainInfo == NULL) {
    CFRelease(src);
    return data;
  }

  CFStringRef uti = CGImageSourceGetType(src);
  if (uti == NULL) {
    if (gainInfo != NULL) CFRelease(gainInfo);
    CFRelease(src);
    return data;
  }

  NSMutableData* outData = [NSMutableData dataWithCapacity:data.length];
  CGImageDestinationRef dst =
      CGImageDestinationCreateWithData((__bridge CFMutableDataRef)outData, uti, 1, NULL);
  if (dst == NULL) {
    if (gainInfo != NULL) CFRelease(gainInfo);
    CFRelease(src);
    return data;
  }

  NSMutableDictionary* dstProps = [NSMutableDictionary dictionary];
  const double q = (quality >= 1u && quality <= 100u) ? ((double)quality / 100.0) : 0.92;
  dstProps[(__bridge NSString*)kCGImageDestinationLossyCompressionQuality] = @(q);
  if (!preserve_exif) {
    NSDictionary* props =
        (__bridge_transfer NSDictionary*)CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
    NSNumber* orient = nve_read_orientation_prop(props);
    dstProps[(__bridge NSString*)kCGImagePropertyExifDictionary] = (id)kCFNull;
    dstProps[(__bridge NSString*)kCGImagePropertyExifAuxDictionary] = (id)kCFNull;
    dstProps[(__bridge NSString*)kCGImagePropertyGPSDictionary] = (id)kCFNull;
    dstProps[(__bridge NSString*)kCGImagePropertyIPTCDictionary] = (id)kCFNull;
    dstProps[(__bridge NSString*)kCGImagePropertyMakerAppleDictionary] = (id)kCFNull;
    dstProps[(__bridge NSString*)kCGImagePropertyTIFFDictionary] = (id)kCFNull;
    if (orient != nil && orient.intValue >= 1 && orient.intValue <= 8) {
      dstProps[(__bridge NSString*)kCGImagePropertyOrientation] = orient;
    }
  }
  CGImageDestinationAddImageFromSource(dst, src, 0, (__bridge CFDictionaryRef)dstProps);
  if (!strip_hdr_gain_map && gainInfo != NULL) {
    if (@available(macOS 11.0, iOS 14.1, *)) {
      CGImageDestinationAddAuxiliaryDataInfo(
          dst, kCGImageAuxiliaryDataTypeHDRGainMap, gainInfo);
    }
  }
  const bool ok = CGImageDestinationFinalize(dst);
  if (gainInfo != NULL) CFRelease(gainInfo);
  CFRelease(dst);
  CFRelease(src);
  return (ok && outData.length > 0u) ? outData : data;
}

void nve_cam_apple_resolve_photo_paths_ns(
    NSString* requestedPath,
    NveHybridPhotoCaptureFormat format,
    bool actualIsHeif,
    NSString** outMainPath,
    NSString** outRawPath) {
  NSString* mainExt = actualIsHeif ? @"heic" : @"jpg";
  const bool isRawOnly =
      (format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
       format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW);
  const bool isRawPlusJpeg = (format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG);

  if (requestedPath.length == 0u) {
    NSString* stem = [NSTemporaryDirectory()
        stringByAppendingPathComponent:[NSString stringWithFormat:@"nve-photo-%@",
                                                                  [NSUUID UUID].UUIDString]];
    if (isRawOnly) {
      NSString* dng = [stem stringByAppendingPathExtension:@"dng"];
      *outMainPath = dng;
      *outRawPath = dng;
    } else if (isRawPlusJpeg) {
      *outMainPath = [stem stringByAppendingPathExtension:@"jpg"];
      *outRawPath = [stem stringByAppendingPathExtension:@"dng"];
    } else {
      *outMainPath = [stem stringByAppendingPathExtension:mainExt];
      *outRawPath = @"";
    }
    return;
  }

  if (isRawOnly) {
    *outMainPath = requestedPath;
    *outRawPath = requestedPath;
    return;
  }
  if (isRawPlusJpeg) {
    NSString* ext = requestedPath.pathExtension.lowercaseString;
    if ([ext isEqualToString:@"dng"]) {
      *outRawPath = requestedPath;
      *outMainPath =
          [requestedPath.stringByDeletingPathExtension stringByAppendingPathExtension:@"jpg"];
    } else if (ext.length == 0u) {
      *outMainPath = [requestedPath stringByAppendingPathExtension:@"jpg"];
      *outRawPath = [requestedPath stringByAppendingPathExtension:@"dng"];
    } else {
      *outMainPath = requestedPath;
      *outRawPath =
          [requestedPath.stringByDeletingPathExtension stringByAppendingPathExtension:@"dng"];
    }
    return;
  }
  *outMainPath = requestedPath;
  *outRawPath = @"";
}

void nve_camera_apple_extract_photo_exif(
    const uint8_t* data_ptr, size_t data_len, NveCameraApplePhotoExif* out_exif) {
  if (out_exif == NULL) return;
  memset(out_exif, 0, sizeof(*out_exif));
  if (data_ptr == NULL || data_len == 0u) return;
  @autoreleasepool {
    NSData* data = [NSData dataWithBytesNoCopy:(void*)data_ptr length:data_len freeWhenDone:NO];
    nve_cam_apple_extract_photo_exif_ns(data, out_exif);
  }
}

size_t nve_camera_apple_sanitize_photo_data(
    const uint8_t* data_ptr,
    size_t data_len,
    bool preserve_exif,
    bool strip_hdr_gain_map,
    uint8_t quality,
    uint8_t** out_ptr) {
  if (out_ptr != NULL) *out_ptr = NULL;
  if (data_ptr == NULL || data_len == 0u || out_ptr == NULL) return 0u;
  @autoreleasepool {
    NSData* input = [NSData dataWithBytesNoCopy:(void*)data_ptr length:data_len freeWhenDone:NO];
    NSData* out =
        nve_cam_apple_sanitize_photo_data_ns(input, preserve_exif, strip_hdr_gain_map, quality);
    if (out == nil || out.length == 0u) return 0u;
    uint8_t* buf = (uint8_t*)malloc(out.length);
    if (buf == NULL) return 0u;
    memcpy(buf, out.bytes, out.length);
    *out_ptr = buf;
    return out.length;
  }
}

size_t nve_camera_apple_strip_exif_preserving_orientation(
    const uint8_t* data_ptr, size_t data_len, uint8_t** out_ptr) {
  return nve_camera_apple_sanitize_photo_data(data_ptr, data_len, false, true, 92u, out_ptr);
}

void nve_camera_apple_free_bytes(uint8_t* ptr) {
  free(ptr);
}

void nve_camera_apple_resolve_photo_paths(
    const char* requested_path_utf8,
    uint8_t format,
    bool actual_is_heif,
    char* out_main_buf,
    size_t out_main_cap,
    char* out_raw_buf,
    size_t out_raw_cap) {
  if (out_main_buf != NULL && out_main_cap > 0u) out_main_buf[0] = '\0';
  if (out_raw_buf != NULL && out_raw_cap > 0u) out_raw_buf[0] = '\0';
  @autoreleasepool {
    NSString* req =
        (requested_path_utf8 != NULL && requested_path_utf8[0] != '\0')
            ? [NSString stringWithUTF8String:requested_path_utf8]
            : nil;
    NSString* mainPath = @"";
    NSString* rawPath = @"";
    nve_cam_apple_resolve_photo_paths_ns(
        req, (NveHybridPhotoCaptureFormat)format, actual_is_heif, &mainPath, &rawPath);
    if (out_main_buf != NULL && out_main_cap > 0u) {
      const char* m = mainPath.UTF8String ?: "";
      snprintf(out_main_buf, out_main_cap, "%s", m);
    }
    if (out_raw_buf != NULL && out_raw_cap > 0u) {
      const char* r = rawPath.UTF8String ?: "";
      snprintf(out_raw_buf, out_raw_cap, "%s", r);
    }
  }
}
