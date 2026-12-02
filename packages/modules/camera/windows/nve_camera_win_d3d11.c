/* D3D11 `IMFDXGIDeviceManager` + `ID3D11VideoProcessorBlt` -> 3-slot `SHARED_NTHANDLE` BGRA8 ring,
 * optional shared `ID3D11Fence` (`aux_handle`, `frame_seq >= 1` matching `external_texture_d3d12.rs`),
 * staging-texture CPU map fallback, and refcounted `NveVideoFrame` emission. */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

#if NVE_WIN_CAM_HAS_D3D11_FENCE
/* Explicit D3D11_3 / D3D11_4 IIDs (verified against Windows SDK / MinGW `d3d11_3.h` & `d3d11_4.h`)
 * so linking works identically across MSVC and MinGW without extra `dxguid` symbol requirements. */
static const GUID NVE_IID_ID3D11Device5 = {
    0x8ffde202u, 0xa0e7u, 0x45dfu, {0x9eu, 0x01u, 0xe8u, 0x37u, 0x80u, 0x1bu, 0x5eu, 0xa0u}};
static const GUID NVE_IID_ID3D11Fence = {
    0xaffde9d1u, 0x1df7u, 0x4bb7u, {0x8au, 0x34u, 0x0fu, 0x46u, 0x25u, 0x1du, 0xabu, 0x80u}};
static const GUID NVE_IID_ID3D11DeviceContext4 = {
    0x917600dau, 0xf58cu, 0x4c33u, {0x98u, 0xd8u, 0x3eu, 0x15u, 0xb3u, 0x90u, 0xfau, 0x24u}};
#endif

typedef struct NveWinFrameLeaseBox {
  volatile LONG ref_count;
  NveWinCameraSession* session;
  uint32_t slot_index;
  bool mapped;
} NveWinFrameLeaseBox;

void nve_win_cam_d3d_ring_destroy(NveWinD3d11Ring* ring) {
  if (ring == NULL) return;
  if (ring->lock_init) EnterCriticalSection(&ring->lock);
  ring->active = false;
  ring->has_latest = false;
  for (uint32_t i = 0u; i < NVE_WIN_CAM_RING_SLOTS; ++i) {
    if (ring->slots[i].shared_handle != NULL) {
      CloseHandle(ring->slots[i].shared_handle);
      ring->slots[i].shared_handle = NULL;
    }
    NVE_COM_SAFE_RELEASE(ring->slots[i].vp_out_view);
    NVE_COM_SAFE_RELEASE(ring->slots[i].texture);
    ring->slots[i].width = 0u;
    ring->slots[i].height = 0u;
  }
#if NVE_WIN_CAM_HAS_D3D11_FENCE
  if (ring->fence_shared_handle != NULL) {
    CloseHandle(ring->fence_shared_handle);
    ring->fence_shared_handle = NULL;
  }
  NVE_COM_SAFE_RELEASE(ring->fence);
#endif
  NVE_COM_SAFE_RELEASE(ring->staging_tex);
  NVE_COM_SAFE_RELEASE(ring->cpu_upload_tex);
  NVE_COM_SAFE_RELEASE(ring->vp);
  NVE_COM_SAFE_RELEASE(ring->vp_enum);
  NVE_COM_SAFE_RELEASE(ring->video_context);
  NVE_COM_SAFE_RELEASE(ring->video_device);
  NVE_COM_SAFE_RELEASE(ring->dxgi_mgr);
  NVE_COM_SAFE_RELEASE(ring->context);
  NVE_COM_SAFE_RELEASE(ring->device);
  if (ring->lock_init) LeaveCriticalSection(&ring->lock);
}

static bool nve_win_d3d_ring_alloc_slots_locked(
    NveWinD3d11Ring* ring, uint32_t w, uint32_t h) {
  if (ring->width == w && ring->height == h && ring->slots[0].texture != NULL) return true;
  for (uint32_t i = 0u; i < NVE_WIN_CAM_RING_SLOTS; ++i) {
    if (ring->slots[i].shared_handle != NULL) {
      CloseHandle(ring->slots[i].shared_handle);
      ring->slots[i].shared_handle = NULL;
    }
    NVE_COM_SAFE_RELEASE(ring->slots[i].vp_out_view);
    NVE_COM_SAFE_RELEASE(ring->slots[i].texture);
  }
  NVE_COM_SAFE_RELEASE(ring->staging_tex);
  NVE_COM_SAFE_RELEASE(ring->cpu_upload_tex);

  D3D11_TEXTURE2D_DESC td;
  memset(&td, 0, sizeof(td));
  td.Width = w;
  td.Height = h;
  td.MipLevels = 1u;
  td.ArraySize = 1u;
  td.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
  td.SampleDesc.Count = 1u;
  td.Usage = D3D11_USAGE_DEFAULT;
  td.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
  td.MiscFlags = D3D11_RESOURCE_MISC_SHARED | D3D11_RESOURCE_MISC_SHARED_NTHANDLE;

  for (uint32_t i = 0u; i < NVE_WIN_CAM_RING_SLOTS; ++i) {
    ID3D11Texture2D* tex = NULL;
    if (FAILED(ID3D11Device_CreateTexture2D(ring->device, &td, NULL, &tex)) || tex == NULL) {
      return false;
    }
    IDXGIResource1* dxgi_res = NULL;
    HANDLE shared = NULL;
    if (SUCCEEDED(ID3D11Texture2D_QueryInterface(tex, &IID_IDXGIResource1, (void**)&dxgi_res)) &&
        dxgi_res != NULL) {
      (void)IDXGIResource1_CreateSharedHandle(
          dxgi_res, NULL, DXGI_SHARED_RESOURCE_READ, NULL, &shared);
      IUnknown_Release((IUnknown*)dxgi_res);
    }
    if (shared == NULL) {
      IUnknown_Release((IUnknown*)tex);
      return false;
    }
    ring->slots[i].texture = tex;
    ring->slots[i].shared_handle = shared;
    ring->slots[i].width = w;
    ring->slots[i].height = h;
    InterlockedExchange(&ring->slots[i].in_use, 0);
  }

  D3D11_TEXTURE2D_DESC stg = td;
  stg.Usage = D3D11_USAGE_STAGING;
  stg.BindFlags = 0u;
  stg.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
  stg.MiscFlags = 0u;
  (void)ID3D11Device_CreateTexture2D(ring->device, &stg, NULL, &ring->staging_tex);

  ring->width = w;
  ring->height = h;
  return true;
}

static bool nve_win_d3d_ring_ensure_vp_locked(
    NveWinD3d11Ring* ring, uint32_t in_w, uint32_t in_h, DXGI_FORMAT in_fmt) {
  if (ring->video_device == NULL || ring->video_context == NULL) return false;
  if (ring->vp != NULL && ring->input_width == in_w && ring->input_height == in_h &&
      ring->input_format == in_fmt) {
    return true;
  }
  for (uint32_t i = 0u; i < NVE_WIN_CAM_RING_SLOTS; ++i) {
    NVE_COM_SAFE_RELEASE(ring->slots[i].vp_out_view);
  }
  NVE_COM_SAFE_RELEASE(ring->vp);
  NVE_COM_SAFE_RELEASE(ring->vp_enum);

  D3D11_VIDEO_PROCESSOR_CONTENT_DESC cd;
  memset(&cd, 0, sizeof(cd));
  cd.InputFrameFormat = D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
  cd.InputWidth = in_w;
  cd.InputHeight = in_h;
  cd.OutputWidth = ring->width;
  cd.OutputHeight = ring->height;
  cd.Usage = D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;

  if (FAILED(ID3D11VideoDevice_CreateVideoProcessorEnumerator(ring->video_device, &cd, &ring->vp_enum)) ||
      ring->vp_enum == NULL) {
    return false;
  }
  if (FAILED(ID3D11VideoDevice_CreateVideoProcessor(ring->video_device, ring->vp_enum, 0u, &ring->vp)) ||
      ring->vp == NULL) {
    NVE_COM_SAFE_RELEASE(ring->vp_enum);
    return false;
  }

  for (uint32_t i = 0u; i < NVE_WIN_CAM_RING_SLOTS; ++i) {
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC ovd;
    memset(&ovd, 0, sizeof(ovd));
    ovd.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
    ovd.Texture2D.MipSlice = 0u;
    if (FAILED(ID3D11VideoDevice_CreateVideoProcessorOutputView(
            ring->video_device, (ID3D11Resource*)ring->slots[i].texture,
            ring->vp_enum, &ovd, &ring->slots[i].vp_out_view))) {
      return false;
    }
  }
  ring->input_width = in_w;
  ring->input_height = in_h;
  ring->input_format = in_fmt;
  return true;
}

bool nve_win_cam_d3d_ring_init(NveWinD3d11Ring* ring, uint32_t w, uint32_t h) {
  if (ring == NULL) return false;
  if (!ring->lock_init) {
    InitializeCriticalSection(&ring->lock);
    ring->lock_init = true;
  }
  const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
  const UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
  HRESULT hr = D3D11CreateDevice(
      NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, flags, levels, 2u, D3D11_SDK_VERSION,
      &ring->device, NULL, &ring->context);
  if (FAILED(hr)) {
    hr = D3D11CreateDevice(
        NULL, D3D_DRIVER_TYPE_WARP, NULL, flags, levels, 2u, D3D11_SDK_VERSION,
        &ring->device, NULL, &ring->context);
  }
  if (FAILED(hr) || ring->device == NULL || ring->context == NULL) {
    nve_win_cam_d3d_ring_destroy(ring);
    return false;
  }

  ID3D10Multithread* mt = NULL;
  if (SUCCEEDED(ID3D11Device_QueryInterface(ring->device, &IID_ID3D10Multithread, (void**)&mt)) &&
      mt != NULL) {
    (void)ID3D10Multithread_SetMultithreadProtected(mt, TRUE);
    IUnknown_Release((IUnknown*)mt);
  }

  (void)ID3D11Device_QueryInterface(
      ring->device, &IID_ID3D11VideoDevice, (void**)&ring->video_device);
  (void)ID3D11DeviceContext_QueryInterface(
      ring->context, &IID_ID3D11VideoContext, (void**)&ring->video_context);

  if (SUCCEEDED(MFCreateDXGIDeviceManager(&ring->dxgi_reset_token, &ring->dxgi_mgr)) &&
      ring->dxgi_mgr != NULL) {
    (void)IMFDXGIDeviceManager_ResetDevice(
        ring->dxgi_mgr, (IUnknown*)ring->device, ring->dxgi_reset_token);
  }

#if NVE_WIN_CAM_HAS_D3D11_FENCE
  ID3D11Device5* dev5 = NULL;
  if (SUCCEEDED(ID3D11Device_QueryInterface(ring->device, &NVE_IID_ID3D11Device5, (void**)&dev5)) &&
      dev5 != NULL) {
    if (SUCCEEDED(ID3D11Device5_CreateFence(
            dev5, 0ULL, D3D11_FENCE_FLAG_SHARED, &NVE_IID_ID3D11Fence, (void**)&ring->fence)) &&
        ring->fence != NULL) {
      if (FAILED(ID3D11Fence_CreateSharedHandle(
              ring->fence, NULL, GENERIC_ALL, NULL, &ring->fence_shared_handle))) {
        NVE_COM_SAFE_RELEASE(ring->fence);
        ring->fence_shared_handle = NULL;
      }
    }
    IUnknown_Release((IUnknown*)dev5);
  }
#endif

  EnterCriticalSection(&ring->lock);
  const bool ok = nve_win_d3d_ring_alloc_slots_locked(ring, w > 0u ? w : 1280u, h > 0u ? h : 720u);
  ring->active = ok;
  LeaveCriticalSection(&ring->lock);
  if (!ok) nve_win_cam_d3d_ring_destroy(ring);
  return ok;
}

static void nve_win_lease_retain(void* ctx) {
  if (ctx != NULL) {
    InterlockedIncrement(&((NveWinFrameLeaseBox*)ctx)->ref_count);
  }
}

static void nve_win_lease_release(void* ctx) {
  if (ctx == NULL) return;
  NveWinFrameLeaseBox* box = (NveWinFrameLeaseBox*)ctx;
  if (InterlockedDecrement(&box->ref_count) == 0) {
    if (box->session != NULL) {
      if (box->slot_index < NVE_WIN_CAM_RING_SLOTS) {
        InterlockedExchange(&box->session->ring.slots[box->slot_index].in_use, 0);
      }
      nve_win_cam_session_release(box->session);
    }
    free(box);
  }
}

static bool nve_win_lease_map_cpu(
    void* ctx, NveMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (ctx == NULL || out_planes == NULL || out_plane_count == NULL || max_planes < 1u) {
    return false;
  }
  NveWinFrameLeaseBox* box = (NveWinFrameLeaseBox*)ctx;
  if (box->session == NULL || box->slot_index >= NVE_WIN_CAM_RING_SLOTS) return false;
  NveWinD3d11Ring* ring = &box->session->ring;
  if (!ring->lock_init) return false;

  EnterCriticalSection(&ring->lock);
  if (!ring->active || ring->context == NULL || ring->staging_tex == NULL ||
      ring->slots[box->slot_index].texture == NULL) {
    LeaveCriticalSection(&ring->lock);
    return false;
  }
  ID3D11DeviceContext_CopyResource(
      ring->context, (ID3D11Resource*)ring->staging_tex,
      (ID3D11Resource*)ring->slots[box->slot_index].texture);
  D3D11_MAPPED_SUBRESOURCE mapped;
  memset(&mapped, 0, sizeof(mapped));
  if (FAILED(ID3D11DeviceContext_Map(
          ring->context, (ID3D11Resource*)ring->staging_tex, 0u, D3D11_MAP_READ, 0u, &mapped)) ||
      mapped.pData == NULL || mapped.RowPitch == 0u) {
    LeaveCriticalSection(&ring->lock);
    return false;
  }
  box->mapped = true;
  out_planes[0].data = (const uint8_t*)mapped.pData;
  out_planes[0].len = (size_t)mapped.RowPitch * (size_t)ring->slots[box->slot_index].height;
  out_planes[0].stride_bytes = mapped.RowPitch;
  out_planes[0].pixel_stride = 4u;
  out_planes[0]._pad = 0u;
  *out_plane_count = 1u;
  return true;
}

static void nve_win_lease_unmap_cpu(void* ctx) {
  if (ctx == NULL) return;
  NveWinFrameLeaseBox* box = (NveWinFrameLeaseBox*)ctx;
  if (!box->mapped || box->session == NULL) return;
  NveWinD3d11Ring* ring = &box->session->ring;
  box->mapped = false;
  if (ring->context != NULL && ring->staging_tex != NULL) {
    ID3D11DeviceContext_Unmap(ring->context, (ID3D11Resource*)ring->staging_tex, 0u);
  }
  LeaveCriticalSection(&ring->lock);
}

void nve_win_cam_session_emit_sample(NveWinCameraSession* s, IMFSample* sample) {
  if (s == NULL || sample == NULL || InterlockedCompareExchange(&s->closed, 0, 0) != 0) return;

  nve_win_cam_recorder_on_video_sample(s, sample);

  NveCameraWinFrameFn cb = NULL;
  void* cb_ctx = NULL;
  nve_win_cam_get_frame_cb(s->core, &cb, &cb_ctx);
  if (cb == NULL) return;

  IMFMediaBuffer* buf = NULL;
  if (FAILED(IMFSample_GetBufferByIndex(sample, 0u, &buf)) || buf == NULL) return;

  NveWinD3d11Ring* ring = &s->ring;
  if (!ring->lock_init) {
    IUnknown_Release((IUnknown*)buf);
    return;
  }

  EnterCriticalSection(&ring->lock);
  if (!ring->active || ring->device == NULL || ring->context == NULL) {
    LeaveCriticalSection(&ring->lock);
    IUnknown_Release((IUnknown*)buf);
    return;
  }

  uint32_t slot_idx = NVE_WIN_CAM_RING_SLOTS;
  for (uint32_t probe = 0u; probe < NVE_WIN_CAM_RING_SLOTS; ++probe) {
    const uint32_t cand = (ring->next_slot + probe) % NVE_WIN_CAM_RING_SLOTS;
    if (InterlockedCompareExchange(&ring->slots[cand].in_use, 1, 0) == 0) {
      slot_idx = cand;
      ring->next_slot = (cand + 1u) % NVE_WIN_CAM_RING_SLOTS;
      break;
    }
  }
  if (slot_idx >= NVE_WIN_CAM_RING_SLOTS) {
    LeaveCriticalSection(&ring->lock);
    IUnknown_Release((IUnknown*)buf);
    return;
  }

  bool blt_ok = false;
  IMFDXGIBuffer* dxgi_buf = NULL;
  if (SUCCEEDED(IMFMediaBuffer_QueryInterface(buf, &IID_IMFDXGIBuffer, (void**)&dxgi_buf)) &&
      dxgi_buf != NULL) {
    ID3D11Texture2D* src_tex = NULL;
    UINT subres = 0u;
    if (SUCCEEDED(IMFDXGIBuffer_GetResource(dxgi_buf, &IID_ID3D11Texture2D, (void**)&src_tex)) &&
        src_tex != NULL) {
      (void)IMFDXGIBuffer_GetSubresourceIndex(dxgi_buf, &subres);
      D3D11_TEXTURE2D_DESC sd;
      ID3D11Texture2D_GetDesc(src_tex, &sd);
      if (nve_win_d3d_ring_alloc_slots_locked(ring, sd.Width, sd.Height)) {
        if (sd.Format == DXGI_FORMAT_B8G8R8A8_UNORM) {
          ID3D11DeviceContext_CopySubresourceRegion(
              ring->context, (ID3D11Resource*)ring->slots[slot_idx].texture, 0u, 0u, 0u, 0u,
              (ID3D11Resource*)src_tex, subres, NULL);
          blt_ok = true;
        } else if (nve_win_d3d_ring_ensure_vp_locked(ring, sd.Width, sd.Height, sd.Format)) {
          D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC ivd;
          memset(&ivd, 0, sizeof(ivd));
          ivd.ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D;
          ivd.Texture2D.MipSlice = 0u;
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
                ring->video_context, ring->vp, ring->slots[slot_idx].vp_out_view, 0u, 1u, &stream));
            IUnknown_Release((IUnknown*)in_view);
          }
        }
      }
      IUnknown_Release((IUnknown*)src_tex);
    }
    IUnknown_Release((IUnknown*)dxgi_buf);
  } else {
    BYTE* data = NULL;
    DWORD cur_len = 0u;
    if (SUCCEEDED(IMFMediaBuffer_Lock(buf, &data, NULL, &cur_len)) && data != NULL) {
      const uint32_t row_bytes = ring->width * 4u;
      if (row_bytes > 0u && cur_len >= row_bytes * ring->height) {
        ID3D11DeviceContext_UpdateSubresource(
            ring->context, (ID3D11Resource*)ring->slots[slot_idx].texture, 0u, NULL, data,
            row_bytes, 0u);
        blt_ok = true;
      }
      (void)IMFMediaBuffer_Unlock(buf);
    }
  }

  IUnknown_Release((IUnknown*)buf);
  if (!blt_ok) {
    InterlockedExchange(&ring->slots[slot_idx].in_use, 0);
    LeaveCriticalSection(&ring->lock);
    return;
  }

  const uint64_t seq = nve_win_cam_next_frame_seq(s->core);
  uint64_t aux_fence = 0u;
#if NVE_WIN_CAM_HAS_D3D11_FENCE
  if (ring->fence != NULL && ring->fence_shared_handle != NULL) {
    ID3D11DeviceContext4* ctx4 = NULL;
    if (SUCCEEDED(ID3D11DeviceContext_QueryInterface(
            ring->context, &NVE_IID_ID3D11DeviceContext4, (void**)&ctx4)) &&
        ctx4 != NULL) {
      if (SUCCEEDED(ID3D11DeviceContext4_Signal(ctx4, ring->fence, seq))) {
        aux_fence = (uint64_t)(uintptr_t)ring->fence_shared_handle;
      }
      IUnknown_Release((IUnknown*)ctx4);
    }
  }
#endif
  ID3D11DeviceContext_Flush(ring->context);
  ring->latest_slot = slot_idx;
  ring->has_latest = true;

  const uint32_t out_w = ring->slots[slot_idx].width;
  const uint32_t out_h = ring->slots[slot_idx].height;
  const HANDLE tex_handle = ring->slots[slot_idx].shared_handle;
  LeaveCriticalSection(&ring->lock);

  NveWinFrameLeaseBox* box = (NveWinFrameLeaseBox*)calloc(1u, sizeof(NveWinFrameLeaseBox));
  if (box == NULL) {
    InterlockedExchange(&ring->slots[slot_idx].in_use, 0);
    return;
  }
  box->ref_count = 1;
  box->session = s;
  box->slot_index = slot_idx;
  nve_win_cam_session_acquire(s);

  LONGLONG pts_100ns = 0;
  (void)IMFSample_GetSampleTime(sample, &pts_100ns);
  const uint64_t ts_ns = pts_100ns > 0 ? (uint64_t)pts_100ns * 100ULL : 0ULL;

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
  frame.rotation_deg = 0u;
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
  if (!ring->active || !ring->has_latest || ring->context == NULL || ring->staging_tex == NULL) {
    LeaveCriticalSection(&ring->lock);
    return false;
  }
  NveWinD3d11Slot* slot = &ring->slots[ring->latest_slot];
  if (slot->texture == NULL || slot->width == 0u || slot->height == 0u) {
    LeaveCriticalSection(&ring->lock);
    return false;
  }
  ID3D11DeviceContext_CopyResource(
      ring->context, (ID3D11Resource*)ring->staging_tex, (ID3D11Resource*)slot->texture);
  D3D11_MAPPED_SUBRESOURCE mapped;
  memset(&mapped, 0, sizeof(mapped));
  if (FAILED(ID3D11DeviceContext_Map(
          ring->context, (ID3D11Resource*)ring->staging_tex, 0u, D3D11_MAP_READ, 0u, &mapped)) ||
      mapped.pData == NULL) {
    LeaveCriticalSection(&ring->lock);
    return false;
  }

  const size_t row_bytes = (size_t)slot->width * 4u;
  const size_t total = row_bytes * (size_t)slot->height;
  uint8_t* copy = (uint8_t*)malloc(total);
  if (copy != NULL) {
    const uint8_t* src = (const uint8_t*)mapped.pData;
    for (uint32_t y = 0u; y < slot->height; ++y) {
      memcpy(copy + (size_t)y * row_bytes, src + (size_t)y * (size_t)mapped.RowPitch, row_bytes);
    }
    *out_pixels = copy;
    *out_w = slot->width;
    *out_h = slot->height;
  }
  ID3D11DeviceContext_Unmap(ring->context, (ID3D11Resource*)ring->staging_tex, 0u);
  LeaveCriticalSection(&ring->lock);
  return copy != NULL;
}

#endif /* _WIN32 */
