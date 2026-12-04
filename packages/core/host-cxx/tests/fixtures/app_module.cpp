// App `cdylib` fixtures for `HostSession` / runtime `load_app_module` tests (built by
// `NvHostFixtures.cmake`):
//   NV_FIXTURE_COUNTER          exports the built-in counter demo (`nv::host::demo::CounterApp`)
//   NV_FIXTURE_COUNTER_DOUBLE   the "rebuilt" counter: same state format, but every event batch is
//                                applied twice (a press counts 2), so a hot reload that copies it
//                                over the counter's path proves the NEW code runs
//   NV_FIXTURE_PARTIAL_SURFACE  exports `NV_IFACE_SURFACE` with a NULL `dispatch_events` slot
//   NV_FIXTURE_NO_SURFACE       exports `nv_get_interface` without `NV_IFACE_SURFACE`
//   NV_FIXTURE_NO_ENTRY         exports no `nv_get_interface` at all
#include "nv/host/demo_counter_app.hpp"

using nv::host::demo::CounterApp;

#if defined(NV_FIXTURE_COUNTER)
extern "C" NV_API const void* nv_get_interface(uint32_t interface_id) {
  return CounterApp::get_interface(interface_id);
}
#elif defined(NV_FIXTURE_COUNTER_DOUBLE) || defined(NV_FIXTURE_PARTIAL_SURFACE)
namespace {
const NvSurfaceApi& counter_surface() {
  return *static_cast<const NvSurfaceApi*>(CounterApp::get_interface(NV_IFACE_SURFACE));
}
#if defined(NV_FIXTURE_COUNTER_DOUBLE)
uint32_t dispatch_twice(NvAppHandle h, NvEventBatch batch) {
  const uint32_t first = counter_surface().dispatch_events(h, batch);
  return counter_surface().dispatch_events(h, batch) | first;
}
constexpr decltype(NvSurfaceApi::dispatch_events) kDispatch = &dispatch_twice;
#else
constexpr decltype(NvSurfaceApi::dispatch_events) kDispatch = nullptr;  // the runtime must refuse it
#endif
}  // namespace

extern "C" NV_API const void* nv_get_interface(uint32_t interface_id) {
  if (interface_id != NV_IFACE_SURFACE) return CounterApp::get_interface(interface_id);
  static const NvSurfaceApi kSurface = [] {
    NvSurfaceApi s = counter_surface();
    s.dispatch_events = kDispatch;
    return s;
  }();
  return &kSurface;
}
#elif defined(NV_FIXTURE_NO_SURFACE)
extern "C" NV_API const void* nv_get_interface(uint32_t) { return nullptr; }
#elif defined(NV_FIXTURE_NO_ENTRY)
extern "C" NV_API int nv_fixture_without_entry(void) { return 42; }
#else
#error "define one NV_FIXTURE_* variant"
#endif
