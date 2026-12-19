#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <vector>

namespace {

/// Minimal in-process `nv::host::ServiceTransport` so this example compiles and runs standalone.
/// In a desktop app, pass `std::make_shared<nv::host::RuntimeRouterTransport>(session)`.
class ExampleSystemEnvTransport final : public nv::host::ServiceTransport {
 public:
  nv::hybrid::RawThemeSnapshot theme{
      nv::hybrid::RawColorScheme::Dark, nv::hybrid::RawContrastLevel::Standard, false, false,
      0x007AFFFFu, 1000u, 200u};
  nv::hybrid::LocaleSnapshot locale{"en-US", "en", "US", nv::hybrid::TextDirection::Ltr, false, "UTC"};

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t, uint32_t method_id, std::span<const uint8_t>) override {
    nv::host::WireWriter w;
    if (method_id == NV_MOD_SYSTEM_ENV_METHOD_GET_THEME) {
      theme.encode_wire(w);
    } else if (method_id == NV_MOD_SYSTEM_ENV_METHOD_GET_LOCALE) {
      locale.encode_wire(w);
    } else {
      return nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
    }
    auto bytes = w.bytes();
    return std::vector<uint8_t>(bytes.begin(), bytes.end());
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t s, uint32_t m, std::span<const uint8_t> req,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> done) override {
    if (done) done(invoke_sync(s, m, req));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> on_event) override {
    listener_ = std::move(on_event);
    return nv::host::EventSubscription([this]() { listener_ = nullptr; });
  }

  void push_theme(const nv::hybrid::RawThemeSnapshot& next) {
    theme = next;
    if (!listener_) return;
    nv::host::WireWriter w;
    nv::hybrid::SystemEnvThemeChangedEvent{next}.encode_wire(w);
    listener_(NV_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED, NV_DIRECT_EVENT_FLAG_RETAINED, w.bytes());
  }

 private:
  std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> listener_;
};

}  // namespace

int main() {
  auto transport = std::make_shared<ExampleSystemEnvTransport>();
  nv::host::ServiceRegistry::set_default_transport(transport);

  // #region quickstart
  nv::hybrid::SystemEnvClient sys;

  auto theme = sys.get_theme();
  auto locale = sys.get_locale();

  // Subscribe with an RAII handle; unsubscribes automatically on reset or scope exit.
  std::vector<nv::hybrid::RawColorScheme> seen;
  auto sub = sys.on_theme_changed([&](const nv::hybrid::SystemEnvThemeChangedEvent& ev) {
    seen.push_back(ev.snapshot.colorScheme);
  });
  // #endregion quickstart

  assert(theme.has_value() && theme->colorScheme == nv::hybrid::RawColorScheme::Dark);
  assert(locale.has_value() && locale->tag == "en-US");
  assert(sub.has_value());
  transport->push_theme({nv::hybrid::RawColorScheme::Light, nv::hybrid::RawContrastLevel::High,
                         true, false, 0x007AFFFFu, 1250u, 200u});
  sub->reset();
  transport->push_theme({nv::hybrid::RawColorScheme::Dark, nv::hybrid::RawContrastLevel::Standard,
                         false, false, 0x007AFFFFu, 1000u, 200u});

  assert(seen.size() == 1u && seen[0] == nv::hybrid::RawColorScheme::Light);
  std::cout << "C++ SystemEnvClient example passed: locale=" << locale->tag << "\n";
  return 0;
}
