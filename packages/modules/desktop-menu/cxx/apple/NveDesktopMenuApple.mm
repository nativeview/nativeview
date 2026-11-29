#import "NveDesktopMenuApple.hpp"

#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>

#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

#include <nve/desktop_menu/desktop_menu_common.hpp>

namespace {

using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::DesktopMenuHostRegistration;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::PredefinedMenuRole;
using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;

NSString* ns_string(std::string_view sv) {
  if (sv.empty()) return @"";
  return [[NSString alloc] initWithBytes:sv.data() length:sv.size() encoding:NSUTF8StringEncoding] ?: @"";
}

std::string to_std_string(NSString* s) {
  if (!s) return {};
  const char* utf8 = [s UTF8String];
  return utf8 ? std::string(utf8) : std::string();
}

struct MenuItemMeta {
  MenuEventSource source = MenuEventSource::AppMenuBar;
  uint64_t window_id = 0u;
  uint32_t item_id = 0u;
  MenuItemKind kind = MenuItemKind::Action;
  uint16_t radio_group = 0u;
  __unsafe_unretained NSMenu* parent_menu = nil;
};

struct PredefinedBinding {
  const char* default_title;
  const char* key_equiv;
  NSEventModifierFlags mods;
  SEL action;
};

PredefinedBinding resolve_predefined(PredefinedMenuRole role) {
  switch (role) {
    case PredefinedMenuRole::About:
      return {"About", "", 0, @selector(orderFrontStandardAboutPanel:)};
    case PredefinedMenuRole::Hide:
      return {"Hide", "h", NSEventModifierFlagCommand, @selector(hide:)};
    case PredefinedMenuRole::HideOthers:
      return {"Hide Others", "h", NSEventModifierFlagCommand | NSEventModifierFlagOption,
              @selector(hideOtherApplications:)};
    case PredefinedMenuRole::ShowAll:
      return {"Show All", "", 0, @selector(unhideAllApplications:)};
    case PredefinedMenuRole::Quit:
      return {"Quit", "q", NSEventModifierFlagCommand, @selector(terminate:)};
    case PredefinedMenuRole::Undo:
      return {"Undo", "z", NSEventModifierFlagCommand, @selector(undo:)};
    case PredefinedMenuRole::Redo:
      return {"Redo", "z", NSEventModifierFlagCommand | NSEventModifierFlagShift, @selector(redo:)};
    case PredefinedMenuRole::Cut:
      return {"Cut", "x", NSEventModifierFlagCommand, @selector(cut:)};
    case PredefinedMenuRole::Copy:
      return {"Copy", "c", NSEventModifierFlagCommand, @selector(copy:)};
    case PredefinedMenuRole::Paste:
      return {"Paste", "v", NSEventModifierFlagCommand, @selector(paste:)};
    case PredefinedMenuRole::SelectAll:
      return {"Select All", "a", NSEventModifierFlagCommand, @selector(selectAll:)};
    case PredefinedMenuRole::Minimize:
      return {"Minimize", "m", NSEventModifierFlagCommand, @selector(performMiniaturize:)};
    case PredefinedMenuRole::Zoom:
      return {"Zoom", "", 0, @selector(performZoom:)};
    case PredefinedMenuRole::FullScreen:
      return {"Toggle Full Screen", "f", NSEventModifierFlagCommand | NSEventModifierFlagControl,
              @selector(toggleFullScreen:)};
    case PredefinedMenuRole::CloseWindow:
      return {"Close Window", "w", NSEventModifierFlagCommand, @selector(performClose:)};
    case PredefinedMenuRole::None:
      break;
  }
  return {"", "", 0, nil};
}

void resolve_macos_accelerator(std::string_view spec, NSString* __autoreleasing* out_key,
                               NSEventModifierFlags* out_mods) {
  *out_key = @"";
  *out_mods = 0;
  const auto parsed = nve::desktop_menu::parse_accelerator(spec);
  if (!parsed.has_value()) return;
  NSEventModifierFlags mods = 0;
  if (parsed->ctrl) mods |= NSEventModifierFlagControl;
  if (parsed->alt) mods |= NSEventModifierFlagOption;
  if (parsed->shift) mods |= NSEventModifierFlagShift;
  if (parsed->meta || parsed->cmd_or_ctrl) mods |= NSEventModifierFlagCommand;
  *out_mods = mods;

  const std::string& k = parsed->key_upper;
  if (k.size() == 1) {
    char lower = static_cast<char>(std::tolower(static_cast<unsigned char>(k[0])));
    *out_key = [[NSString alloc] initWithBytes:&lower length:1 encoding:NSASCIIStringEncoding];
    return;
  }
  auto uni = [](unichar c) -> NSString* { return [NSString stringWithCharacters:&c length:1]; };
  if (k == "ENTER") *out_key = @"\r";
  else if (k == "ESCAPE") *out_key = uni(0x001B);
  else if (k == "TAB") *out_key = @"\t";
  else if (k == "SPACE") *out_key = @" ";
  else if (k == "BACKSPACE") *out_key = uni(0x0008);
  else if (k == "DELETE") *out_key = uni(NSDeleteFunctionKey);
  else if (k == "UP" || k == "ARROWUP") *out_key = uni(NSUpArrowFunctionKey);
  else if (k == "DOWN" || k == "ARROWDOWN") *out_key = uni(NSDownArrowFunctionKey);
  else if (k == "LEFT" || k == "ARROWLEFT") *out_key = uni(NSLeftArrowFunctionKey);
  else if (k == "RIGHT" || k == "ARROWRIGHT") *out_key = uni(NSRightArrowFunctionKey);
  else if (k == "HOME") *out_key = uni(NSHomeFunctionKey);
  else if (k == "END") *out_key = uni(NSEndFunctionKey);
  else if (k == "PAGEUP") *out_key = uni(NSPageUpFunctionKey);
  else if (k == "PAGEDOWN") *out_key = uni(NSPageDownFunctionKey);
  else if (k.size() >= 2 && k[0] == 'F') {
    const int fn = std::atoi(k.c_str() + 1);
    if (fn >= 1 && fn <= 24) *out_key = uni(static_cast<unichar>(NSF1FunctionKey + (fn - 1)));
  }
}

NSImage* image_from_rgba(uint32_t w, uint32_t h, const std::vector<uint8_t>& rgba, bool is_template) {
  if (rgba.empty() || w == 0u || h == 0u) return nil;
  NSBitmapImageRep* rep = [[NSBitmapImageRep alloc]
      initWithBitmapDataPlanes:NULL
                    pixelsWide:static_cast<NSInteger>(w)
                    pixelsHigh:static_cast<NSInteger>(h)
                 bitsPerSample:8
               samplesPerPixel:4
                      hasAlpha:YES
                      isPlanar:NO
                colorSpaceName:NSCalibratedRGBColorSpace
                   bytesPerRow:static_cast<NSInteger>(w * 4u)
                  bitsPerPixel:32];
  if (!rep || !rep.bitmapData) return nil;
  std::memcpy(rep.bitmapData, rgba.data(), rgba.size());
  NSImage* img = [[NSImage alloc] initWithSize:NSMakeSize(static_cast<CGFloat>(w), static_cast<CGFloat>(h))];
  [img addRepresentation:rep];
  [img setTemplate:(is_template ? YES : NO)];
  return img;
}

}  // namespace

@interface NveAppleMenuActionTarget : NSObject {
 @public
  NveDirectEventSink eventSink;
  NveSurfaceToken targetSurface;
  std::unordered_map<uintptr_t, MenuItemMeta> itemMeta;
}
- (void)onMenuItem:(NSMenuItem*)sender;
- (void)onTrayButton:(NSStatusBarButton*)sender;
@end

@implementation NveAppleMenuActionTarget

- (void)onMenuItem:(NSMenuItem*)sender {
  if (!sender) return;
  const auto it = self->itemMeta.find(reinterpret_cast<uintptr_t>((__bridge void*)sender));
  if (it == self->itemMeta.end()) return;
  const MenuItemMeta meta = it->second;
  if (meta.kind == MenuItemKind::Checkbox) {
    sender.state = (sender.state == NSControlStateValueOn) ? NSControlStateValueOff : NSControlStateValueOn;
  } else if (meta.kind == MenuItemKind::Radio && meta.radio_group != 0u && meta.parent_menu != nil) {
    for (NSMenuItem* sibling in meta.parent_menu.itemArray) {
      const auto sit = self->itemMeta.find(reinterpret_cast<uintptr_t>((__bridge void*)sibling));
      if (sit != self->itemMeta.end() && sit->second.kind == MenuItemKind::Radio &&
          sit->second.radio_group == meta.radio_group) {
        sibling.state = (sibling == sender) ? NSControlStateValueOn : NSControlStateValueOff;
      }
    }
  }
  (void)DesktopMenuHostRegistration::pushMenuAction(
      self->eventSink, self->targetSurface, meta.source, meta.window_id, meta.item_id);
}

- (void)onTrayButton:(NSStatusBarButton*)sender {
  if (!sender) return;
  const uint32_t tray_id = static_cast<uint32_t>(sender.tag);
  if (tray_id == 0u) return;
  NSEvent* ev = [NSApp currentEvent];
  TrayTrigger trigger = TrayTrigger::LeftClick;
  float x = 0.0f;
  float y = 0.0f;
  if (ev) {
    if (ev.type == NSEventTypeRightMouseUp || ev.type == NSEventTypeRightMouseDown) {
      trigger = TrayTrigger::RightClick;
    } else if (ev.clickCount >= 2) {
      trigger = TrayTrigger::DoubleClick;
    }
    x = static_cast<float>(ev.locationInWindow.x);
    y = static_cast<float>(ev.locationInWindow.y);
  }
  (void)DesktopMenuHostRegistration::pushTrayActivated(
      self->eventSink, self->targetSurface, tray_id, trigger, x, y);
}

@end

namespace nve::desktop_menu {

struct OwnedAppleMenu {
  NSMenu* root = nil;
  std::unordered_map<uint32_t, NSMenuItem*> by_id;
  std::vector<uintptr_t> registered_keys;
};

struct OwnedAppleTray {
  NSStatusItem* status_item = nil;
  OwnedAppleMenu menu;
};

struct AppleDesktopMenuHost::Impl {
  std::mutex mu;
  bool apply_to_nsapp = true;
  NveAppleMenuActionTarget* target = nil;
  OwnedAppleMenu app_menu;
  std::unordered_map<uint32_t, OwnedAppleTray> trays;

  Impl(NveDirectEventSink sink, bool apply_nsapp) : apply_to_nsapp(apply_nsapp) {
    target = [[NveAppleMenuActionTarget alloc] init];
    target->eventSink = sink;
    target->targetSurface = NveSurfaceToken{0u, 0u};
  }

  void clear_menu_registration(OwnedAppleMenu& m) {
    for (uintptr_t key : m.registered_keys) {
      target->itemMeta.erase(key);
    }
    m.registered_keys.clear();
    m.by_id.clear();
    m.root = nil;
  }

  OwnedAppleMenu build_menu(const std::vector<MenuItemSpec>& items, MenuEventSource source,
                            uint64_t window_id) {
    OwnedAppleMenu out;
    out.root = [[NSMenu alloc] initWithTitle:@""];
    out.root.autoenablesItems = NO;

    std::unordered_map<uint32_t, NSMenu*> menus_by_parent;
    menus_by_parent.emplace(0u, out.root);

    for (const auto& spec : items) {
      const auto pit = menus_by_parent.find(spec.parentId);
      if (pit == menus_by_parent.end()) {
        clear_menu_registration(out);
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "missing parent submenu");
      }
      NSMenu* parent_menu = pit->second;
      NSMenuItem* item = nil;
      if (spec.kind == MenuItemKind::Separator) {
        item = [NSMenuItem separatorItem];
      } else if (spec.kind == MenuItemKind::Predefined) {
        const auto bind = resolve_predefined(spec.role);
        NSString* title = spec.label.empty() ? [NSString stringWithUTF8String:bind.default_title]
                                             : ns_string(spec.label);
        NSString* key_eq = [NSString stringWithUTF8String:bind.key_equiv];
        item = [[NSMenuItem alloc] initWithTitle:title action:bind.action keyEquivalent:key_eq];
        if (bind.mods != 0) item.keyEquivalentModifierMask = bind.mods;
        item.target = nil;
        item.enabled = spec.enabled ? YES : NO;
        item.tag = static_cast<NSInteger>(spec.id);
      } else {
        NSString* title = ns_string(spec.label);
        NSString* key_eq = @"";
        NSEventModifierFlags mods = 0;
        resolve_macos_accelerator(spec.accelerator, &key_eq, &mods);
        SEL action = (spec.kind == MenuItemKind::Submenu) ? nil : @selector(onMenuItem:);
        item = [[NSMenuItem alloc] initWithTitle:title action:action keyEquivalent:key_eq];
        if (mods != 0) item.keyEquivalentModifierMask = mods;
        item.target = (spec.kind == MenuItemKind::Submenu) ? nil : target;
        item.enabled = spec.enabled ? YES : NO;
        item.tag = static_cast<NSInteger>(spec.id);
        if (spec.kind == MenuItemKind::Checkbox || spec.kind == MenuItemKind::Radio) {
          item.state = spec.checked ? NSControlStateValueOn : NSControlStateValueOff;
        }
        if (spec.kind == MenuItemKind::Submenu) {
          NSMenu* sub = [[NSMenu alloc] initWithTitle:title];
          sub.autoenablesItems = NO;
          item.submenu = sub;
          menus_by_parent.emplace(spec.id, sub);
        } else {
          const uintptr_t key = reinterpret_cast<uintptr_t>((__bridge void*)item);
          target->itemMeta[key] = MenuItemMeta{
              .source = source,
              .window_id = window_id,
              .item_id = spec.id,
              .kind = spec.kind,
              .radio_group = spec.radioGroup,
              .parent_menu = parent_menu,
          };
          out.registered_keys.push_back(key);
        }
      }
      [parent_menu addItem:item];
      out.by_id.emplace(spec.id, item);
    }
    return out;
  }

  NSMenuItem* find_item_locked(uint32_t item_id) const {
    if (const auto it = app_menu.by_id.find(item_id); it != app_menu.by_id.end()) {
      return it->second;
    }
    for (const auto& [_, tray] : trays) {
      if (const auto it = tray.menu.by_id.find(item_id); it != tray.menu.by_id.end()) {
        return it->second;
      }
    }
    return nil;
  }
};

AppleDesktopMenuHost::AppleDesktopMenuHost(NveDirectEventSink event_sink, bool apply_to_nsapp)
    : impl_(std::make_unique<Impl>(event_sink, apply_to_nsapp)) {}

AppleDesktopMenuHost::~AppleDesktopMenuHost() {
  if (!impl_) return;
  @autoreleasepool {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->clear_menu_registration(impl_->app_menu);
    NSStatusBar* bar = [NSStatusBar systemStatusBar];
    for (auto& [_, tray] : impl_->trays) {
      impl_->clear_menu_registration(tray.menu);
      if (tray.status_item) {
        [bar removeStatusItem:tray.status_item];
        tray.status_item = nil;
      }
    }
    impl_->trays.clear();
  }
}

void AppleDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->target->eventSink = sink;
}

void AppleDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->target->targetSurface = token;
}

DesktopMenuCapabilities AppleDesktopMenuHost::capabilities(NveSurfaceToken) {
  return DesktopMenuCapabilities{
      .hasAppMenuBar = true,
      .hasWindowMenuBar = false,
      .hasNativeContextMenu = true,
      .hasSystemTray = true,
  };
}

void AppleDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  @autoreleasepool {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->clear_menu_registration(impl_->app_menu);
    impl_->app_menu = impl_->build_menu(items, MenuEventSource::AppMenuBar, 0u);
    if (impl_->apply_to_nsapp && NSApp != nil) {
      [NSApp setMainMenu:impl_->app_menu.root];
    }
  }
}

void AppleDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t,
                                         const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "macOS uses global application menu bar");
}

void AppleDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  @autoreleasepool {
    std::lock_guard<std::mutex> lock(impl_->mu);
    NSMenuItem* item = impl_->find_item_locked(patch.itemId);
    if (!item) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
    }
    if (patch.label.has_value()) {
      item.title = ns_string(*patch.label);
    }
    if (patch.enabled.has_value()) {
      item.enabled = *patch.enabled ? YES : NO;
    }
    if (patch.checked.has_value()) {
      item.state = *patch.checked ? NSControlStateValueOn : NSControlStateValueOff;
    }
  }
}

void AppleDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  validate_context_menu_request(req);
  NveDirectEventSink sink{};
  NveSurfaceToken target_surface = surface;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    sink = impl_->target->eventSink;
    if (target_surface.surface_id == 0u) target_surface = impl_->target->targetSurface;
  }
  ContextMenuRequest req_copy = req;
  // Non-blocking: dispatch onto the next main run-loop turn outside all locks.
  dispatch_async(dispatch_get_main_queue(), ^{
    @autoreleasepool {
      NveAppleMenuActionTarget* local_target = [[NveAppleMenuActionTarget alloc] init];
      local_target->eventSink = sink;
      local_target->targetSurface = target_surface;

      NSMenu* root = [[NSMenu alloc] initWithTitle:@""];
      root.autoenablesItems = NO;
      std::unordered_map<uint32_t, NSMenu*> menus;
      menus.emplace(0u, root);
      for (const auto& spec : req_copy.items) {
        const auto pit = menus.find(spec.parentId);
        if (pit == menus.end()) continue;
        NSMenu* parent = pit->second;
        NSMenuItem* item = nil;
        if (spec.kind == MenuItemKind::Separator) {
          item = [NSMenuItem separatorItem];
        } else {
          NSString* title = ns_string(spec.label);
          NSString* key_eq = @"";
          NSEventModifierFlags mods = 0;
          resolve_macos_accelerator(spec.accelerator, &key_eq, &mods);
          SEL action = (spec.kind == MenuItemKind::Submenu) ? nil : @selector(onMenuItem:);
          item = [[NSMenuItem alloc] initWithTitle:title action:action keyEquivalent:key_eq];
          if (mods != 0) item.keyEquivalentModifierMask = mods;
          item.target = (spec.kind == MenuItemKind::Submenu) ? nil : local_target;
          item.enabled = spec.enabled ? YES : NO;
          item.tag = static_cast<NSInteger>(spec.id);
          if (spec.kind == MenuItemKind::Checkbox || spec.kind == MenuItemKind::Radio) {
            item.state = spec.checked ? NSControlStateValueOn : NSControlStateValueOff;
          }
          if (spec.kind == MenuItemKind::Submenu) {
            NSMenu* sub = [[NSMenu alloc] initWithTitle:title];
            sub.autoenablesItems = NO;
            item.submenu = sub;
            menus.emplace(spec.id, sub);
          } else {
            local_target->itemMeta[reinterpret_cast<uintptr_t>((__bridge void*)item)] = MenuItemMeta{
                .source = MenuEventSource::ContextMenu,
                .window_id = req_copy.windowId,
                .item_id = spec.id,
                .kind = spec.kind,
                .radio_group = spec.radioGroup,
                .parent_menu = parent,
            };
          }
        }
        [parent addItem:item];
      }

      NSView* view = [NSApp keyWindow].contentView;
      NSPoint pt = NSMakePoint(static_cast<CGFloat>(req_copy.x), static_cast<CGFloat>(req_copy.y));
      if (view && ![view isFlipped]) {
        pt.y = std::max<CGFloat>(0.0, view.bounds.size.height - pt.y);
      }
      (void)[root popUpMenuPositioningItem:nil atLocation:pt inView:view];
      (void)DesktopMenuHostRegistration::pushContextMenuClosed(sink, target_surface, req_copy.requestId);
    }
  });
}

void AppleDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  @autoreleasepool {
    std::lock_guard<std::mutex> lock(impl_->mu);
    auto& tray = impl_->trays[spec.trayId];
    if (!tray.status_item) {
      tray.status_item = [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
      if (!tray.status_item) {
        impl_->trays.erase(spec.trayId);
        throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSStatusBar unavailable");
      }
    }
    impl_->clear_menu_registration(tray.menu);
    if (!spec.menuItems.empty()) {
      tray.menu = impl_->build_menu(spec.menuItems, MenuEventSource::TrayMenu, 0u);
    }

    NSStatusBarButton* btn = tray.status_item.button;
    if (btn) {
      btn.toolTip = ns_string(spec.tooltip);
      btn.tag = static_cast<NSInteger>(spec.trayId);
      btn.image = image_from_rgba(spec.iconWidth, spec.iconHeight, spec.iconRgba, spec.isTemplate);
      if (tray.menu.root == nil) {
        btn.target = impl_->target;
        btn.action = @selector(onTrayButton:);
        [btn sendActionOn:(NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp)];
      } else {
        btn.target = nil;
        btn.action = nil;
      }
    }
    tray.status_item.menu = tray.menu.root;
  }
}

void AppleDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  @autoreleasepool {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const auto it = impl_->trays.find(trayId);
    if (it == impl_->trays.end()) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
    }
    impl_->clear_menu_registration(it->second.menu);
    if (it->second.status_item) {
      [[NSStatusBar systemStatusBar] removeStatusItem:it->second.status_item];
      it->second.status_item = nil;
    }
    impl_->trays.erase(it);
  }
}

void* AppleDesktopMenuHost::app_menu_handle() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return (__bridge void*)impl_->app_menu.root;
}

void* AppleDesktopMenuHost::item_handle(uint32_t item_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return (__bridge void*)impl_->find_item_locked(item_id);
}

void* AppleDesktopMenuHost::tray_item_handle(uint32_t tray_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  const auto it = impl_->trays.find(tray_id);
  return it != impl_->trays.end() ? (__bridge void*)it->second.status_item : nullptr;
}

std::string AppleDesktopMenuHost::item_title(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  NSMenuItem* item = impl_->find_item_locked(item_id);
  return item ? to_std_string(item.title) : std::string();
}

bool AppleDesktopMenuHost::item_enabled(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  NSMenuItem* item = impl_->find_item_locked(item_id);
  return item && item.enabled;
}

bool AppleDesktopMenuHost::item_checked(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  NSMenuItem* item = impl_->find_item_locked(item_id);
  return item && item.state == NSControlStateValueOn;
}

bool AppleDesktopMenuHost::perform_item_action(uint32_t item_id) {
  NSMenuItem* item = nil;
  NveAppleMenuActionTarget* target = nil;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    item = impl_->find_item_locked(item_id);
    target = impl_->target;
  }
  if (!item || !item.enabled) return false;
  if (item.target == target && item.action == @selector(onMenuItem:)) {
    [target onMenuItem:item];
    return true;
  }
  return false;
}

bool AppleDesktopMenuHost::perform_tray_click(uint32_t tray_id, TrayTrigger trigger, float x, float y) {
  NveDirectEventSink sink{};
  NveSurfaceToken surface{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->trays.find(tray_id) == impl_->trays.end()) return false;
    sink = impl_->target->eventSink;
    surface = impl_->target->targetSurface;
  }
  return DesktopMenuHostRegistration::pushTrayActivated(sink, surface, tray_id, trigger, x, y) >= 0;
}

}  // namespace nve::desktop_menu
