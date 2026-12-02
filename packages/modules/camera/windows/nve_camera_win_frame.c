/* Zero-copy `NveVideoFrame` emission, refcounted `NveWinFrameLeaseBox` (retaining its
 * `NveWinD3dRingGen` generation), non-blocking CPU map/unmap, `IMF2DBuffer` upload, and snapshot
 * readback for still-photo capture. */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

typedef struct NveWinFrameLeaseBox {
  volatile LONG ref_count;
  volatile LONG map_state;
  NveWinD3dRingGen* gen;
  uint32_t slot_index;
  uint8_t* cpu_buf;
  uint32_t cpu_stride;
  uint32_t cpu_height;
} NveWinFrameLeaseBox;

static void nve_win_lease_retain(void* ctx) {
  if (ctx != NULL) InterlockedIncrement(&((NveWinFrameLeaseBox*)ctx)->ref_count);
}

static void nve_win_lease_release(void* ctx) {
  if (ctx == NULL) return;
  NveWinFrameLeaseBox* box = (NveWinFrameLeaseBox*)ctx;
  if (InterlockedDecrement(&box->ref_count) == 0) {
    free(box->cpu_buf);
    box->cpu_buf = NULL;
    if (box->gen != NULL) {
      if (box->slot_index < NVE_WIN_CAM_RING_SLOTS) {
        InterlockedExchange(&box->gen->slots[box->slot_index].in_use, 0);
      }
      nve_win_d3d_gen_release(box->gen);
      box->gen = NULL;
    }
    free(box);
  }
}

static bool nve_win_lease_map_cpu(
    void* ctx, NveMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (ctx == NULL || out_planes == NULL || out_plane_count == NULL || max_planes < 1u) return false;
  NveWinFrameLeaseBox* box = (NveWinFrameLeaseBox*)ctx;
  if (box->gen == NULL || box->slot_index >= NVE_WIN_CAM_RING_SLOTS) return false;
  /* 3-state atomic map_state: 0 = unmapped, 1 = mapped, 2 = transitioning. */
  if (InterlockedCompareExchange(&box->map_state, 2, 0) != 0) return false;

  NveWinD3dRingGen* gen = box->gen;
  NveWinD3d11Slot* slot = &gen->slots[box->slot_index];
  uint8_t* copy = NULL;
  uint32_t stride = 0u;
  EnterCriticalSection(&gen->gpu_lock);
  const bool ok = nve_win_d3d_copy_tex_to_buf(
      gen->device, gen->context, slot->texture, slot->width, slot->height, &copy, &stride);
  LeaveCriticalSection(&gen->gpu_lock);
  if (!ok || copy == NULL) {
    InterlockedExchange(&box->map_state, 0);
    return false;
  }

  box->cpu_buf = copy;
  box->cpu_stride = stride;
  box->cpu_height = slot->height;
  InterlockedExchange(&box->map_state, 1);
  out_planes[0].data = copy;
  out_planes[0].len = (size_t)stride * (size_t)slot->height;
  out_planes[0].stride_bytes = stride;
  out_planes[0].pixel_stride = 4u;
  out_planes[0]._pad = 0u;
  *out_plane_count = 1u;
  return true;
}

static void nve_win_lease_unmap_cpu(void* ctx) {
  if (ctx == NULL) return;
  NveWinFrameLeaseBox* box = (NveWinFrameLeaseBox*)ctx;
  if (InterlockedCompareExchange(&box->map_state, 2, 1) == 1) {
    uint8_t* buf = box->cpu_buf;
    box->cpu_buf = NULL;
    box->cpu_stride = 0u;
    box->cpu_height = 0u;
    InterlockedExchange(&box->map_state, 0);
    free(buf);
  }
}

static bool nve_win_upload_cpu_bgra(
    NveWinCameraSession* s, NveWinD3dRingGen* gen, uint32_t slot_idx, IMFMediaBuffer* buf) {
  if (!IsEqualGUID(&s->video_subtype, &MFVideoFormat_RGB32) &&
      !IsEqualGUID(&s->video_subtype, &MFVideoFormat_ARGB32)) {
    return false;
  }
  const uint32_t w = gen->slots[slot_idx].width;
  const uint32_t h = gen->slots[slot_idx].height;
  const uint32_t row_bytes = w * 4u;
  IMF2DBuffer* buf2d = NULL;
  if (SUCCEEDED(IMFMediaBuffer_QueryInterface(buf, &IID_IMF2DBuffer, (void**)&buf2d)) &&
      buf2d != NULL) {
    BYTE* scan0 = NULL;
    LONG pitch = 0;
    bool ok = false;
    if (SUCCEEDED(IMF2DBuffer_Lock2D(buf2d, &scan0, &pitch)) && scan0 != NULL) {
      if (pitch > 0 && (uint32_t)pitch >= row_bytes) {
        ID3D11DeviceContext_UpdateSubresource(
            gen->context, (ID3D11Resource*)gen->slots[slot_idx].texture, 0u, NULL,
            scan0, (UINT)pitch, 0u);
        ok = true;
      } else if (pitch < 0 && (uint32_t)(-pitch) >= row_bytes) {
        uint8_t* tmp = (uint8_t*)malloc((size_t)row_bytes * (size_t)h);
        if (tmp != NULL) {
          for (uint32_t y = 0u; y < h; ++y) {
            memcpy(tmp + (size_t)y * (size_t)row_bytes,
                   scan0 + (ptrdiff_t)y * (ptrdiff_t)pitch, row_bytes);
          }
          ID3D11DeviceContext_UpdateSubresource(
              gen->context, (ID3D11Resource*)gen->slots[slot_idx].texture, 0u, NULL,
              tmp, row_bytes, 0u);
          free(tmp);
          ok = true;
        }
      }
      (void)IMF2DBuffer_Unlock2D(buf2d);
    }
    IUnknown_Release((IUnknown*)buf2d);
    return ok;
  }

  BYTE* data = NULL;
  DWORD cur_len = 0u;
  bool ok = false;
  if (SUCCEEDED(IMFMediaBuffer_Lock(buf, &data, NULL, &cur_len)) && data != NULL) {
    if (row_bytes > 0u && cur_len >= row_bytes * h) {
      ID3D11DeviceContext_UpdateSubresource(
          gen->context, (ID3D11Resource*)gen->slots[slot_idx].texture, 0u, NULL,
          data, row_bytes, 0u);
      ok = true;
    }
    (void)IMFMediaBuffer_Unlock(buf);
  }
  return ok;
}

void nve_win_cam_session_emit_sample(NveWinCameraSession* s, IMFSample* sample) {
  if (s == NULL || sample == NULL || InterlockedCompareExchange(&s->closed, 0, 0) != 0) return;

  LONGLONG pts_100ns = 0;
  (void)IMFSample_GetSampleTime(sample, &pts_100ns);
  const uint64_t ts_ns = pts_100ns > 0 ? (uint64_t)pts_100ns * 100ULL : 0ULL;

  nve_win_cam_recorder_on_video_sample(s, sample);

  IMFMediaBuffer* buf = NULL;
  if (FAILED(IMFSample_GetBufferByIndex(sample, 0u, &buf)) || buf == NULL) return;

  NveWinD3d11Ring* ring = &s->ring;
  if (!ring->lock_init) {
    IUnknown_Release((IUnknown*)buf);
    return;
  }

  EnterCriticalSection(&ring->lock);
  if (!ring->active || ring->device == NULL || ring->context == NULL || ring->gen == NULL) {
    LeaveCriticalSection(&ring->lock);
    IUnknown_Release((IUnknown*)buf);
    return;
  }

  IMFDXGIBuffer* dxgi_buf = NULL;
  ID3D11Texture2D* src_tex = NULL;
  UINT subres = 0u;
  D3D11_TEXTURE2D_DESC sd;
  memset(&sd, 0, sizeof(sd));
  if (SUCCEEDED(IMFMediaBuffer_QueryInterface(buf, &IID_IMFDXGIBuffer, (void**)&dxgi_buf)) &&
      dxgi_buf != NULL) {
    if (SUCCEEDED(IMFDXGIBuffer_GetResource(dxgi_buf, &NVE_IID_ID3D11Texture2D, (void**)&src_tex)) &&
        src_tex != NULL) {
      (void)IMFDXGIBuffer_GetSubresourceIndex(dxgi_buf, &subres);
      ID3D11Texture2D_GetDesc(src_tex, &sd);
      if (sd.Width > 0u && sd.Height > 0u) {
        (void)nve_win_d3d_ring_ensure_gen_locked(ring, sd.Width, sd.Height);
      }
    }
    IUnknown_Release((IUnknown*)dxgi_buf);
  } else if (s->width > 0u && s->height > 0u) {
    (void)nve_win_d3d_ring_ensure_gen_locked(ring, s->width, s->height);
  }

  NveWinD3dRingGen* gen = ring->gen;
  uint32_t slot_idx = NVE_WIN_CAM_RING_SLOTS;
  for (uint32_t probe = 0u; probe < NVE_WIN_CAM_RING_SLOTS; ++probe) {
    const uint32_t cand = (ring->next_slot + probe) % NVE_WIN_CAM_RING_SLOTS;
    if (InterlockedCompareExchange(&gen->slots[cand].in_use, 1, 0) == 0) {
      slot_idx = cand;
      ring->next_slot = (cand + 1u) % NVE_WIN_CAM_RING_SLOTS;
      break;
    }
  }
  if (slot_idx >= NVE_WIN_CAM_RING_SLOTS) {
    NVE_COM_SAFE_RELEASE(src_tex);
    LeaveCriticalSection(&ring->lock);
    IUnknown_Release((IUnknown*)buf);
    return;
  }

  bool blt_ok = false;
  EnterCriticalSection(&gen->gpu_lock);
  if (src_tex != NULL) {
    if (sd.Format == DXGI_FORMAT_B8G8R8A8_UNORM &&
        sd.Width == gen->width && sd.Height == gen->height) {
      ID3D11DeviceContext_CopySubresourceRegion(
          gen->context, (ID3D11Resource*)gen->slots[slot_idx].texture, 0u, 0u, 0u, 0u,
          (ID3D11Resource*)src_tex, subres, NULL);
      blt_ok = true;
    } else if (nve_win_d3d_ring_ensure_vp_locked(ring, sd.Width, sd.Height, sd.Format)) {
      D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC ivd;
      memset(&ivd, 0, sizeof(ivd));
      ivd.ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D;
      ivd.Texture2D.ArraySlice = subres;
      ID3D11VideoProcessorInputView* in_view = NULL;
      if (SUCCEEDED(ID3D11VideoDevice_CreateVideoProcessorInputView(
              ring->video_device, (ID3D11Resource*)src_tex, ring->vp_enum, &ivd, &in_view)) &&
          in_view != NULL) {
        D3D11_VIDEO_PROCESSOR_STREAM stream;
        memset(&stream, 0, sizeof(stream));
        stream.Enable = TRUE;
        stream.pInputSurface = in_view;
        blt_ok = SUCCEEDED(ID3D11VideoContext_VideoProcessorBlt(
            ring->video_context, ring->vp, gen->slots[slot_idx].vp_out_view, 0u, 1u, &stream));
        IUnknown_Release((IUnknown*)in_view);
      }
    }
    IUnknown_Release((IUnknown*)src_tex);
  } else {
    blt_ok = nve_win_upload_cpu_bgra(s, gen, slot_idx, buf);
  }
  IUnknown_Release((IUnknown*)buf);

  if (!blt_ok) {
    LeaveCriticalSection(&gen->gpu_lock);
    InterlockedExchange(&gen->slots[slot_idx].in_use, 0);
    LeaveCriticalSection(&ring->lock);
    return;
  }

  const uint64_t seq = nve_win_cam_next_frame_seq(s->core);
  uint64_t aux_fence = 0u;
#if NVE_WIN_CAM_HAS_D3D11_FENCE
  if (gen->fence != NULL && gen->fence_shared_handle != NULL && gen->context4 != NULL) {
    if (SUCCEEDED(ID3D11DeviceContext4_Signal(gen->context4, gen->fence, seq))) {
      aux_fence = (uint64_t)(uintptr_t)gen->fence_shared_handle;
    }
  }
#endif
  ID3D11DeviceContext_Flush(gen->context);
  nve_win_d3d_present_to_hwnd_locked(ring, gen->slots[slot_idx].texture, gen->width, gen->height);
  LeaveCriticalSection(&gen->gpu_lock);

  ring->latest_slot = slot_idx;
  ring->has_latest = true;

  nve_win_d3d_gen_acquire(gen);
  const uint32_t out_w = gen->slots[slot_idx].width;
  const uint32_t out_h = gen->slots[slot_idx].height;
  const HANDLE tex_handle = gen->slots[slot_idx].shared_handle;
  LeaveCriticalSection(&ring->lock);

  /* Acquire frame callback strictly AFTER D3D11/DXGI work & swapchain presentation so
   * `set_frame_callback` / `core_destroy` never deadlock against HWND message pumps. */
  NveCameraWinFrameFn cb = NULL;
  void* cb_ctx = NULL;
  if (!nve_win_cam_begin_frame_cb(s->core, &cb, &cb_ctx)) {
    InterlockedExchange(&gen->slots[slot_idx].in_use, 0);
    nve_win_d3d_gen_release(gen);
    return;
  }

  NveWinFrameLeaseBox* box = (NveWinFrameLeaseBox*)calloc(1u, sizeof(NveWinFrameLeaseBox));
  if (box == NULL) {
    InterlockedExchange(&gen->slots[slot_idx].in_use, 0);
    nve_win_d3d_gen_release(gen);
    nve_win_cam_end_frame_cb(s->core);
    return;
  }
  box->ref_count = 1;
  box->gen = gen;
  box->slot_index = slot_idx;

  NveVideoFrame frame;
  memset(&frame, 0, sizeof(frame));
  frame.version = (uint8_t)NVE_VIDEO_FRAME_VERSION;
  frame.plane_count = 1u;
  frame.pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_BGRA8;
  frame.color_space = (uint8_t)NVE_FRAME_COLOR_SPACE_SRGB;
  frame.transfer = (uint8_t)NVE_FRAME_TRANSFER_SRGB;
  frame.color_range = (uint8_t)NVE_FRAME_COLOR_RANGE_FULL;
  frame.flags = (uint8_t)(NVE_FRAME_FLAG_GPU_BACKED | NVE_FRAME_FLAG_CPU_MAPPABLE |
                          (s->is_front ? NVE_FRAME_FLAG_MIRRORED : 0u));
  frame.width = out_w;
  frame.height = out_h;
  frame.rotation_deg = nve_camera_win_exif_orientation_deg(s->sensor_orientation_exif);
  frame.source_id = s->session_id;
  frame.timestamp_ns = ts_ns;
  frame.frame_seq = seq;
  frame.planes[0].offset = 0u;
  frame.planes[0].stride_bytes = out_w * 4u;
  frame.planes[0].pixel_stride = 4u;
  frame.backing_kind = (uint8_t)NVE_FRAME_BACKING_D3D11_SHARED_HANDLE;
  frame.raw_handle = (uint64_t)(uintptr_t)tex_handle;
  frame.aux_handle = aux_fence;
  frame.lease_ctx = box;
  frame.retain_fn = &nve_win_lease_retain;
  frame.release_fn = &nve_win_lease_release;
  frame.map_cpu_fn = &nve_win_lease_map_cpu;
  frame.unmap_cpu_fn = &nve_win_lease_unmap_cpu;

  cb(cb_ctx, s->session_id, &frame);
  nve_win_cam_end_frame_cb(s->core);
}

bool nve_win_cam_session_copy_latest_bgra(
    NveWinCameraSession* s, uint8_t** out_pixels, uint32_t* out_w, uint32_t* out_h) {
  if (s == NULL || out_pixels == NULL || out_w == NULL || out_h == NULL) return false;
  *out_pixels = NULL;
  *out_w = 0u;
  *out_h = 0u;
  NveWinD3d11Ring* ring = &s->ring;
  if (!ring->lock_init) return false;

  EnterCriticalSection(&ring->lock);
  if (!ring->active || !ring->has_latest || ring->gen == NULL) {
    LeaveCriticalSection(&ring->lock);
    return false;
  }
  NveWinD3dRingGen* gen = ring->gen;
  const uint32_t idx = ring->latest_slot;
  nve_win_d3d_gen_acquire(gen);
  LeaveCriticalSection(&ring->lock);

  uint8_t* copy = NULL;
  uint32_t stride = 0u;
  EnterCriticalSection(&gen->gpu_lock);
  const bool ok = nve_win_d3d_copy_tex_to_buf(
      gen->device, gen->context, gen->slots[idx].texture,
      gen->slots[idx].width, gen->slots[idx].height, &copy, &stride);
  LeaveCriticalSection(&gen->gpu_lock);
  if (ok && copy != NULL) {
    *out_pixels = copy;
    *out_w = gen->slots[idx].width;
    *out_h = gen->slots[idx].height;
  }
  nve_win_d3d_gen_release(gen);
  return ok && copy != NULL;
}

#endif /* _WIN32 */
