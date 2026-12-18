// Verifies `nv::hybrid::SystemEnvClient` over:
// 1. In-process `SystemEnvProvider` (zero FFI hop)
// 2. Wire-level `nv::host::ServiceTransport` (RAII EventSubscription, move, reset, multiple
//    subscribers, bounded ring buffering, re-entrant unsubscribe, malformed payload resilience)
// 3. Live `libnv_runtime` `nv::host::RuntimeRouterTransport` (real Rust HostRouter +
//    `SystemEnvHostRegistration::wire_to_direct_system_env` + `DirectEventHub` retained replay +
//    `push_host_event` + subscription outliving transport without UAF under ASan/UBSan).

#include <nv/host/testing/runtime_loader.hpp>
#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>

#include <atomic>
#include <cassert>
#include <cstdint>
#include <deque>
#include <iostream>
#include <memory>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace {

using nv::hybrid::SystemEnvProvider;
using nv::hybrid::LocaleSnapshot;
using nv::hybrid::RawColorScheme;
using nv::hybrid::RawContrastLevel;
using nv::hybrid::RawThemeSnapshot;
using nv::hybrid::SystemEnvClient;
using nv::hybrid::SystemEnvHostRegistration;
using nv::hybrid::SystemEnvLocaleChangedEvent;
using nv::hybrid::SystemEnvThemeChangedEvent;
using nv::hybrid::TextDirection;

RawThemeSnapshot make_theme(RawColorScheme scheme, RawContrastLevel contrast = RawContrastLevel::Standard,
                            uint32_t accent = 0x007AFFFFu, uint16_t font = 1000u, uint16_t scale = 200u) {
  RawThemeSnapshot t{};
  t.colorScheme = scheme;
  t.contrast = contrast;
  t.reducedMotion = (contrast == RawContrastLevel::High);
  t.reducedTransparency = false;
  t.accentRgba = accent;
  t.fontScaleX1000 = font;
  t.scaleFactorX100 = scale;
  return t;
}

LocaleSnapshot make_locale(std::string tag, std::string lang, std::string region,
                           TextDirection dir, bool h24, std::string tz) {
  LocaleSnapshot l{};
  l.tag = std::move(tag);
  l.language = std::move(lang);
  l.region = std::move(region);
  l.textDirection = dir;
  l.uses24hClock = h24;
  l.timezone = std::move(tz);
  return l;
}

class MemorySystemEnvHost final : public SystemEnvProvider {
 public:
  RawThemeSnapshot theme = make_theme(RawColorScheme::Light);
  LocaleSnapshot locale = make_locale("en-US", "en", "US", TextDirection::Ltr, false, "UTC");
  int calls = 0;

  RawThemeSnapshot getTheme(NvSurfaceToken) override {
    ++calls;
    return theme;
  }

  LocaleSnapshot getLocale(NvSurfaceToken) override {
    ++calls;
    return locale;
  }
};

class MemorySystemEnvTransport final : public nv::host::ServiceTransport {
 public:
  RawThemeSnapshot theme = make_theme(RawColorScheme::Dark, RawContrastLevel::High, 0xFF3366FFu, 1250u, 300u);
  LocaleSnapshot locale = make_locale("ar-EG", "ar", "EG", TextDirection::Rtl, true, "Africa/Cairo");
  int wire_calls = 0;

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t>) override {
    if (service_id != SystemEnvClient::kServiceId) {
      return nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    ++wire_calls;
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
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> on_event) override {
    if (service_id != SystemEnvClient::kServiceId || !on_event) return {};
    uint64_t id = ++next_id_;
    subs_.push_back(Sub{id, std::move(on_event)});
    return nv::host::EventSubscription([this, id]() {
      for (size_t i = 0; i < subs_.size(); ++i) {
        if (subs_[i].id == id) {
          subs_.erase(subs_.begin() + static_cast<ptrdiff_t>(i));
          break;
        }
      }
    });
  }

  void emit_raw(uint32_t event_id, uint32_t flags, std::span<const uint8_t> payload) {
    auto snapshot = subs_;
    for (const auto& s : snapshot) {
      s.fn(event_id, flags, payload);
    }
  }

  void emit_theme(const RawThemeSnapshot& snap) {
    nv::host::WireWriter w;
    SystemEnvThemeChangedEvent{snap}.encode_wire(w);
    emit_raw(NV_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED, NV_DIRECT_EVENT_FLAG_RETAINED, w.bytes());
  }

  void emit_locale(const LocaleSnapshot& loc) {
    nv::host::WireWriter w;
    SystemEnvLocaleChangedEvent{loc}.encode_wire(w);
    emit_raw(NV_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED, NV_DIRECT_EVENT_FLAG_RETAINED, w.bytes());
  }

  [[nodiscard]] size_t subscriber_count() const noexcept { return subs_.size(); }

 private:
  struct Sub {
    uint64_t id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };
  uint64_t next_id_ = 0u;
  std::vector<Sub> subs_;
};

void test_in_process_client() {
  auto host = std::make_shared<MemorySystemEnvHost>();
  SystemEnvClient client(host);

  auto t = client.get_theme();
  assert(t.has_value());
  assert(t->colorScheme == RawColorScheme::Light);
  assert(t->scaleFactorX100 == 200u);

  auto l = client.get_locale();
  assert(l.has_value());
  assert(l->tag == "en-US");
  assert(l->textDirection == TextDirection::Ltr);
  assert(host->calls == 2);
}

void test_transport_events_raii_multi_subscriber_and_buffering() {
  auto tx = std::make_shared<MemorySystemEnvTransport>();
  SystemEnvClient client(tx);

  // Sync wire calls
  auto t0 = client.get_theme();
  assert(t0.has_value() && t0->colorScheme == RawColorScheme::Dark && t0->accentRgba == 0xFF3366FFu);
  auto l0 = client.get_locale();
  assert(l0.has_value() && l0->tag == "ar-EG" && l0->textDirection == TextDirection::Rtl && l0->uses24hClock);

  // Multiple subscribers + event-ID filtering + RAII scope unsubscribe + move semantics.
  std::vector<RawColorScheme> seen_a;
  std::vector<RawColorScheme> seen_b;
  std::vector<std::string> seen_locales;

  nv::host::EventSubscription sub_a;
  {
    auto tmp_a = client.on_theme_changed([&](const SystemEnvThemeChangedEvent& ev) {
      seen_a.push_back(ev.snapshot.colorScheme);
    }).value();
    assert(tmp_a.active());
    sub_a = std::move(tmp_a);
    assert(!tmp_a.active() && sub_a.active());

    auto sub_b = client.on_theme_changed([&](const SystemEnvThemeChangedEvent& ev) {
      seen_b.push_back(ev.snapshot.colorScheme);
    }).value();
    auto sub_loc = client.on_locale_changed([&](const SystemEnvLocaleChangedEvent& ev) {
      seen_locales.push_back(ev.locale.tag);
    }).value();
    assert(tx->subscriber_count() == 3u);

    tx->emit_theme(make_theme(RawColorScheme::Dark));
    tx->emit_locale(make_locale("ja-JP", "ja", "JP", TextDirection::Ltr, true, "Asia/Tokyo"));
    // Malformed truncated & invalid-enum payloads must be dropped silently without breaking delivery.
    const std::vector<uint8_t> bad_truncated{1u, 0u};
    const std::vector<uint8_t> bad_enum{99u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u};
    tx->emit_raw(NV_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED, 0u, bad_truncated);
    tx->emit_raw(NV_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED, 0u, bad_enum);
    tx->emit_theme(make_theme(RawColorScheme::Light));

    assert(seen_a.size() == 2u && seen_a[0] == RawColorScheme::Dark && seen_a[1] == RawColorScheme::Light);
    assert(seen_b.size() == 2u && seen_b[0] == RawColorScheme::Dark && seen_b[1] == RawColorScheme::Light);
    assert(seen_locales.size() == 1u && seen_locales[0] == "ja-JP");
  }
  // `sub_b` and `sub_loc` unsubscribed on scope exit; `sub_a` remains active.
  assert(tx->subscriber_count() == 1u);
  tx->emit_theme(make_theme(RawColorScheme::Unspecified));
  assert(seen_a.size() == 3u && seen_a[2] == RawColorScheme::Unspecified);
  assert(seen_b.size() == 2u);
  sub_a.reset();
  assert(!sub_a.active());
  assert(tx->subscriber_count() == 0u);

  // Bounded drop-oldest buffering under burst load + re-entrant self-unsubscribe.
  constexpr size_t kMaxBuf = 2u;
  std::deque<uint16_t> ring;
  size_t dropped = 0u;
  auto sub_ring = client.on_theme_changed([&](const SystemEnvThemeChangedEvent& ev) {
    if (ring.size() >= kMaxBuf) {
      ring.pop_front();
      ++dropped;
    }
    ring.push_back(ev.snapshot.fontScaleX1000);
  }).value();
  for (uint16_t i = 1u; i <= 5u; ++i) {
    tx->emit_theme(make_theme(RawColorScheme::Dark, RawContrastLevel::Standard, 0x007AFFFFu,
                              static_cast<uint16_t>(1000u + i * 100u)));
  }
  assert(dropped == 3u);
  assert(ring.size() == 2u && ring[0] == 1400u && ring[1] == 1500u);
  sub_ring.reset();

  // Re-entrant unsubscribe from inside callback must not crash or fire twice.
  int self_hits = 0;
  nv::host::EventSubscription sub_self;
  sub_self = client.on_theme_changed([&](const SystemEnvThemeChangedEvent&) {
    ++self_hits;
    sub_self.reset();
  }).value();
  tx->emit_theme(make_theme(RawColorScheme::Dark));
  tx->emit_theme(make_theme(RawColorScheme::Light));
  assert(self_hits == 1);
  assert(tx->subscriber_count() == 0u);
}

void test_live_runtime_router_transport() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime for live router verification");
  auto session = rt->create_session();
  assert(session.has_value());

  // Register a real C++ `SystemEnvProvider` + `NvHostCallbacks` bridge forwarding through
  // `SystemEnvHostRegistration::wire_to_direct_system_env` on the live `RuntimeSession`.
  MemorySystemEnvHost host;
  host.theme = make_theme(RawColorScheme::Dark, RawContrastLevel::High, 0x112233FFu, 1300u, 200u);
  host.locale = make_locale("de-DE", "de", "DE", TextDirection::Ltr, true, "Europe/Berlin");
  SystemEnvHostRegistration reg(host);
  const int32_t reg_rc = reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops);
  assert(reg_rc >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModSystemEnvHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != SystemEnvClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = SystemEnvHostRegistration::wire_to_direct_system_env(
        ctx, {0u, 0u}, request_id, method_id, req.ptr, req.len, on_done, &reply);
    if (rc < 0) return rc;
    if (reply.status < 0) return reply.status;
    if (out_len != nullptr) *out_len = reply.bytes.size();
    if (reply.bytes.size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!reply.bytes.empty() && out_buf != nullptr) {
      std::memcpy(out_buf, reply.bytes.data(), reply.bytes.size());
    }
    return NV_HOST_OK;
  };
  assert(session->set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  auto transport = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  SystemEnvClient client(transport);

  // 1. Live sync invoke across Rust RuntimeHostRouter -> NvHostCallbacks -> wire_to_direct -> C++ host.
  auto live_theme = client.get_theme();
  assert(live_theme.has_value());
  assert(live_theme->colorScheme == RawColorScheme::Dark);
  assert(live_theme->contrast == RawContrastLevel::High);
  assert(live_theme->accentRgba == 0x112233FFu);
  assert(live_theme->fontScaleX1000 == 1300u);

  auto live_locale = client.get_locale();
  assert(live_locale.has_value());
  assert(live_locale->tag == "de-DE");
  assert(live_locale->uses24hClock == true);
  assert(live_locale->timezone == "Europe/Berlin");

  // 2. Push retained event via `DirectEventHub` (`api->direct_event_emit`) BEFORE subscribing,
  //    then verify first AND second subscribers both receive the retained replay AND live updates!
  assert(rt->api()->direct_event_emit != nullptr);
  const NvDirectEventSink direct_sink{nullptr, rt->api()->direct_event_emit};
  const auto seeded_theme = make_theme(RawColorScheme::Dark, RawContrastLevel::Standard, 0x445566FFu, 1100u, 200u);
  assert(SystemEnvHostRegistration::pushThemeChanged(direct_sink, {0u, 0u}, seeded_theme) >= 0);

  std::vector<RawThemeSnapshot> sub1_themes;
  std::vector<RawThemeSnapshot> sub2_themes;
  std::vector<LocaleSnapshot> sub1_locales;

  auto sub1 = client.on_theme_changed([&](const SystemEnvThemeChangedEvent& ev) {
    sub1_themes.push_back(ev.snapshot);
  }).value();
  assert(sub1_themes.size() == 1u && sub1_themes[0].accentRgba == 0x445566FFu);

  // Second subscriber on the same `RuntimeRouterTransport` receives cached retained replay too!
  auto sub2 = client.on_theme_changed([&](const SystemEnvThemeChangedEvent& ev) {
    sub2_themes.push_back(ev.snapshot);
  }).value();
  assert(sub2_themes.size() == 1u && sub2_themes[0].accentRgba == 0x445566FFu);

  auto sub_loc = client.on_locale_changed([&](const SystemEnvLocaleChangedEvent& ev) {
    sub1_locales.push_back(ev.locale);
  }).value();

  // 3. Push live events through BOTH `DirectEventHub` AND `RuntimeSession::push_host_event`.
  const auto next_theme = make_theme(RawColorScheme::Light, RawContrastLevel::High, 0xAABBCCFFu, 1500u, 300u);
  assert(SystemEnvHostRegistration::pushThemeChanged(direct_sink, {0u, 0u}, next_theme) >= 0);
  assert(sub1_themes.size() == 2u && sub1_themes[1].colorScheme == RawColorScheme::Light);
  assert(sub2_themes.size() == 2u && sub2_themes[1].fontScaleX1000 == 1500u);

  const auto next_locale = make_locale("fr-FR", "fr", "FR", TextDirection::Ltr, true, "Europe/Paris");
  nv::host::WireWriter lw;
  SystemEnvLocaleChangedEvent{next_locale}.encode_wire(lw);
  assert(session->push_host_event(SystemEnvClient::kServiceId, NV_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED, lw.bytes()) ==
         NV_RUNTIME_OK);
  assert(sub1_locales.size() == 1u && sub1_locales[0].tag == "fr-FR" && sub1_locales[0].timezone == "Europe/Paris");

  // 4. Unsubscribe `sub1` while `sub2` stays subscribed; verify only `sub2` gets the next event.
  sub1.reset();
  const auto third_theme = make_theme(RawColorScheme::Dark, RawContrastLevel::Standard, 0x010203FFu, 1000u, 100u);
  assert(SystemEnvHostRegistration::pushThemeChanged(direct_sink, {0u, 0u}, third_theme) >= 0);
  assert(sub1_themes.size() == 2u);
  assert(sub2_themes.size() == 3u && sub2_themes[2].accentRgba == 0x010203FFu);

  // 5. In-process client with optional event transport delivers both direct host reads and live events.
  auto local_host = std::make_shared<MemorySystemEnvHost>();
  local_host->theme = make_theme(RawColorScheme::Light, RawContrastLevel::Standard, 0xCAFEBABEu, 1000u, 100u);
  SystemEnvClient hybrid_client(local_host, {0u, 0u}, transport);
  auto hybrid_t = hybrid_client.get_theme();
  assert(hybrid_t.has_value() && hybrid_t->accentRgba == 0xCAFEBABEu && local_host->calls == 1);
  int hybrid_ev_count = 0;
  auto hybrid_sub = hybrid_client.on_theme_changed([&](const SystemEnvThemeChangedEvent&) {
    ++hybrid_ev_count;
  }).value();
  assert(hybrid_ev_count >= 1);  // retained replay through transport
  hybrid_sub.reset();

  // 6. Re-entrant unsubscribe during retained replay on live RuntimeRouterTransport must not deadlock.
  sub2.reset();
  sub_loc.reset();
  int reentrant_hits = 0;
  nv::host::EventSubscription reentrant_sub;
  reentrant_sub = client.on_theme_changed([&](const SystemEnvThemeChangedEvent&) {
    ++reentrant_hits;
    reentrant_sub.reset();
  }).value();
  assert(reentrant_hits == 1);

  // 7. Concurrent subscribe/unsubscribe + emit stress loop on live RuntimeRouterTransport (ASan/TSan).
  {
    std::atomic<bool> stop{false};
    std::atomic<size_t> delivered{0u};
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
      workers.emplace_back([&]() {
        for (int i = 0; i < 80; ++i) {
          auto s = client.on_theme_changed([&](const SystemEnvThemeChangedEvent&) {
            delivered.fetch_add(1u, std::memory_order_relaxed);
          }).value();
          std::this_thread::yield();
          s.reset();
        }
      });
    }
    std::thread emitter([&]() {
      uint16_t k = 1000u;
      while (!stop.load(std::memory_order_relaxed)) {
        const auto snap = make_theme(RawColorScheme::Dark, RawContrastLevel::Standard, 0x123456FFu, k, 200u);
        (void)SystemEnvHostRegistration::pushThemeChanged(direct_sink, {0u, 0u}, snap);
        k = (k >= 1800u) ? 1000u : static_cast<uint16_t>(k + 50u);
      }
    });
    for (auto& w : workers) w.join();
    stop.store(true, std::memory_order_relaxed);
    emitter.join();
    assert(delivered.load(std::memory_order_relaxed) > 0u);
  }

  // 8. Lifetime safety: destroy `RuntimeRouterTransport` BEFORE an active subscription is destroyed
  //    (verifies weak_ptr guard — must not UAF under ASan/UBSan!).
  auto dangling_sub = client.on_theme_changed([](const SystemEnvThemeChangedEvent&) {}).value();
  transport.reset();
  dangling_sub.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_client();
  test_transport_events_raii_multi_subscriber_and_buffering();
  test_live_runtime_router_transport();
  std::cout << "system-env C++ SystemEnvClient event tests passed\n";
  return 0;
}
