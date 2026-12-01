// Linux Direct-FFI SystemEnv host leaf backed by canonical C11 `nve_system_env_linux_core.{h,c}`
// (`org.freedesktop.portal.Settings` D-Bus + text scale + POSIX/GLib locale; zero GTK/Qt deps).
#pragma once

#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <memory>

namespace nve::system_env_linux {

class LinuxSystemEnvHost final : public nve::hybrid::HybridSystemEnvHost {
 public:
  LinuxSystemEnvHost();
  ~LinuxSystemEnvHost() override;

  LinuxSystemEnvHost(const LinuxSystemEnvHost&) = delete;
  LinuxSystemEnvHost& operator=(const LinuxSystemEnvHost&) = delete;

  void start_watching(
      NveDirectEventSink sink,
      NveSurfaceToken target = NveSurfaceToken{0u, 0u},
      bool emit_initial = true);
  void stop_watching() noexcept;

  void set_scale_factor(double scale_factor);
  void notify_theme_changed(bool force = false);
  void notify_locale_changed(bool force = false);

  nve::hybrid::RawThemeSnapshot getTheme(NveSurfaceToken surface) override;
  nve::hybrid::LocaleSnapshot getLocale(NveSurfaceToken surface) override;

 private:
  struct State;
  std::shared_ptr<State> state_;
};

}  // namespace nve::system_env_linux
