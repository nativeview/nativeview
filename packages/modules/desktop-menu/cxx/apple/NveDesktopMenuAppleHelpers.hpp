// Internal macOS AppKit helpers for `NveDesktopMenuApple.mm` (included only under `#if TARGET_OS_OSX`).
#pragma once

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <CoreFoundation/CoreFoundation.h>
#import <dispatch/dispatch.h>

#include <algorithm>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <vector>

#include <nve/desktop_menu/desktop_menu_common.hpp>

namespace nve::desktop_menu::apple_detail {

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

inline NSString* ns_string(std::string_view sv) {
  if (sv.empty()) return @"";
  return [[NSString alloc] initWithBytes:sv.data() length:sv.size() encoding:NSUTF8StringEncoding] ?: @"";
}

inline std::string to_std_string(NSString* s) {
  if (!s) return {};
  const char* utf8 = [s UTF8String];
  return utf8 ? std::string(utf8) : std::string();
}

struct MenuItemMeta {
  nve::hybrid::MenuEventSource source = nve::hybrid::MenuEventSource::AppMenuBar;
  uint64_t window_id = 0u;
  uint32_t item_id = 0u;
  nve::hybrid::MenuItemKind kind = nve::hybrid::MenuItemKind::Action;
  uint16_t radio_group = 0u;
  __weak NSMenu* parent_menu = nil;
};

struct PredefinedBinding {
  const char* default_title;
  const char* key_equiv;
  NSEventModifierFlags mods;
  SEL action;
};

inline PredefinedBinding resolve_predefined(nve::hybrid::PredefinedMenuRole role) {
  using R = nve::hybrid::PredefinedMenuRole;
  switch (role) {
    case R::About:
      return {"About", "", 0, @selector(orderFrontStandardAboutPanel:)};
    case R::Hide:
      return {"Hide", "h", NSEventModifierFlagCommand, @selector(hide:)};
    case R::HideOthers:
      return {"Hide Others", "h", NSEventModifierFlagCommand | NSEventModifierFlagOption,
              @selector(hideOtherApplications:)};
    case R::ShowAll:
      return {"Show All", "", 0, @selector(unhideAllApplications:)};
    case R::Quit:
      return {"Quit", "q", NSEventModifierFlagCommand, @selector(terminate:)};
    case R::Undo:
      return {"Undo", "z", NSEventModifierFlagCommand, @selector(undo:)};
    case R::Redo:
      return {"Redo", "z", NSEventModifierFlagCommand | NSEventModifierFlagShift, @selector(redo:)};
    case R::Cut:
      return {"Cut", "x", NSEventModifierFlagCommand, @selector(cut:)};
    case R::Copy:
      return {"Copy", "c", NSEventModifierFlagCommand, @selector(copy:)};
    case R::Paste:
      return {"Paste", "v", NSEventModifierFlagCommand, @selector(paste:)};
    case R::SelectAll:
      return {"Select All", "a", NSEventModifierFlagCommand, @selector(selectAll:)};
    case R::Minimize:
      return {"Minimize", "m", NSEventModifierFlagCommand, @selector(performMiniaturize:)};
    case R::Zoom:
      return {"Zoom", "", 0, @selector(performZoom:)};
    case R::FullScreen:
      return {"Toggle Full Screen", "f", NSEventModifierFlagCommand | NSEventModifierFlagControl,
              @selector(toggleFullScreen:)};
    case R::CloseWindow:
      return {"Close Window", "w", NSEventModifierFlagCommand, @selector(performClose:)};
    case R::None:
      break;
  }
  return {"", "", 0, nil};
}

inline void resolve_macos_accelerator(std::string_view spec, NSString* __autoreleasing* out_key,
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
  else if (k == "UP") *out_key = uni(NSUpArrowFunctionKey);
  else if (k == "DOWN") *out_key = uni(NSDownArrowFunctionKey);
  else if (k == "LEFT") *out_key = uni(NSLeftArrowFunctionKey);
  else if (k == "RIGHT") *out_key = uni(NSRightArrowFunctionKey);
  else if (k == "HOME") *out_key = uni(NSHomeFunctionKey);
  else if (k == "END") *out_key = uni(NSEndFunctionKey);
  else if (k == "PAGEUP") *out_key = uni(NSPageUpFunctionKey);
  else if (k == "PAGEDOWN") *out_key = uni(NSPageDownFunctionKey);
  else if (k.size() >= 2 && k[0] == 'F') {
    const int fn = std::atoi(k.c_str() + 1);
    if (fn >= 1 && fn <= 24) *out_key = uni(static_cast<unichar>(NSF1FunctionKey + (fn - 1)));
  }
}

inline NSImage* image_from_rgba(uint32_t w, uint32_t h, const std::vector<uint8_t>& rgba,
                                bool is_template) {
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
  mutable std::mutex mu;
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

  [[nodiscard]] bool empty() const {
    std::lock_guard<std::mutex> lock(mu);
    for (__weak NSMenu* m : menus) {
      if (m != nil) return false;
    }
    return true;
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

}  // namespace nve::desktop_menu::apple_detail
#endif
