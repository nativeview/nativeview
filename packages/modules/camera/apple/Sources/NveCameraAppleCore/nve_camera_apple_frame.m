/* Zero-copy `CVPixelBuffer` -> `NveVideoFrame` bridge (zero heap allocations per frame).
 * Retains/releases the `CVPixelBufferRef` directly via `lease_ctx` and maps planes via
 * `CVPixelBufferLockBaseAddress(kCVPixelBufferLock_ReadOnly)`. */
#import "nve_camera_apple_internal.h"

#include <string.h>

static void nve_cvpb_retain(void* ctx) {
  if (ctx != NULL) {
    CVPixelBufferRetain((CVPixelBufferRef)ctx);
  }
}

static void nve_cvpb_release(void* ctx) {
  if (ctx != NULL) {
    CVPixelBufferRelease((CVPixelBufferRef)ctx);
  }
}

static uint16_t nve_cvpb_pixel_stride(OSType fmt, size_t plane_idx) {
  switch (fmt) {
    case kCVPixelFormatType_32BGRA:
    case kCVPixelFormatType_32RGBA:
      return 4u;
    case kCVPixelFormatType_420YpCbCr8BiPlanarFullRange:
    case kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange:
      return plane_idx == 0u ? 1u : 2u;
    case kCVPixelFormatType_420YpCbCr10BiPlanarFullRange:
    case kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange:
      return plane_idx == 0u ? 2u : 4u;
    default:
      return 1u;
  }
}

static bool nve_cvpb_map_cpu(
    void* ctx,
    NveMappedPlane* out_planes,
    uint32_t max_planes,
    uint32_t* out_plane_count) {
  if (ctx == NULL || out_planes == NULL || out_plane_count == NULL) {
    return false;
  }
  CVPixelBufferRef pb = (CVPixelBufferRef)ctx;
  if (CVPixelBufferLockBaseAddress(pb, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) {
    return false;
  }
  const OSType cv_fmt = CVPixelBufferGetPixelFormatType(pb);
  if (CVPixelBufferIsPlanar(pb)) {
    const size_t planes = CVPixelBufferGetPlaneCount(pb);
    if (planes == 0u || planes > (size_t)max_planes) {
      CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
      return false;
    }
    for (size_t i = 0u; i < planes; ++i) {
      const uint8_t* base = (const uint8_t*)CVPixelBufferGetBaseAddressOfPlane(pb, i);
      const size_t stride = CVPixelBufferGetBytesPerRowOfPlane(pb, i);
      const size_t height = CVPixelBufferGetHeightOfPlane(pb, i);
      if (base == NULL || stride == 0u || height == 0u) {
        CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
        return false;
      }
      out_planes[i].data = base;
      out_planes[i].len = stride * height;
      out_planes[i].stride_bytes = (uint32_t)stride;
      out_planes[i].pixel_stride = nve_cvpb_pixel_stride(cv_fmt, i);
      out_planes[i]._pad = 0u;
    }
    *out_plane_count = (uint32_t)planes;
    return true;
  }

  if (max_planes < 1u) {
    CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
    return false;
  }
  const uint8_t* base = (const uint8_t*)CVPixelBufferGetBaseAddress(pb);
  const size_t stride = CVPixelBufferGetBytesPerRow(pb);
  const size_t height = CVPixelBufferGetHeight(pb);
  if (base == NULL || stride == 0u || height == 0u) {
    CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
    return false;
  }
  out_planes[0].data = base;
  out_planes[0].len = stride * height;
  out_planes[0].stride_bytes = (uint32_t)stride;
  out_planes[0].pixel_stride = nve_cvpb_pixel_stride(cv_fmt, 0u);
  out_planes[0]._pad = 0u;
  *out_plane_count = 1u;
  return true;
}

static void nve_cvpb_unmap_cpu(void* ctx) {
  if (ctx != NULL) {
    CVPixelBufferUnlockBaseAddress((CVPixelBufferRef)ctx, kCVPixelBufferLock_ReadOnly);
  }
}

static bool nve_map_cv_pixel_format(
    OSType cv_fmt,
    uint8_t* out_fmt,
    uint8_t* out_planes,
    uint8_t* out_range) {
  switch (cv_fmt) {
    case kCVPixelFormatType_32BGRA:
      *out_fmt = (uint8_t)NVE_FRAME_PIXEL_FORMAT_BGRA8;
      *out_planes = 1u;
      *out_range = (uint8_t)NVE_FRAME_COLOR_RANGE_FULL;
      return true;
    case kCVPixelFormatType_32RGBA:
      *out_fmt = (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8;
      *out_planes = 1u;
      *out_range = (uint8_t)NVE_FRAME_COLOR_RANGE_FULL;
      return true;
    case kCVPixelFormatType_420YpCbCr8BiPlanarFullRange:
      *out_fmt = (uint8_t)NVE_FRAME_PIXEL_FORMAT_NV12;
      *out_planes = 2u;
      *out_range = (uint8_t)NVE_FRAME_COLOR_RANGE_FULL;
      return true;
    case kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange:
      *out_fmt = (uint8_t)NVE_FRAME_PIXEL_FORMAT_NV12;
      *out_planes = 2u;
      *out_range = (uint8_t)NVE_FRAME_COLOR_RANGE_VIDEO;
      return true;
    case kCVPixelFormatType_420YpCbCr10BiPlanarFullRange:
      *out_fmt = (uint8_t)NVE_FRAME_PIXEL_FORMAT_P010;
      *out_planes = 2u;
      *out_range = (uint8_t)NVE_FRAME_COLOR_RANGE_FULL;
      return true;
    case kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange:
      *out_fmt = (uint8_t)NVE_FRAME_PIXEL_FORMAT_P010;
      *out_planes = 2u;
      *out_range = (uint8_t)NVE_FRAME_COLOR_RANGE_VIDEO;
      return true;
    default:
      return false;
  }
}

static uint8_t nve_detect_color_space(CVPixelBufferRef pb, uint8_t pixel_format) {
  CFTypeRef matrix = CVBufferCopyAttachment(pb, kCVImageBufferYCbCrMatrixKey, NULL);
  if (matrix != NULL) {
    uint8_t cs = (uint8_t)NVE_FRAME_COLOR_SPACE_REC601;
    if (CFEqual(matrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2)) {
      cs = (uint8_t)NVE_FRAME_COLOR_SPACE_REC709;
    } else if (CFEqual(matrix, kCVImageBufferYCbCrMatrix_ITU_R_2020)) {
      cs = (uint8_t)NVE_FRAME_COLOR_SPACE_BT2020;
    }
    CFRelease(matrix);
    return cs;
  }
  CFTypeRef primaries = CVBufferCopyAttachment(pb, kCVImageBufferColorPrimariesKey, NULL);
  if (primaries != NULL) {
    uint8_t cs = (pixel_format == (uint8_t)NVE_FRAME_PIXEL_FORMAT_BGRA8 ||
                  pixel_format == (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8)
                     ? (uint8_t)NVE_FRAME_COLOR_SPACE_SRGB
                     : (uint8_t)NVE_FRAME_COLOR_SPACE_REC601;
    if (CFEqual(primaries, kCVImageBufferColorPrimaries_P3_D65)) {
      cs = (uint8_t)NVE_FRAME_COLOR_SPACE_DISPLAY_P3;
    } else if (CFEqual(primaries, kCVImageBufferColorPrimaries_ITU_R_2020)) {
      cs = (uint8_t)NVE_FRAME_COLOR_SPACE_BT2020;
    } else if (CFEqual(primaries, kCVImageBufferColorPrimaries_ITU_R_709_2)) {
      cs = (uint8_t)NVE_FRAME_COLOR_SPACE_REC709;
    }
    CFRelease(primaries);
    return cs;
  }
  return (pixel_format == (uint8_t)NVE_FRAME_PIXEL_FORMAT_BGRA8 ||
          pixel_format == (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8)
             ? (uint8_t)NVE_FRAME_COLOR_SPACE_SRGB
             : (uint8_t)NVE_FRAME_COLOR_SPACE_REC601;
}

static uint8_t nve_detect_transfer(CVPixelBufferRef pb) {
  CFTypeRef xfer = CVBufferCopyAttachment(pb, kCVImageBufferTransferFunctionKey, NULL);
  if (xfer == NULL) {
    return (uint8_t)NVE_FRAME_TRANSFER_SRGB;
  }
  uint8_t out = (uint8_t)NVE_FRAME_TRANSFER_SRGB;
  if (CFEqual(xfer, kCVImageBufferTransferFunction_ITU_R_2100_HLG)) {
    out = (uint8_t)NVE_FRAME_TRANSFER_HLG;
  } else if (CFEqual(xfer, kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ)) {
    out = (uint8_t)NVE_FRAME_TRANSFER_PQ;
  } else if (CFEqual(xfer, kCVImageBufferTransferFunction_Linear)) {
    out = (uint8_t)NVE_FRAME_TRANSFER_LINEAR;
  }
  CFRelease(xfer);
  return out;
}

int32_t nve_cam_apple_emit_pb_internal(
    NveCameraAppleCoreObj* coreObj,
    uint32_t session_id,
    CVPixelBufferRef pb,
    uint64_t timestamp_ns,
    uint16_t rotation_deg,
    bool mirrored) {
  if (coreObj == nil || pb == NULL || session_id == 0u) {
    return NVE_MOD_INVALID_ARG;
  }
  const uint16_t norm_rot = (uint16_t)(((rotation_deg / 90u) % 4u) * 90u);
  NveCameraAppleFrameFn cb = NULL;
  void* cb_ctx = NULL;
  nve_cam_apple_get_frame_cb(coreObj, &cb, &cb_ctx);
  if (cb == NULL) {
    return NVE_MOD_OK;
  }

  const size_t width = CVPixelBufferGetWidth(pb);
  const size_t height = CVPixelBufferGetHeight(pb);
  if (width == 0u || height == 0u || width > UINT32_MAX || height > UINT32_MAX) {
    return NVE_MOD_INVALID_ARG;
  }

  const OSType cv_fmt = CVPixelBufferGetPixelFormatType(pb);
  uint8_t pixel_format = 0u;
  uint8_t plane_count = 0u;
  uint8_t color_range = 0u;
  if (!nve_map_cv_pixel_format(cv_fmt, &pixel_format, &plane_count, &color_range)) {
    return NVE_MOD_UNSUPPORTED;
  }

  NveVideoFrame frame;
  memset(&frame, 0, sizeof(frame));
  frame.version = (uint8_t)NVE_VIDEO_FRAME_VERSION;
  frame.plane_count = plane_count;
  frame.pixel_format = pixel_format;
  frame.color_space = nve_detect_color_space(pb, pixel_format);
  frame.transfer = nve_detect_transfer(pb);
  frame.color_range = color_range;

  IOSurfaceRef surface = CVPixelBufferGetIOSurface(pb);
  uint8_t flags = (uint8_t)NVE_FRAME_FLAG_CPU_MAPPABLE;
  if (surface != NULL) {
    flags |= (uint8_t)NVE_FRAME_FLAG_GPU_BACKED;
  }
  if (mirrored) {
    flags |= (uint8_t)NVE_FRAME_FLAG_MIRRORED;
  }
  frame.flags = flags;
  frame.width = (uint32_t)width;
  frame.height = (uint32_t)height;
  frame.rotation_deg = norm_rot;
  frame.source_id = session_id;
  frame.timestamp_ns = timestamp_ns;
  frame.frame_seq = nve_cam_apple_next_frame_seq(coreObj);

  if (CVPixelBufferIsPlanar(pb)) {
    const size_t actual_planes = CVPixelBufferGetPlaneCount(pb);
    if (actual_planes < (size_t)plane_count) {
      return NVE_MOD_INVALID_ARG;
    }
    for (uint8_t i = 0u; i < plane_count; ++i) {
      const size_t stride = CVPixelBufferGetBytesPerRowOfPlane(pb, (size_t)i);
      if (stride == 0u || stride > UINT32_MAX) {
        return NVE_MOD_INVALID_ARG;
      }
      frame.planes[i].offset = 0u;
      frame.planes[i].stride_bytes = (uint32_t)stride;
      frame.planes[i].pixel_stride = nve_cvpb_pixel_stride(cv_fmt, (size_t)i);
      frame.planes[i]._pad = 0u;
    }
  } else {
    if (plane_count != 1u) {
      return NVE_MOD_INVALID_ARG;
    }
    const size_t stride = CVPixelBufferGetBytesPerRow(pb);
    if (stride == 0u || stride > UINT32_MAX) {
      return NVE_MOD_INVALID_ARG;
    }
    frame.planes[0].offset = 0u;
    frame.planes[0].stride_bytes = (uint32_t)stride;
    frame.planes[0].pixel_stride = nve_cvpb_pixel_stride(cv_fmt, 0u);
    frame.planes[0]._pad = 0u;
  }

  frame.backing_kind = (uint8_t)NVE_FRAME_BACKING_CV_PIXEL_BUFFER;
  frame.raw_handle = (uint64_t)(uintptr_t)pb;
  frame.aux_handle = (uint64_t)(uintptr_t)surface;
  frame.lease_ctx = (void*)pb;
  frame.retain_fn = &nve_cvpb_retain;
  frame.release_fn = &nve_cvpb_release;
  frame.map_cpu_fn = &nve_cvpb_map_cpu;
  frame.unmap_cpu_fn = &nve_cvpb_unmap_cpu;

  /* Transfer exactly one `CVPixelBufferRetain` to the frame callback owner. */
  CVPixelBufferRetain(pb);
  cb(cb_ctx, session_id, &frame);
  return NVE_MOD_OK;
}

int32_t nve_camera_apple_core_emit_pixel_buffer(
    NveCameraAppleCore* core,
    uint32_t session_id,
    void* cv_pixel_buffer,
    uint64_t timestamp_ns,
    uint16_t rotation_deg,
    bool mirrored) {
  NveCameraAppleCoreObj* coreObj = nve_cam_apple_core_obj(core);
  CVPixelBufferRef pb = (CVPixelBufferRef)cv_pixel_buffer;
  if (coreObj != nil && pb != NULL && session_id != 0u) {
    NveCameraAppleSessionObj* session = nve_cam_apple_session_lookup(coreObj, session_id);
    if (session != nil) {
      nve_session_update_latest_pb(session, pb, timestamp_ns, rotation_deg, mirrored);
    }
  }
  return nve_cam_apple_emit_pb_internal(
      coreObj,
      session_id,
      pb,
      timestamp_ns,
      rotation_deg,
      mirrored);
}
