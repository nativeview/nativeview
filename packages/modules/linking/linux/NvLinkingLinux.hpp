// Linux Direct-FFI Linking host leaf backed by canonical C11 `nv_linking_linux_core.{h,c}`
// (GIO `GAppInfo` or safe `xdg-open` fallback; zero GTK/Qt UI dependency).
#pragma once

#include <nv/linking/incoming_urls.hpp>

#include <string_view>

namespace nv::linking_linux {

class LinuxLinkingHost final : public nv::linking_cxx::LinkingHostBase {
 public:
  LinuxLinkingHost() = default;
  ~LinuxLinkingHost() override = default;

  void openUrl(NvSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NvSurfaceToken surface, std::string_view url) override;
};

}  // namespace nv::linking_linux
