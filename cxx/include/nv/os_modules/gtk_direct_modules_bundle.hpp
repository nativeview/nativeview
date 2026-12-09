// Shared OS-unified Direct-FFI module bundle for GTK4 hosts (macOS Apple leaves, Linux/GTK4
// leaves) — zero `hosts/gtk-shell` coupling.
#pragma once

#if defined(__APPLE__)
#include <nv/clipboard/apple/host.h>
#include <nv/filesystem/apple/host.h>
#include <nv/haptics/apple/host.h>
#include <nv/linking/apple/host.h>
#include <nv/secure_store/apple/host.h>
#include <nv/system_env/apple/host.h>
#include <optional>
#include <string>
#include <utility>
#else
#include <nv/clipboard/gtk/host.hpp>
#include <nv/filesystem/gtk/host.hpp>
#include <nv/system_env/gtk/host.hpp>
#include <nv/linking/linux/host.hpp>
#include <nv/secure_store/linux/host.hpp>
#include <nv/haptics/unsupported_haptics_host.hpp>
#endif

#include <nv/app_scene/gtk/host.hpp>
#include <nv/desktop_menu/gtk/host.hpp>
#include <nv_host_modules.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

#include <memory>

namespace nv::os_modules {

/// Owns the 8 GTK4 Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
class GtkDirectModulesBundle {
 public:
#if defined(__APPLE__)
  using ClipboardHost = nv::clipboard::apple::AppleClipboardHost;
  using FilesystemHost = nv::filesystem::apple::AppleFilesystemHost;
  using SecureStoreHost = nv::secure_store::apple::AppleSecureStoreHost;
  using LinkingHost = nv::linking::apple::AppleLinkingHost;
  using SystemEnvHost = nv::system_env::apple::AppleSystemEnvHost;
  using HapticsHost = nv::haptics::apple::AppleHapticsHost;

  explicit GtkDirectModulesBundle(std::optional<std::string> pasteboard_name = std::nullopt)
      : dispatch_gate_(std::make_shared<UiDispatchGate>()),
        clipboard_(std::move(pasteboard_name)),
        desktop_menu_(NvDirectEventSink{nullptr, nullptr}, nullptr, dispatch_gate_),
        app_scene_(NvDirectEventSink{nullptr, nullptr}, nullptr, dispatch_gate_) {}
#else
  using ClipboardHost = nv::clipboard_gtk::GtkClipboardHost;
  using FilesystemHost = nv::filesystem_gtk::GtkFilesystemHost;
  using SecureStoreHost = nv::secure_store_linux::LinuxSecureStoreHost;
  using LinkingHost = nv::linking_linux::LinuxLinkingHost;
  using SystemEnvHost = nv::system_env_gtk::GtkSystemEnvHost;
  using HapticsHost = nv::haptics::UnsupportedHapticsHost;

  GtkDirectModulesBundle()
      : dispatch_gate_(std::make_shared<UiDispatchGate>()),
        clipboard_(nullptr, dispatch_gate_),
        filesystem_(nullptr, dispatch_gate_),
        system_env_(dispatch_gate_),
        desktop_menu_(NvDirectEventSink{nullptr, nullptr}, nullptr, dispatch_gate_),
        app_scene_(NvDirectEventSink{nullptr, nullptr}, nullptr, dispatch_gate_) {}
#endif

  ~GtkDirectModulesBundle() noexcept { unregister_all(); }
  GtkDirectModulesBundle(const GtkDirectModulesBundle&) = delete;
  GtkDirectModulesBundle& operator=(const GtkDirectModulesBundle&) = delete;

  bool register_all(const NvRuntimeApi* api, NvDirectRegisterWireBridgeFn wire_reg = nullptr) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    dispatch_gate_->reopen();
    const NvDirectEventSink sink{nullptr, api->direct_event_emit};
    linking_.set_event_sink(sink);
    system_env_.start_watching(sink);
    desktop_menu_.set_event_sink(sink);
    app_scene_.set_event_sink(sink);
    optional_modules_.set_event_sink(sink);
    const bool ok = register_direct_module_regs(
        api, wire_reg, clipboard_reg_, filesystem_reg_, secure_store_reg_, linking_reg_,
        system_env_reg_, haptics_reg_, desktop_menu_reg_, app_scene_reg_, optional_modules_);
    if (!ok) {
      unregister_all();
      return false;
    }
    optional_modules_.activate_sinks(sink);
    return true;
  }

  void unregister_all() noexcept {
    dispatch_gate_->close();
    system_env_.stop_watching();
    linking_.set_event_sink({nullptr, nullptr});
    desktop_menu_.set_event_sink({nullptr, nullptr});
    app_scene_.set_event_sink({nullptr, nullptr});
    optional_modules_.set_event_sink({nullptr, nullptr});
    unregister_direct_module_regs(
        optional_modules_, app_scene_reg_, desktop_menu_reg_, haptics_reg_, system_env_reg_,
        linking_reg_, secure_store_reg_, filesystem_reg_, clipboard_reg_);
  }

  void set_application(GtkApplication* app) noexcept {
    desktop_menu_.set_application(app);
    app_scene_.set_application(app);
  }

#if defined(__APPLE__)
  void set_parent_window(GtkWindow*) noexcept {}
#else
  void set_parent_window(GtkWindow* window) noexcept { filesystem_.set_parent_window(window); }
#endif

  void handle_gapplication_open(GFile** files, gint n_files) noexcept {
    if (files == nullptr) return;
    for (gint i = 0; i < n_files; ++i) {
      if (char* uri = files[i] != nullptr ? g_file_get_uri(files[i]) : nullptr) {
        (void)linking_.deliver_incoming_url(uri);
        g_free(uri);
      }
    }
  }

  [[nodiscard]] ClipboardHost& clipboard() noexcept { return clipboard_; }
  [[nodiscard]] FilesystemHost& filesystem() noexcept { return filesystem_; }
  [[nodiscard]] SecureStoreHost& secure_store() noexcept { return secure_store_; }
  [[nodiscard]] LinkingHost& linking() noexcept { return linking_; }
  [[nodiscard]] SystemEnvHost& system_env() noexcept { return system_env_; }
  [[nodiscard]] HapticsHost& haptics() noexcept { return haptics_; }
  [[nodiscard]] desktop_menu::GtkDesktopMenuHost& desktop_menu() noexcept { return desktop_menu_; }
  [[nodiscard]] app_scene::GtkAppSceneHost& app_scene() noexcept { return app_scene_; }
  [[nodiscard]] nv::host_modules::OptionalDirectModules& optional_modules() noexcept {
    return optional_modules_;
  }
  [[nodiscard]] std::shared_ptr<UiDispatchGate> dispatch_gate() const noexcept {
    return dispatch_gate_;
  }

 private:
  std::shared_ptr<UiDispatchGate> dispatch_gate_;
  ClipboardHost clipboard_;
  FilesystemHost filesystem_;
  SecureStoreHost secure_store_;
  LinkingHost linking_;
  SystemEnvHost system_env_;
  HapticsHost haptics_;
  desktop_menu::GtkDesktopMenuHost desktop_menu_;
  app_scene::GtkAppSceneHost app_scene_;
  hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_};
  hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_};
  hybrid::LinkingHostRegistration linking_reg_{linking_};
  hybrid::SystemEnvHostRegistration system_env_reg_{system_env_};
  hybrid::HapticsHostRegistration haptics_reg_{haptics_};
  hybrid::DesktopMenuHostRegistration desktop_menu_reg_{desktop_menu_};
  hybrid::AppSceneHostRegistration app_scene_reg_{app_scene_};
  nv::host_modules::OptionalDirectModules optional_modules_{};
};

}  // namespace nv::os_modules
