#pragma once

#include "Internal.hpp"
#include "GuestFolder.hpp"

// Use Microsoft's interfaces for options and authentication. Older or SDK-less
// builds can run ordinary sessions but must refuse a guest before navigation.
#if defined(_MSC_VER) && __has_include(<WebView2EnvironmentOptions.h>)
#include <wrl.h>
#include <WebView2.h>
#include <WebView2EnvironmentOptions.h>

namespace nv::webview_windows::proxy {

inline constexpr bool supported = true;

inline HRESULT start(abi::CreateEnvWithOptionsFn create, const wchar_t* folder, void* handler,
                     const nv::webview_cxx::Proxy& route) {
  auto options = Microsoft::WRL::Make<CoreWebView2EnvironmentOptions>();
  if (!options) return E_OUTOFMEMORY;
  const auto args = L"--proxy-server=" + nv::host::utf8_to_wstring_lossy(route.endpoint()) +
                    L" --proxy-bypass-list=<-loopback> --disable-quic"
                    L" --force-webrtc-ip-handling-policy=disable_non_proxied_udp";
  const HRESULT hr = options->put_AdditionalBrowserArguments(args.c_str());
  if (FAILED(hr)) return hr;
  return create(nullptr, folder, static_cast<ICoreWebView2EnvironmentOptions*>(options.Get()), handler);
}

inline void watch(abi::ICoreWebView2Environment* env, const std::wstring& folder) {
  using namespace Microsoft::WRL;
  struct WatchState {
    ComPtr<ICoreWebView2Environment5> source;
    ::EventRegistrationToken token{};
  };
  auto state = std::make_shared<WatchState>();
  if (FAILED(env->lpVtbl->QueryInterface(env, __uuidof(ICoreWebView2Environment5),
                                         reinterpret_cast<void**>(state->source.GetAddressOf())))) {
    return;
  }
  auto handler = Callback<ICoreWebView2BrowserProcessExitedEventHandler>(
      [folder, state](ICoreWebView2Environment*,
                      ICoreWebView2BrowserProcessExitedEventArgs*) -> HRESULT {
        discard(folder);
        if (state->source) {
          (void)state->source->remove_BrowserProcessExited(state->token);
          state->source.Reset();
        }
        return S_OK;
      });
  if (FAILED(state->source->add_BrowserProcessExited(handler.Get(), &state->token))) {
    state->source.Reset();
  }
}

inline HRESULT authenticate(abi::ICoreWebView2* view, const nv::webview_cxx::Proxy& route,
                            int64_t& registration) {
  using namespace Microsoft::WRL;
  ComPtr<ICoreWebView2_10> browser;
  HRESULT hr = view->lpVtbl->QueryInterface(view, __uuidof(ICoreWebView2_10),
                                            reinterpret_cast<void**>(browser.GetAddressOf()));
  if (FAILED(hr)) return hr;
  auto handler = Callback<ICoreWebView2BasicAuthenticationRequestedEventHandler>(
      [route](ICoreWebView2*, ICoreWebView2BasicAuthenticationRequestedEventArgs* args) -> HRESULT {
        LPWSTR uri = nullptr;
        LPWSTR challenge = nullptr;
        const auto endpoint = route.endpoint();
        const bool match = SUCCEEDED(args->get_Uri(&uri)) && uri &&
            (wide_to_utf8(uri) == endpoint || wide_to_utf8(uri) == endpoint + "/") &&
            SUCCEEDED(args->get_Challenge(&challenge)) && challenge &&
            wide_to_utf8(challenge) == "Basic realm=\"" + route.realm + "\"";
        ::CoTaskMemFree(uri);
        ::CoTaskMemFree(challenge);
        if (!match) return args->put_Cancel(TRUE);
        ComPtr<ICoreWebView2BasicAuthenticationResponse> response;
        if (FAILED(args->get_Response(&response)) || !response ||
            FAILED(response->put_UserName(nv::host::utf8_to_wstring_lossy(route.user).c_str())) ||
            FAILED(response->put_Password(nv::host::utf8_to_wstring_lossy(route.password).c_str()))) {
          return args->put_Cancel(TRUE);
        }
        return S_OK;
      });
  ::EventRegistrationToken token{};
  hr = browser->add_BasicAuthenticationRequested(handler.Get(), &token);
  if (SUCCEEDED(hr)) registration = token.value;
  return hr;
}

inline void detach(abi::ICoreWebView2* view, int64_t registration) {
  Microsoft::WRL::ComPtr<ICoreWebView2_10> browser;
  if (SUCCEEDED(view->lpVtbl->QueryInterface(view, __uuidof(ICoreWebView2_10),
                                            reinterpret_cast<void**>(browser.GetAddressOf())))) {
    (void)browser->remove_BasicAuthenticationRequested(::EventRegistrationToken{registration});
  }
}

}  // namespace nv::webview_windows::proxy
#else
namespace nv::webview_windows::proxy {
inline constexpr bool supported = false;
inline HRESULT start(abi::CreateEnvWithOptionsFn, const wchar_t*, void*, const nv::webview_cxx::Proxy&) {
  return E_NOINTERFACE;
}
inline void watch(abi::ICoreWebView2Environment*, const std::wstring&) {}
inline void detach(abi::ICoreWebView2*, int64_t) {}
inline HRESULT authenticate(abi::ICoreWebView2*, const nv::webview_cxx::Proxy&, int64_t&) {
  return E_NOINTERFACE;
}
}  // namespace nv::webview_windows::proxy
#endif
