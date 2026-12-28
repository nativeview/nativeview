#include <nv/permissions/provider.hpp>
#if defined(_WIN32)
#include <windows.h>
#include <shellapi.h>
#if __has_include(<winrt/Windows.Security.Authorization.AppCapabilityAccess.h>)
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Security.Authorization.AppCapabilityAccess.h>
#include <winrt/Windows.UI.Notifications.h>
#include <map>
#define NV_HAS_CAPABILITIES 1
#endif

namespace nv::permissions {
using hybrid::Permission;
using hybrid::PermissionState;

#if NV_HAS_CAPABILITIES
using namespace winrt::Windows::Security::Authorization::AppCapabilityAccess;
static PermissionState translate(AppCapabilityAccessStatus status) {
  switch (status) {
    case AppCapabilityAccessStatus::Allowed: return PermissionState::Granted;
    case AppCapabilityAccessStatus::DeniedByUser: return PermissionState::PermanentlyDenied;
    case AppCapabilityAccessStatus::UserPromptRequired: return PermissionState::NotDetermined;
    default: return PermissionState::Restricted;
  }
}
static const wchar_t* name(Permission key) {
  switch (key) {
    case Permission::Camera: return L"webcam";
    case Permission::Microphone: return L"microphone";
    case Permission::Location: return L"location";
    case Permission::Photos: return L"picturesLibrary";
    case Permission::Bluetooth: return L"bluetooth";
    case Permission::Calendars: return L"appointments";
    case Permission::PhotosAdd: return L"picturesLibrary";
    case Permission::LocationAlways: return L"location";
    case Permission::Contacts: return L"contacts";
    default: return L"";
  }
}
#endif

class WindowsPermissions final : public hybrid::PermissionsProvider {
  NvDirectEventSink sink_;
#if NV_HAS_CAPABILITIES
  using Op = winrt::Windows::Foundation::IAsyncOperation<AppCapabilityAccessStatus>;
  struct Requests {
    std::mutex mutex;
    std::map<Permission, std::map<uint64_t, Answer>> groups;
  };
  std::shared_ptr<Requests> pending_ = std::make_shared<Requests>();
  std::map<Permission, AppCapability> capabilities_;
  std::map<Permission, AppCapability::AccessChanged_revoker> observers_;
  std::mutex mutex_;

  AppCapability capability(Permission key) {
    std::lock_guard lock(mutex_);
    if (auto existing = capabilities_.find(key); existing != capabilities_.end()) return existing->second;
    auto cap = AppCapability::Create(name(key));
    capabilities_.emplace(key, cap);
    if (sink_.emit_fn && !observers_.contains(key)) {
      observers_.emplace(key, cap.AccessChanged(winrt::auto_revoke, [key, sink = sink_](auto const& source, auto const&) {
        hybrid::PermissionsHostRegistration::pushChanged(sink, {}, key, translate(source.CheckAccess()));
      }));
    }
    return cap;
  }
#endif

 public:
  explicit WindowsPermissions(NvDirectEventSink sink) : sink_(sink) {}
  ~WindowsPermissions() override {
#if NV_HAS_CAPABILITIES
    std::lock_guard lock(pending_->mutex);
    pending_->groups.clear();
#endif
  }
  void check(NvSurfaceToken, uint64_t, Permission key, Answer done) override {
    auto state = PermissionState::Unsupported;
#if NV_HAS_CAPABILITIES
    try {
      if (key == Permission::Notifications) {
        using namespace winrt::Windows::UI::Notifications;
        const auto setting = ToastNotificationManager::CreateToastNotifier().Setting();
        state = setting == NotificationSetting::Enabled ? PermissionState::Granted : PermissionState::Restricted;
      } else state = translate(capability(key).CheckAccess());
    } catch (const winrt::hresult_error&) { state = PermissionState::Unsupported; }
#else
    (void)key;
    (void)sink_;
#endif
    done(NV_MOD_OK, state);
  }

  void request(NvSurfaceToken surface, uint64_t id, Permission key, Answer done) override {
#if NV_HAS_CAPABILITIES
    if (key != Permission::Notifications) {
      auto complete = [pending = pending_, key](PermissionState state) {
        std::unique_lock lock(pending->mutex);
        auto group = pending->groups.extract(key);
        lock.unlock();
        if (group) for (auto& pair : group.mapped()) pair.second(NV_MOD_OK, state);
      };
      {
        std::lock_guard lock(pending_->mutex);
        const auto start = !pending_->groups.contains(key);
        pending_->groups[key].emplace(id, std::move(done));
        if (!start) return;
      }
      try {
        capability(key).RequestAccessAsync().Completed([complete](Op const& op, auto status) {
          complete(status == winrt::Windows::Foundation::AsyncStatus::Completed
              ? translate(op.GetResults()) : PermissionState::Unsupported);
        });
      } catch (const winrt::hresult_error&) { complete(PermissionState::Unsupported); }
      return;
    }
#endif
    check(surface, id, key, std::move(done));
  }

  void cancel(NvSurfaceToken, uint64_t id) override {
#if NV_HAS_CAPABILITIES
    std::lock_guard lock(pending_->mutex);
    for (auto& entry : pending_->groups) entry.second.erase(id);
#else
    (void)id;
#endif
  }

  void openAppSettings(NvSurfaceToken, uint64_t, Settings done) override {
    const auto result = ShellExecuteW(nullptr, L"open", L"ms-settings:privacy", nullptr, nullptr, SW_SHOWNORMAL);
    done(NV_MOD_OK, reinterpret_cast<INT_PTR>(result) > 32);
  }
};

std::unique_ptr<hybrid::PermissionsProvider> make_windows_host(NvDirectEventSink sink) {
  return std::make_unique<WindowsPermissions>(sink);
}
}  // namespace nv::permissions
#endif
