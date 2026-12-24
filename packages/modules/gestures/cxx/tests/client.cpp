// Verifies `nv::hybrid::GesturesClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_gestures`, exercising EXT-4
// `GestureArenaHandle` RAII and EXT-5 `GestureSpecNode`/`GestureOutcome`/`FrameDemand` variants.

#include <nv/gestures/GesturesHybridSpec.generated.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <variant>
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

nv::hybrid::PointerFilter default_filter() {
  return nv::hybrid::PointerFilter{7u, 1u, 1u, 10u};
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_GESTURES_DYLIB", "nativeview_gestures");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build gestures` to execute live C++ GesturesClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_h = LoadLibraryA(rt_path.c_str());
  require(rt_h != nullptr, "LoadLibrary(nv_runtime) failed");
  HMODULE mod_h = LoadLibraryA(mod_path.c_str());
  require(mod_h != nullptr, "LoadLibrary(nativeview_gestures) failed");
  auto get_iface = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_h, "nv_runtime_get_interface"));
  auto unregister_mod = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_h, "nv_mod_gestures_unregister_runtime"));
#else
  void* rt_h = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_h != nullptr, "dlopen(nv_runtime) failed");
  void* mod_h = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_h != nullptr, "dlopen(nativeview_gestures) failed");
  auto get_iface = reinterpret_cast<GetIfaceFn>(dlsym(rt_h, "nv_runtime_get_interface"));
  auto unregister_mod = reinterpret_cast<UnregisterFn>(dlsym(mod_h, "nv_mod_gestures_unregister_runtime"));
#endif
  require(get_iface != nullptr, "nv_runtime_get_interface missing");
  const NvRuntimeApi* api = get_iface(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "NvRuntimeApi unavailable");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 800.0f, 600.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create failed");
  auto transport = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::GesturesClient client(transport);

  {
    auto arena = client.create_arena(800.0f, 600.0f);
    require(arena.has_value(), "create_arena failed");
    require(client.live_arena_count().value() == 1u, "live_arena_count == 1");
    require(client.is_idle(*arena).value(), "fresh arena is idle");
    require(std::holds_alternative<nv::hybrid::FrameDemand::Idle>(client.demand(*arena, 0u).value().value),
            "fresh arena demand is Idle");

    // 1. Exclusive double-tap vs single-tap composition
    nv::hybrid::GestureSpecNode double_tap{nv::hybrid::GestureSpecNode::Tap{
        nv::hybrid::TapConfig{2u, 0u, 250u, 0.0f, 0.0f, default_filter()}, 10u, {}}};
    nv::hybrid::GestureSpecNode single_tap{nv::hybrid::GestureSpecNode::Tap{
        nv::hybrid::TapConfig{1u, 0u, 0u, 0.0f, 0.0f, default_filter()}, 11u, {}}};
    nv::hybrid::GestureSpecNode taps_group{nv::hybrid::GestureSpecNode::Group{
        nv::hybrid::Composition::Exclusive, {double_tap, single_tap}, 0u, {}}};

    auto target = client.add_target(*arena, std::nullopt, nv::hybrid::TreePriority::Default, taps_group);
    require(target.has_value(), "add_target failed");

    bool saw_double_tap = false;
    const std::pair<nv::hybrid::PointerPhase, uint64_t> seq[] = {
        {nv::hybrid::PointerPhase::Down, 10'000u},
        {nv::hybrid::PointerPhase::Up, 40'000u},
        {nv::hybrid::PointerPhase::Down, 100'000u},
        {nv::hybrid::PointerPhase::Up, 130'000u},
    };
    for (auto [phase, ts] : seq) {
      nv::hybrid::PointerInput sample{
          nv::hybrid::PointerKind::Touch, 1u, phase, 0u,
          phase == nv::hybrid::PointerPhase::Down ? 1u : 0u,
          120.0f, 120.0f, true, 0u, ts, *target, false,
      };
      auto step = client.on_pointer(*arena, sample);
      require(step.has_value(), "on_pointer failed");
      for (const auto& ev : step->outcomes) {
        if (const auto* tap = std::get_if<nv::hybrid::GestureOutcome::Tap>(&ev.value)) {
          if (tap->target == *target && tap->slot == 0u &&
              tap->phase == nv::hybrid::GesturePhase::End && tap->tapCount == 2u) {
            saw_double_tap = true;
          }
        }
      }
    }
    require(saw_double_tap, "expected double-tap End outcome");

    // 2. Long press via deadline tick
    nv::hybrid::GestureSpecNode lp{nv::hybrid::GestureSpecNode::LongPress{
        nv::hybrid::LongPressConfig{400u, 10.0f, default_filter()}, 20u, {}}};
    auto lp_target = client.add_target(*arena, std::nullopt, nv::hybrid::TreePriority::Default, lp);
    require(lp_target.has_value(), "add_target(LongPress) failed");

    auto down = client.on_pointer(*arena, nv::hybrid::PointerInput{
        nv::hybrid::PointerKind::Touch, 2u, nv::hybrid::PointerPhase::Down, 0u, 1u,
        200.0f, 200.0f, true, 0u, 1'000'000u, *lp_target, false,
    });
    require(down.has_value() && !std::holds_alternative<nv::hybrid::FrameDemand::Idle>(down->nextDemand.value),
            "long press schedules deadline");
    require(client.tick(*arena, 1000u).has_value(), "anchor tick failed");
    auto fired = client.tick(*arena, 1450u);
    require(fired.has_value(), "fire tick failed");
    bool saw_lp = false;
    for (const auto& ev : fired->outcomes) {
      if (const auto* lpe = std::get_if<nv::hybrid::GestureOutcome::LongPress>(&ev.value)) {
        if (lpe->target == *lp_target && lpe->phase == nv::hybrid::GesturePhase::Active) saw_lp = true;
      }
    }
    require(saw_lp, "expected LongPress Active on tick");
  }

  // RAII handle destruction drops live_arena_count back to 0.
  require(client.live_arena_count().value() == 0u, "live_arena_count == 0 after RAII close");
  if (unregister_mod != nullptr) unregister_mod();
  std::cout << "C++ GesturesClient live test passed.\n";
  return 0;
}
