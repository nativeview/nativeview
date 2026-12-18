/* Refcounted D3D11 `IMFDXGIDeviceManager` + `NvWinD3dRingGen` (3-slot `SHARED_NTHANDLE` BGRA8
 * ring + cached `ID3D11DeviceContext4` + shared `ID3D11Fence`), VideoProcessor BT.709/BT.2020
 * color conversion setup, and DXGI HWND preview swapchain blitter. */
#include "internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

/* Single canonical definitions for all D3D11 / DXGI / KS GUIDs (zero `dxguid`/`ksguid` deps). */
const GUID NV_IID_IKsControl = {
    0x28F54685u, 0x06FDu, 0x11D2u, {0xB2u, 0x7Au, 0x00u, 0xA0u, 0xC9u, 0x22u, 0x31u, 0x96u}};
const GUID NV_KSPROPERTYSETID_EXTENDED_CAMERA_CONTROL = {
    0x1cb79112u, 0xc0d2u, 0x4213u, {0x9cu, 0xa6u, 0xcdu, 0x4fu, 0xdbu, 0x92u, 0x79u, 0x72u}};
const GUID NV_IID_IDXGIResource1 = {
    0x30961379u, 0x4609u, 0x4a41u, {0x99u, 0x8eu, 0x54u, 0xfeu, 0x56u, 0x7eu, 0xe0u, 0xc1u}};
const GUID NV_IID_IDXGIDevice = {
    0x54ec77fau, 0x1377u, 0x44e6u, {0x8cu, 0x32u, 0x88u, 0xfdu, 0x5fu, 0x44u, 0xc8u, 0x4cu}};
const GUID NV_IID_IDXGIFactory2 = {
    0x50c83a1cu, 0xe072u, 0x4c48u, {0x87u, 0xb0u, 0x36u, 0x30u, 0xfau, 0x36u, 0xa6u, 0xd0u}};
const GUID NV_IID_ID3D11Texture2D = {
    0x6f15aaf2u, 0xd208u, 0x4e89u, {0x9au, 0xb4u, 0x48u, 0x95u, 0x35u, 0xd3u, 0x4fu, 0x9cu}};
const GUID NV_IID_ID3D10Multithread = {
    0x9b7e4e00u, 0x342cu, 0x4106u, {0xa1u, 0x9fu, 0x4fu, 0x27u, 0x04u, 0xf6u, 0x89u, 0xf0u}};
const GUID NV_IID_ID3D11VideoDevice = {
    0x10ec4d5bu, 0x975au, 0x4689u, {0xb9u, 0xe4u, 0xd0u, 0xaau, 0xc3u, 0x0fu, 0xe3u, 0x33u}};
const GUID NV_IID_ID3D11VideoContext = {
    0x61f21c45u, 0x3c0eu, 0x4a74u, {0x9cu, 0xeau, 0x67u, 0x10u, 0x0du, 0x9au, 0xd5u, 0xe4u}};
const GUID NV_IID_ID3D11VideoContext1 = {
    0xa7f026dau, 0xa5f8u, 0x4487u, {0xa5u, 0x64u, 0x15u, 0xe3u, 0x43u, 0x57u, 0x65u, 0x1eu}};
const GUID NV_IID_ID3D11Device5 = {
    0x8ffde202u, 0xa0e7u, 0x45dfu, {0x9eu, 0x01u, 0xe8u, 0x37u, 0x80u, 0x1bu, 0x5eu, 0xa0u}};
const GUID NV_IID_ID3D11Fence = {
    0xaffde9d1u, 0x1df7u, 0x4bb7u, {0x8au, 0x34u, 0x0fu, 0x46u, 0x25u, 0x1du, 0xabu, 0x80u}};
const GUID NV_IID_ID3D11DeviceContext4 = {
    0x917600dau, 0xf58cu, 0x4c33u, {0x98u, 0xd8u, 0x3eu, 0x15u, 0xb3u, 0x90u, 0xfau, 0x24u}};

void nv_win_d3d_gen_acquire(NvWinD3dRingGen* gen) {
  if (gen != NULL) InterlockedIncrement(&gen->ref_count);
}

void nv_win_d3d_gen_release(NvWinD3dRingGen* gen) {
  if (gen == NULL) return;
  if (InterlockedDecrement(&gen->ref_count) == 0) {
    for (uint32_t i = 0u; i < NV_WIN_CAM_RING_SLOTS; ++i) {
      if (gen->slots[i].shared_handle != NULL) {
        CloseHandle(gen->slots[i].shared_handle);
        gen->slots[i].shared_handle = NULL;
      }
      NV_COM_SAFE_RELEASE(gen->slots[i].vp_out_view);
      NV_COM_SAFE_RELEASE(gen->slots[i].texture);
      free(gen->slots[i].lease.cpu_buf);
      gen->slots[i].lease.cpu_buf = NULL;
      gen->slots[i].lease.cpu_buf_cap = 0u;
    }
    NV_COM_SAFE_RELEASE(gen->staging_tex);
#if NV_WIN_CAM_HAS_D3D11_FENCE
    if (gen->fence_shared_handle != NULL) {
      CloseHandle(gen->fence_shared_handle);
      gen->fence_shared_handle = NULL;
    }
    NV_COM_SAFE_RELEASE(gen->fence);
    NV_COM_SAFE_RELEASE(gen->context4);
#endif
    NV_COM_SAFE_RELEASE(gen->context);
    NV_COM_SAFE_RELEASE(gen->device);
    DeleteCriticalSection(&gen->gpu_lock);
    free(gen);
  }
}

bool nv_win_d3d_copy_tex_into_buf(
    NvWinD3dRingGen* gen, ID3D11Texture2D* tex, uint32_t w, uint32_t h,
    uint8_t** io_buf, size_t* io_cap, uint32_t* out_stride) {
  if (gen == NULL || gen->device == NULL || gen->context == NULL || tex == NULL ||
      w == 0u || h == 0u || io_buf == NULL || io_cap == NULL || out_stride == NULL) {
    return false;
  }
  if (gen->staging_tex == NULL || gen->width != w || gen->height != h) {
    NV_COM_SAFE_RELEASE(gen->staging_tex);
    D3D11_TEXTURE2D_DESC stg;
    memset(&stg, 0, sizeof(stg));
    stg.Width = w;
    stg.Height = h;
    stg.MipLevels = 1u;
    stg.ArraySize = 1u;
    stg.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    stg.SampleDesc.Count = 1u;
    stg.Usage = D3D11_USAGE_STAGING;
    stg.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    if (FAILED(ID3D11Device_CreateTexture2D(gen->device, &stg, NULL, &gen->staging_tex)) ||
        gen->staging_tex == NULL) {
      return false;
    }
  }
  ID3D11Texture2D* staging = gen->staging_tex;
  ID3D11DeviceContext_CopyResource(gen->context, (ID3D11Resource*)staging, (ID3D11Resource*)tex);
  D3D11_MAPPED_SUBRESOURCE mapped;
  memset(&mapped, 0, sizeof(mapped));
  bool ok = false;
  if (SUCCEEDED(ID3D11DeviceContext_Map(
          gen->context, (ID3D11Resource*)staging, 0u, D3D11_MAP_READ, 0u, &mapped)) &&
      mapped.pData != NULL && mapped.RowPitch >= w * 4u) {
    const size_t row_bytes = (size_t)w * 4u;
    uint8_t* dst = nv_camera_win_ensure_scratch_buf(io_buf, io_cap, row_bytes * (size_t)h);
    if (dst != NULL) {
      const uint8_t* src = (const uint8_t*)mapped.pData;
      for (uint32_t y = 0u; y < h; ++y) {
        memcpy(dst + (size_t)y * row_bytes, src + (size_t)y * (size_t)mapped.RowPitch, row_bytes);
      }
      *out_stride = (uint32_t)row_bytes;
      ok = true;
    }
    ID3D11DeviceContext_Unmap(gen->context, (ID3D11Resource*)staging, 0u);
  }
  return ok;
}

static NvWinD3dRingGen* nv_win_d3d_gen_create(
    NvWinD3d11Ring* ring, uint32_t w, uint32_t h) {
  if (ring == NULL || ring->device == NULL || ring->context == NULL || w == 0u || h == 0u) {
    return NULL;
  }
  NvWinD3dRingGen* gen = (NvWinD3dRingGen*)calloc(1u, sizeof(NvWinD3dRingGen));
  if (gen == NULL) return NULL;
  gen->ref_count = 1;
  gen->gen_id = ++ring->next_gen_id;
  InitializeCriticalSection(&gen->gpu_lock);
  gen->device = ring->device;
  IUnknown_AddRef((IUnknown*)gen->device);
  gen->context = ring->context;
  IUnknown_AddRef((IUnknown*)gen->context);
#if NV_WIN_CAM_HAS_D3D11_FENCE
  if (ring->context4 != NULL) {
    gen->context4 = ring->context4;
    IUnknown_AddRef((IUnknown*)gen->context4);
  }
  ID3D11Device5* dev5 = NULL;
  if (gen->context4 != NULL &&
      SUCCEEDED(ID3D11Device_QueryInterface(gen->device, &NV_IID_ID3D11Device5, (void**)&dev5)) &&
      dev5 != NULL) {
    if (SUCCEEDED(ID3D11Device5_CreateFence(
            dev5, 0ULL, D3D11_FENCE_FLAG_SHARED, &NV_IID_ID3D11Fence, (void**)&gen->fence)) &&
        gen->fence != NULL) {
      if (FAILED(ID3D11Fence_CreateSharedHandle(
              gen->fence, NULL, GENERIC_ALL, NULL, &gen->fence_shared_handle))) {
        NV_COM_SAFE_RELEASE(gen->fence);
        gen->fence_shared_handle = NULL;
      }
    }
    IUnknown_Release((IUnknown*)dev5);
  }
#endif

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

  for (uint32_t i = 0u; i < NV_WIN_CAM_RING_SLOTS; ++i) {
    ID3D11Texture2D* tex = NULL;
    if (FAILED(ID3D11Device_CreateTexture2D(gen->device, &td, NULL, &tex)) || tex == NULL) {
      nv_win_d3d_gen_release(gen);
      return NULL;
    }
    IDXGIResource1* dxgi_res = NULL;
    HANDLE shared = NULL;
    if (SUCCEEDED(ID3D11Texture2D_QueryInterface(tex, &NV_IID_IDXGIResource1, (void**)&dxgi_res)) &&
        dxgi_res != NULL) {
      /* GENERIC_ALL is required for D3D12 `OpenSharedHandle` cross-API interop. */
      (void)IDXGIResource1_CreateSharedHandle(dxgi_res, NULL, GENERIC_ALL, NULL, &shared);
      IUnknown_Release((IUnknown*)dxgi_res);
    }
    if (shared == NULL) {
      IUnknown_Release((IUnknown*)tex);
      nv_win_d3d_gen_release(gen);
      return NULL;
    }
    gen->slots[i].texture = tex;
    gen->slots[i].shared_handle = shared;
    gen->slots[i].width = w;
    gen->slots[i].height = h;
    gen->slots[i].in_use = 0;
  }
  gen->width = w;
  gen->height = h;
  return gen;
}

bool nv_win_d3d_ring_ensure_gen_locked(NvWinD3d11Ring* ring, uint32_t w, uint32_t h) {
  if (ring->gen != NULL && ring->gen->width == w && ring->gen->height == h) return true;
  NvWinD3dRingGen* next = nv_win_d3d_gen_create(ring, w, h);
  if (next == NULL) return false;
  NvWinD3dRingGen* old = ring->gen;
  ring->gen = next;
  ring->next_slot = 0u;
  ring->has_latest = false;
  ring->vp_gen_id = 0u;
  NV_COM_SAFE_RELEASE(ring->vp);
  NV_COM_SAFE_RELEASE(ring->vp_enum);
  nv_win_d3d_gen_release(old);
  return true;
}

bool nv_win_d3d_ring_ensure_vp_locked(
    NvWinD3d11Ring* ring, uint32_t in_w, uint32_t in_h, DXGI_FORMAT in_fmt) {
  if (ring->video_device == NULL || ring->video_context == NULL || ring->gen == NULL) return false;
  NvWinD3dRingGen* gen = ring->gen;
  if (ring->vp != NULL && ring->vp_gen_id == gen->gen_id &&
      ring->input_width == in_w && ring->input_height == in_h && ring->input_format == in_fmt) {
    return true;
  }
  for (uint32_t i = 0u; i < NV_WIN_CAM_RING_SLOTS; ++i) {
    NV_COM_SAFE_RELEASE(gen->slots[i].vp_out_view);
  }
  NV_COM_SAFE_RELEASE(ring->vp);
  NV_COM_SAFE_RELEASE(ring->vp_enum);

  D3D11_VIDEO_PROCESSOR_CONTENT_DESC cd;
  memset(&cd, 0, sizeof(cd));
  cd.InputFrameFormat = D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
  cd.InputWidth = in_w;
  cd.InputHeight = in_h;
  cd.OutputWidth = gen->width;
  cd.OutputHeight = gen->height;
  cd.Usage = D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;

  if (FAILED(ID3D11VideoDevice_CreateVideoProcessorEnumerator(ring->video_device, &cd, &ring->vp_enum)) ||
      ring->vp_enum == NULL) {
    return false;
  }
  if (FAILED(ID3D11VideoDevice_CreateVideoProcessor(ring->video_device, ring->vp_enum, 0u, &ring->vp)) ||
      ring->vp == NULL) {
    NV_COM_SAFE_RELEASE(ring->vp_enum);
    return false;
  }

  ID3D11VideoContext_VideoProcessorSetOutputAlphaFillMode(
      ring->video_context, ring->vp, D3D11_VIDEO_PROCESSOR_ALPHA_FILL_MODE_OPAQUE, 0u);
  D3D11_VIDEO_PROCESSOR_COLOR_SPACE in_cs;
  memset(&in_cs, 0, sizeof(in_cs));
  in_cs.YCbCr_Matrix = 1u;
  in_cs.Nominal_Range = 1u;
  ID3D11VideoContext_VideoProcessorSetStreamColorSpace(ring->video_context, ring->vp, 0u, &in_cs);
  D3D11_VIDEO_PROCESSOR_COLOR_SPACE out_cs;
  memset(&out_cs, 0, sizeof(out_cs));
  out_cs.RGB_Range = 0u;
  ID3D11VideoContext_VideoProcessorSetOutputColorSpace(ring->video_context, ring->vp, &out_cs);

  if (in_fmt == DXGI_FORMAT_P010) {
    ID3D11VideoContext1* vc1 = NULL;
    if (SUCCEEDED(ID3D11VideoContext_QueryInterface(
            ring->video_context, &NV_IID_ID3D11VideoContext1, (void**)&vc1)) &&
        vc1 != NULL) {
      ID3D11VideoContext1_VideoProcessorSetStreamColorSpace1(
          vc1, ring->vp, 0u, DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020);
      ID3D11VideoContext1_VideoProcessorSetOutputColorSpace1(
          vc1, ring->vp, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
      IUnknown_Release((IUnknown*)vc1);
    }
  }

  for (uint32_t i = 0u; i < NV_WIN_CAM_RING_SLOTS; ++i) {
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC ovd;
    memset(&ovd, 0, sizeof(ovd));
    ovd.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
    ovd.Texture2D.MipSlice = 0u;
    if (FAILED(ID3D11VideoDevice_CreateVideoProcessorOutputView(
            ring->video_device, (ID3D11Resource*)gen->slots[i].texture,
            ring->vp_enum, &ovd, &gen->slots[i].vp_out_view))) {
      return false;
    }
  }
  ring->vp_gen_id = gen->gen_id;
  ring->input_width = in_w;
  ring->input_height = in_h;
  ring->input_format = in_fmt;
  return true;
}

void nv_win_d3d_present_to_hwnd_locked(
    NvWinD3d11Ring* ring, ID3D11Texture2D* src_tex, uint32_t w, uint32_t h) {
  if (ring->swap_hwnd == NULL || !IsWindow(ring->swap_hwnd) || src_tex == NULL) return;
  if (ring->swap_chain != NULL && (ring->swap_w != w || ring->swap_h != h)) {
    ID3D11DeviceContext_ClearState(ring->context);
    ID3D11DeviceContext_Flush(ring->context);
    if (SUCCEEDED(IDXGISwapChain1_ResizeBuffers(
            ring->swap_chain, 2u, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, 0u))) {
      ring->swap_w = w;
      ring->swap_h = h;
    } else {
      NV_COM_SAFE_RELEASE(ring->swap_chain);
      ring->swap_w = 0u;
      ring->swap_h = 0u;
    }
  }
  if (ring->swap_chain == NULL) {
    IDXGIDevice* dxgi_dev = NULL;
    IDXGIAdapter* adapter = NULL;
    IDXGIFactory2* factory = NULL;
    if (SUCCEEDED(ID3D11Device_QueryInterface(ring->device, &NV_IID_IDXGIDevice, (void**)&dxgi_dev)) &&
        dxgi_dev != NULL &&
        SUCCEEDED(IDXGIDevice_GetAdapter(dxgi_dev, &adapter)) && adapter != NULL &&
        SUCCEEDED(IDXGIAdapter_GetParent(adapter, &NV_IID_IDXGIFactory2, (void**)&factory)) &&
        factory != NULL) {
      DXGI_SWAP_CHAIN_DESC1 scd;
      memset(&scd, 0, sizeof(scd));
      scd.Width = w;
      scd.Height = h;
      scd.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
      scd.SampleDesc.Count = 1u;
      scd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
      scd.BufferCount = 2u;
      scd.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
      if (SUCCEEDED(IDXGIFactory2_CreateSwapChainForHwnd(
              factory, (IUnknown*)ring->device, ring->swap_hwnd, &scd, NULL, NULL,
              &ring->swap_chain))) {
        (void)IDXGIFactory2_MakeWindowAssociation(
            factory, ring->swap_hwnd, DXGI_MWA_NO_WINDOW_CHANGES);
        ring->swap_w = w;
        ring->swap_h = h;
      }
    }
    NV_COM_SAFE_RELEASE(factory);
    NV_COM_SAFE_RELEASE(adapter);
    NV_COM_SAFE_RELEASE(dxgi_dev);
  }
  if (ring->swap_chain != NULL) {
    ID3D11Texture2D* back_buf = NULL;
    if (SUCCEEDED(IDXGISwapChain1_GetBuffer(
            ring->swap_chain, 0u, &NV_IID_ID3D11Texture2D, (void**)&back_buf)) &&
        back_buf != NULL) {
      ID3D11DeviceContext_CopyResource(
          ring->context, (ID3D11Resource*)back_buf, (ID3D11Resource*)src_tex);
      IUnknown_Release((IUnknown*)back_buf);
      (void)IDXGISwapChain1_Present(ring->swap_chain, 0u, 0u);
    }
  }
}

void nv_win_cam_d3d_ring_set_preview_hwnd(NvWinD3d11Ring* ring, HWND hwnd) {
  if (ring == NULL || !ring->lock_init) return;
  EnterCriticalSection(&ring->lock);
  if (ring->swap_hwnd != hwnd) {
    ring->swap_hwnd = hwnd;
    NV_COM_SAFE_RELEASE(ring->swap_chain);
    ring->swap_w = 0u;
    ring->swap_h = 0u;
  }
  LeaveCriticalSection(&ring->lock);
}

void nv_win_cam_d3d_ring_destroy(NvWinD3d11Ring* ring) {
  if (ring == NULL) return;
  if (ring->lock_init) EnterCriticalSection(&ring->lock);
  ring->active = false;
  ring->has_latest = false;
  ring->swap_hwnd = NULL;
  NV_COM_SAFE_RELEASE(ring->swap_chain);
  NvWinD3dRingGen* old_gen = ring->gen;
  ring->gen = NULL;
  NV_COM_SAFE_RELEASE(ring->vp);
  NV_COM_SAFE_RELEASE(ring->vp_enum);
  NV_COM_SAFE_RELEASE(ring->video_context);
  NV_COM_SAFE_RELEASE(ring->video_device);
  NV_COM_SAFE_RELEASE(ring->dxgi_mgr);
#if NV_WIN_CAM_HAS_D3D11_FENCE
  NV_COM_SAFE_RELEASE(ring->context4);
#endif
  NV_COM_SAFE_RELEASE(ring->context);
  NV_COM_SAFE_RELEASE(ring->device);
  free(ring->flip_scratch);
  ring->flip_scratch = NULL;
  ring->flip_scratch_cap = 0u;
  if (ring->lock_init) LeaveCriticalSection(&ring->lock);
  nv_win_d3d_gen_release(old_gen);
}

bool nv_win_cam_d3d_ring_init(NvWinD3d11Ring* ring, uint32_t w, uint32_t h) {
  if (ring == NULL) return false;
  if (!ring->lock_init) {
    InitializeCriticalSection(&ring->lock);
    ring->lock_init = true;
  }
  const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
  const UINT hw_flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
  HRESULT hr = D3D11CreateDevice(
      NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, hw_flags, levels, 2u, D3D11_SDK_VERSION,
      &ring->device, NULL, &ring->context);
  if (FAILED(hr)) {
    hr = D3D11CreateDevice(
        NULL, D3D_DRIVER_TYPE_WARP, NULL, D3D11_CREATE_DEVICE_BGRA_SUPPORT, levels, 2u,
        D3D11_SDK_VERSION, &ring->device, NULL, &ring->context);
  }
  if (FAILED(hr) || ring->device == NULL || ring->context == NULL) {
    nv_win_cam_d3d_ring_destroy(ring);
    return false;
  }

  ID3D10Multithread* mt = NULL;
  if (SUCCEEDED(ID3D11Device_QueryInterface(ring->device, &NV_IID_ID3D10Multithread, (void**)&mt)) &&
      mt != NULL) {
    (void)ID3D10Multithread_SetMultithreadProtected(mt, TRUE);
    IUnknown_Release((IUnknown*)mt);
  }

  (void)ID3D11Device_QueryInterface(
      ring->device, &NV_IID_ID3D11VideoDevice, (void**)&ring->video_device);
  (void)ID3D11DeviceContext_QueryInterface(
      ring->context, &NV_IID_ID3D11VideoContext, (void**)&ring->video_context);
#if NV_WIN_CAM_HAS_D3D11_FENCE
  (void)ID3D11DeviceContext_QueryInterface(
      ring->context, &NV_IID_ID3D11DeviceContext4, (void**)&ring->context4);
#endif

  if (SUCCEEDED(MFCreateDXGIDeviceManager(&ring->dxgi_reset_token, &ring->dxgi_mgr)) &&
      ring->dxgi_mgr != NULL) {
    (void)IMFDXGIDeviceManager_ResetDevice(
        ring->dxgi_mgr, (IUnknown*)ring->device, ring->dxgi_reset_token);
  }

  EnterCriticalSection(&ring->lock);
  const bool ok = nv_win_d3d_ring_ensure_gen_locked(ring, w > 0u ? w : 1280u, h > 0u ? h : 720u);
  ring->active = ok;
  LeaveCriticalSection(&ring->lock);
  if (!ok) nv_win_cam_d3d_ring_destroy(ring);
  return ok;
}

bool nv_win_cam_d3d_ring_resize(NvWinD3d11Ring* ring, uint32_t w, uint32_t h) {
  if (ring == NULL || !ring->lock_init || w == 0u || h == 0u) return false;
  EnterCriticalSection(&ring->lock);
  const bool ok = ring->active && nv_win_d3d_ring_ensure_gen_locked(ring, w, h);
  LeaveCriticalSection(&ring->lock);
  return ok;
}

#endif /* _WIN32 */
