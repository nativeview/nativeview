#include <nv/splash/SplashHybridSpec.generated.hpp>
#include <nv/splash/linux/host.hpp>
#include <nv/splash/windows/host.hpp>

#include <cassert>
#include <cmath>

namespace {

constexpr float kEps = 1e-4f;

bool approx_eq(float a, float b) {
  return std::fabs(a - b) <= kEps;
}

void exercise_host_via_vtable(nv::hybrid::HybridSplashHost& host) {
  nv::hybrid::SplashHostRegistration reg(host);
  const NvModSplashHostOps* ops = reg.ops();
  assert(ops != nullptr);
  assert(ops->interface_id == NV_MOD_SPLASH_SERVICE_ID);
  assert(ops->schema_hash == NV_MOD_SPLASH_SCHEMA_HASH);

  const NvSurfaceToken surface{1u, 1u};

  NvHybridSplashState st = 0u;
  assert(ops->state(ops->host_ctx, surface, &st) == NV_MOD_OK);
  assert(st == NV_HYBRID_SPLASH_STATE_VISIBLE);

  assert(ops->prevent_auto_hide(ops->host_ctx, surface) == NV_MOD_OK);

  NvHybridSplashMetrics m{};
  assert(ops->metrics(ops->host_ctx, surface, &m) == NV_MOD_OK);
  assert(m.visible == true);
  assert(m.has_icon_rect == true);
  assert(approx_eq(m.viewport_width, 1024.0f));
  assert(approx_eq(m.icon_width, 120.0f));

  // Invalid exit returns NV_MOD_INVALID_ARG via DirectError thunk translation.
  NvHybridSplashExit bad_exit{};
  bad_exit.kind = NV_HYBRID_SPLASH_EXIT_KIND_INSTANT;
  bad_exit.duration_ms = 50u;
  bad_exit.scale_x1000 = 1000u;
  assert(ops->hide(ops->host_ctx, surface, bad_exit) == NV_MOD_INVALID_ARG);

  // Instant exit transitions Visible -> Hidden immediately.
  NvHybridSplashExit instant{};
  instant.kind = NV_HYBRID_SPLASH_EXIT_KIND_INSTANT;
  instant.duration_ms = 0u;
  instant.scale_x1000 = 1000u;
  assert(ops->hide(ops->host_ctx, surface, instant) == NV_MOD_OK);

  assert(ops->state(ops->host_ctx, surface, &st) == NV_MOD_OK);
  assert(st == NV_HYBRID_SPLASH_STATE_HIDDEN);

  assert(ops->metrics(ops->host_ctx, surface, &m) == NV_MOD_OK);
  assert(m.visible == false);
}

}  // namespace

int main() {
  {
    nv::splash::linux_host::LinuxSplashHost linux_host;
    assert(nv_splash_linux_set_viewport(linux_host.raw(), 1024.0f, 768.0f) == NV_SPLASH_OK);
    assert(nv_splash_linux_set_icon_rect(linux_host.raw(), 1u, 452.0f, 324.0f, 120.0f, 120.0f) ==
           NV_SPLASH_OK);
    exercise_host_via_vtable(linux_host);
  }
  {
    nv::splash::windows::WindowsSplashHost win_host;
    assert(nv_splash_win_set_viewport(win_host.raw(), 1024.0f, 768.0f) == NV_SPLASH_OK);
    assert(nv_splash_win_set_icon_rect(win_host.raw(), 1u, 452.0f, 324.0f, 120.0f, 120.0f) ==
           NV_SPLASH_OK);
    exercise_host_via_vtable(win_host);
  }
  return 0;
}
