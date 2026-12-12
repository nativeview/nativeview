#include <nv/context_menu/state.hpp>

#include <cassert>
#include <iostream>

int main() {
  using namespace nv::context_menu;

  MenuSpec spec{};
  spec.title = "Message";
  spec.preview = PreviewConfig{42u, 260.0f, 180.0f, 14.0f, PreviewCommitStyle::Pop};
  spec.auxiliary_preview_node_id = 99u;

  MenuItem act{};
  act.kind = kElementAction;
  act.id = 1u;
  act.flags = kActionAttrKeepsPresented;
  act.state = MenuItemState::On;
  act.title = "Pin";
  act.subtitle = "Keep visible";
  act.icon = "pin";
  spec.items.push_back(act);

  MenuItem sub{};
  sub.kind = kElementSubmenu;
  sub.id = 10u;
  sub.flags = kSubmenuOptDisplayInline | kSubmenuOptSingleSelection;
  sub.title = "Sort";
  MenuItem sub_act{};
  sub_act.kind = kElementAction;
  sub_act.id = 11u;
  sub_act.state = MenuItemState::Mixed;
  sub_act.title = "Date";
  sub.children.push_back(sub_act);
  spec.items.push_back(sub);

  MenuItem sep{};
  sep.kind = kElementSeparator;
  spec.items.push_back(sep);

  MenuItem def{};
  def.kind = kElementDeferred;
  def.id = 77u;
  spec.items.push_back(def);

  const auto bytes = encode_spec_bytes(spec);
  assert(!bytes.empty());

  MenuSpec decoded{};
  assert(decode_spec(bytes, decoded));
  assert(decoded == spec);

  // Corrupt version rejected.
  auto bad = bytes;
  bad[0] = 2u;
  MenuSpec rejected{};
  assert(!decode_spec(bad, rejected));

  // Truncated rejected.
  assert(!decode_spec(std::span<const uint8_t>(bytes.data(), bytes.size() - 4u), rejected));

  // Nested deferred inside ContextMenuDeferred rejected cleanly.
  const uint32_t cyclic_words[] = {kWireVersion, 1u, 1u, 77u, 1u, kElementDeferred, 77u};
  DeferredPayload cyclic_out{};
  assert(!decode_deferred(
      std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(cyclic_words), sizeof(cyclic_words)), cyclic_out));

  std::cout << "nv_context_menu_cxx_test: ok\n";
  return 0;
}
