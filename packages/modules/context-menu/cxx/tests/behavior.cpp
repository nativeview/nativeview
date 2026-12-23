#include <nv/context_menu/accessory_layout.hpp>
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

  // Accessory geometry solver: anchoring, alignment, RTL mirroring, sibling stacking, viewport clamping.
  {
    const AccessoryRect preview{100.0f, 120.0f, 200.0f, 100.0f};
    const AccessoryRect menu{100.0f, 240.0f, 220.0f, 180.0f};
    const AccessoryRect viewport{0.0f, 0.0f, 400.0f, 500.0f};

    const std::vector<MenuAccessory> accs = {
        MenuAccessory{1u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Center, 0.0f, -12.0f, true},
        MenuAccessory{2u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Start, 0.0f, -12.0f, true},
        MenuAccessory{3u, AccessoryLocation::Menu, AccessoryEdge::Bottom, AccessoryAlignment::End, -4.0f, 8.0f, false},
        MenuAccessory{4u, AccessoryLocation::Preview, AccessoryEdge::Trailing, AccessoryAlignment::Center, 10.0f, 0.0f, true},
    };
    const std::vector<AccessorySize> sizes = {
        {120.0f, 36.0f},
        {80.0f, 30.0f},
        {100.0f, 32.0f},
        {90.0f, 40.0f},
    };
    const auto ltr = compute_accessory_rects(accs, sizes, preview, menu, viewport, 8.0f, false, 1.0f);
    assert(ltr.size() == 4u);
    assert((ltr[0] == AccessoryRect{140.0f, 72.0f, 120.0f, 36.0f}));
    assert((ltr[1] == AccessoryRect{100.0f, 34.0f, 80.0f, 30.0f}));
    assert((ltr[2] == AccessoryRect{216.0f, 428.0f, 100.0f, 32.0f}));
    assert((ltr[3] == AccessoryRect{302.0f, 150.0f, 90.0f, 40.0f}));

    const std::vector<MenuAccessory> rtl_accs = {
        MenuAccessory{10u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Start, 0.0f, 0.0f, true},
        MenuAccessory{11u, AccessoryLocation::Preview, AccessoryEdge::Leading, AccessoryAlignment::End, -8.0f, 0.0f, true},
        MenuAccessory{12u, AccessoryLocation::Preview, AccessoryEdge::Trailing, AccessoryAlignment::Center, 10.0f, 0.0f, true},
    };
    const std::vector<AccessorySize> rtl_sizes = {{60.0f, 24.0f}, {50.0f, 30.0f}, {40.0f, 20.0f}};
    const auto rtl = compute_accessory_rects(rtl_accs, rtl_sizes, preview, menu, viewport, 8.0f, true, 1.0f);
    assert(rtl.size() == 3u);
    assert((rtl[0] == AccessoryRect{240.0f, 96.0f, 60.0f, 24.0f}));
    assert((rtl[1] == AccessoryRect{308.0f, 190.0f, 50.0f, 30.0f}));
    assert((rtl[2] == AccessoryRect{50.0f, 160.0f, 40.0f, 20.0f}));

    // Preview fallback to menu + scale=2 clamping.
    const std::vector<MenuAccessory> fb_accs = {
        MenuAccessory{12u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Start, -500.0f, -500.0f, true},
    };
    const auto scaled = compute_accessory_rects(
        fb_accs, {}, AccessoryRect{}, AccessoryRect{200.0f, 240.0f, 400.0f, 300.0f},
        AccessoryRect{0.0f, 0.0f, 800.0f, 1000.0f}, 12.0f, false, 2.0f);
    assert(scaled.size() == 1u);
    assert((scaled[0] == AccessoryRect{24.0f, 24.0f, 240.0f, 72.0f}));
  }

  // ContextMenuResolvedState dismiss_revision equality sensitivity.
  {
    ContextMenuResolvedState a{};
    ContextMenuResolvedState b{};
    assert(a == b);
    b.dismiss_revision = 1u;
    assert(!(a == b));
  }

  std::cout << "nv_context_menu_cxx_test: ok\n";
  return 0;
}
