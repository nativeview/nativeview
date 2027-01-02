#include <nv/biometrics/provider.hpp>
#include <nv/host/cancel_tracker.hpp>
#if defined(_WIN32)
#include <windows.h>
#if __has_include(<winrt/Windows.Security.Credentials.UI.h>) && __has_include(<UserConsentVerifierInterop.h>)
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Security.Credentials.UI.h>
#include <UserConsentVerifierInterop.h>
#define NV_HAS_HELLO 1
#endif

namespace nv::biometrics {
using hybrid::Authenticator;
using hybrid::Availability;
#if NV_HAS_HELLO
using namespace winrt::Windows::Security::Credentials::UI;
using Operation = winrt::Windows::Foundation::IAsyncOperation<UserConsentVerificationResult>;

class Hello final : public LocalProvider {
  std::shared_ptr<host::CancelTracker> probes_ = std::make_shared<host::CancelTracker>();
  struct Active {
    std::mutex mutex;
    Operation operation{nullptr};
    uint64_t id = 0;
  };
  std::shared_ptr<Active> state_ = std::make_shared<Active>();


  void stop(std::optional<uint64_t> id, bool suppress) {
    Operation op{nullptr};
    {
      std::lock_guard lock(state_->mutex);
      if (id && *id != state_->id) return;
      op = state_->operation;
      if (suppress) state_->operation = nullptr;
    }
    if (op) op.Cancel();
  }

 public:
  ~Hello() override { probes_->mark_destroyed(); try { stop({}, true); } catch (const winrt::hresult_error&) {} }

  void probe(NvSurfaceToken, uint64_t id, Authenticator kind, Done<Availability> done) override {
    if (kind != Authenticator::DeviceCredential && kind != Authenticator::Face && kind != Authenticator::Fingerprint) { done(NV_MOD_OK, Availability::Unavailable); return; }
    auto flag = probes_->register_or_suppress(id);
    if (!flag) return;
    try {
      UserConsentVerifier::CheckAvailabilityAsync().Completed([kind, id, flag, probes = probes_, done](auto const& op, auto status) {
        auto result = Availability::Unavailable;
        if (status == winrt::Windows::Foundation::AsyncStatus::Completed) {
          switch (op.GetResults()) {
            case UserConsentVerifierAvailability::Available: result = Availability::Available; break;
            case UserConsentVerifierAvailability::NotConfiguredForUser: result = Availability::NotEnrolled; break;
            case UserConsentVerifierAvailability::DisabledByPolicy: result = Availability::Restricted; break;
            default: break;
          }
        }
        if (result == Availability::Available && kind != Authenticator::DeviceCredential)
          result = Availability::UnknownEnrollment;
        if (!probes->finish_and_check_suppressed(id, flag)) done(NV_MOD_OK, result);
      });
    } catch (const winrt::hresult_error&) {
      if (!probes_->finish_and_check_suppressed(id, flag)) done(NV_MOD_UNSUPPORTED, Availability::Unavailable);
    }
  }

  void authenticate(NvSurfaceToken, uint64_t id, std::string_view reason, bool allowDeviceCredential, Done<bool> done) override {
    // Windows Hello may offer a PIN. Never downgrade a biometrics-only request.
    if (!allowDeviceCredential) { done(NV_MOD_UNSUPPORTED, false); return; }
    try {
      std::unique_lock lock(state_->mutex);
      HWND window = GetForegroundWindow();
      DWORD owner = 0;
      if (window) GetWindowThreadProcessId(window, &owner);
      if (owner != GetCurrentProcessId()) window = nullptr;
      if (state_->operation || reason.find_first_not_of(" \t\r\n") == std::string_view::npos || !window) {
        lock.unlock();
        done(NV_MOD_INVALID_ARG, false);
        return;
      }
      auto factory = winrt::get_activation_factory<UserConsentVerifier, IUserConsentVerifierInterop>();
      Operation op{nullptr};
      const auto message = winrt::to_hstring(reason);
      winrt::check_hresult(factory->RequestVerificationForWindowAsync(window,
          reinterpret_cast<HSTRING>(winrt::get_abi(message)), winrt::guid_of<Operation>(), winrt::put_abi(op)));
      state_->operation = op;
      state_->id = id;
      lock.unlock();
      op.Completed([state = state_, done](auto const& task, auto status) {
        {
          std::lock_guard guard(state->mutex);
          if (state->operation != task) return;
          state->operation = nullptr;
        }
        using winrt::Windows::Foundation::AsyncStatus;
        if (status == AsyncStatus::Canceled) { done(NV_MOD_CANCELLED, false); return; }
        if (status != AsyncStatus::Completed) { done(NV_MOD_IO_ERROR, false); return; }
        const auto result = task.GetResults();
        switch (result) {
          case UserConsentVerificationResult::Canceled: done(NV_MOD_CANCELLED, false); break;
          case UserConsentVerificationResult::DeviceNotPresent: done(NV_MOD_UNSUPPORTED, false); break;
          case UserConsentVerificationResult::NotConfiguredForUser: done(NV_MOD_NOT_FOUND, false); break;
          case UserConsentVerificationResult::DisabledByPolicy: done(NV_MOD_PERMISSION_DENIED, false); break;
          case UserConsentVerificationResult::RetriesExhausted: done(NV_MOD_PERMISSION_DENIED, false); break;
          default: done(NV_MOD_OK, result == UserConsentVerificationResult::Verified);
        }
      });
    } catch (const winrt::hresult_error&) { done(NV_MOD_UNSUPPORTED, false); }
  }
  void cancel(NvSurfaceToken, uint64_t id) override { probes_->cancel(id); stop(id, true); }
  void abort(NvSurfaceToken) override { stop({}, false); }
};
#endif

std::unique_ptr<hybrid::BiometricsProvider> make_windows_host(NvDirectEventSink) {
#if NV_HAS_HELLO
  return std::make_unique<Hello>();
#else
  return std::make_unique<BiometricsUnavailable>();
#endif
}
}  // namespace nv::biometrics
#endif
