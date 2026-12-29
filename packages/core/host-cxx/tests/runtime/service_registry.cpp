#include <nv/host/service_registry.hpp>

#include <cassert>
#include <cstdint>
#include <memory>
#include <string>
#include <vector>

namespace {

struct MixinBase {
  int pad = 123;
  virtual ~MixinBase() = default;
};

struct TestInterface {
  virtual ~TestInterface() = default;
  virtual std::string tag() const = 0;
};

// Multiple inheritance ensures `static_cast<TestInterface*>(derived)` has a non-zero pointer offset!
struct MultiDerived final : MixinBase, TestInterface {
  std::string value;
  explicit MultiDerived(std::string v) : value(std::move(v)) {}
  std::string tag() const override { return value; }
};

struct UnrelatedInterface {
  virtual ~UnrelatedInterface() = default;
};

struct StubTransport final : nv::host::ServiceTransport {
  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t, uint32_t, std::span<const uint8_t>) override {
    return std::vector<uint8_t>{};
  }
  nv::host::AsyncCallHandle invoke_async(
      uint32_t, uint32_t, std::span<const uint8_t>,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)>)
      override {
    return {};
  }
  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

void test_type_safe_registry_and_lazy_defaults() {
  constexpr uint32_t kSvc = 0x7201u;
  int factory_calls = 0;
  nv::host::ServiceRegistry::register_default_provider_factory<TestInterface>(
      kSvc, [&]() -> std::shared_ptr<TestInterface> {
        ++factory_calls;
        return std::make_shared<MultiDerived>("default");
      });
  assert(factory_calls == 0);

  // Type mismatch returns nullptr instead of UB static_pointer_cast!
  assert(nv::host::ServiceRegistry::provider<UnrelatedInterface>(kSvc) == nullptr);
  assert(factory_calls == 0);

  auto p1 = nv::host::ServiceRegistry::provider<TestInterface>(kSvc);
  auto p2 = nv::host::ServiceRegistry::provider<TestInterface>(kSvc);
  assert(p1 != nullptr && p1 == p2 && p1->tag() == "default");
  assert(factory_calls == 1);

  // Explicit override with multiple-inheritance concrete type adjusts base pointer safely.
  nv::host::ServiceRegistry::register_provider<TestInterface>(
      kSvc, std::make_shared<MultiDerived>("override"));
  assert(nv::host::ServiceRegistry::provider<UnrelatedInterface>(kSvc) == nullptr);
  assert(nv::host::ServiceRegistry::provider<TestInterface>(kSvc)->tag() == "override");

  nv::host::ServiceRegistry::unregister_provider(kSvc);
  assert(nv::host::ServiceRegistry::provider<TestInterface>(kSvc)->tag() == "default");

  nv::host::ServiceRegistry::clear();
  assert(nv::host::ServiceRegistry::provider<TestInterface>(kSvc) == nullptr);
  nv::host::ServiceRegistry::restore_defaults();
  assert(nv::host::ServiceRegistry::provider<TestInterface>(kSvc)->tag() == "default");
}

void test_clear_default_transport_if() {
  auto tx_a = std::make_shared<StubTransport>();
  auto tx_b = std::make_shared<StubTransport>();
  nv::host::ServiceRegistry::set_default_transport(tx_a);
  nv::host::ServiceRegistry::clear_default_transport_if(tx_b);
  assert(nv::host::ServiceRegistry::default_transport() == tx_a);
  nv::host::ServiceRegistry::clear_default_transport_if(tx_a);
  assert(nv::host::ServiceRegistry::default_transport() == nullptr);
}

void test_local_event_hub_and_direct_sink() {
  auto hub = std::make_shared<nv::host::LocalEventHub>();
  const NvDirectEventSink sink = hub->direct_event_sink();
  const uint8_t init_bytes[2] = {7u, 8u};
  assert(sink.emit_fn(sink.sink_ctx, NvSurfaceToken{0u, 0u}, 0x7202u, 1u,
                      NV_DIRECT_EVENT_FLAG_RETAINED, init_bytes, 2u) == NV_MOD_OK);

  std::vector<uint8_t> seen;
  nv::host::EventSubscription sub;
  sub = hub->subscribe_events(0x7202u, [&](uint32_t eid, uint32_t, std::span<const uint8_t> bytes) {
    assert(eid == 1u);
    seen.insert(seen.end(), bytes.begin(), bytes.end());
  });
  const uint8_t live_bytes[1] = {9u};
  hub->publish(0x7202u, 1u, 0u, live_bytes);
  sub.reset();
  hub->publish(0x7202u, 1u, 0u, live_bytes);
  assert(seen.size() == 3u && seen[0] == 7u && seen[1] == 8u && seen[2] == 9u);
}

void test_null_default_factory_not_cached() {
  constexpr uint32_t kNullProvSvc = 0x7203u;
  constexpr uint32_t kNullTxSvc = 0x7204u;
  int prov_calls = 0;
  nv::host::ServiceRegistry::register_default_provider_factory<TestInterface>(
      kNullProvSvc, [&]() -> std::shared_ptr<TestInterface> {
        ++prov_calls;
        if (prov_calls == 1) return nullptr;
        return std::make_shared<MultiDerived>("recovered");
      });
  assert(nv::host::ServiceRegistry::provider<TestInterface>(kNullProvSvc) == nullptr);
  auto recovered = nv::host::ServiceRegistry::provider<TestInterface>(kNullProvSvc);
  assert(recovered != nullptr && recovered->tag() == "recovered");
  assert(prov_calls == 2);

  int tx_calls = 0;
  nv::host::ServiceRegistry::register_default_event_transport_factory(
      kNullTxSvc, [&]() -> std::shared_ptr<nv::host::ServiceTransport> {
        ++tx_calls;
        if (tx_calls == 1) return nullptr;
        return std::make_shared<StubTransport>();
      });
  assert(nv::host::ServiceRegistry::event_transport(kNullTxSvc) == nullptr);
  auto tx = nv::host::ServiceRegistry::event_transport(kNullTxSvc);
  assert(tx != nullptr);
  assert(tx_calls == 2);
}

}  // namespace

int main() {
  test_type_safe_registry_and_lazy_defaults();
  test_clear_default_transport_if();
  test_local_event_hub_and_direct_sink();
  test_null_default_factory_not_cached();
  nv::host::ServiceRegistry::clear();
  nv::host::ServiceRegistry::restore_defaults();
  return 0;
}
