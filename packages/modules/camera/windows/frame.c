/* Zero-copy `NvVideoFrame` emission, inline slot-embedded `NvWinFrameLeaseBox` (0 per-frame
 * `calloc`/`free`), reusable `staging_tex` + per-slot `cpu_buf` for `map_cpu`, reusable
 * `flip_scratch` for bottom-up `IMF2DBuffer` upload, and snapshot readback. */
#include "internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

static void nv_win_lease_retain(void* ctx) {
  if (ctx != NULL) InterlockedIncrement(&((NvWinFrameLeaseBox*)ctx)->ref_count);
}

static void nv_win_lease_release(void* ctx) {
  if (ctx == NULL) return;
  NvWinFrameLeaseBox* box = (NvWinFrameLeaseBox*)ctx;
  if (InterlockedDecrement(&box->ref_count) == 0) {
    NvWinD3dRingGen* gen = box->gen;
    const uint32_t slot_idx = box->slot_index;
    /* Reset per-lease fields BEFORE releasing the slot (`in_use = 0`), while preserving
     * `box->cpu_buf`/`cpu_buf_cap` for zero-alloc steady-state reuse (freed when `gen` drops).
     * Never touch `box` after clearing `in_use`. */
    box->gen = NULL;
    box->cpu_stride = 0u;
    box->cpu_height = 0u;
    InterlockedExchange(&box->map_state, 0);
    if (gen != NULL) {
      if (slot_idx < NV_WIN_CAM_RING_SLOTS) {
        InterlockedExchange(&gen->slots[slot_idx].in_use, 0);
      }
      nv_win_d3d_gen_release(gen);
    }
  }
}

static bool nv_win_lease_map_cpu(
    void* ctx, NvMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (ctx == NULL || out_planes == NULL || out_plane_count == NULL || max_planes < 1u) return false;
  NvWinFrameLeaseBox* box = (NvWinFrameLeaseBox*)ctx;
  if (box->gen == NULL || box->slot_index >= NV_WIN_CAM_RING_SLOTS) return false;
  /* 3-state atomic map_state: 0 = unmapped, 1 = mapped, 2 = transitioning. */
  if (InterlockedCompareExchange(&box->map_state, 2, 0) != 0) return false;

  NvWinD3dRingGen* gen = box->gen;
  NvWinD3d11Slot* slot = &gen->slots[box->slot_index];
  uint32_t stride = 0u;
  EnterCriticalSection(&gen->gpu_lock);
  const bool ok = nv_win_d3d_copy_tex_into_buf(
      gen, slot->texture, slot->width, slot->height,
      &box->cpu_buf, &box->cpu_buf_cap, &stride);
  LeaveCriticalSection(&gen->gpu_lock);
  if (!ok || box->cpu_buf == NULL) {
    InterlockedExchange(&box->map_state, 0);
    return false;
  }

  box->cpu_stride = stride;
  box->cpu_height = slot->height;
  InterlockedExchange(&box->map_state, 1);
  out_planes[0].data = box->cpu_buf;
  out_planes[0].len = (size_t)stride * (size_t)slot->height;
  out_planes[0].stride_bytes = stride;
  out_planes[0].pixel_stride = 4u;
  out_planes[0]._pad = 0u;
  *out_plane_count = 1u;
  return true;
}

static void nv_win_lease_unmap_cpu(void* ctx) {
  if (ctx == NULL) return;
  NvWinFrameLeaseBox* box = (NvWinFrameLeaseBox*)ctx;
  if (InterlockedCompareExchange(&box->map_state, 2, 1) == 1) {
    box->cpu_stride = 0u;
    box->cpu_height = 0u;
    /* Keep `box->cpu_buf` allocated on the slot so steady-state `map_cpu` does 0 malloc/free. */
    InterlockedExchange(&box->map_state, 0);
  }
}

static bool nv_win_upload_cpu_bgra(
    NvWinCameraSession* s, NvWinD3dRingGen* gen, uint32_t slot_idx, IMFMediaBuffer* buf) {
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
        /* Reuse `s->ring.flip_scratch` under `ring->lock` (0 per-frame malloc/free). */
        const size_t need = (size_t)row_bytes * (size_t)h;
        uint8_t* scratch = nv_camera_win_ensure_scratch_buf(
            &s->ring.flip_scratch, &s->ring.flip_scratch_cap, need);
        if (scratch != NULL &&
            nv_camera_win_flip_rows_into(
                scan0, (ptrdiff_t)pitch, row_bytes, h, scratch, s->ring.flip_scratch_cap)) {
          ID3D11DeviceContext_UpdateSubresource(
              gen->context, (ID3D11Resource*)gen->slots[slot_idx].texture, 0u, NULL,
              scratch, row_bytes, 0u);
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

void nv_win_cam_session_emit_sample(NvWinCameraSession* s, IMFSample* sample) {
  if (s == NULL || sample == NULL || InterlockedCompareExchange(&s->closed, 0, 0) != 0) return;

  LONGLONG pts_100ns = 0;
  (void)IMFSample_GetSampleTime(sample, &pts_100ns);
  const uint64_t ts_ns = pts_100ns > 0 ? (uint64_t)pts_100ns * 100ULL : 0ULL;

  nv_win_cam_recorder_on_video_sample(s, sample);

  IMFMediaBuffer* buf = NULL;
  if (FAILED(IMFSample_GetBufferByIndex(sample, 0u, &buf)) || buf == NULL) return;

  NvWinD3d11Ring* ring = &s->ring;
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
    if (SUCCEEDED(IMFDXGIBuffer_GetResource(dxgi_buf, &NV_IID_ID3D11Texture2D, (void**)&src_tex)) &&
        src_tex != NULL) {
      (void)IMFDXGIBuffer_GetSubresourceIndex(dxgi_buf, &subres);
      ID3D11Texture2D_GetDesc(src_tex, &sd);
      if (sd.Width > 0u && sd.Height > 0u) {
        (void)nv_win_d3d_ring_ensure_gen_locked(ring, sd.Width, sd.Height);
      }
    }
    IUnknown_Release((IUnknown*)dxgi_buf);
  } else if (s->width > 0u && s->height > 0u) {
    (void)nv_win_d3d_ring_ensure_gen_locked(ring, s->width, s->height);
  }

  NvWinD3dRingGen* gen = ring->gen;
  uint32_t slot_idx = NV_WIN_CAM_RING_SLOTS;
  for (uint32_t probe = 0u; probe < NV_WIN_CAM_RING_SLOTS; ++probe) {
    const uint32_t cand = (ring->next_slot + probe) % NV_WIN_CAM_RING_SLOTS;
    if (InterlockedCompareExchange(&gen->slots[cand].in_use, 1, 0) == 0) {
      slot_idx = cand;
      ring->next_slot = (cand + 1u) % NV_WIN_CAM_RING_SLOTS;
      break;
    }
  }
  if (slot_idx >= NV_WIN_CAM_RING_SLOTS) {
    NV_COM_SAFE_RELEASE(src_tex);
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
    } else if (nv_win_d3d_ring_ensure_vp_locked(ring, sd.Width, sd.Height, sd.Format)) {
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
    blt_ok = nv_win_upload_cpu_bgra(s, gen, slot_idx, buf);
  }
  IUnknown_Release((IUnknown*)buf);

  if (!blt_ok) {
    LeaveCriticalSection(&gen->gpu_lock);
    InterlockedExchange(&gen->slots[slot_idx].in_use, 0);
    LeaveCriticalSection(&ring->lock);
    return;
  }

  const uint64_t seq = nv_win_cam_next_frame_seq(s->core);
  uint64_t aux_fence = 0u;
#if NV_WIN_CAM_HAS_D3D11_FENCE
  if (gen->fence != NULL && gen->fence_shared_handle != NULL && gen->context4 != NULL) {
    if (SUCCEEDED(ID3D11DeviceContext4_Signal(gen->context4, gen->fence, seq))) {
      aux_fence = (uint64_t)(uintptr_t)gen->fence_shared_handle;
    }
  }
#endif
  ID3D11DeviceContext_Flush(gen->context);
  nv_win_d3d_present_to_hwnd_locked(ring, gen->slots[slot_idx].texture, gen->width, gen->height);
  LeaveCriticalSection(&gen->gpu_lock);

  ring->latest_slot = slot_idx;
  ring->has_latest = true;

  nv_win_d3d_gen_acquire(gen);
  const uint32_t out_w = gen->slots[slot_idx].width;
  const uint32_t out_h = gen->slots[slot_idx].height;
  const HANDLE tex_handle = gen->slots[slot_idx].shared_handle;
  LeaveCriticalSection(&ring->lock);

  /* Acquire frame callback strictly AFTER D3D11/DXGI work & swapchain presentation so
   * `set_frame_callback` / `core_destroy` never deadlock against HWND message pumps. */
  NvCameraWinFrameFn cb = NULL;
  void* cb_ctx = NULL;
  if (!nv_win_cam_begin_frame_cb(s->core, &cb, &cb_ctx)) {
    InterlockedExchange(&gen->slots[slot_idx].in_use, 0);
    nv_win_d3d_gen_release(gen);
    return;
  }

  /* Inline slot lease box (`gen->slots[slot_idx].lease`): 0 per-frame calloc/free. */
  NvWinFrameLeaseBox* box = &gen->slots[slot_idx].lease;
  box->ref_count = 1;
  box->map_state = 0;
  box->gen = gen;
  box->slot_index = slot_idx;
  box->cpu_stride = 0u;
  box->cpu_height = 0u;

  NvVideoFrame frame;
  memset(&frame, 0, sizeof(frame));
  frame.version = (uint8_t)NV_VIDEO_FRAME_VERSION;
  frame.plane_count = 1u;
  frame.pixel_format = (uint8_t)NV_FRAME_PIXEL_FORMAT_BGRA8;
  frame.color_space = (uint8_t)NV_FRAME_COLOR_SPACE_SRGB;
  frame.transfer = (uint8_t)NV_FRAME_TRANSFER_SRGB;
  frame.color_range = (uint8_t)NV_FRAME_COLOR_RANGE_FULL;
  frame.flags = (uint8_t)(NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE |
                          (s->is_front ? NV_FRAME_FLAG_MIRRORED : 0u));
  frame.width = out_w;
  frame.height = out_h;
  frame.rotation_deg = nv_camera_win_exif_orientation_deg(s->sensor_orientation_exif);
  frame.source_id = s->session_id;
  frame.timestamp_ns = ts_ns;
  frame.frame_seq = seq;
  frame.planes[0].offset = 0u;
  frame.planes[0].stride_bytes = out_w * 4u;
  frame.planes[0].pixel_stride = 4u;
  frame.backing_kind = (uint8_t)NV_FRAME_BACKING_D3D11_SHARED_HANDLE;
  frame.raw_handle = (uint64_t)(uintptr_t)tex_handle;
  frame.aux_handle = aux_fence;
  frame.lease_ctx = box;
  frame.retain_fn = &nv_win_lease_retain;
  frame.release_fn = &nv_win_lease_release;
  frame.map_cpu_fn = &nv_win_lease_map_cpu;
  frame.unmap_cpu_fn = &nv_win_lease_unmap_cpu;

  cb(cb_ctx, s->session_id, &frame);
  nv_win_cam_end_frame_cb(s->core);
}

bool nv_win_cam_session_copy_latest_bgra(
    NvWinCameraSession* s, uint8_t** out_pixels, uint32_t* out_w, uint32_t* out_h) {
  if (s == NULL || out_pixels == NULL || out_w == NULL || out_h == NULL) return false;
  *out_pixels = NULL;
  *out_w = 0u;
  *out_h = 0u;
  NvWinD3d11Ring* ring = &s->ring;
  if (!ring->lock_init) return false;

  EnterCriticalSection(&ring->lock);
  if (!ring->active || !ring->has_latest || ring->gen == NULL) {
    LeaveCriticalSection(&ring->lock);
    return false;
  }
  NvWinD3dRingGen* gen = ring->gen;
  const uint32_t idx = ring->latest_slot;
  nv_win_d3d_gen_acquire(gen);
  LeaveCriticalSection(&ring->lock);

  uint8_t* copy = NULL;
  size_t copy_cap = 0u;
  uint32_t stride = 0u;
  EnterCriticalSection(&gen->gpu_lock);
  const bool ok = nv_win_d3d_copy_tex_into_buf(
      gen, gen->slots[idx].texture, gen->slots[idx].width, gen->slots[idx].height,
      &copy, &copy_cap, &stride);
  LeaveCriticalSection(&gen->gpu_lock);
  if (ok && copy != NULL) {
    *out_pixels = copy;
    *out_w = gen->slots[idx].width;
    *out_h = gen->slots[idx].height;
  }
  nv_win_d3d_gen_release(gen);
  return ok && copy != NULL;
}

#endif /* _WIN32 */
