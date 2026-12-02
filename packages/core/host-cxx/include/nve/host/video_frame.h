/* C11/C++20 ABI mirror of `nve_resources::external_frame::NveVideoFrame`
 * (`packages/core/resources/src/external_frame/mod.rs`).
 * Locked with compile-time `offsetof` / `sizeof` static assertions (`[INV:abi-repr-c-locks]`). */
#ifndef NVE_HOST_VIDEO_FRAME_H
#define NVE_HOST_VIDEO_FRAME_H

#include <nve/host/api.h>

NVE_EXTERN_C_BEGIN

#define NVE_VIDEO_FRAME_VERSION 1u
#define NVE_VIDEO_FRAME_MAX_PLANES 3u

#define NVE_FRAME_FLAG_MIRRORED 0x01u
#define NVE_FRAME_FLAG_GPU_BACKED 0x02u
#define NVE_FRAME_FLAG_CPU_MAPPABLE 0x04u

enum NveFramePixelFormat {
  NVE_FRAME_PIXEL_FORMAT_BGRA8 = 0,
  NVE_FRAME_PIXEL_FORMAT_RGBA8 = 1,
  NVE_FRAME_PIXEL_FORMAT_NV12 = 2,
  NVE_FRAME_PIXEL_FORMAT_P010 = 3,
  NVE_FRAME_PIXEL_FORMAT_YUV420_888 = 4,
};

enum NveFrameColorSpace {
  NVE_FRAME_COLOR_SPACE_UNSPECIFIED = 0,
  NVE_FRAME_COLOR_SPACE_SRGB = 1,
  NVE_FRAME_COLOR_SPACE_REC601 = 2,
  NVE_FRAME_COLOR_SPACE_REC709 = 3,
  NVE_FRAME_COLOR_SPACE_BT2020 = 4,
  NVE_FRAME_COLOR_SPACE_DISPLAY_P3 = 5,
};

enum NveFrameTransfer {
  NVE_FRAME_TRANSFER_UNSPECIFIED = 0,
  NVE_FRAME_TRANSFER_SRGB = 1,
  NVE_FRAME_TRANSFER_LINEAR = 2,
  NVE_FRAME_TRANSFER_HLG = 3,
  NVE_FRAME_TRANSFER_PQ = 4,
};

enum NveFrameColorRange {
  NVE_FRAME_COLOR_RANGE_UNSPECIFIED = 0,
  NVE_FRAME_COLOR_RANGE_VIDEO = 1,
  NVE_FRAME_COLOR_RANGE_FULL = 2,
};

enum NveFrameBackingKind {
  NVE_FRAME_BACKING_CPU_BUFFER = 0,
  NVE_FRAME_BACKING_IOSURFACE = 1,
  NVE_FRAME_BACKING_CV_PIXEL_BUFFER = 2,
  NVE_FRAME_BACKING_ANDROID_HARDWARE_BUFFER = 3,
  NVE_FRAME_BACKING_D3D11_SHARED_HANDLE = 4,
  NVE_FRAME_BACKING_DMA_BUF = 5,
  NVE_FRAME_BACKING_WEB_VIDEO_FRAME = 6,
};

typedef struct NveFramePlane {
  uint32_t offset;
  uint32_t stride_bytes;
  uint16_t pixel_stride;
  uint16_t _pad;
} NveFramePlane;

typedef struct NveMappedPlane {
  const uint8_t* data;
  size_t len;
  uint32_t stride_bytes;
  uint16_t pixel_stride;
  uint16_t _pad;
} NveMappedPlane;

typedef void (*NveFrameRetainFn)(void* ctx);
typedef void (*NveFrameReleaseFn)(void* ctx);
typedef bool (*NveFrameMapCpuFn)(
    void* ctx,
    NveMappedPlane* out_planes,
    uint32_t max_planes,
    uint32_t* out_plane_count);
typedef void (*NveFrameUnmapCpuFn)(void* ctx);

typedef struct NveVideoFrame {
  uint8_t version;
  uint8_t plane_count;
  uint8_t pixel_format;
  uint8_t color_space;
  uint8_t transfer;
  uint8_t color_range;
  uint8_t flags;
  uint8_t _pad0;
  uint32_t width;
  uint32_t height;
  uint16_t rotation_deg;
  uint16_t _pad1;
  uint32_t source_id;
  uint64_t timestamp_ns;
  uint64_t frame_seq;
  NveFramePlane planes[NVE_VIDEO_FRAME_MAX_PLANES];
  uint8_t backing_kind;
  uint8_t _pad2[3];
  uint64_t raw_handle;
  uint64_t aux_handle;
  void* lease_ctx;
  NveFrameRetainFn retain_fn;
  NveFrameReleaseFn release_fn;
  NveFrameMapCpuFn map_cpu_fn;
  NveFrameUnmapCpuFn unmap_cpu_fn;
  void* reserved_ptr;
} NveVideoFrame;

NVE_EXTERN_C_END

/* Compile-time ABI layout locks matching `nve_resources::external_frame`. */
NVE_STATIC_ASSERT(sizeof(NveFramePlane) == 12, "NveFramePlane size");
NVE_STATIC_ASSERT(offsetof(NveFramePlane, offset) == 0, "NveFramePlane::offset");
NVE_STATIC_ASSERT(offsetof(NveFramePlane, stride_bytes) == 4, "NveFramePlane::stride_bytes");
NVE_STATIC_ASSERT(offsetof(NveFramePlane, pixel_stride) == 8, "NveFramePlane::pixel_stride");
NVE_STATIC_ASSERT(offsetof(NveFramePlane, _pad) == 10, "NveFramePlane::_pad");

NVE_STATIC_ASSERT(offsetof(NveMappedPlane, data) == 0, "NveMappedPlane::data");
NVE_STATIC_ASSERT(offsetof(NveMappedPlane, len) == sizeof(void*), "NveMappedPlane::len");
NVE_STATIC_ASSERT(offsetof(NveMappedPlane, stride_bytes) == 2 * sizeof(void*), "NveMappedPlane::stride_bytes");
NVE_STATIC_ASSERT(offsetof(NveMappedPlane, pixel_stride) == 2 * sizeof(void*) + 4, "NveMappedPlane::pixel_stride");
NVE_STATIC_ASSERT(offsetof(NveMappedPlane, _pad) == 2 * sizeof(void*) + 6, "NveMappedPlane::_pad");
NVE_STATIC_ASSERT(sizeof(NveMappedPlane) == 2 * sizeof(void*) + 8, "NveMappedPlane size");

NVE_STATIC_ASSERT(offsetof(NveVideoFrame, version) == 0, "NveVideoFrame::version");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, plane_count) == 1, "NveVideoFrame::plane_count");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, pixel_format) == 2, "NveVideoFrame::pixel_format");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, color_space) == 3, "NveVideoFrame::color_space");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, transfer) == 4, "NveVideoFrame::transfer");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, color_range) == 5, "NveVideoFrame::color_range");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, flags) == 6, "NveVideoFrame::flags");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, _pad0) == 7, "NveVideoFrame::_pad0");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, width) == 8, "NveVideoFrame::width");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, height) == 12, "NveVideoFrame::height");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, rotation_deg) == 16, "NveVideoFrame::rotation_deg");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, _pad1) == 18, "NveVideoFrame::_pad1");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, source_id) == 20, "NveVideoFrame::source_id");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, timestamp_ns) == 24, "NveVideoFrame::timestamp_ns");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, frame_seq) == 32, "NveVideoFrame::frame_seq");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, planes) == 40, "NveVideoFrame::planes");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, backing_kind) == 76, "NveVideoFrame::backing_kind");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, _pad2) == 77, "NveVideoFrame::_pad2");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, raw_handle) == 80, "NveVideoFrame::raw_handle");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, aux_handle) == 88, "NveVideoFrame::aux_handle");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, lease_ctx) == 96, "NveVideoFrame::lease_ctx");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, retain_fn) == 96 + sizeof(void*), "NveVideoFrame::retain_fn");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, release_fn) == 96 + 2 * sizeof(void*), "NveVideoFrame::release_fn");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, map_cpu_fn) == 96 + 3 * sizeof(void*), "NveVideoFrame::map_cpu_fn");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, unmap_cpu_fn) == 96 + 4 * sizeof(void*), "NveVideoFrame::unmap_cpu_fn");
NVE_STATIC_ASSERT(offsetof(NveVideoFrame, reserved_ptr) == 96 + 5 * sizeof(void*), "NveVideoFrame::reserved_ptr");
NVE_STATIC_ASSERT(
    sizeof(NveVideoFrame) ==
        ((96 + 6 * sizeof(void*) + NVE_ALIGNOF(NveVideoFrame) - 1) & ~(NVE_ALIGNOF(NveVideoFrame) - 1)),
    "NveVideoFrame size");
NVE_STATIC_ASSERT(sizeof(NveVideoFrame) == 96 + 6 * sizeof(void*), "NveVideoFrame zero tail padding");

#endif /* NVE_HOST_VIDEO_FRAME_H */
