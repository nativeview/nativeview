#import <nv/apple/surface.h>

#if defined(NV_APPLE_RUNTIME_DLSYM) && !TARGET_OS_WATCH
#include <atomic>
#include <dlfcn.h>

static std::atomic<const NvRuntimeApi *> g_runtime_api_override{nullptr};

extern "C" void nv_apple_set_runtime_api_override(const NvRuntimeApi *api) {
  g_runtime_api_override.store(api, std::memory_order_release);
}

extern "C" __attribute__((weak)) const NvRuntimeApi *nv_runtime_get_interface(uint32_t abi_version) {
  if (const NvRuntimeApi *override_api = g_runtime_api_override.load(std::memory_order_acquire)) {
    return abi_version == NV_RUNTIME_ABI_VERSION ? override_api : nullptr;
  }
  using Fn = const NvRuntimeApi *(*)(uint32_t);
  static Fn fn = reinterpret_cast<Fn>(dlsym(RTLD_NEXT, "nv_runtime_get_interface"));
  return fn ? fn(abi_version) : nullptr;
}

extern "C" __attribute__((weak)) uint8_t nv_box_shape_resolve(
    const uint8_t *shape_bytes, uint32_t shape_len, float x, float y, float width, float height,
    float inset_px, uint8_t *out_verbs, uint32_t verb_cap, float *out_coords, uint32_t coord_cap,
    uint32_t *out_verb_count, uint32_t *out_coord_count) {
  using Fn = decltype(&nv_box_shape_resolve);
  static Fn fn = reinterpret_cast<Fn>(dlsym(RTLD_NEXT, "nv_box_shape_resolve"));
  return fn ? fn(shape_bytes, shape_len, x, y, width, height, inset_px, out_verbs, verb_cap,
                 out_coords, coord_cap, out_verb_count, out_coord_count)
            : 0u;
}

extern "C" __attribute__((weak)) uint8_t nv_box_shape_contains_point(
    const uint8_t *shape_bytes, uint32_t shape_len, float px, float py, float width, float height) {
  using Fn = decltype(&nv_box_shape_contains_point);
  static Fn fn = reinterpret_cast<Fn>(dlsym(RTLD_NEXT, "nv_box_shape_contains_point"));
  return fn ? fn(shape_bytes, shape_len, px, py, width, height) : 0u;
}

extern "C" __attribute__((weak)) uint8_t nv_box_shape_offsets_exactly(
    const uint8_t *shape_bytes, uint32_t shape_len) {
  using Fn = decltype(&nv_box_shape_offsets_exactly);
  static Fn fn = reinterpret_cast<Fn>(dlsym(RTLD_NEXT, "nv_box_shape_offsets_exactly"));
  return fn ? fn(shape_bytes, shape_len) : 0u;
}

extern "C" __attribute__((weak)) uint8_t nv_box_shape_rect_radii(
    const uint8_t *shape_bytes, uint32_t shape_len, float width, float height, float *out_radii) {
  using Fn = decltype(&nv_box_shape_rect_radii);
  static Fn fn = reinterpret_cast<Fn>(dlsym(RTLD_NEXT, "nv_box_shape_rect_radii"));
  return fn ? fn(shape_bytes, shape_len, width, height, out_radii) : 0u;
}
#endif
