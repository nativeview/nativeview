// Host-side unit tests for `UiKitAppSceneHost` (`NveAppSceneUiKit.mm`), exercising
// ingress validation against single-source `APP_SCENE_SURFACE_POLICY`, honest capabilities,
// hibernated singleton re-presentation, outside-dismiss handling, reanchor checks, and
// host-scoped teardown UAF safety.

#include "NveAppSceneUiKit.h"
#include "nve_app_scene_uikit_core.h"

#include <nve/app_scene/app_scene_policy.h>

#include <cassert>
#include <cstdio>
#include <cstring>
#include <limits>
#include <unordered_map>
#include <vector>

struct NveAppSceneUiKitHost {
  bool destroyed{false};
  struct ActivePresentation {
    nve_app_scene_uikit_dismiss_cb cb{nullptr};
    void* ctx{nullptr};
  };
  std::unordered_map<uint32_t, ActivePresentation> active;
};

namespace {

struct FakeCoreState {
  int popover_presents{0};
  int sheet_presents{0};
  int reanchors{0};
  int dismisses{0};
  int destroys{0};
  std::string last_badge;
  bool badge_cleared{false};
  std::vector<NveAppSceneUiKitHost*> hosts;
};

FakeCoreState g_fake;

}  // namespace

extern "C" {

NveAppSceneUiKitHost* nve_app_scene_uikit_host_create(void) {
  auto* h = new NveAppSceneUiKitHost();
  g_fake.hosts.push_back(h);
  return h;
}

void nve_app_scene_uikit_host_destroy(NveAppSceneUiKitHost* host) {
  if (host == nullptr) return;
  host->destroyed = true;
  for (auto& kv : host->active) {
    kv.second.cb = nullptr;
    kv.second.ctx = nullptr;
  }
  host->active.clear();
  g_fake.destroys += 1;
}

void nve_app_scene_uikit_capabilities(NveAppSceneUiKitCapabilities* out_caps) {
  memset(out_caps, 0, sizeof(*out_caps));
  out_caps->supports_multi_surface = true;
  out_caps->supports_anchored_flyout = true;
  out_caps->supports_sheet = true;
  out_caps->supports_pip = false;
  out_caps->supports_backdrop_material = true;
  out_caps->supports_app_badge = true;
}

int32_t nve_app_scene_uikit_set_badge(const char* label_utf8, size_t label_len) {
  if (label_utf8 == nullptr || label_len == 0u) {
    g_fake.last_badge.clear();
    g_fake.badge_cleared = true;
  } else {
    g_fake.last_badge.assign(label_utf8, label_len);
    g_fake.badge_cleared = false;
  }
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_list_displays(
    NveAppSceneUiKitDisplayInfo* out_buf, size_t cap, size_t* out_count) {
  if (cap > 0u && out_buf != nullptr) {
    memset(&out_buf[0], 0, sizeof(out_buf[0]));
    out_buf[0].display_id = 1u;
    out_buf[0].bounds_width = 1194.0f;
    out_buf[0].bounds_height = 834.0f;
    out_buf[0].work_y = 24.0f;
    out_buf[0].work_width = 1194.0f;
    out_buf[0].work_height = 810.0f;
    out_buf[0].scale_factor = 2.0f;
    out_buf[0].is_primary = true;
    *out_count = 1u;
  } else {
    *out_count = 0u;
  }
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_request_secondary_scene(
    const char* /*key*/, size_t /*len*/, uint32_t /*sid*/) {
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_present_popover(
    NveAppSceneUiKitHost* host, uint32_t surface_id, NveAppSceneUiKitRect /*anchor*/,
    float /*w*/, float /*h*/, uint8_t /*edge*/, bool /*transient*/,
    nve_app_scene_uikit_dismiss_cb on_dismiss, void* dismiss_ctx) {
  g_fake.popover_presents += 1;
  host->active[surface_id] = {on_dismiss, dismiss_ctx};
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_reanchor_popover(
    NveAppSceneUiKitHost* host, uint32_t surface_id, NveAppSceneUiKitRect /*anchor*/,
    uint8_t /*edge*/) {
  if (host->active.find(surface_id) == host->active.end()) return NVE_APP_SCENE_UIKIT_NOT_FOUND;
  g_fake.reanchors += 1;
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_present_sheet(
    NveAppSceneUiKitHost* host, uint32_t surface_id, const char* /*title*/, size_t /*len*/,
    float /*w*/, float /*h*/, bool /*transient*/,
    nve_app_scene_uikit_dismiss_cb on_dismiss, void* dismiss_ctx) {
  g_fake.sheet_presents += 1;
  host->active[surface_id] = {on_dismiss, dismiss_ctx};
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_dismiss_presented(NveAppSceneUiKitHost* host, uint32_t surface_id) {
  g_fake.dismisses += 1;
  host->active.erase(surface_id);
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_focus_surface(uint32_t /*surface_id*/) {
  return NVE_APP_SCENE_UIKIT_OK;
}

}  // extern "C"

int main() {
  using namespace nve::app_scene::apple;
  using namespace nve::hybrid;
  const NveSurfaceToken tok{1u, 1u};

  {
    UiKitAppSceneHost host;
    const auto caps = host.capabilities(tok);
    assert(caps.supportsMultiSurface);
    assert(caps.supportsAnchoredFlyout);
    assert(caps.supportsSheet);
    assert(!caps.supportsPip);  // B4: honest false until PiP is implemented

    // Policy-driven ingress validation (B1 + M4).
    bool caught = false;
    try {
      SurfaceOpenSpec bad{};
      bad.surfaceKey = std::string(NVE_MAX_SURFACE_KEY_BYTES + 1u, 'a');
      bad.initialBounds = ScreenRect{0.0f, 0.0f, 300.0f, 200.0f};
      host.openSurface(tok, bad);
    } catch (const nve::host::DirectError& e) {
      caught = (e.code() == NVE_MOD_INVALID_ARG);
    }
    assert(caught);

    caught = false;
    try {
      SurfaceOpenSpec bad{};
      bad.surfaceKey = "ok";
      bad.flags = 0x1000u;  // unknown WindowFlags bit
      bad.initialBounds = ScreenRect{0.0f, 0.0f, 300.0f, 200.0f};
      host.openSurface(tok, bad);
    } catch (const nve::host::DirectError& e) {
      caught = (e.code() == NVE_MOD_INVALID_ARG);
    }
    assert(caught);

    // Open primary + hibernating singleton flyout, dismiss outside, and wake (B7).
    SurfaceOpenSpec primary{};
    primary.surfaceKey = "main";
    primary.role = SurfaceRole::Primary;
    primary.initialBounds = ScreenRect{0.0f, 0.0f, 800.0f, 600.0f};
    const uint32_t pid = host.openSurface(tok, primary);
    assert(pid == 1u);

    SurfaceOpenSpec flyout{};
    flyout.surfaceKey = "inspector";
    flyout.role = SurfaceRole::AnchoredFlyout;
    flyout.singleton = true;
    flyout.hibernateOnDismiss = true;
    flyout.dismiss = DismissPolicy::Transient;
    flyout.anchorKind = FlyoutAnchorKind::SurfaceRect;
    flyout.parentSurfaceId = pid;
    flyout.anchorRect = ScreenRect{10.0f, 20.0f, 40.0f, 24.0f};
    flyout.initialBounds = ScreenRect{0.0f, 0.0f, 320.0f, 240.0f};
    const uint32_t fid = host.openSurface(tok, flyout);
    assert(g_fake.popover_presents == 1);

    // Reanchor validates role & updates anchor (M4).
    FlyoutReanchorSpec reanchor{};
    reanchor.surfaceId = fid;
    reanchor.anchorKind = FlyoutAnchorKind::ScreenRect;
    reanchor.anchorRect = ScreenRect{50.0f, 60.0f, 40.0f, 24.0f};
    reanchor.preferredEdge = FlyoutEdge::Bottom;
    host.reanchorFlyout(tok, reanchor);
    assert(g_fake.reanchors == 1);

    // Simulate native outside dismissal -> must hibernate (not delete), and reopen re-presents (B7).
    NveAppSceneUiKitHost* core = g_fake.hosts.back();
    auto cb = core->active[fid].cb;
    void* ctx = core->active[fid].ctx;
    core->active.erase(fid);
    cb(ctx, fid);

    const uint32_t reopened = host.openSurface(tok, flyout);
    assert(reopened == fid);
    assert(g_fake.popover_presents == 2);

    // setSurfaceState Hibernated -> Normal re-presents (B7).
    host.setSurfaceState(tok, fid, SceneState::Hibernated);
    host.setSurfaceState(tok, fid, SceneState::Normal);
    assert(g_fake.popover_presents == 3);

    // setSurfaceTitle validates NUL bytes (M4).
    caught = false;
    try {
      host.setSurfaceTitle(tok, fid, std::string_view("a\0b", 3u));
    } catch (const nve::host::DirectError& e) {
      caught = (e.code() == NVE_MOD_INVALID_ARG);
    }
    assert(caught);
  }
  // Host destructor must destroy core host and detach all callbacks (B2).
  assert(g_fake.destroys == 1);
  assert(g_fake.hosts.back()->destroyed);
  assert(g_fake.hosts.back()->active.empty());

  for (auto* h : g_fake.hosts) delete h;
  std::puts("uikit_host_test: ALL PASSED");
  return 0;
}
