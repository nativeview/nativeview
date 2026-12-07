// `nv::native_component::Component` over a fake toolkit: registered factories create / update /
// release views and emit events; the name hash is the subtag (a rename remounts); unknown and
// oversized names get one placeholder and one diagnostic; props bytes pass through verbatim.
#include <nv/native_component/core.hpp>
#include <nv/native_component/testing/rating_card_codec.hpp>

#include <array>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

namespace {

using nv::native_component::Emit;
using nv::native_component::Factory;
using nv::native_component::Registry;

struct FakeView {
  std::string kind;  // factory name or "placeholder:<label>"
  std::vector<uint8_t> props;
  Emit emit;
  int updates = 0;
};
using Handle = FakeView*;

struct Ctx {
  std::vector<std::pair<uint32_t, std::string>> events;
  std::vector<std::vector<uint8_t>> payloads;
};

struct Diagnostics {
  static inline std::vector<std::string> warnings;
  static inline std::vector<std::unique_ptr<FakeView>> host_views;  // the "host" owns every view
};

struct FakeToolkit {
  using Host = Ctx*;
  using Parent = Handle;
  static inline int unmounted_views = 0;
  static Host host(Ctx& ctx) noexcept { return &ctx; }
  static Parent parent(Ctx&) noexcept { return nullptr; }
  static void unmounted(Handle) noexcept { ++unmounted_views; }
  static bool send_event(Host host, uint32_t nid, std::string_view name, std::span<const uint8_t> data) {
    host->events.emplace_back(nid, std::string(name));
    host->payloads.emplace_back(data.begin(), data.end());
    return true;
  }
  static Handle make_placeholder(Ctx&, std::string_view label) {
    Diagnostics::host_views.push_back(
        std::make_unique<FakeView>(FakeView{"placeholder:" + std::string(label), {}, {}, 0}));
    return Diagnostics::host_views.back().get();
  }
  static void warn(std::string_view message) noexcept { Diagnostics::warnings.emplace_back(message); }
};

struct CountingFactory final : Factory<Handle> {
  std::string name;
  int created = 0, released = 0;
  explicit CountingFactory(std::string n) : name(std::move(n)) {}
  Handle create(Handle parent, std::span<const uint8_t> props, Emit emit) override {
    assert(parent == nullptr);
    ++created;
    Diagnostics::host_views.push_back(
        std::make_unique<FakeView>(FakeView{name, {props.begin(), props.end()}, std::move(emit), 0}));
    return Diagnostics::host_views.back().get();
  }
  void update(Handle view, std::span<const uint8_t> props) override {
    view->props.assign(props.begin(), props.end());
    ++view->updates;
  }
  void release(Handle) noexcept override { ++released; }
};

/// One-table scene: node slots 1..3 own rows 0..2 of `nv.native_component`; the slab holds names
/// and the resource lookup serves props id → bytes.
struct Scene {
  std::string slab;
  std::array<uint32_t, 3u * NV_TABLE_NATIVE_COMPONENT_WORDS> words{};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> pages{};
  uint32_t dir[1] = {0u};
  uint32_t owners[3] = {1u, 2u, 3u};
  NvTableView tv{};
  NvNodeRow rows[4]{};
  NvLayoutRect rects[4]{};
  NvSceneView sv{};
  nv::host::SceneFactsTable facts{};
  std::vector<std::vector<uint8_t>> resources;  // id - 1 → bytes

  void set_row(uint32_t r, std::string_view name, uint32_t props_id) {
    uint32_t* w = words.data() + r * NV_TABLE_NATIVE_COMPONENT_WORDS;
    std::memcpy(w, NV_TABLE_NATIVE_COMPONENT_DEFAULTS, NV_TABLE_NATIVE_COMPONENT_WORDS * sizeof(uint32_t));
    w[NV_TABLE_NATIVE_COMPONENT_COMPONENT.word] = static_cast<uint32_t>(slab.size());
    w[NV_TABLE_NATIVE_COMPONENT_COMPONENT.word + 1u] = static_cast<uint32_t>(name.size());
    w[NV_TABLE_NATIVE_COMPONENT_PROPS.word] = props_id;
    slab.append(name);
  }

  nv::host::SceneReader open() {
    for (uint32_t i = 1u; i <= 3u; ++i) pages[i] = i;
    tv.key_lo = static_cast<uint32_t>(NV_TABLE_NATIVE_COMPONENT_KEY & 0xFFFFFFFFu);
    tv.key_hi = static_cast<uint32_t>(NV_TABLE_NATIVE_COMPONENT_KEY >> 32u);
    tv.words = NV_TABLE_NATIVE_COMPONENT_WORDS;
    tv.row_count = 3u;
    tv.rows = words.data();
    tv.owners = owners;
    tv.row_index_dir = dir;
    tv.row_index_dir_len = 1u;
    tv.row_index_pages = pages.data();
    tv.row_index_page_count = 1u;
    for (uint32_t i = 1u; i <= 3u; ++i) {
      rows[i].flags = NV_NODE_ROW_FLAG_LIVE;
      rows[i].primary_slot = 0u;
    }
    sv.schema_hash = NV_RUNTIME_SCHEMA_HASH;
    sv.node_capacity = 4u;
    sv.rows = rows;
    sv.rects = rects;
    sv.text_slab = reinterpret_cast<const uint8_t*>(slab.data());
    sv.text_slab_len = static_cast<uint32_t>(slab.size());
    sv.tables = &tv;
    sv.table_count = 1u;
    facts.top_layer_states.assign(sv.node_capacity, 0u);
    facts.bind(sv);
    auto reader = nv::host::SceneReader::open(&sv);
    assert(reader.has_value());
    return *reader;
  }

  nv::host::ResourceLookup lookup() {
    return {[](void* p, uint32_t id, nv::host::Key64 kind) noexcept -> std::span<const uint8_t> {
              auto* self = static_cast<Scene*>(p);
              if (kind.value != NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND || id > self->resources.size()) return {};
              return self->resources[id - 1u];
            },
            this};
  }
};

using Component = nv::native_component::Component<Handle, Ctx, FakeToolkit>;

struct Harness {
  Registry<Handle> registry;
  Component component{registry};
  nv::host::ResourceUsers users;
  Ctx ctx;
  std::array<Handle, 4> handles{};

  void prepare(Scene& scene, const nv::host::SceneReader& reader, std::span<const uint32_t> dirty) {
    users.reserve_views(4u);
    nv::host::ResourceBinder binder(users, 0u);
    const auto table = reader.find_table(nv::host::Key64{NV_TABLE_NATIVE_COMPONENT_KEY});
    assert(table.has_value());
    component.prepare_batch(reader, {}, *table, dirty, {}, {}, binder, scene.lookup(), false);
  }
  void mount(Scene& scene, const nv::host::SceneReader& reader, std::span<const uint32_t> ids) {
    std::vector<nv::host::MountItem<Handle>> items;
    for (const uint32_t id : ids) items.push_back({id, id, 0u, &handles[id]});
    component.mount_batch(ctx, reader, {}, items, scene.lookup());
  }
  void sync(const nv::host::SceneReader& reader, std::span<const uint32_t> ids) {
    std::vector<nv::host::SyncItem<Handle>> items;
    for (const uint32_t id : ids) items.push_back({id, id, 0u, &handles[id]});
    const auto table = reader.find_table(nv::host::Key64{NV_TABLE_NATIVE_COMPONENT_KEY});
    component.sync_batch(ctx, reader, {}, *table, items, {});
  }
  void unmount(std::span<const uint32_t> ids) {
    std::vector<nv::host::UnmountItem<Handle>> items;
    for (const uint32_t id : ids) items.push_back({id, id, 0u, handles[id]});
    component.unmount_batch(ctx, items);
  }
};

void test_registered_placeholder_update_recreate_and_destroy() {
  auto sw = std::make_shared<CountingFactory>("RCTSwitch");
  auto slider = std::make_shared<CountingFactory>("RCTSlider");
  Harness h;
  h.registry.add("RCTSwitch", sw);
  h.registry.add("RCTSlider", slider);

  Scene scene;
  const std::array<uint8_t, 2> r1{0x01, 0x02};
  const std::array<uint8_t, 1> r2{0xAA};
  const std::array<uint8_t, 1> r3{0x03};
  scene.resources = {nv::native_component::encode_props_words(r1), nv::native_component::encode_props_words(r2),
                     nv::native_component::encode_props_words(r3)};
  scene.set_row(0u, "RCTSwitch", 1u);
  scene.set_row(1u, "Missing", 2u);
  scene.set_row(2u, std::string(NV_NATIVE_COMPONENT_MAX_NAME_BYTES + 1u, 'x'), 0u);
  auto reader = scene.open();
  const uint32_t all[3] = {1u, 2u, 3u};
  // Real RetainedTree order: mount_batch runs BEFORE prepare_batch & sync_batch!
  h.mount(scene, reader, all);
  h.prepare(scene, reader, all);

  // Registered: factory view with verbatim props bytes; events reach the host with node + payload.
  assert(sw->created == 1);
  assert(h.handles[1]->kind == "RCTSwitch");
  assert((h.handles[1]->props == std::vector<uint8_t>{0x01, 0x02}));
  const uint8_t payload[] = {0x09, 0x08};
  assert(h.handles[1]->emit("onChange", payload));
  assert(h.ctx.events.size() == 1u && h.ctx.events[0].first == 1u && h.ctx.events[0].second == "onChange");
  assert((h.ctx.payloads[0] == std::vector<uint8_t>{0x09, 0x08}));

  // Unknown and oversized names: placeholders labelled with the name, one diagnostic each.
  assert(h.handles[2]->kind == "placeholder:Unregistered native component: Missing");
  assert(h.handles[3]->kind.rfind("placeholder:", 0) == 0);
  assert(Diagnostics::warnings.size() == 2u);
  assert(h.component.live_views() == 3u);
  assert(h.component.child_container(h.handles[1]) == nullptr);  // factory default: host container

  // Props change → update in place (no recreate); identical props → no update.
  const std::array<uint8_t, 1> r1_next{0x05};
  scene.resources[0] = nv::native_component::encode_props_words(r1_next);
  h.prepare(scene, reader, std::span<const uint32_t>(all, 1u));
  h.sync(reader, std::span<const uint32_t>(all, 1u));
  assert(sw->created == 1 && h.handles[1]->updates == 1);
  assert((h.handles[1]->props == std::vector<uint8_t>{0x05}));
  h.prepare(scene, reader, std::span<const uint32_t>(all, 1u));
  h.sync(reader, std::span<const uint32_t>(all, 1u));
  assert(h.handles[1]->updates == 1);

  // The subtag is the name hash: a rename changes it, so the tree unmounts and remounts the node.
  const nv::host::SceneTables no_tables{};
  const uint16_t missing_tag = h.component.subtag(reader, no_tables, 2u);
  assert(missing_tag == static_cast<uint16_t>(nv::host::xxh64(std::string_view("Missing"))));
  Scene renamed;
  renamed.resources = scene.resources;
  renamed.set_row(0u, "RCTSwitch", 1u);
  renamed.set_row(1u, "RCTSlider", 3u);
  renamed.set_row(2u, "Missing", 0u);
  auto reader2 = renamed.open();
  assert(h.component.subtag(reader2, no_tables, 2u) != missing_tag);
  assert(h.component.subtag(reader2, no_tables, 1u) == h.component.subtag(reader, no_tables, 1u));
  const uint32_t second[1] = {2u};
  h.unmount(second);
  h.mount(renamed, reader2, second);
  h.prepare(renamed, reader2, all);
  assert(slider->created == 1 && h.handles[2]->kind == "RCTSlider");
  assert((h.handles[2]->props == std::vector<uint8_t>{0x03}));
  h.sync(reader2, all);
  assert(h.handles[3]->kind.rfind("placeholder:", 0) == 0);  // oversized row 3 → "Missing": same view (subtag decides)
  assert(Diagnostics::warnings.size() == 3u);                // the kept view warns once about the rename
  assert(h.component.live_views() == 3u);

  // Unmount releases through the owning factory (the host frees the view); clear() drops the rest.
  const uint32_t first[1] = {1u};
  h.unmount(first);
  assert(sw->released == 1 && h.component.live_views() == 2u);
  h.component.clear();
  assert(slider->released == 1 && h.component.live_views() == 0u);
  assert(FakeToolkit::unmounted_views == 4);  // switch, renamed placeholder, slider, kept placeholder
  size_t visited = 0u;
  h.component.for_each_view([&](uint32_t, Handle) { ++visited; });
  assert(visited == 0u);
}

void test_registry_replaces_and_rejects_oversized_lookups() {
  Registry<Handle> registry;
  auto a = std::make_shared<CountingFactory>("A");
  auto b = std::make_shared<CountingFactory>("B");
  registry.add("X", a);
  assert(registry.find("X") == a);
  registry.add("X", b);
  assert(registry.find("X") == b);
  assert(registry.find("Y") == nullptr);
  assert(registry.find(std::string(NV_NATIVE_COMPONENT_MAX_NAME_BYTES + 1u, 'X')) == nullptr);
  assert(nv::native_component::placeholder_label("Foo") == "Unregistered native component: Foo");
}

void test_rating_card_dogfood_factory() {
  namespace nct = nv::native_component::testing;
  struct RatingCardFakeFactory final : Factory<Handle> {
    std::string rendered_summary;
    Emit last_emit;
    Handle create(Handle, std::span<const uint8_t> props, Emit emit) override {
      rendered_summary = nct::format_rating_card_summary(nct::decode_rating_card_props(props));
      last_emit = std::move(emit);
      Diagnostics::host_views.push_back(std::make_unique<FakeView>(
          FakeView{std::string(nct::kRatingCardComponent), {props.begin(), props.end()}, last_emit, 0}));
      return Diagnostics::host_views.back().get();
    }
    void update(Handle view, std::span<const uint8_t> props) override {
      rendered_summary = nct::format_rating_card_summary(nct::decode_rating_card_props(props));
      view->props.assign(props.begin(), props.end());
      ++view->updates;
    }
  };

  auto factory = std::make_shared<RatingCardFakeFactory>();
  Harness h;
  h.registry.add(std::string(nct::kRatingCardComponent), factory);

  Scene scene;
  const auto p1 = nv::native_component::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Release Readiness", 3, 5, true, "detailed", 0xFF0B9EF5u, 1.0}));
  const auto p2 = nv::native_component::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Audio Engine Latency", 4, 5, false, "compact", 0xFF81B910u, 0.55}));
  scene.resources = {p1, p2};
  scene.set_row(0u, nct::kRatingCardComponent, 1u);
  scene.set_row(1u, "LegacyUnregisteredBanner", 0u);
  scene.set_row(2u, "LegacyUnregisteredBanner", 0u);
  auto reader = scene.open();
  const uint32_t card_only[1] = {1u};
  h.mount(scene, reader, card_only);
  h.prepare(scene, reader, card_only);
  assert(factory->rendered_summary == "Release Readiness [3/5] detailed interactive");

  scene.resources[0] = p2;
  h.prepare(scene, reader, card_only);
  h.sync(reader, card_only);
  assert(factory->rendered_summary == "Audio Engine Latency [4/5] compact readonly");

  const auto ev_bytes = nct::encode_rate_event(5, 4, "cxx");
  assert(factory->last_emit("onRate", ev_bytes));
  assert(factory->last_emit("onReset", {}));
  assert(h.ctx.events.size() == 2u);
  assert(h.ctx.events[0].second == "onRate");
  const auto decoded = nct::decode_rate_event(h.ctx.payloads[0]);
  assert(decoded.has_value() && decoded->rating == 5 && decoded->previous_rating == 4 && decoded->source == "cxx");
  assert(h.ctx.events[1].second == "onReset" && h.ctx.payloads[1].empty());
  h.component.clear();
}

}  // namespace

int main() {
  test_registered_placeholder_update_recreate_and_destroy();
  test_registry_replaces_and_rejects_oversized_lookups();
  test_rating_card_dogfood_factory();
  std::puts("native_component_cxx_test: ok");
  return 0;
}
