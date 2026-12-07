// Reusable live-host lifecycle suite for `nv::native_component` C++ adapters (GTK4, Qt6 Widgets,
// Qt6 Quick, Windows): drives a real `ScriptedApp` through registered factory create/update/dedup,
// custom event emission back to the app, NV child mounting into `child_container`, unknown and
// oversized component placeholders, rename remounting via subtag, late factory registration, and
// unmount/release cleanup.
#pragma once

#include <nv/host/testing/scripted_app.hpp>
#include <nv/host/xxh64.hpp>
#include <nv/native_component/core.hpp>

#include <array>
#include <cstdint>
#include <cstdlib>
#include <iostream>
#include <memory>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::native_component::testing {

#define NV_NC_CHECK(expr)                                                                        \
  do {                                                                                           \
    if (!(expr)) {                                                                               \
      std::cerr << "NV_NC_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr << "\n"; \
      std::abort();                                                                              \
    }                                                                                            \
  } while (0)

inline constexpr uint32_t kGauge = 2u;
inline constexpr uint32_t kMissing = 3u;
inline constexpr uint32_t kOversized = 4u;
inline constexpr uint32_t kMissing2 = 5u;
inline constexpr uint32_t kLate = 6u;
inline constexpr uint32_t kChild = 7u;

inline constexpr std::array<uint8_t, 8> kProps1{0x81, 0xA1, 0x61, 0x01, 0x02, 0x03, 0x04, 0x05};
inline constexpr std::array<uint8_t, 8> kProps2{0x81, 0xA1, 0x61, 0x09, 0x08, 0x07, 0x06, 0x05};
inline constexpr std::array<uint8_t, 3> kEventPayload{0xAA, 0xBB, 0xCC};

/// Generic spy factory parameterized by toolkit hooks `Ops`:
///   Handle create_view(Parent parent, Handle& out_child_container);
template <class Handle, class Parent, class Ops>
class SpyFactory final : public Factory<Handle, Parent> {
 public:
  explicit SpyFactory(Ops ops = {}) : ops_(std::move(ops)) {}

  Handle create(Parent parent, std::span<const uint8_t> props, Emit emit_fn) override {
    ++created;
    last_props.assign(props.begin(), props.end());
    last_emit = std::move(emit_fn);
    last_container = Handle{};
    last_view = ops_.create_view(parent, last_container);
    return last_view;
  }

  void update(Handle view, std::span<const uint8_t> props) override {
    if (view == last_view) ++updated;
    last_props.assign(props.begin(), props.end());
  }

  void release(Handle view) noexcept override {
    ++released;
    released_view = view;
  }

  Handle child_container(Handle view) const noexcept override {
    return view == last_view ? last_container : Handle{};
  }

  int created = 0;
  int updated = 0;
  int released = 0;
  std::vector<uint8_t> last_props;
  Emit last_emit;
  Handle last_view{};
  Handle last_container{};
  Handle released_view{};

 private:
  Ops ops_;
};

inline void set_component_row(host::Nv02Writer& w, uint32_t node, std::string_view name, uint32_t props_res) {
  NV_NC_CHECK(w.set_str(node, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, name));
  NV_NC_CHECK(w.set(node, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, props_res));
}

inline void size_box(host::Nv02Writer& w, uint32_t node, float width, float height) {
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, host::length_points(width));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, host::length_points(height));
}

inline bool span_eq(const std::vector<uint8_t>& got, std::span<const uint8_t> want) noexcept {
  return got.size() == want.size() && std::equal(got.begin(), got.end(), want.begin());
}

/// Runs the full 6-step `nv.native_component` live-host lifecycle against `driver`, which provides:
///   using Handle = ...;
///   using Parent = ...;
///   Registry<Handle, Parent>& registry();
///   std::shared_ptr<SpyFactory<Handle, Parent, Ops>> make_factory(bool with_child_container);
///   bool attach(host::testing::ScriptedApp& app);
///   void flush();
///   Handle view_of(uint32_t node_id);            // may return Handle{} if host doesn't expose raw handles
///   bool supports_child_container() const;       // true when backend reparents NV children into `child_container`
///   bool child_is_in_container(uint32_t child_id, Handle container);
///   bool is_placeholder(uint32_t node_id, std::string_view expected_label);
template <class Driver>
void run_host_suite(Driver& driver, std::string_view tag) {
  const std::string gauge_name = std::string("NvTestGauge_") + std::string(tag);
  const std::string switch_name = std::string("NvTestSwitch_") + std::string(tag);
  const std::string missing_name = std::string("NvTestMissing_") + std::string(tag);
  const std::string oversized_name(NV_NATIVE_COMPONENT_MAX_NAME_BYTES + 1u, 'x');

  // The rename must produce a distinct 16-bit subtag so the retained tree remounts the view.
  NV_NC_CHECK(static_cast<uint16_t>(host::xxh64(gauge_name)) != static_cast<uint16_t>(host::xxh64(switch_name)));

  auto gauge = driver.make_factory(driver.supports_child_container());
  auto sw = driver.make_factory(false);
  driver.registry().add(gauge_name, gauge);
  driver.registry().add(switch_name, sw);

  host::testing::ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kGauge);
  w.create(kMissing);
  w.create(kOversized);
  w.create(kMissing2);
  w.create(kChild);
  size_box(w, kGauge, 120.0f, 40.0f);
  size_box(w, kMissing, 120.0f, 30.0f);
  size_box(w, kOversized, 120.0f, 30.0f);
  size_box(w, kMissing2, 120.0f, 30.0f);
  size_box(w, kChild, 40.0f, 20.0f);
  w.define_resource(1u, kPropsKind, encode_props_words(kProps1));
  set_component_row(w, kGauge, gauge_name, 1u);
  set_component_row(w, kMissing, missing_name, 0u);
  set_component_row(w, kOversized, oversized_name, 0u);
  set_component_row(w, kMissing2, missing_name, 0u);
  const uint32_t root_kids[] = {kGauge, kMissing, kOversized, kMissing2};
  const uint32_t gauge_kids[] = {kChild};
  w.set_children(1u, root_kids);
  w.set_children(kGauge, gauge_kids);

  // Step 0: initial mount — registered factory + placeholders + child container + custom event.
  NV_NC_CHECK(driver.attach(app));
  NV_NC_CHECK(gauge->created == 1 && gauge->updated == 0 && gauge->released == 0);
  NV_NC_CHECK(span_eq(gauge->last_props, kProps1));
  NV_NC_CHECK(gauge->last_emit != nullptr);
  if (auto v = driver.view_of(kGauge); v != typename Driver::Handle{}) {
    NV_NC_CHECK(v == gauge->last_view);
  }
  if (driver.supports_child_container()) {
    NV_NC_CHECK(driver.child_is_in_container(kChild, gauge->last_container));
  }
  NV_NC_CHECK(driver.is_placeholder(kMissing, placeholder_label(missing_name)));
  NV_NC_CHECK(driver.is_placeholder(kMissing2, placeholder_label(missing_name)));
  NV_NC_CHECK(driver.is_placeholder(kOversized, placeholder_label(oversized_name)));

  // Emit a custom component event from the factory back to ScriptedApp (delivery without mutation
  // returns `false` for `changed`, while a mutating handler returns `true`).
  (void)gauge->last_emit("onChange", kEventPayload);
  NV_NC_CHECK(!app.events.empty());
  const auto& last_ev = app.events.back();
  NV_NC_CHECK(last_ev.ev.node == kGauge);
  NV_NC_CHECK(last_ev.custom_name() == "onChange");
  NV_NC_CHECK(last_ev.custom_data().size() == kEventPayload.size() &&
              std::equal(kEventPayload.begin(), kEventPayload.end(), last_ev.custom_data().begin()));

  // Step 1: changed props bytes trigger `update`.
  w.define_resource(2u, kPropsKind, encode_props_words(kProps2));
  set_component_row(w, kGauge, gauge_name, 2u);
  driver.flush();
  NV_NC_CHECK(gauge->created == 1 && gauge->updated == 1 && span_eq(gauge->last_props, kProps2));

  // Step 2: new resource id with identical bytes must NOT trigger a redundant `update`.
  w.define_resource(3u, kPropsKind, encode_props_words(kProps2));
  set_component_row(w, kGauge, gauge_name, 3u);
  driver.flush();
  NV_NC_CHECK(gauge->updated == 1);

  // Step 3: rename remounts via subtag — old factory releases, new factory creates with latest props.
  set_component_row(w, kGauge, switch_name, 3u);
  driver.flush();
  NV_NC_CHECK(gauge->released == 1 && gauge->released_view == gauge->last_view);
  NV_NC_CHECK(sw->created == 1 && span_eq(sw->last_props, kProps2));
  if (auto v = driver.view_of(kGauge); v != typename Driver::Handle{}) {
    NV_NC_CHECK(v == sw->last_view);
  }

  // Step 4: late factory registration serves a newly mounted node while removing old placeholder.
  auto late = driver.make_factory(false);
  driver.registry().add(missing_name, late);
  w.create(kLate);
  size_box(w, kLate, 100.0f, 24.0f);
  w.define_resource(4u, kPropsKind, encode_props_words(kProps1));
  set_component_row(w, kLate, missing_name, 4u);
  const uint32_t step4_kids[] = {kGauge, kOversized, kMissing2, kLate};
  w.set_children(1u, step4_kids);
  w.remove(kMissing);
  driver.flush();
  NV_NC_CHECK(late->created == 1 && span_eq(late->last_props, kProps1));

  // Step 5: removing the renamed component releases its factory view cleanly.
  const uint32_t step5_kids[] = {kOversized, kMissing2, kLate};
  w.set_children(1u, step5_kids);
  w.remove(kGauge);
  w.remove(kChild);
  driver.flush();
  NV_NC_CHECK(sw->released == 1 && sw->released_view == sw->last_view);
}

}  // namespace nv::native_component::testing
