// Thin `#ifdef _WIN32` C++/WinRT MSIX `IWidgetProvider` / `IWidgetProvider2` +
// `Windows::Web::Http::HttpClient` wrapper binding Windows 11 Widgets Board directly to
// `nve::widgets_windows::WidgetProviderCore`.
//
// Strictly isolated under `#ifdef _WIN32` (and WinRT header availability) so macOS/Linux hosts
// compile and verify 100% of `WidgetProviderCore` with zero Windows App SDK dependency.
#pragma once

#include <memory>
#include <string>
#include <utility>

#include <nve/widgets/windows/widget_provider_core.hpp>

#if defined(_WIN32) && defined(__has_include)
#if __has_include(<winrt/Microsoft.Windows.Widgets.Providers.h>) && \
    __has_include(<winrt/Windows.Web.Http.h>) && \
    __has_include(<winrt/Windows.Storage.Streams.h>)
#define NVE_WIDGETS_WINRT_PROVIDER_AVAILABLE 1

#include <winrt/Microsoft.Windows.Widgets.Providers.h>
#include <winrt/Microsoft.Windows.Widgets.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Storage.Streams.h>
#include <winrt/Windows.System.h>
#include <winrt/Windows.Web.Http.Headers.h>
#include <winrt/Windows.Web.Http.h>

namespace nve::widgets_windows {

/// Converts Windows App SDK `WidgetSize` 1:1 onto portable `WindowsWidgetSize`.
[[nodiscard]] inline WindowsWidgetSize from_winrt_widget_size(
    winrt::Microsoft::Windows::Widgets::WidgetSize size) noexcept {
  using winrt::Microsoft::Windows::Widgets::WidgetSize;
  switch (size) {
    case WidgetSize::Small: return WindowsWidgetSize::Small;
    case WidgetSize::Large: return WindowsWidgetSize::Large;
    case WidgetSize::Medium:
    default: return WindowsWidgetSize::Medium;
  }
}

/// Builds an `UpdateWidgetFn` backed by `WidgetManager::GetDefault().UpdateWidget(...)`.
[[nodiscard]] inline UpdateWidgetFn make_winrt_update_widget_fn() {
  return [](const WidgetUpdatePayload& payload) -> bool {
    try {
      using winrt::Microsoft::Windows::Widgets::Providers::WidgetManager;
      using winrt::Microsoft::Windows::Widgets::Providers::WidgetUpdateRequestOptions;
      WidgetUpdateRequestOptions opts(winrt::to_hstring(payload.widget_id));
      opts.Template(winrt::to_hstring(payload.template_json));
      opts.Data(winrt::to_hstring(payload.data_json));
      opts.CustomState(winrt::to_hstring(payload.custom_state));
      WidgetManager::GetDefault().UpdateWidget(opts);
      return true;
    } catch (...) {
      return false;
    }
  };
}

/// Builds an `OpenAppRouteFn` launching a registered app URI scheme via `Launcher::LaunchUriAsync`.
[[nodiscard]] inline OpenAppRouteFn make_winrt_open_app_route_fn(std::string uri_scheme) {
  return [scheme = std::move(uri_scheme)](std::string_view route) {
    try {
      using winrt::Windows::Foundation::Uri;
      using winrt::Windows::System::Launcher;
      std::string target;
      if (route.find("://") != std::string_view::npos) {
        target.assign(route);
      } else {
        target = scheme;
        if (!target.empty() && target.find("://") == std::string::npos) target.append("://");
        if (!route.empty() && route.front() == '/' && !target.empty() && target.back() == '/') {
          route.remove_prefix(1u);
        }
        target.append(route);
      }
      if (!target.empty()) {
        (void)Launcher::LaunchUriAsync(Uri(winrt::to_hstring(target)));
      }
    } catch (...) {
    }
  };
}

/// Builds an `HttpRunnerFn` backed by a single reused `Windows::Web::Http::HttpClient` with a
/// bounded 10 s timeout (`wait_for` + `Cancel()` -> `HttpCompletionErrorKind::Timeout`).
[[nodiscard]] inline HttpRunnerFn make_winrt_http_runner(std::string api_base_url,
                                                         std::string bearer_token = {},
                                                         std::chrono::seconds timeout = std::chrono::seconds(10)) {
  auto shared_client = std::make_shared<winrt::Windows::Web::Http::HttpClient>();
  return [base = std::move(api_base_url), token = std::move(bearer_token), timeout,
          client = std::move(shared_client)](const WidgetHttpRequest& req) -> WidgetHttpResponse {
    WidgetHttpResponse out{};
    try {
      using winrt::Windows::Foundation::AsyncStatus;
      using winrt::Windows::Foundation::Uri;
      using winrt::Windows::Storage::Streams::DataReader;
      using winrt::Windows::Storage::Streams::DataWriter;
      using winrt::Windows::Web::Http::HttpBufferContent;
      using winrt::Windows::Web::Http::HttpMethod;
      using winrt::Windows::Web::Http::HttpRequestMessage;
      using winrt::Windows::Web::Http::Headers::HttpCredentialsHeaderValue;
      using winrt::Windows::Web::Http::Headers::HttpMediaTypeHeaderValue;

      std::string full_url = req.path;
      if (!req.path.starts_with("https://") && !req.path.starts_with("http://")) {
        full_url = base;
        if (!full_url.empty() && full_url.back() == '/' && !req.path.empty() && req.path.front() == '/') {
          full_url.pop_back();
        }
        full_url.append(req.path);
      }

      HttpRequestMessage msg(HttpMethod(winrt::to_hstring(req.method)), Uri(winrt::to_hstring(full_url)));
      if (!token.empty()) {
        msg.Headers().Authorization(HttpCredentialsHeaderValue(L"Bearer", winrt::to_hstring(token)));
      }
      if (!req.body.empty()) {
        DataWriter writer;
        writer.WriteBytes(winrt::array_view<const uint8_t>(req.body.data(), req.body.data() + req.body.size()));
        HttpBufferContent content(writer.DetachBuffer());
        if (!req.content_type.empty()) {
          content.Headers().ContentType(HttpMediaTypeHeaderValue(winrt::to_hstring(req.content_type)));
        }
        msg.Content(content);
      }

      auto send_op = client->SendRequestAsync(msg);
      if (send_op.wait_for(timeout) != AsyncStatus::Completed) {
        send_op.Cancel();
        out.err_kind = HttpCompletionErrorKind::Timeout;
        return out;
      }
      const auto resp = send_op.GetResults();
      out.http_status = static_cast<uint16_t>(resp.StatusCode());
      out.err_kind = HttpCompletionErrorKind::None;
      if (const auto content = resp.Content(); content != nullptr) {
        auto read_op = content.ReadAsBufferAsync();
        if (read_op.wait_for(timeout) != AsyncStatus::Completed) {
          read_op.Cancel();
          out.err_kind = HttpCompletionErrorKind::Timeout;
          return out;
        }
        const auto buf = read_op.GetResults();
        if (buf.Length() > 0u) {
          out.body.resize(buf.Length());
          DataReader reader = DataReader::FromBuffer(buf);
          reader.ReadBytes(winrt::array_view<uint8_t>(out.body.data(), out.body.data() + out.body.size()));
        }
      }
    } catch (const winrt::hresult_canceled&) {
      out.err_kind = HttpCompletionErrorKind::Cancelled;
    } catch (const winrt::hresult_access_denied&) {
      out.err_kind = HttpCompletionErrorKind::Auth;
    } catch (const winrt::hresult_error& e) {
      // `ERROR_TIMEOUT` (0x800705B4) / `WININET_E_TIMEOUT` (0x80072EE2).
      const uint32_t code = static_cast<uint32_t>(e.code().value);
      if (code == 0x800705B4u || code == 0x80072EE2u) {
        out.err_kind = HttpCompletionErrorKind::Timeout;
      } else {
        out.err_kind = HttpCompletionErrorKind::Network;
      }
    } catch (...) {
      out.err_kind = HttpCompletionErrorKind::Other;
    }
    return out;
  };
}

/// Converts a WinRT `WidgetContext` into a portable `WidgetContextSnapshot`.
[[nodiscard]] inline WidgetContextSnapshot snapshot_from_winrt_context(
    winrt::Microsoft::Windows::Widgets::Providers::WidgetContext const& ctx,
    std::string custom_state = {}) {
  return WidgetContextSnapshot{winrt::to_string(ctx.Id()), winrt::to_string(ctx.DefinitionId()),
                               from_winrt_widget_size(ctx.Size()), std::move(custom_state), ctx.IsActive()};
}

/// Thin C++/WinRT COM server class implementing both `IWidgetProvider` and `IWidgetProvider2`.
struct WinRtWidgetProvider
    : winrt::implements<WinRtWidgetProvider,
                        winrt::Microsoft::Windows::Widgets::Providers::IWidgetProvider,
                        winrt::Microsoft::Windows::Widgets::Providers::IWidgetProvider2> {
  explicit WinRtWidgetProvider(std::shared_ptr<WidgetProviderCore> core) : core_(std::move(core)) {
    rehydrate_from_widget_manager();
  }

  void CreateWidget(winrt::Microsoft::Windows::Widgets::Providers::WidgetContext ctx) {
    if (!core_) return;
    (void)core_->create_widget(winrt::to_string(ctx.Id()), winrt::to_string(ctx.DefinitionId()),
                               from_winrt_widget_size(ctx.Size()), {}, ctx.IsActive());
  }

  void DeleteWidget(winrt::hstring const& widget_id, winrt::hstring const& custom_state) {
    if (!core_) return;
    core_->delete_widget(winrt::to_string(widget_id), winrt::to_string(custom_state));
  }

  void OnActionInvoked(winrt::Microsoft::Windows::Widgets::Providers::WidgetActionInvokedArgs args) {
    if (!core_) return;
    const auto ctx = args.WidgetContext();
    (void)core_->on_action_invoked(snapshot_from_winrt_context(ctx, winrt::to_string(args.CustomState())),
                                   winrt::to_string(args.Verb()), winrt::to_string(args.Data()));
  }

  void OnWidgetContextChanged(
      winrt::Microsoft::Windows::Widgets::Providers::WidgetContextChangedArgs args) {
    if (!core_) return;
    (void)core_->on_widget_context_changed(snapshot_from_winrt_context(args.WidgetContext()));
  }

  void Activate(winrt::Microsoft::Windows::Widgets::Providers::WidgetContext ctx) {
    if (!core_) return;
    (void)core_->activate(snapshot_from_winrt_context(ctx));
  }

  void Deactivate(winrt::hstring const& widget_id) {
    if (!core_) return;
    core_->deactivate(winrt::to_string(widget_id));
  }

  void OnCustomizationRequested(
      winrt::Microsoft::Windows::Widgets::Providers::WidgetCustomizationRequestedArgs args) {
    if (!core_) return;
    (void)core_->on_customization_requested(snapshot_from_winrt_context(args.WidgetContext()));
  }

 private:
  void rehydrate_from_widget_manager() {
    if (!core_) return;
    try {
      using winrt::Microsoft::Windows::Widgets::Providers::WidgetManager;
      const auto infos = WidgetManager::GetDefault().GetWidgetInfos();
      std::vector<TrackedWidget> seeded;
      for (const auto& item : infos) {
        const auto ctx = item.WidgetContext();
        TrackedWidget w{};
        w.widget_id = winrt::to_string(ctx.Id());
        w.definition_id = winrt::to_string(ctx.DefinitionId());
        w.custom_state = winrt::to_string(item.CustomState());
        w.size = from_winrt_widget_size(ctx.Size());
        w.is_active = ctx.IsActive();
        seeded.push_back(std::move(w));
      }
      core_->seed_widgets(seeded);
    } catch (...) {
    }
  }

  std::shared_ptr<WidgetProviderCore> core_;
};

}  // namespace nve::widgets_windows

#endif  // __has_include(WinRT Widgets + HttpClient)
#endif  // defined(_WIN32)
