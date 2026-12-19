// Verifies `nv::hybrid::MotionClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_motion` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/motion/MotionHybridSpec.generated.hpp>

#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

bool near(float a, float b, float eps = 1e-3f) { return std::fabs(a - b) < eps; }

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  auto src = std::filesystem::path(__FILE__).parent_path();
  for (int i = 0; i < 6 && !src.empty(); ++i) {
    if (std::filesystem::is_regular_file(src / "Cargo.lock", ec)) return src;
    src = src.parent_path();
  }
  return {};
}

std::string dylib_name(const char* stem) {
#if defined(_WIN32)
  return std::string(stem) + ".dll";
#elif defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

std::string resolve_lib(const char* env_var, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') {
    return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_MOTION_DYLIB", "nativeview_motion");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: build `cargo xtask module build motion` to run live C++ MotionClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  auto get_iface = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_motion)");
  auto unreg_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_motion_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, dlerror());
  auto get_iface = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, dlerror());
  auto unreg_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_motion_unregister_runtime"));
#endif
  require(get_iface != nullptr, "resolve nv_runtime_get_interface");
  const NvRuntimeApi* api = get_iface(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION)");

  {
    auto session = nv::host::RuntimeSession::create(
        api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
    require(session.has_value(), "RuntimeSession::create");
    auto transport = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
    nv::hybrid::MotionClient client(transport);
    require(client.clear().has_value(), "clear()");

    // 1. Spring physics & clock
    auto spring = client.spring_from_duration_bounce(0.5f, 0.25f);
    require(spring.has_value() && spring->stiffness > 0.0f, "spring_from_duration_bounce");

    require(client.animate_spring("x", *spring, 0.0f, 100.0f, 0.0f).has_value(), "animate_spring");
    require(client.has_active().value_or(false), "has_active true");
    auto tick1 = client.tick(0.1f);
    require(tick1.has_value() && tick1->active && tick1->samples.size() == 1, "tick 0.1s");
    require(tick1->samples[0].value > 0.0f && tick1->samples[0].velocity > 0.0f, "spring advancing");

    auto tick_end = client.tick(5.0f);
    require(tick_end.has_value() && !tick_end->active && tick_end->completed.size() == 1 &&
            tick_end->completed[0] == "x", "spring settled");
    auto val_x = client.value("x");
    require(val_x.has_value() && val_x->has_value() && near(**val_x, 100.0f), "value == 100");

    // 2. EXT-5 EasingCurve + Keyframes + Stagger + Timeline
    auto eased = client.eval_easing(
        nv::hybrid::EasingCurve{nv::hybrid::EasingCurve::CubicBezier{0.42f, 0.0f, 0.58f, 1.0f}}, 0.5f);
    require(eased.has_value() && near(*eased, 0.5f), "cubic-bezier ease-in-out midpoint");

    auto delays = client.compute_stagger(5u, 40u, 0u, nv::hybrid::StaggerFrom{nv::hybrid::StaggerFrom::Center{}});
    require(delays.has_value() && delays->size() == 5 &&
            (*delays)[0] == 80u && (*delays)[2] == 0u && (*delays)[4] == 80u, "centered stagger");

    std::vector<nv::hybrid::TimelineStepInput> steps{
        {"alpha", 0u, 200u, 0.0f, 1.0f, nv::hybrid::EasingCurve{nv::hybrid::EasingCurve::Linear{}}},
    };
    auto tl = client.evaluate_timeline(steps, 100.0f);
    require(tl.has_value() && tl->size() == 1 && near((*tl)[0].value, 0.5f), "timeline at 100ms");

    // 3. Decay + RubberBand + Drag solver
    nv::hybrid::DecaySpec decay{0.998f, 0.5f, 20000.0f};
    auto proj = client.decay_projected_distance(decay, 1000.0f);
    require(proj.has_value() && *proj > 400.0f, "decay projected distance");

    nv::hybrid::RubberBandSpec rb{0.55f, 200.0f};
    auto vis = client.eval_rubber_band(rb, 100.0f, 400.0f);
    require(vis.has_value() && *vis > 0.0f && *vis < 100.0f, "rubber band forward");
    auto inv = client.eval_rubber_band_inverse(rb, *vis, 400.0f);
    require(inv.has_value() && near(*inv, 100.0f, 1e-2f), "rubber band inverse");

    nv::hybrid::DragConfig dcfg{
        nv::hybrid::DragAxis::X,
        nv::hybrid::DragBounds{0.0f, 300.0f, 0.0f, 0.0f},
        rb,
        400.0f,
        decay,
        *spring,
        {0.0f, 150.0f, 300.0f},
        {},
    };
    require(client.drag_configure(dcfg, 0.0f, 0.0f).has_value(), "drag_configure");
    require(client.drag_begin().has_value(), "drag_begin");
    auto upd = client.drag_update(120.0f, 0.0f);
    require(upd.has_value() && near(upd->x, 120.0f) && upd->dragging, "drag_update");
    auto rel = client.drag_release(600.0f, 0.0f);
    require(rel.has_value() && !rel->dragging && rel->settling && near(rel->targetX, 300.0f), "drag snaps to 300");

    require(client.clear().has_value(), "final clear()");
  }

  if (unreg_fn != nullptr) unreg_fn();
  std::cout << "C++ MotionClient live libnv_runtime test passed!\n";
  return 0;
}
