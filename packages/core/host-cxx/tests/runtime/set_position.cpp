// Live `libnv_runtime` tests of where a node says it is among others (`nv.set_semantics`), and of what is counted where it
// does not say so.
#include <cstdio>
#include <vector>

#include "../check.h"
#include "nv/host/testing/recorder.hpp"

namespace {

using namespace nv::host;
using Harness = testing::TreeHarness<testing::Recorder>;

constexpr uint32_t kUnset[2] = {0u, 0u};
constexpr uint8_t kEffects[2] = {0x20u, 0x20u};
constexpr std::string_view kName = "nv.set_semantics";
/// The table as an app declares it.
constexpr NvTableDesc kTable = {Key64::of("nv.set_semantics").value, 1u, kName.data(), static_cast<uint32_t>(kName.size()),
                                1u, 2u, 2u, 0u, 0u, 0u, kUnset, kEffects};

struct Place {
  uint32_t at, of;
  bool operator==(const Place&) const = default;
};

Place place(Harness& h, uint32_t id) {
  auto g = h.host->runtime().acquire_scene();
  CHECK(g.has_value());
  if (!g) return {};
  SceneTables t;
  t.bind(g->reader());
  const NodeData n = read_node(g->reader(), t, id, TextStyle{});
  return {n.a11y.pos_in_set, n.a11y.set_size};
}

void say(Nv02Writer& w, uint32_t id, Place place) {
  CHECK(w.set(id, kTable, kPosInSet, place.at));
  CHECK(w.set(id, kTable, kSetSize, place.of));
}

void test_a_node_says_where_it_is() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  Nv02Writer& w = h.w;
  for (uint32_t id = 1u; id <= 9u; ++id) w.create(id);
  const auto role = [&](uint32_t id, uint32_t role) { CHECK(w.set(id, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, role)); };
  role(2u, NV_ARIA_ROLE_LIST);
  for (const uint32_t id : {3u, 4u, 5u}) role(id, NV_ARIA_ROLE_LIST_ITEM);
  role(6u, NV_ARIA_ROLE_TREE);
  for (const uint32_t id : {7u, 8u}) role(id, NV_ARIA_ROLE_TREE_ITEM);
  role(9u, NV_ARIA_ROLE_OPTION);
  w.set_children(1u, std::vector<uint32_t>{2u, 6u, 9u});
  w.set_children(2u, std::vector<uint32_t>{3u, 4u, 5u});
  w.set_children(6u, std::vector<uint32_t>{7u, 8u});

  // Nobody says anything: only the items of a list are counted.
  CHECK(h.submit());
  CHECK((place(h, 3u) == Place{1u, 3u}) && (place(h, 5u) == Place{3u, 3u}));
  CHECK((place(h, 7u) == Place{0u, 0u}) && (place(h, 9u) == Place{0u, 0u}));

  // A list that has only the items on the screen says where they are. What it leaves out is counted.
  say(w, 3u, {12u, 240u});
  say(w, 4u, {7u, 0u});
  say(w, 5u, {0u, 9u});
  say(w, 7u, {2u, 53u});
  say(w, 9u, {4u, 0u});
  CHECK(h.submit());
  CHECK((place(h, 3u) == Place{12u, 240u}));
  CHECK((place(h, 4u) == Place{7u, 3u}));
  CHECK((place(h, 5u) == Place{3u, 9u}));
  CHECK((place(h, 7u) == Place{2u, 53u}));
  CHECK((place(h, 8u) == Place{0u, 0u}));
  CHECK((place(h, 9u) == Place{4u, 0u}));

  // The node is drawn again when nothing but its place changes, and it can stop to say it.
  (void)h.sync();
  const int before = h.rec.views.at(7u).updates;
  say(w, 7u, {3u, 53u});
  CHECK(h.submit());
  (void)h.sync();
  CHECK(h.rec.views.at(7u).updates == before + 1);
  CHECK((place(h, 7u) == Place{3u, 53u}));
  w.detach(3u, kTable);
  CHECK(h.submit());
  CHECK((place(h, 3u) == Place{1u, 3u}));
}

}  // namespace

int main() {
  test_a_node_says_where_it_is();
  if (g_failures != 0) { fprintf(stderr, "nv_host_runtime_set_position_test: %d failure(s)\n", g_failures); return 1; }
  printf("nv_host_runtime_set_position_test: ok\n");
  return 0;
}
