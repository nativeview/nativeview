// Fixture app dylibs for the macOS shell tests (one variant per compile definition).
#include <nv/generated/nv_abi.generated.h>

#include <cstdint>

#if defined(NV_FIXTURE_NO_ENTRY)

extern "C" int nv_fixture_dummy_symbol(void) { return 42; }

#elif defined(NV_FIXTURE_NO_SURFACE)

extern "C" const void *nv_get_interface(uint32_t) { return nullptr; }

#elif defined(NV_FIXTURE_STATEFUL)

#include <nv/apple/demo_app.hpp>

extern "C" const void *nv_get_interface(uint32_t id) { return nv::apple::DemoApp::get_interface(id); }

#elif defined(NV_FIXTURE_CREATE_FAIL)

namespace {
NvAppHandle fail_create(uint32_t) { return nullptr; }
void fail_destroy(NvAppHandle) {}
NvBufferSlice fail_render(NvAppHandle, uint64_t) { return NvBufferSlice{nullptr, 0u}; }
uint32_t fail_dispatch(NvAppHandle, NvEventBatch) { return 0u; }
}  // namespace

extern "C" const void *nv_get_interface(uint32_t id) {
  static const NvSurfaceApi kSurface{&fail_create, &fail_destroy, &fail_render, &fail_dispatch, nullptr, nullptr};
  return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
}

#else
#error "define one NV_FIXTURE_* variant"
#endif