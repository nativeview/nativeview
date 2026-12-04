// Linux Direct-FFI SystemEnv host leaf backed by canonical C11 `nv_system_env_linux_core.{h,c}`
// (`org.freedesktop.portal.Settings` D-Bus + text scale + POSIX/GLib locale; zero GTK/Qt deps).
#pragma once

#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>

#include <memory>

namespace nv::system_env_linux {

class LinuxSystemEnvHost final : public nv::hybrid::HybridSystemEnvHost {
 public:
  LinuxSystemEnvHost();
  ~LinuxSystemEnvHost() override;

  LinuxSystemEnvHost(const LinuxSystemEnvHost&) = delete;
  LinuxSystemEnvHost& operator=(const LinuxSystemEnvHost&) = delete;

  void start_watching(
      NvDirectEventSink sink,
      NvSurfaceToken target = NvSurfaceToken{0u, 0u},
      bool emit_initial = true);
  void stop_watching() noexcept;

  void set_scale_factor(double scale_factor);
  void notify_theme_changed(bool force = false);
  void notify_locale_changed(bool force = false);

  nv::hybrid::RawThemeSnapshot getTheme(NvSurfaceToken surface) override;
  nv::hybrid::LocaleSnapshot getLocale(NvSurfaceToken surface) override;

 private:
  struct State;
  std::shared_ptr<State> state_;
};

}  // namespace nv::system_env_linux
