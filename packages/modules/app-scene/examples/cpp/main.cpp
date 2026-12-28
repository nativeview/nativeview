// Compiled C++20 quickstart example for AppSceneClient.

#include <nv/app_scene/AppSceneHybridSpec.generated.hpp>
#include <nv/host/service_transport.hpp>

#include <cassert>
#include <cstdio>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

using nv::hybrid::AppPresence;
using nv::hybrid::AppSceneCapabilities;
using nv::hybrid::AppSceneClient;
using nv::hybrid::AppSceneProvider;
using nv::hybrid::DismissPolicy;
using nv::hybrid::DisplayInfo;
using nv::hybrid::FlyoutAnchorKind;
using nv::hybrid::FlyoutChrome;
using nv::hybrid::FlyoutEdge;
using nv::hybrid::FlyoutReanchorSpec;
using nv::hybrid::FlyoutSizing;
using nv::hybrid::SceneState;
using nv::hybrid::ScreenRect;
using nv::hybrid::SurfaceMaterial;
using nv::hybrid::SurfaceOpenSpec;
using nv::hybrid::SurfaceRole;

class DemoAppSceneProvider final : public AppSceneProvider {
 public:
  uint32_t next_id = 1u;
  std::map<uint32_t, SurfaceOpenSpec> surfaces;

  AppSceneCapabilities capabilities(NvSurfaceToken) override {
    AppSceneCapabilities c{};
    c.supportsMultiSurface = true;
    return c;
  }
  void setAppPresence(NvSurfaceToken, AppPresence) override {}
  void setAppBadge(NvSurfaceToken, const std::optional<std::string>&) override {}
  void setAppProgress(NvSurfaceToken, const nv::hybrid::AppProgress&) override {}
  void requestAppQuit(NvSurfaceToken) override {}
  uint32_t openSurface(NvSurfaceToken, const SurfaceOpenSpec& spec) override {
    const uint32_t id = next_id++;
    surfaces[id] = spec;
    return id;
  }
  std::optional<uint32_t> toggleSurface(NvSurfaceToken surf, const SurfaceOpenSpec& spec) override {
    return openSurface(surf, spec);
  }
  void closeSurface(NvSurfaceToken, uint32_t sid, bool) override { surfaces.erase(sid); }
  void focusSurface(NvSurfaceToken, uint32_t) override {}
  void setSurfaceTitle(NvSurfaceToken, uint32_t sid, std::string_view title) override {
    surfaces[sid].title = std::string(title);
  }
  void setSurfaceBounds(NvSurfaceToken, uint32_t, const ScreenRect&) override {}
  void setSurfaceState(NvSurfaceToken, uint32_t, SceneState) override {}
  void reanchorFlyout(NvSurfaceToken, const FlyoutReanchorSpec&) override {}
  void respondCloseRequest(NvSurfaceToken, uint32_t, bool) override {}
  std::vector<DisplayInfo> listDisplays(NvSurfaceToken) override { return {}; }
};

}  // namespace

int main() {
  auto provider = std::make_shared<DemoAppSceneProvider>();
  AppSceneClient::register_provider(provider);

  // #region quickstart
  AppSceneClient scene;

  auto caps = scene.capabilities();
  if (!caps || !caps->supportsMultiSurface) return 1;

  SurfaceOpenSpec spec{};
  spec.surfaceKey = "settings";
  spec.singleton = true;
  spec.role = SurfaceRole::Secondary;
  spec.title = "Settings";
  spec.initialBounds = ScreenRect{120.0f, 80.0f, 640.0f, 480.0f};
  spec.flags = 0x3u;
  spec.anchorKind = FlyoutAnchorKind::None;
  spec.preferredEdge = FlyoutEdge::Auto;
  spec.chrome = FlyoutChrome::FloatingPanel;
  spec.sizing = FlyoutSizing::Fixed;
  spec.dismiss = DismissPolicy::Manual;
  spec.material = SurfaceMaterial::Opaque;

  auto sid = scene.open_surface(spec);
  if (!sid) return 1;
  (void)scene.set_surface_title(*sid, "Preferences");
  (void)scene.close_surface(*sid, true);
  // #endregion quickstart

  assert(provider->surfaces.empty());
  nv::host::ServiceRegistry::clear();
  std::printf("C++ AppSceneClient example passed: sid=%u\n", *sid);
  return 0;
}
