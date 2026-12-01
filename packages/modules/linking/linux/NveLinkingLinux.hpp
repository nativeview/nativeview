// Linux Direct-FFI Linking host leaf backed by canonical C11 `nve_linking_linux_core.{h,c}`
// (GIO `GAppInfo` or safe `xdg-open` fallback; zero GTK/Qt UI dependency).
#pragma once

#include <nve/linking/incoming_urls.hpp>

#include <string_view>

namespace nve::linking_linux {

class LinuxLinkingHost final : public nve::linking_cxx::LinkingHostBase {
 public:
  LinuxLinkingHost() = default;
  ~LinuxLinkingHost() override = default;

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;
};

}  // namespace nve::linking_linux
