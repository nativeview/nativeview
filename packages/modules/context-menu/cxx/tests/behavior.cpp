#include <nv/context_menu/state.hpp>

#include <cassert>
#include <iostream>

int main() {
  using namespace nv::context_menu;

  MenuSpec spec{};
  spec.title = "Message";
  spec.preview = PreviewConfig{42u, 260.0f, 180.0f, 14.0f, PreviewCommitStyle::Pop};
  spec.accessories.push_back(MenuAccessory{
      99u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Center, 0.0f, -12.0f, true});
  spec.accessories.push_back(MenuAccessory{
      100u, AccessoryLocation::Menu, AccessoryEdge::Bottom, AccessoryAlignment::End, -4.0f, 8.0f, false});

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

  // Corrupt version (including wire v1) rejected.
  auto bad = bytes;
  bad[0] = 1u;
  MenuSpec rejected{};
  assert(!decode_spec(bad, rejected));

  // Flag/count mismatch rejected.
  auto bad_acc_count = bytes;
  bad_acc_count[8] = 0u;
  assert(!decode_spec(bad_acc_count, rejected));

  // Reserved upper bit in packed accessory meta rejected.
  auto bad_acc_bits = bytes;
  bad_acc_bits[(kSpecHeaderWords + 1u) * 4u + 3u] |= 0x02u;
  assert(!decode_spec(bad_acc_bits, rejected));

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
