#import "NveDesktopMenuApple.hpp"

#import <Foundation/Foundation.h>
#include <TargetConditionals.h>

#include <nve/desktop_menu/desktop_menu_common.hpp>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>

#include <algorithm>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <mutex>
#include <optional>
#include <type_traits>
#include <unordered_map>
#include <utility>
#include <vector>

namespace {

using nve::desktop_menu::SinkGuard;
using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::PredefinedMenuRole;
using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;

template <typename Fn>
auto run_on_main_sync(Fn&& fn) -> std::invoke_result_t<Fn> {
  if ([NSThread isMainThread]) {
    return fn();
  }
  using R = std::invoke_result_t<Fn>;
  std::exception_ptr ex;
  auto* ex_ptr = &ex;
  auto* fn_ptr = &fn;
  if constexpr (std::is_void_v<R>) {
    dispatch_sync(dispatch_get_main_queue(), ^{
      try {
        (*fn_ptr)();
      } catch (...) {
        *ex_ptr = std::current_exception();
      }
    });
    if (ex) std::rethrow_exception(ex);
  } else {
    std::optional<R> res;
    auto* res_ptr = &res;
    dispatch_sync(dispatch_get_main_queue(), ^{
      try {
        res_ptr->emplace((*fn_ptr)());
      } catch (...) {
        *ex_ptr = std::current_exception();
      }
    });
    if (ex) std::rethrow_exception(ex);
    return std::move(*res);
  }
}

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
  __weak NSMenu* parent_menu = nil;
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
  else if (k == "INSERT") *out_key = uni(NSInsertFunctionKey);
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
                  bitmapFormat:NSBitmapFormatAlphaNonpremultiplied
                   bytesPerRow:static_cast<NSInteger>(w * 4u)
                  bitsPerPixel:32];
  if (!rep || !rep.bitmapData) return nil;
  std::memcpy(rep.bitmapData, rgba.data(), rgba.size());
  // Clamp high-DPI Retina tray images (> 22 px) proportionally to 18 pt so 36x36 @2x renders crisp.
  const CGFloat max_dim = static_cast<CGFloat>(std::max(w, h));
  const CGFloat scale = (max_dim > 22.0) ? (18.0 / max_dim) : 1.0;
  NSImage* img = [[NSImage alloc] initWithSize:NSMakeSize(static_cast<CGFloat>(w) * scale,
                                                          static_cast<CGFloat>(h) * scale)];
  [img addRepresentation:rep];
  [img setTemplate:(is_template ? YES : NO)];
  return img;
}

struct ActivePopups {
  std::mutex mu;
  std::vector<__weak NSMenu*> menus;

  void add(NSMenu* m) {
    if (!m) return;
    std::lock_guard<std::mutex> lock(mu);
    menus.push_back(m);
  }

  void remove(NSMenu* m) {
    std::lock_guard<std::mutex> lock(mu);
    menus.erase(std::remove_if(menus.begin(), menus.end(),
                               [m](__weak NSMenu* cur) { return cur == nil || cur == m; }),
                menus.end());
  }

  // Must run on the AppKit main thread.
  void cancel_all_on_main() {
    std::vector<NSMenu*> strong_list;
    {
      std::lock_guard<std::mutex> lock(mu);
      for (__weak NSMenu* m : menus) {
        if (NSMenu* strong = m) strong_list.push_back(strong);
      }
      menus.clear();
    }
    for (NSMenu* m : strong_list) {
      [m cancelTrackingWithoutAnimation];
    }
  }
};

}  // namespace

@interface NveAppleMenuActionTarget : NSObject {
 @public
  std::shared_ptr<SinkGuard> sinkGuard;
  NveSurfaceToken surfaceOverride;
  std::unordered_map<uintptr_t, MenuItemMeta> itemMeta;
}
- (void)onMenuItem:(NSMenuItem*)sender;
- (void)onTrayButton:(NSStatusBarButton*)sender;
@end

@implementation NveAppleMenuActionTarget

- (void)onMenuItem:(NSMenuItem*)sender {
  if (!sender || !self->sinkGuard) return;
  const auto it = self->itemMeta.find(reinterpret_cast<uintptr_t>((__bridge void*)sender));
  if (it == self->itemMeta.end()) return;
  const MenuItemMeta meta = it->second;
  if (meta.kind == MenuItemKind::Checkbox) {
    sender.state = (sender.state == NSControlStateValueOn) ? NSControlStateValueOff : NSControlStateValueOn;
  } else if (meta.kind == MenuItemKind::Radio && meta.radio_group != 0u) {
    if (NSMenu* parent = meta.parent_menu) {
      for (NSMenuItem* sibling in parent.itemArray) {
        const auto sit = self->itemMeta.find(reinterpret_cast<uintptr_t>((__bridge void*)sibling));
        if (sit != self->itemMeta.end() && sit->second.kind == MenuItemKind::Radio &&
            sit->second.radio_group == meta.radio_group) {
          sibling.state = (sibling == sender) ? NSControlStateValueOn : NSControlStateValueOff;
        }
      }
    }
  }
  (void)self->sinkGuard->emit_menu_action(meta.source, meta.window_id, meta.item_id, self->surfaceOverride);
}

- (void)onTrayButton:(NSStatusBarButton*)sender {
  if (!sender || !self->sinkGuard) return;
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
  (void)self->sinkGuard->emit_tray_activated(tray_id, trigger, x, y, self->surfaceOverride);
}

@end

namespace nve::desktop_menu {
namespace {

struct OwnedAppleMenu {
  NSMenu* root = nil;
  std::unordered_map<uint32_t, NSMenuItem*> by_id;
  std::vector<uintptr_t> registered_keys;
};

void clear_owned_menu_on_main(OwnedAppleMenu& m, NveAppleMenuActionTarget* tgt) {
  for (auto& [_, item] : m.by_id) {
    if (item != nil && tgt != nil && item.target == tgt) {
      item.target = nil;
      item.action = nil;
    }
  }
  if (tgt != nil) {
    for (uintptr_t key : m.registered_keys) {
      tgt->itemMeta.erase(key);
    }
  }
  m.registered_keys.clear();
  m.by_id.clear();
  m.root = nil;
}

OwnedAppleMenu build_apple_menu_on_main(const std::vector<MenuItemSpec>& items,
                                        MenuEventSource source, uint64_t window_id,
                                        NveAppleMenuActionTarget* tgt) {
  OwnedAppleMenu out;
  out.root = [[NSMenu alloc] initWithTitle:@""];
  out.root.autoenablesItems = NO;

  std::unordered_map<uint32_t, NSMenu*> menus_by_parent;
  menus_by_parent.emplace(0u, out.root);

  for (const auto& spec : items) {
    const auto pit = menus_by_parent.find(spec.parentId);
    if (pit == menus_by_parent.end()) {
      clear_owned_menu_on_main(out, tgt);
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
      if (key_eq.length > 0) item.keyEquivalentModifierMask = bind.mods;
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
      // Always assign modifier mask when a keyEquivalent is present (even when mods == 0, e.g. F5/Escape)
      // because AppKit defaults non-empty keyEquivalents to NSEventModifierFlagCommand.
      if (key_eq.length > 0) item.keyEquivalentModifierMask = mods;
      item.target = (spec.kind == MenuItemKind::Submenu) ? nil : tgt;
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
        tgt->itemMeta[key] = MenuItemMeta{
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

}  // namespace

struct OwnedAppleTray {
  NSStatusItem* status_item = nil;
  OwnedAppleMenu menu;
};

struct AppleDesktopMenuHost::Impl {
  mutable std::mutex mu;
  bool apply_to_nsapp = true;
  std::shared_ptr<SinkGuard> sink_guard;
  std::shared_ptr<ActivePopups> active_popups;
  NveAppleMenuActionTarget* target = nil;
  OwnedAppleMenu app_menu;
  std::unordered_map<uint32_t, OwnedAppleTray> trays;

  Impl(NveDirectEventSink sink, bool apply_nsapp)
      : apply_to_nsapp(apply_nsapp),
        sink_guard(std::make_shared<SinkGuard>(sink)),
        active_popups(std::make_shared<ActivePopups>()) {
    target = [[NveAppleMenuActionTarget alloc] init];
    target->sinkGuard = sink_guard;
    target->surfaceOverride = NveSurfaceToken{0u, 0u};
  }

  std::vector<NSMenuItem*> find_all_items_locked(uint32_t item_id) const {
    std::vector<NSMenuItem*> out;
    if (const auto it = app_menu.by_id.find(item_id); it != app_menu.by_id.end() && it->second != nil) {
      out.push_back(it->second);
    }
    for (const auto& [_, tray] : trays) {
      if (const auto it = tray.menu.by_id.find(item_id); it != tray.menu.by_id.end() && it->second != nil) {
        out.push_back(it->second);
      }
    }
    return out;
  }

  NSMenuItem* find_first_item_locked(uint32_t item_id) const {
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

  void teardown_all() noexcept {
    // Immediately block any queued context menu or AppKit callback from using a stale sink_ctx.
    sink_guard->invalidate();

    NSMenu* old_app_root = nil;
    OwnedAppleMenu old_app_menu;
    std::vector<OwnedAppleTray> old_trays;
    NveAppleMenuActionTarget* tgt = nil;
    const bool detach_nsapp = apply_to_nsapp;
    auto popups = active_popups;
    {
      std::lock_guard<std::mutex> lock(mu);
      old_app_root = app_menu.root;
      old_app_menu = std::move(app_menu);
      app_menu = OwnedAppleMenu{};
      old_trays.reserve(trays.size());
      for (auto& [_, t] : trays) {
        old_trays.push_back(std::move(t));
      }
      trays.clear();
      tgt = target;
    }

    auto cleanup = [detach_nsapp, old_app_root,
                    old_app = std::make_shared<OwnedAppleMenu>(std::move(old_app_menu)),
                    old_t = std::make_shared<std::vector<OwnedAppleTray>>(std::move(old_trays)),
                    tgt, popups]() {
      @autoreleasepool {
        if (popups) popups->cancel_all_on_main();
        if (detach_nsapp && NSApp != nil && old_app_root != nil && [NSApp mainMenu] == old_app_root) {
          [NSApp setMainMenu:nil];
        }
        clear_owned_menu_on_main(*old_app, tgt);
        NSStatusBar* bar = [NSStatusBar systemStatusBar];
        for (auto& tray : *old_t) {
          clear_owned_menu_on_main(tray.menu, tgt);
          if (tray.status_item != nil) {
            NSStatusBarButton* btn = tray.status_item.button;
            if (btn != nil) {
              btn.target = nil;
              btn.action = nil;
            }
            tray.status_item.menu = nil;
            [bar removeStatusItem:tray.status_item];
            tray.status_item = nil;
          }
        }
        old_t->clear();
      }
    };

    if ([NSThread isMainThread]) {
      cleanup();
    } else if (old_app_root != nil || !old_trays.empty()) {
      dispatch_async(dispatch_get_main_queue(), ^{
        cleanup();
      });
    }
  }
};

AppleDesktopMenuHost::AppleDesktopMenuHost(NveDirectEventSink event_sink, bool apply_to_nsapp)
    : impl_(std::make_unique<Impl>(event_sink, apply_to_nsapp)) {}

AppleDesktopMenuHost::~AppleDesktopMenuHost() {
  shutdown();
}

void AppleDesktopMenuHost::shutdown() noexcept {
  if (impl_) impl_->teardown_all();
}

void AppleDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (impl_) impl_->sink_guard->set_sink(sink);
}

void AppleDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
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
  run_on_main_sync([&] {
    @autoreleasepool {
      std::lock_guard<std::mutex> lock(impl_->mu);
      NSMenu* prev_root = impl_->app_menu.root;
      clear_owned_menu_on_main(impl_->app_menu, impl_->target);
      impl_->app_menu = build_apple_menu_on_main(items, MenuEventSource::AppMenuBar, 0u, impl_->target);
      if (impl_->apply_to_nsapp && NSApp != nil) {
        if (items.empty() && [NSApp mainMenu] == prev_root) {
          [NSApp setMainMenu:nil];
        } else {
          [NSApp setMainMenu:impl_->app_menu.root];
        }
      }
    }
  });
}

void AppleDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t,
                                         const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "macOS uses global application menu bar");
}

void AppleDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  run_on_main_sync([&] {
    @autoreleasepool {
      std::lock_guard<std::mutex> lock(impl_->mu);
      auto items = impl_->find_all_items_locked(patch.itemId);
      if (items.empty()) {
        throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
      }
      for (NSMenuItem* item : items) {
        if (patch.label.has_value()) {
          NSString* title = ns_string(*patch.label);
          item.title = title;
          if (item.submenu != nil) {
            item.submenu.title = title;
          }
        }
        if (patch.enabled.has_value()) {
          item.enabled = *patch.enabled ? YES : NO;
        }
        if (patch.checked.has_value()) {
          item.state = *patch.checked ? NSControlStateValueOn : NSControlStateValueOff;
        }
      }
    }
  });
}

void AppleDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  validate_context_menu_request(req);
  auto guard = impl_->sink_guard;
  auto popups = impl_->active_popups;
  ContextMenuRequest req_copy = req;
  // Non-blocking: dispatch onto the next main run-loop turn outside all locks.
  dispatch_async(dispatch_get_main_queue(), ^{
    if (!guard->is_alive()) return;
    @autoreleasepool {
      NveAppleMenuActionTarget* local_target = [[NveAppleMenuActionTarget alloc] init];
      local_target->sinkGuard = guard;
      local_target->surfaceOverride = surface;

      OwnedAppleMenu built;
      try {
        built = build_apple_menu_on_main(req_copy.items, MenuEventSource::ContextMenu,
                                         req_copy.windowId, local_target);
      } catch (...) {
        (void)guard->emit_context_menu_closed(req_copy.requestId, surface);
        return;
      }

      NSView* view = [NSApp keyWindow].contentView;
      NSPoint pt = NSMakePoint(static_cast<CGFloat>(req_copy.x), static_cast<CGFloat>(req_copy.y));
      if (view && ![view isFlipped]) {
        pt.y = std::max<CGFloat>(0.0, view.bounds.size.height - pt.y);
      }
      popups->add(built.root);
      (void)[built.root popUpMenuPositioningItem:nil atLocation:pt inView:view];
      popups->remove(built.root);
      clear_owned_menu_on_main(built, local_target);
      (void)guard->emit_context_menu_closed(req_copy.requestId, surface);
    }
  });
}

void AppleDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  run_on_main_sync([&] {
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
      clear_owned_menu_on_main(tray.menu, impl_->target);
      if (!spec.menuItems.empty()) {
        tray.menu = build_apple_menu_on_main(spec.menuItems, MenuEventSource::TrayMenu, 0u, impl_->target);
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
  });
}

void AppleDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  run_on_main_sync([&] {
    @autoreleasepool {
      std::lock_guard<std::mutex> lock(impl_->mu);
      const auto it = impl_->trays.find(trayId);
      if (it == impl_->trays.end()) {
        throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
      }
      clear_owned_menu_on_main(it->second.menu, impl_->target);
      if (it->second.status_item) {
        NSStatusBarButton* btn = it->second.status_item.button;
        if (btn != nil) {
          btn.target = nil;
          btn.action = nil;
        }
        it->second.status_item.menu = nil;
        [[NSStatusBar systemStatusBar] removeStatusItem:it->second.status_item];
        it->second.status_item = nil;
      }
      impl_->trays.erase(it);
    }
  });
}

void* AppleDesktopMenuHost::app_menu_handle() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return (__bridge void*)impl_->app_menu.root;
}

void* AppleDesktopMenuHost::item_handle(uint32_t item_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return (__bridge void*)impl_->find_first_item_locked(item_id);
}

void* AppleDesktopMenuHost::tray_item_handle(uint32_t tray_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  const auto it = impl_->trays.find(tray_id);
  return it != impl_->trays.end() ? (__bridge void*)it->second.status_item : nullptr;
}

std::string AppleDesktopMenuHost::item_title(uint32_t item_id) const {
  return run_on_main_sync([&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    NSMenuItem* item = impl_->find_first_item_locked(item_id);
    return item ? to_std_string(item.title) : std::string();
  });
}

bool AppleDesktopMenuHost::item_enabled(uint32_t item_id) const {
  return run_on_main_sync([&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    NSMenuItem* item = impl_->find_first_item_locked(item_id);
    return item && item.enabled;
  });
}

bool AppleDesktopMenuHost::item_checked(uint32_t item_id) const {
  return run_on_main_sync([&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    NSMenuItem* item = impl_->find_first_item_locked(item_id);
    return item && item.state == NSControlStateValueOn;
  });
}

std::string AppleDesktopMenuHost::item_key_equivalent(uint32_t item_id) const {
  return run_on_main_sync([&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    NSMenuItem* item = impl_->find_first_item_locked(item_id);
    return item ? to_std_string(item.keyEquivalent) : std::string();
  });
}

uint64_t AppleDesktopMenuHost::item_modifier_mask(uint32_t item_id) const {
  return run_on_main_sync([&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    NSMenuItem* item = impl_->find_first_item_locked(item_id);
    return item ? static_cast<uint64_t>(item.keyEquivalentModifierMask) : 0ull;
  });
}

bool AppleDesktopMenuHost::perform_item_action(uint32_t item_id) {
  return run_on_main_sync([&] {
    NSMenuItem* item = nil;
    NveAppleMenuActionTarget* target = nil;
    {
      std::lock_guard<std::mutex> lock(impl_->mu);
      item = impl_->find_first_item_locked(item_id);
      target = impl_->target;
    }
    if (!item || !item.enabled) return false;
    if (item.target == target && item.action == @selector(onMenuItem:)) {
      [target onMenuItem:item];
      return true;
    }
    return false;
  });
}

bool AppleDesktopMenuHost::perform_tray_click(uint32_t tray_id, TrayTrigger trigger, float x, float y) {
  std::shared_ptr<SinkGuard> guard;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->trays.find(tray_id) == impl_->trays.end()) return false;
    guard = impl_->sink_guard;
  }
  return guard && guard->emit_tray_activated(tray_id, trigger, x, y);
}

}  // namespace nve::desktop_menu

#else  // !TARGET_OS_OSX (iOS / tvOS / watchOS / visionOS)

namespace nve::desktop_menu {

struct AppleDesktopMenuHost::Impl {
  std::shared_ptr<SinkGuard> sink_guard;
  explicit Impl(NveDirectEventSink sink) : sink_guard(std::make_shared<SinkGuard>(sink)) {}
};

AppleDesktopMenuHost::AppleDesktopMenuHost(NveDirectEventSink event_sink, bool)
    : impl_(std::make_unique<Impl>(event_sink)) {}

AppleDesktopMenuHost::~AppleDesktopMenuHost() { shutdown(); }
void AppleDesktopMenuHost::shutdown() noexcept {
  if (impl_) impl_->sink_guard->invalidate();
}
void AppleDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (impl_) impl_->sink_guard->set_sink(sink);
}
void AppleDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
}

nve::hybrid::DesktopMenuCapabilities AppleDesktopMenuHost::capabilities(NveSurfaceToken) {
  return nve::hybrid::DesktopMenuCapabilities{false, false, false, false};
}
void AppleDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<nve::hybrid::MenuItemSpec>& items) {
  validate_menu_items(items);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "desktop-menu is unavailable on iOS");
}
void AppleDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t, const std::vector<nve::hybrid::MenuItemSpec>& items) {
  validate_menu_items(items);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "desktop-menu is unavailable on iOS");
}
void AppleDesktopMenuHost::updateItem(NveSurfaceToken, const nve::hybrid::MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "desktop-menu is unavailable on iOS");
}
void AppleDesktopMenuHost::showContextMenu(NveSurfaceToken, const nve::hybrid::ContextMenuRequest& req) {
  validate_context_menu_request(req);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "desktop-menu is unavailable on iOS");
}
void AppleDesktopMenuHost::setTrayIcon(NveSurfaceToken, const nve::hybrid::TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "desktop-menu is unavailable on iOS");
}
void AppleDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "desktop-menu is unavailable on iOS");
}

void* AppleDesktopMenuHost::app_menu_handle() const noexcept { return nullptr; }
void* AppleDesktopMenuHost::item_handle(uint32_t) const noexcept { return nullptr; }
void* AppleDesktopMenuHost::tray_item_handle(uint32_t) const noexcept { return nullptr; }
std::string AppleDesktopMenuHost::item_title(uint32_t) const { return {}; }
bool AppleDesktopMenuHost::item_enabled(uint32_t) const { return false; }
bool AppleDesktopMenuHost::item_checked(uint32_t) const { return false; }
std::string AppleDesktopMenuHost::item_key_equivalent(uint32_t) const { return {}; }
uint64_t AppleDesktopMenuHost::item_modifier_mask(uint32_t) const { return 0ull; }
bool AppleDesktopMenuHost::perform_item_action(uint32_t) { return false; }
bool AppleDesktopMenuHost::perform_tray_click(uint32_t, nve::hybrid::TrayTrigger, float, float) { return false; }

}  // namespace nve::desktop_menu
#endif
