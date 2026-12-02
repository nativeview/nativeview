#import "nve_desktop_menu_apple_core.h"
#include "../../../cxx/include/nve/desktop_menu/desktop_menu_helpers_c.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <CoreFoundation/CoreFoundation.h>
#endif

#if !__has_feature(objc_arc)
#error "nve_desktop_menu_apple_core.m requires ARC (-fobjc-arc)"
#endif

#ifdef NVE_DESKTOP_MENU_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct when a host loads both a Rust
 * cdylib (compiled via build.rs) and native Apple host targets in the same process. */
#define NveDmAppleItemMeta NveDmAppleRustItemMeta
#define NveDmAppleTarget NveDmAppleRustTarget
#define NveDmAppleOwnedMenu NveDmAppleRustOwnedMenu
#define NveDmAppleOwnedTray NveDmAppleRustOwnedTray
#define NveDmAppleHostState NveDmAppleRustHostState
#endif

_Static_assert(sizeof(NveDmAppleCapabilities) == sizeof(NveDmCCapabilities),
               "NveDmAppleCapabilities must match NveDmCCapabilities");
_Static_assert(sizeof(NveDmAppleTrayAnchorRect) == sizeof(NveDmCTrayAnchorRect),
               "NveDmAppleTrayAnchorRect must match NveDmCTrayAnchorRect");
_Static_assert(sizeof(NveDmAppleTrayFrame) == sizeof(NveDmCTrayFrameView),
               "NveDmAppleTrayFrame must match NveDmCTrayFrameView");
_Static_assert(sizeof(NveDmAppleTrayPatch) == sizeof(NveDmCTrayPatchView),
               "NveDmAppleTrayPatch must match NveDmCTrayPatchView");
_Static_assert(sizeof(NveDmAppleItem) == sizeof(NveDmCItemView),
               "NveDmAppleItem must match NveDmCItemView");
_Static_assert(offsetof(NveDmAppleItem, id) == offsetof(NveDmCItemView, id), "id offset");
_Static_assert(offsetof(NveDmAppleItem, parent_id) == offsetof(NveDmCItemView, parent_id),
               "parent_id offset");
_Static_assert(offsetof(NveDmAppleItem, label) == offsetof(NveDmCItemView, label), "label offset");
_Static_assert(offsetof(NveDmAppleItem, accelerator_len) ==
                   offsetof(NveDmCItemView, accelerator_len),
               "accelerator_len offset");

void nve_dm_apple_capabilities(NveDmAppleCapabilities* out) {
  if (out == NULL) return;
  memset(out, 0, sizeof(*out));
#if TARGET_OS_OSX
  out->has_app_menu_bar = 1u;
  out->has_window_menu_bar = 0u;
  out->has_native_context_menu = 1u;
  out->has_system_tray = 1u;
  out->has_tray_title = 1u;
  out->has_tray_anchor_rect = 1u;
  out->has_tray_split_clicks = 1u;
#endif
}

#if TARGET_OS_OSX

static NSString* nve_dm_nsstring(const uint8_t* ptr, size_t len) {
  if (ptr == NULL || len == 0u) return @"";
  NSString* s = [[NSString alloc] initWithBytes:ptr length:len encoding:NSUTF8StringEncoding];
  return s != nil ? s : @"";
}

static void nve_dm_emit_nsstring(NSString* s, nve_dm_apple_str_cb cb, void* ctx) {
  if (cb == NULL) return;
  if (s == nil || s.length == 0u) {
    static const uint8_t kEmpty[1] = {0u};
    cb(ctx, kEmpty, 0u);
    return;
  }
  NSData* utf8 = [s dataUsingEncoding:NSUTF8StringEncoding];
  if (utf8 == nil || utf8.length == 0u) {
    static const uint8_t kEmpty[1] = {0u};
    cb(ctx, kEmpty, 0u);
    return;
  }
  cb(ctx, (const uint8_t*)utf8.bytes, (size_t)utf8.length);
}

static void nve_dm_run_on_main_sync(void (^block)(void)) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_sync(dispatch_get_main_queue(), block);
  }
}

typedef struct NveDmPredefinedBinding {
  const char* default_title;
  const char* key_equiv;
  NSEventModifierFlags mods;
  SEL action;
} NveDmPredefinedBinding;

static NveDmPredefinedBinding nve_dm_resolve_predefined(uint8_t role) {
  switch (role) {
    case NVE_DM_ROLE_ABOUT:
      return (NveDmPredefinedBinding){"About", "", 0, @selector(orderFrontStandardAboutPanel:)};
    case NVE_DM_ROLE_HIDE:
      return (NveDmPredefinedBinding){"Hide", "h", NSEventModifierFlagCommand, @selector(hide:)};
    case NVE_DM_ROLE_HIDE_OTHERS:
      return (NveDmPredefinedBinding){
          "Hide Others", "h", NSEventModifierFlagCommand | NSEventModifierFlagOption,
          @selector(hideOtherApplications:)};
    case NVE_DM_ROLE_SHOW_ALL:
      return (NveDmPredefinedBinding){"Show All", "", 0, @selector(unhideAllApplications:)};
    case NVE_DM_ROLE_QUIT:
      return (NveDmPredefinedBinding){"Quit", "q", NSEventModifierFlagCommand, @selector(terminate:)};
    case NVE_DM_ROLE_UNDO:
      return (NveDmPredefinedBinding){"Undo", "z", NSEventModifierFlagCommand, @selector(undo:)};
    case NVE_DM_ROLE_REDO:
      return (NveDmPredefinedBinding){
          "Redo", "z", NSEventModifierFlagCommand | NSEventModifierFlagShift, @selector(redo:)};
    case NVE_DM_ROLE_CUT:
      return (NveDmPredefinedBinding){"Cut", "x", NSEventModifierFlagCommand, @selector(cut:)};
    case NVE_DM_ROLE_COPY:
      return (NveDmPredefinedBinding){"Copy", "c", NSEventModifierFlagCommand, @selector(copy:)};
    case NVE_DM_ROLE_PASTE:
      return (NveDmPredefinedBinding){"Paste", "v", NSEventModifierFlagCommand, @selector(paste:)};
    case NVE_DM_ROLE_SELECT_ALL:
      return (NveDmPredefinedBinding){"Select All", "a", NSEventModifierFlagCommand, @selector(selectAll:)};
    case NVE_DM_ROLE_MINIMIZE:
      return (NveDmPredefinedBinding){"Minimize", "m", NSEventModifierFlagCommand, @selector(performMiniaturize:)};
    case NVE_DM_ROLE_ZOOM:
      return (NveDmPredefinedBinding){"Zoom", "", 0, @selector(performZoom:)};
    case NVE_DM_ROLE_FULL_SCREEN:
      return (NveDmPredefinedBinding){
          "Toggle Full Screen", "f", NSEventModifierFlagCommand | NSEventModifierFlagControl,
          @selector(toggleFullScreen:)};
    case NVE_DM_ROLE_CLOSE_WINDOW:
      return (NveDmPredefinedBinding){"Close Window", "w", NSEventModifierFlagCommand, @selector(performClose:)};
    default:
      return (NveDmPredefinedBinding){"", "", 0, nil};
  }
}

static NSString* nve_dm_unichar_str(unichar c) {
  return [NSString stringWithCharacters:&c length:1];
}

static void nve_dm_resolve_macos_accel(
    const uint8_t* spec,
    size_t spec_len,
    NSString* __autoreleasing* out_key,
    NSEventModifierFlags* out_mods) {
  *out_key = @"";
  *out_mods = 0;
  NveDmCParsedAccel parsed;
  if (!nve_dm_c_parse_accelerator(spec, spec_len, &parsed)) return;

  NSEventModifierFlags mods = 0;
  if (parsed.ctrl) mods |= NSEventModifierFlagControl;
  if (parsed.alt) mods |= NSEventModifierFlagOption;
  if (parsed.shift) mods |= NSEventModifierFlagShift;
  if (parsed.meta || parsed.cmd_or_ctrl) mods |= NSEventModifierFlagCommand;

  NSString* key = @"";
  switch (parsed.key_kind) {
    case NVE_DM_KEY_ASCII: {
      char lower = (char)nve_dm_c_ascii_lower(parsed.key_value);
      key = [[NSString alloc] initWithBytes:&lower length:1 encoding:NSASCIIStringEncoding];
      break;
    }
    case NVE_DM_KEY_FUNCTION:
      if (parsed.key_value >= 1u && parsed.key_value <= 24u) {
        key = nve_dm_unichar_str((unichar)(NSF1FunctionKey + (parsed.key_value - 1u)));
      }
      break;
    case NVE_DM_KEY_ENTER: key = @"\r"; break;
    case NVE_DM_KEY_ESCAPE: key = nve_dm_unichar_str(0x001B); break;
    case NVE_DM_KEY_TAB: key = @"\t"; break;
    case NVE_DM_KEY_SPACE: key = @" "; break;
    case NVE_DM_KEY_BACKSPACE: key = nve_dm_unichar_str(0x0008); break;
    case NVE_DM_KEY_DELETE: key = nve_dm_unichar_str(NSDeleteFunctionKey); break;
    case NVE_DM_KEY_INSERT: key = nve_dm_unichar_str(NSInsertFunctionKey); break;
    case NVE_DM_KEY_HOME: key = nve_dm_unichar_str(NSHomeFunctionKey); break;
    case NVE_DM_KEY_END: key = nve_dm_unichar_str(NSEndFunctionKey); break;
    case NVE_DM_KEY_PAGE_UP: key = nve_dm_unichar_str(NSPageUpFunctionKey); break;
    case NVE_DM_KEY_PAGE_DOWN: key = nve_dm_unichar_str(NSPageDownFunctionKey); break;
    case NVE_DM_KEY_UP: key = nve_dm_unichar_str(NSUpArrowFunctionKey); break;
    case NVE_DM_KEY_DOWN: key = nve_dm_unichar_str(NSDownArrowFunctionKey); break;
    case NVE_DM_KEY_LEFT: key = nve_dm_unichar_str(NSLeftArrowFunctionKey); break;
    case NVE_DM_KEY_RIGHT: key = nve_dm_unichar_str(NSRightArrowFunctionKey); break;
    default: break;
  }
  if (key.length > 0u) {
    *out_key = key;
    *out_mods = mods;
  }
}

static NSImage* nve_dm_image_from_frames(
    const NveDmAppleTrayFrame* frames,
    size_t frame_count,
    uint8_t is_template) {
  if (frames == NULL || frame_count == 0u) return nil;

  /* Determine canonical logical point size: prefer explicit 1x frame, else divide by scale_x100
   * (or clamp oversized auto-scale icons to 18pt for macOS menu-bar ergonomics). */
  const NveDmAppleTrayFrame* base = &frames[0];
  for (size_t i = 0u; i < frame_count; ++i) {
    if (frames[i].scale_x100 == 100u) {
      base = &frames[i];
      break;
    }
  }
  CGFloat pt_w = (CGFloat)base->width;
  CGFloat pt_h = (CGFloat)base->height;
  if (base->scale_x100 > 0u) {
    CGFloat div = (CGFloat)base->scale_x100 / 100.0;
    pt_w /= div;
    pt_h /= div;
  } else {
    CGFloat max_dim = pt_w > pt_h ? pt_w : pt_h;
    if (max_dim > 22.0) {
      CGFloat scale = 18.0 / max_dim;
      pt_w *= scale;
      pt_h *= scale;
    }
  }
  NSSize logical_size = NSMakeSize(pt_w, pt_h);
  NSImage* img = [[NSImage alloc] initWithSize:logical_size];
  NSUInteger added = 0u;

  for (size_t i = 0u; i < frame_count; ++i) {
    const NveDmAppleTrayFrame* f = &frames[i];
    if (f->rgba == NULL || f->rgba_len == 0u || f->width == 0u || f->height == 0u) continue;
    NSBitmapImageRep* rep = [[NSBitmapImageRep alloc]
        initWithBitmapDataPlanes:NULL
                      pixelsWide:(NSInteger)f->width
                      pixelsHigh:(NSInteger)f->height
                   bitsPerSample:8
                 samplesPerPixel:4
                        hasAlpha:YES
                        isPlanar:NO
                  colorSpaceName:NSCalibratedRGBColorSpace
                    bitmapFormat:NSBitmapFormatAlphaNonpremultiplied
                     bytesPerRow:(NSInteger)(f->width * 4u)
                    bitsPerPixel:32];
    if (rep == nil || rep.bitmapData == NULL) continue;
    memcpy(rep.bitmapData, f->rgba, f->rgba_len);
    rep.size = logical_size;
    [img addRepresentation:rep];
    added += 1u;
  }
  if (added == 0u) return nil;
  [img setTemplate:(is_template != 0u ? YES : NO)];
  return img;
}

static void nve_dm_apply_button_title_and_pos(NSStatusBarButton* btn, NSString* title) {
  if (btn == nil) return;
  btn.title = title != nil ? title : @"";
  if (btn.image != nil && btn.title.length > 0u) {
    btn.imagePosition = NSImageLeading;
  } else if (btn.image != nil) {
    btn.imagePosition = NSImageOnly;
  } else {
    btn.imagePosition = NSNoImage;
  }
}

static CGFloat nve_dm_primary_screen_height(void) {
  NSArray<NSScreen*>* screens = [NSScreen screens];
  if (screens != nil && screens.count > 0u) {
    return screens.firstObject.frame.size.height;
  }
  NSScreen* main = [NSScreen mainScreen];
  return main != nil ? main.frame.size.height : 0.0;
}

void nve_dm_apple_flip_screen_rect(
    double origin_x,
    double origin_y,
    double width,
    double height,
    double primary_height,
    float* out_x,
    float* out_y,
    float* out_w,
    float* out_h) {
  if (out_x != NULL) *out_x = (float)origin_x;
  if (out_y != NULL) *out_y = (float)(primary_height - (origin_y + height));
  if (out_w != NULL) *out_w = (float)width;
  if (out_h != NULL) *out_h = (float)height;
}

static NveDmAppleTrayAnchorRect nve_dm_compute_tray_anchor_on_main(NSStatusBarButton* btn) {
  NveDmAppleTrayAnchorRect out;
  memset(&out, 0, sizeof(out));
  out.scale_factor = 1.0f;
  out.bar_edge = NVE_DM_BAR_EDGE_TOP;
  if (btn == nil) return out;
  NSWindow* win = btn.window;
  if (win == nil) return out;

  NSRect rectInWin = [btn convertRect:btn.bounds toView:nil];
  NSRect screenRect = [win convertRectToScreen:rectInWin];
  CGFloat primaryH = nve_dm_primary_screen_height();

  nve_dm_apple_flip_screen_rect(
      (double)screenRect.origin.x, (double)screenRect.origin.y,
      (double)screenRect.size.width, (double)screenRect.size.height,
      (double)primaryH, &out.x, &out.y, &out.width, &out.height);

  NSScreen* scr = win.screen ?: [NSScreen screens].firstObject ?: [NSScreen mainScreen];
  if (scr != nil) {
    out.scale_factor = scr.backingScaleFactor > 0.0 ? (float)scr.backingScaleFactor : 1.0f;
    NSNumber* screenNum = scr.deviceDescription[@"NSScreenNumber"];
    out.display_id = screenNum != nil ? [screenNum unsignedIntValue] : 0u;
  }
  out.bar_edge = NVE_DM_BAR_EDGE_TOP;
  out.is_exact = (screenRect.size.width > 0.0 && screenRect.size.height > 0.0) ? 1u : 0u;
  return out;
}

@class NveDmAppleHostState;

@interface NveDmAppleItemMeta : NSObject
@property(nonatomic, assign) uint8_t source;
@property(nonatomic, assign) uint32_t targetSurfaceId;
@property(nonatomic, assign) uint32_t itemId;
@property(nonatomic, assign) uint8_t kind;
@property(nonatomic, assign) uint16_t radioGroup;
@property(nonatomic, weak) NSMenu* parentMenu;
@end

@implementation NveDmAppleItemMeta
@end

@interface NveDmAppleTarget : NSObject
@property(nonatomic, weak) NveDmAppleHostState* hostState;
@property(nonatomic, assign) uint32_t surfaceId;
@property(nonatomic, assign) uint32_t reloadGen;
@property(nonatomic, strong) NSMapTable<NSMenuItem*, NveDmAppleItemMeta*>* itemMeta;
- (instancetype)initWithHostState:(NveDmAppleHostState*)state;
- (void)onMenuItem:(NSMenuItem*)sender;
- (void)onTrayButton:(NSStatusBarButton*)sender;
- (BOOL)dispatchTrayButton:(NSStatusBarButton*)sender
                     event:(NSEvent*)ev
                allowPopup:(BOOL)allowPopup
              wouldPopMenu:(BOOL*)outWouldPopMenu;
@end

@interface NveDmAppleOwnedMenu : NSObject
@property(nonatomic, strong) NSMenu* root;
@property(nonatomic, strong) NSMutableDictionary<NSNumber*, NSMenuItem*>* byId;
@property(nonatomic, strong) NSMutableArray<NSMenuItem*>* registeredItems;
- (void)clearWithTarget:(NveDmAppleTarget*)tgt;
@end

@implementation NveDmAppleOwnedMenu
- (instancetype)init {
  if ((self = [super init])) {
    _byId = [NSMutableDictionary dictionary];
    _registeredItems = [NSMutableArray array];
  }
  return self;
}
- (void)clearWithTarget:(NveDmAppleTarget*)tgt {
  for (NSMenuItem* item in _byId.allValues) {
    if (tgt != nil && item.target == tgt) {
      item.target = nil;
      item.action = nil;
    }
  }
  if (tgt != nil) {
    for (NSMenuItem* item in _registeredItems) {
      [tgt.itemMeta removeObjectForKey:item];
    }
  }
  [_registeredItems removeAllObjects];
  [_byId removeAllObjects];
  _root = nil;
}
@end

@interface NveDmAppleOwnedTray : NSObject
@property(nonatomic, strong) NSStatusItem* statusItem;
@property(nonatomic, strong) NveDmAppleOwnedMenu* menu;
@property(nonatomic, assign) BOOL menuOnLeftClick;
@property(nonatomic, assign) BOOL hasCustomA11y;
@end

@implementation NveDmAppleOwnedTray
@end

static uint64_t nve_dm_apple_current_tid(void) {
  return (uint64_t)(uintptr_t)pthread_self();
}

@interface NveDmAppleHostState : NSObject {
 @public
  pthread_mutex_t mu;
  pthread_cond_t cv;
  BOOL alive;
  BOOL applyToNsApp;
  NveDmCCbTracker cbTracker;
  NveDmAppleCallbacks callbacks;
  NveDmAppleTarget* target;
  NveDmAppleOwnedMenu* appMenu;
  NSMutableDictionary<NSNumber*, NveDmAppleOwnedTray*>* trays;
  NSMapTable<NSNumber*, NSWindow*>* boundWindows;
  NSPointerArray* activePopups;
}
- (instancetype)initWithApplyToNsApp:(BOOL)apply callbacks:(NveDmAppleCallbacks)cbs;
- (BOOL)isAlive;
- (void)emitMenuActionSurfaceId:(uint32_t)sid
                      reloadGen:(uint32_t)gen
                         source:(uint8_t)source
                targetSurfaceId:(uint32_t)targetSid
                         itemId:(uint32_t)iid;
- (void)emitContextMenuClosedSurfaceId:(uint32_t)sid
                             reloadGen:(uint32_t)gen
                             requestId:(uint64_t)rid;
- (void)emitTrayActivatedSurfaceId:(uint32_t)sid
                         reloadGen:(uint32_t)gen
                            trayId:(uint32_t)tid
                           trigger:(uint8_t)trigger
                            anchor:(NveDmAppleTrayAnchorRect)anchor;
- (void)emitTrayAvailability:(uint8_t)available;
- (void)popTrayMenuOnMain:(NSMenu*)menu fromButton:(NSStatusBarButton*)btn;
- (void)shutdown;
@end

@implementation NveDmAppleTarget

- (instancetype)initWithHostState:(NveDmAppleHostState*)state {
  if ((self = [super init])) {
    _hostState = state;
    _surfaceId = 0u;
    _reloadGen = 0u;
    _itemMeta = [NSMapTable mapTableWithKeyOptions:(NSPointerFunctionsOpaqueMemory |
                                                    NSPointerFunctionsObjectPointerPersonality)
                                      valueOptions:NSPointerFunctionsStrongMemory];
  }
  return self;
}

- (void)onMenuItem:(NSMenuItem*)sender {
  if (sender == nil) return;
  NveDmAppleItemMeta* meta = [_itemMeta objectForKey:sender];
  if (meta == nil) return;
  if (meta.kind == NVE_DM_KIND_CHECKBOX) {
    sender.state = (sender.state == NSControlStateValueOn) ? NSControlStateValueOff
                                                           : NSControlStateValueOn;
  } else if (meta.kind == NVE_DM_KIND_RADIO && meta.radioGroup != 0u) {
    NSMenu* parent = meta.parentMenu;
    if (parent != nil) {
      for (NSMenuItem* sibling in parent.itemArray) {
        NveDmAppleItemMeta* sm = [_itemMeta objectForKey:sibling];
        if (sm != nil && sm.kind == NVE_DM_KIND_RADIO && sm.radioGroup == meta.radioGroup) {
          sibling.state = (sibling == sender) ? NSControlStateValueOn : NSControlStateValueOff;
        }
      }
    }
  }
  NveDmAppleHostState* state = _hostState;
  if (state != nil) {
    [state emitMenuActionSurfaceId:_surfaceId
                         reloadGen:_reloadGen
                            source:meta.source
                   targetSurfaceId:meta.targetSurfaceId
                            itemId:meta.itemId];
  }
}

- (void)onTrayButton:(NSStatusBarButton*)sender {
  (void)[self dispatchTrayButton:sender
                           event:[NSApp currentEvent]
                      allowPopup:YES
                    wouldPopMenu:NULL];
}

- (BOOL)dispatchTrayButton:(NSStatusBarButton*)sender
                     event:(NSEvent*)ev
                allowPopup:(BOOL)allowPopup
              wouldPopMenu:(BOOL*)outWouldPopMenu {
  if (outWouldPopMenu != NULL) *outWouldPopMenu = NO;
  if (sender == nil) return NO;
  uint32_t tray_id = sender.tag > 0 ? (uint32_t)sender.tag : 0u;
  if (tray_id == 0u) return NO;

  uint8_t trigger = NVE_DM_TRAY_LEFT_CLICK;
  if (ev != nil) {
    if (ev.type == NSEventTypeRightMouseUp || ev.type == NSEventTypeRightMouseDown) {
      trigger = NVE_DM_TRAY_RIGHT_CLICK;
    } else if ((ev.type == NSEventTypeLeftMouseUp || ev.type == NSEventTypeLeftMouseDown) &&
               (ev.modifierFlags & NSEventModifierFlagControl) != 0) {
      trigger = NVE_DM_TRAY_RIGHT_CLICK;
    } else if (ev.type == NSEventTypeOtherMouseUp || ev.type == NSEventTypeOtherMouseDown) {
      if (ev.buttonNumber != 2) return NO;
      trigger = NVE_DM_TRAY_MIDDLE_CLICK;
    } else if (ev.clickCount >= 2) {
      trigger = NVE_DM_TRAY_DOUBLE_CLICK;
    }
  }

  NveDmAppleHostState* state = _hostState;
  if (state == nil) return NO;

  NSMenu* popupMenu = nil;
  if (trigger == NVE_DM_TRAY_RIGHT_CLICK) {
    pthread_mutex_lock(&state->mu);
    NveDmAppleOwnedTray* tray = state->trays[@(tray_id)];
    if (tray != nil && tray.menu != nil && tray.menu.root != nil &&
        tray.menu.root.numberOfItems > 0) {
      popupMenu = tray.menu.root;
    }
    pthread_mutex_unlock(&state->mu);
  }

  /* Parity with Win32/Qt/Linux: when a tray menu is attached, right-click / Ctrl+LeftClick opens
   * the native menu instead of also emitting `TrayActivated(RightClick)`. */
  if (popupMenu != nil) {
    if (outWouldPopMenu != NULL) *outWouldPopMenu = YES;
    if (allowPopup) {
      [state popTrayMenuOnMain:popupMenu fromButton:sender];
    }
    return YES;
  }

  NveDmAppleTrayAnchorRect anchor = nve_dm_compute_tray_anchor_on_main(sender);
  [state emitTrayActivatedSurfaceId:_surfaceId
                          reloadGen:_reloadGen
                             trayId:tray_id
                            trigger:trigger
                             anchor:anchor];
  return YES;
}

@end

@implementation NveDmAppleHostState

- (instancetype)initWithApplyToNsApp:(BOOL)apply callbacks:(NveDmAppleCallbacks)cbs {
  if ((self = [super init])) {
    pthread_mutex_init(&mu, NULL);
    pthread_cond_init(&cv, NULL);
    alive = YES;
    applyToNsApp = apply;
    memset(&cbTracker, 0, sizeof(cbTracker));
    callbacks = cbs;
    target = [[NveDmAppleTarget alloc] initWithHostState:self];
    appMenu = [[NveDmAppleOwnedMenu alloc] init];
    trays = [NSMutableDictionary dictionary];
    boundWindows = [NSMapTable strongToWeakObjectsMapTable];
    activePopups = [NSPointerArray weakObjectsPointerArray];
  }
  return self;
}

- (void)dealloc {
  nve_dm_c_cb_tracker_destroy(&cbTracker);
  pthread_cond_destroy(&cv);
  pthread_mutex_destroy(&mu);
}

- (BOOL)isAlive {
  pthread_mutex_lock(&mu);
  BOOL a = alive;
  pthread_mutex_unlock(&mu);
  return a;
}

- (void)emitMenuActionSurfaceId:(uint32_t)sid
                      reloadGen:(uint32_t)gen
                         source:(uint8_t)source
                targetSurfaceId:(uint32_t)targetSid
                         itemId:(uint32_t)iid {
  uint64_t tid = nve_dm_apple_current_tid();
  pthread_mutex_lock(&mu);
  if (!alive || callbacks.on_menu_action == NULL) {
    pthread_mutex_unlock(&mu);
    return;
  }
  nve_dm_apple_menu_action_cb fn = callbacks.on_menu_action;
  void* ctx = callbacks.ctx;
  nve_dm_c_cb_enter(&cbTracker, tid);
  pthread_mutex_unlock(&mu);

  fn(ctx, sid, gen, source, targetSid, iid);

  pthread_mutex_lock(&mu);
  nve_dm_c_cb_leave(&cbTracker, tid);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
}

- (void)emitContextMenuClosedSurfaceId:(uint32_t)sid
                             reloadGen:(uint32_t)gen
                             requestId:(uint64_t)rid {
  uint64_t tid = nve_dm_apple_current_tid();
  pthread_mutex_lock(&mu);
  if (!alive || callbacks.on_context_menu_closed == NULL) {
    pthread_mutex_unlock(&mu);
    return;
  }
  nve_dm_apple_ctx_closed_cb fn = callbacks.on_context_menu_closed;
  void* ctx = callbacks.ctx;
  nve_dm_c_cb_enter(&cbTracker, tid);
  pthread_mutex_unlock(&mu);

  fn(ctx, sid, gen, rid);

  pthread_mutex_lock(&mu);
  nve_dm_c_cb_leave(&cbTracker, tid);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
}

- (void)emitTrayActivatedSurfaceId:(uint32_t)sid
                         reloadGen:(uint32_t)gen
                            trayId:(uint32_t)tid
                           trigger:(uint8_t)trigger
                            anchor:(NveDmAppleTrayAnchorRect)anchor {
  uint64_t selfTid = nve_dm_apple_current_tid();
  pthread_mutex_lock(&mu);
  if (!alive || callbacks.on_tray_activated == NULL) {
    pthread_mutex_unlock(&mu);
    return;
  }
  nve_dm_apple_tray_activated_cb fn = callbacks.on_tray_activated;
  void* ctx = callbacks.ctx;
  nve_dm_c_cb_enter(&cbTracker, selfTid);
  pthread_mutex_unlock(&mu);

  fn(ctx, sid, gen, tid, trigger, &anchor);

  pthread_mutex_lock(&mu);
  nve_dm_c_cb_leave(&cbTracker, selfTid);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
}

- (void)emitTrayAvailability:(uint8_t)available {
  uint64_t tid = nve_dm_apple_current_tid();
  pthread_mutex_lock(&mu);
  if (!alive || callbacks.on_tray_availability_changed == NULL) {
    pthread_mutex_unlock(&mu);
    return;
  }
  nve_dm_apple_tray_availability_cb fn = callbacks.on_tray_availability_changed;
  void* ctx = callbacks.ctx;
  nve_dm_c_cb_enter(&cbTracker, tid);
  pthread_mutex_unlock(&mu);

  fn(ctx, available);

  pthread_mutex_lock(&mu);
  nve_dm_c_cb_leave(&cbTracker, tid);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
}

- (void)popTrayMenuOnMain:(NSMenu*)menu fromButton:(NSStatusBarButton*)btn {
  if (menu == nil || btn == nil) return;
  pthread_mutex_lock(&mu);
  if (!alive) {
    pthread_mutex_unlock(&mu);
    return;
  }
  [activePopups addPointer:(__bridge void*)menu];
  pthread_mutex_unlock(&mu);

  [btn highlight:YES];
  NSPoint loc = NSMakePoint(0.0, [btn isFlipped] ? btn.bounds.size.height : 0.0);
  (void)[menu popUpMenuPositioningItem:nil atLocation:loc inView:btn];
  [btn highlight:NO];

  pthread_mutex_lock(&mu);
  for (NSUInteger i = activePopups.count; i > 0u; --i) {
    void* p = [activePopups pointerAtIndex:i - 1u];
    if (p == NULL || p == (__bridge void*)menu) {
      [activePopups removePointerAtIndex:i - 1u];
    }
  }
  pthread_mutex_unlock(&mu);
}

- (void)shutdown {
  NveDmAppleOwnedMenu* oldAppMenu = nil;
  NSArray<NveDmAppleOwnedTray*>* oldTrays = nil;
  NSMutableArray<NSMenu*>* oldPopups = [NSMutableArray array];
  NveDmAppleTarget* oldTarget = nil;
  BOOL detachNsApp = NO;
  uint64_t selfTid = nve_dm_apple_current_tid();

  pthread_mutex_lock(&mu);
  alive = NO;
  memset(&callbacks, 0, sizeof(callbacks));
  while (cbTracker.in_flight > nve_dm_c_cb_self_depth(&cbTracker, selfTid)) {
    pthread_cond_wait(&cv, &mu);
  }
  detachNsApp = applyToNsApp;
  oldAppMenu = appMenu;
  appMenu = [[NveDmAppleOwnedMenu alloc] init];
  oldTrays = [trays allValues];
  [trays removeAllObjects];
  [boundWindows removeAllObjects];
  oldTarget = target;
  [activePopups compact];
  for (NSUInteger i = 0u; i < activePopups.count; ++i) {
    NSMenu* m = (__bridge NSMenu*)[activePopups pointerAtIndex:i];
    if (m != nil) [oldPopups addObject:m];
  }
  while (activePopups.count > 0u) {
    [activePopups removePointerAtIndex:activePopups.count - 1u];
  }
  pthread_mutex_unlock(&mu);

  BOOL hasWork = (oldAppMenu.root != nil) || (oldTrays.count > 0u) || (oldPopups.count > 0u);
  if (!hasWork) return;

  void (^cleanup)(void) = ^{
    @autoreleasepool {
      for (NSMenu* popup in oldPopups) {
        [popup cancelTrackingWithoutAnimation];
      }
      if (detachNsApp && NSApp != nil && oldAppMenu.root != nil &&
          [NSApp mainMenu] == oldAppMenu.root) {
        [NSApp setMainMenu:nil];
      }
      [oldAppMenu clearWithTarget:oldTarget];
      NSStatusBar* bar = [NSStatusBar systemStatusBar];
      for (NveDmAppleOwnedTray* tray in oldTrays) {
        [tray.menu clearWithTarget:oldTarget];
        if (tray.statusItem != nil) {
          NSStatusBarButton* btn = tray.statusItem.button;
          if (btn != nil) {
            btn.target = nil;
            btn.action = nil;
          }
          tray.statusItem.menu = nil;
          [bar removeStatusItem:tray.statusItem];
          tray.statusItem = nil;
        }
      }
    }
  };

  if ([NSThread isMainThread]) {
    cleanup();
  } else {
    CFRunLoopRef main_rl = CFRunLoopGetMain();
    if (main_rl != NULL) {
      CFRunLoopPerformBlock(main_rl, kCFRunLoopCommonModes, cleanup);
      CFRunLoopWakeUp(main_rl);
    } else {
      dispatch_async(dispatch_get_main_queue(), cleanup);
    }
  }
}

@end

static NveDmAppleOwnedMenu* nve_dm_build_menu_on_main(
    const NveDmAppleItem* items,
    size_t count,
    uint8_t source,
    uint32_t target_surface_id,
    NveDmAppleTarget* tgt,
    int32_t* out_status) {
  NveDmAppleOwnedMenu* out = [[NveDmAppleOwnedMenu alloc] init];
  out.root = [[NSMenu alloc] initWithTitle:@""];
  out.root.autoenablesItems = NO;

  NSMutableDictionary<NSNumber*, NSMenu*>* menusByParent = [NSMutableDictionary dictionary];
  menusByParent[@(0u)] = out.root;

  for (size_t i = 0u; i < count; ++i) {
    const NveDmAppleItem* spec = &items[i];
    NSMenu* parentMenu = menusByParent[@(spec->parent_id)];
    if (parentMenu == nil) {
      [out clearWithTarget:tgt];
      *out_status = NVE_DM_APPLE_INVALID_ARG;
      return nil;
    }

    NSMenuItem* item = nil;
    if (spec->kind == NVE_DM_KIND_SEPARATOR) {
      item = [NSMenuItem separatorItem];
    } else if (spec->kind == NVE_DM_KIND_PREDEFINED) {
      NveDmPredefinedBinding bind = nve_dm_resolve_predefined(spec->role);
      NSString* title = (spec->label_len == 0u)
                            ? [NSString stringWithUTF8String:bind.default_title]
                            : nve_dm_nsstring(spec->label, spec->label_len);
      NSString* keyEq = [NSString stringWithUTF8String:bind.key_equiv];
      item = [[NSMenuItem alloc] initWithTitle:title action:bind.action keyEquivalent:keyEq];
      item.keyEquivalentModifierMask = bind.mods;
      item.target = nil;
      item.enabled = spec->enabled != 0u ? YES : NO;
      item.tag = (NSInteger)spec->id;
    } else {
      NSString* title = nve_dm_nsstring(spec->label, spec->label_len);
      NSString* keyEq = @"";
      NSEventModifierFlags mods = 0;
      if (spec->kind != NVE_DM_KIND_SUBMENU) {
        nve_dm_resolve_macos_accel(spec->accelerator, spec->accelerator_len, &keyEq, &mods);
      }
      SEL action = (spec->kind == NVE_DM_KIND_SUBMENU) ? nil : @selector(onMenuItem:);
      item = [[NSMenuItem alloc] initWithTitle:title action:action keyEquivalent:keyEq];
      /* Always set modifier mask (even when 0) to override AppKit's default Command mask. */
      item.keyEquivalentModifierMask = mods;
      item.target = (spec->kind == NVE_DM_KIND_SUBMENU) ? nil : tgt;
      item.enabled = spec->enabled != 0u ? YES : NO;
      item.tag = (NSInteger)spec->id;
      if (spec->kind == NVE_DM_KIND_CHECKBOX || spec->kind == NVE_DM_KIND_RADIO) {
        item.state = spec->checked != 0u ? NSControlStateValueOn : NSControlStateValueOff;
      }
      if (spec->kind == NVE_DM_KIND_SUBMENU) {
        NSMenu* sub = [[NSMenu alloc] initWithTitle:title];
        sub.autoenablesItems = NO;
        item.submenu = sub;
        menusByParent[@(spec->id)] = sub;
      } else {
        NveDmAppleItemMeta* meta = [[NveDmAppleItemMeta alloc] init];
        meta.source = source;
        meta.targetSurfaceId = target_surface_id;
        meta.itemId = spec->id;
        meta.kind = spec->kind;
        meta.radioGroup = spec->radio_group;
        meta.parentMenu = parentMenu;
        [tgt.itemMeta setObject:meta forKey:item];
        [out.registeredItems addObject:item];
      }
    }

    [parentMenu addItem:item];
    out.byId[@(spec->id)] = item;
  }

  *out_status = NVE_DM_APPLE_OK;
  return out;
}

static NSMenuItem* nve_dm_find_first_item_locked(NveDmAppleHostState* st, uint32_t item_id) {
  NSNumber* key = @(item_id);
  NSMenuItem* item = st->appMenu.byId[key];
  if (item != nil) return item;
  for (NveDmAppleOwnedTray* tray in st->trays.allValues) {
    item = tray.menu.byId[key];
    if (item != nil) return item;
  }
  return nil;
}

/* Deep-copied flat item storage for async `show_context_menu` main-queue dispatch. */
typedef struct NveDmOwnedItemSlice {
  NveDmAppleItem* items;
  size_t count;
  uint8_t* str_buf;
} NveDmOwnedItemSlice;

static void nve_dm_free_owned_slice(NveDmOwnedItemSlice* s) {
  if (s == NULL) return;
  free(s->items);
  free(s->str_buf);
  free(s);
}

static NveDmOwnedItemSlice* nve_dm_clone_items(const NveDmAppleItem* items, size_t count) {
  if (count > SIZE_MAX / sizeof(NveDmAppleItem)) return NULL;
  size_t total_bytes = 0u;
  for (size_t i = 0u; i < count; ++i) {
    if (items[i].label_len > SIZE_MAX - total_bytes) return NULL;
    total_bytes += items[i].label_len;
    if (items[i].accelerator_len > SIZE_MAX - total_bytes) return NULL;
    total_bytes += items[i].accelerator_len;
  }
  NveDmOwnedItemSlice* out = (NveDmOwnedItemSlice*)calloc(1u, sizeof(NveDmOwnedItemSlice));
  if (out == NULL) return NULL;
  if (count == 0u) return out;
  out->items = (NveDmAppleItem*)malloc(count * sizeof(NveDmAppleItem));
  if (out->items == NULL) {
    free(out);
    return NULL;
  }
  if (total_bytes > 0u) {
    out->str_buf = (uint8_t*)malloc(total_bytes);
    if (out->str_buf == NULL) {
      free(out->items);
      free(out);
      return NULL;
    }
  }
  size_t offset = 0u;
  for (size_t i = 0u; i < count; ++i) {
    out->items[i] = items[i];
    if (items[i].label_len > 0u && items[i].label != NULL) {
      memcpy(out->str_buf + offset, items[i].label, items[i].label_len);
      out->items[i].label = out->str_buf + offset;
      offset += items[i].label_len;
    } else {
      out->items[i].label = NULL;
      out->items[i].label_len = 0u;
    }
    if (items[i].accelerator_len > 0u && items[i].accelerator != NULL) {
      memcpy(out->str_buf + offset, items[i].accelerator, items[i].accelerator_len);
      out->items[i].accelerator = out->str_buf + offset;
      offset += items[i].accelerator_len;
    } else {
      out->items[i].accelerator = NULL;
      out->items[i].accelerator_len = 0u;
    }
  }
  out->count = count;
  return out;
}

struct NveDmAppleHost {
  void* retained_state;
};

static NveDmAppleHostState* nve_dm_state(const NveDmAppleHost* host) {
  if (host == NULL || host->retained_state == NULL) return nil;
  return (__bridge NveDmAppleHostState*)host->retained_state;
}

NveDmAppleHost* nve_dm_apple_host_create(uint8_t apply_to_nsapp, NveDmAppleCallbacks callbacks) {
  @autoreleasepool {
    NveDmAppleHostState* st =
        [[NveDmAppleHostState alloc] initWithApplyToNsApp:(apply_to_nsapp != 0u)
                                                callbacks:callbacks];
    if (st == nil) return NULL;
    NveDmAppleHost* host = (NveDmAppleHost*)calloc(1u, sizeof(NveDmAppleHost));
    if (host == NULL) return NULL;
    host->retained_state = (void*)CFBridgingRetain(st);
    [st emitTrayAvailability:1u];
    return host;
  }
}

void nve_dm_apple_host_set_callbacks(NveDmAppleHost* host, NveDmAppleCallbacks callbacks) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return;
  pthread_mutex_lock(&st->mu);
  BOOL should_emit = NO;
  if (st->alive) {
    st->callbacks = callbacks;
    should_emit = (callbacks.on_tray_availability_changed != NULL);
  }
  pthread_mutex_unlock(&st->mu);
  if (should_emit) {
    [st emitTrayAvailability:1u];
  }
}

void nve_dm_apple_host_shutdown(NveDmAppleHost* host) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return;
  @autoreleasepool {
    [st shutdown];
  }
}

void nve_dm_apple_host_destroy(NveDmAppleHost* host) {
  if (host == NULL) return;
  @autoreleasepool {
    NveDmAppleHostState* st = (NveDmAppleHostState*)CFBridgingRelease(host->retained_state);
    host->retained_state = NULL;
    free(host);
    [st shutdown];
  }
}

void nve_dm_apple_bind_window(NveDmAppleHost* host, uint32_t surface_id, void* ns_window) {
  if (surface_id == 0u) return;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return;
  @autoreleasepool {
    pthread_mutex_lock(&st->mu);
    if (st->alive) {
      if (ns_window != NULL) {
        [st->boundWindows setObject:(__bridge NSWindow*)ns_window forKey:@(surface_id)];
      } else {
        [st->boundWindows removeObjectForKey:@(surface_id)];
      }
    }
    pthread_mutex_unlock(&st->mu);
  }
}

void nve_dm_apple_unbind_window(NveDmAppleHost* host, uint32_t surface_id) {
  nve_dm_apple_bind_window(host, surface_id, NULL);
}

int32_t nve_dm_apple_set_app_menu(
    NveDmAppleHost* host,
    const NveDmAppleItem* items,
    size_t item_count) {
  int32_t v = nve_dm_c_validate_items((const NveDmCItemView*)items, item_count);
  if (v != NVE_DM_OK) return v;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NVE_DM_APPLE_INVALID_ARG;

  __block int32_t status = NVE_DM_APPLE_OK;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_CANCELLED;
        return;
      }
      NSMenu* prevRoot = st->appMenu.root;
      [st->appMenu clearWithTarget:st->target];
      NveDmAppleOwnedMenu* built = nve_dm_build_menu_on_main(
          items, item_count, NVE_DM_SOURCE_APP_MENU_BAR, 0u, st->target, &status);
      if (status == NVE_DM_APPLE_OK && built != nil) {
        st->appMenu = built;
        if (st->applyToNsApp && NSApp != nil) {
          if (item_count == 0u && [NSApp mainMenu] == prevRoot) {
            [NSApp setMainMenu:nil];
          } else {
            [NSApp setMainMenu:built.root];
          }
        }
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nve_dm_apple_set_window_menu(
    NveDmAppleHost* host,
    uint32_t surface_id,
    const NveDmAppleItem* items,
    size_t item_count) {
  (void)host;
  (void)surface_id;
  int32_t v = nve_dm_c_validate_items((const NveDmCItemView*)items, item_count);
  if (v != NVE_DM_OK) return v;
  return NVE_DM_APPLE_UNSUPPORTED;
}

int32_t nve_dm_apple_update_item(NveDmAppleHost* host, const NveDmApplePatch* patch) {
  if (patch == NULL) return NVE_DM_APPLE_INVALID_ARG;
  int32_t v =
      nve_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  if (v != NVE_DM_OK) return v;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NVE_DM_APPLE_INVALID_ARG;

  __block int32_t status = NVE_DM_APPLE_OK;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_CANCELLED;
        return;
      }
      NSMutableArray<NSMenuItem*>* matches = [NSMutableArray arrayWithCapacity:2u];
      NSNumber* key = @(patch->item_id);
      NSMenuItem* appItem = st->appMenu.byId[key];
      if (appItem != nil) [matches addObject:appItem];
      for (NveDmAppleOwnedTray* tray in st->trays.allValues) {
        NSMenuItem* tItem = tray.menu.byId[key];
        if (tItem != nil) [matches addObject:tItem];
      }
      if (matches.count == 0u) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_NOT_FOUND;
        return;
      }
      for (NSMenuItem* item in matches) {
        if (patch->has_label != 0u) {
          NSString* title = nve_dm_nsstring(patch->label, patch->label_len);
          item.title = title;
          if (item.submenu != nil) {
            item.submenu.title = title;
          }
        }
        if (patch->has_enabled != 0u) {
          item.enabled = patch->enabled != 0u ? YES : NO;
        }
        if (patch->has_checked != 0u) {
          item.state = patch->checked != 0u ? NSControlStateValueOn : NSControlStateValueOff;
        }
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nve_dm_apple_show_context_menu(
    NveDmAppleHost* host,
    const NveDmAppleContextMenuReq* req) {
  if (req == NULL) return NVE_DM_APPLE_INVALID_ARG;
  int32_t v = nve_dm_c_validate_context_menu(
      req->request_id, req->x, req->y, (const NveDmCItemView*)req->items, req->item_count);
  if (v != NVE_DM_OK) return v;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NVE_DM_APPLE_INVALID_ARG;
  if (![st isAlive]) return NVE_DM_APPLE_CANCELLED;

  NveDmOwnedItemSlice* cloned = nve_dm_clone_items(req->items, req->item_count);
  if (cloned == NULL) return NVE_DM_APPLE_INTERNAL_ERROR;

  uint64_t request_id = req->request_id;
  uint32_t target_surface_id = req->target_surface_id;
  uint32_t surface_id = req->surface_id;
  uint32_t reload_gen = req->reload_gen;
  CGFloat req_x = (CGFloat)req->x;
  CGFloat req_y = (CGFloat)req->y;

  dispatch_async(dispatch_get_main_queue(), ^{
    @autoreleasepool {
      if (![st isAlive]) {
        nve_dm_free_owned_slice(cloned);
        return;
      }
      NveDmAppleTarget* localTarget = [[NveDmAppleTarget alloc] initWithHostState:st];
      localTarget.surfaceId = surface_id;
      localTarget.reloadGen = reload_gen;

      int32_t build_status = NVE_DM_APPLE_OK;
      NveDmAppleOwnedMenu* built = nve_dm_build_menu_on_main(
          cloned->items, cloned->count, NVE_DM_SOURCE_CONTEXT_MENU, target_surface_id, localTarget,
          &build_status);
      nve_dm_free_owned_slice(cloned);

      if (build_status != NVE_DM_APPLE_OK || built == nil || built.root == nil) {
        [st emitContextMenuClosedSurfaceId:surface_id reloadGen:reload_gen requestId:request_id];
        return;
      }

      NSWindow* targetWindow = nil;
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        [built clearWithTarget:localTarget];
        return;
      }
      if (target_surface_id != 0u) {
        targetWindow = [st->boundWindows objectForKey:@(target_surface_id)];
      }
      [st->activePopups addPointer:(__bridge void*)built.root];
      pthread_mutex_unlock(&st->mu);

      /* When `target_surface_id == 0`, anchor at the pointer / Cocoa screen coordinates rather
       * than binding into an arbitrary background window's client space. */
      if (target_surface_id != 0u && targetWindow == nil && NSApp != nil) {
        targetWindow = [NSApp keyWindow] ?: [NSApp mainWindow];
      }
      NSView* view = (target_surface_id != 0u && targetWindow != nil) ? targetWindow.contentView
                                                                      : nil;
      NSPoint pt = NSMakePoint(req_x, req_y);
      if (view != nil) {
        if (![view isFlipped]) {
          CGFloat flippedY = view.bounds.size.height - pt.y;
          pt.y = flippedY > 0.0 ? flippedY : 0.0;
        }
      } else {
        /* Accessory / 0-window fallback: anchor safely in Cocoa screen coordinates. */
        if (req_x == 0.0 && req_y == 0.0) {
          pt = [NSEvent mouseLocation];
        } else {
          CGFloat primaryH = nve_dm_primary_screen_height();
          pt = NSMakePoint(req_x, primaryH - req_y);
        }
      }

      (void)[built.root popUpMenuPositioningItem:nil atLocation:pt inView:view];

      pthread_mutex_lock(&st->mu);
      for (NSUInteger i = st->activePopups.count; i > 0u; --i) {
        void* p = [st->activePopups pointerAtIndex:i - 1u];
        if (p == NULL || p == (__bridge void*)built.root) {
          [st->activePopups removePointerAtIndex:i - 1u];
        }
      }
      pthread_mutex_unlock(&st->mu);

      [built clearWithTarget:localTarget];
      [st emitContextMenuClosedSurfaceId:surface_id reloadGen:reload_gen requestId:request_id];
    }
  });
  return NVE_DM_APPLE_OK;
}

int32_t nve_dm_apple_set_tray_icon(NveDmAppleHost* host, const NveDmAppleTraySpec* spec) {
  if (spec == NULL) return NVE_DM_APPLE_INVALID_ARG;
  int32_t v = nve_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NveDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NveDmCItemView*)spec->menu_items, spec->menu_item_count);
  if (v != NVE_DM_OK) return v;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NVE_DM_APPLE_INVALID_ARG;

  __block int32_t status = NVE_DM_APPLE_OK;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_CANCELLED;
        return;
      }
      /* Build menu BEFORE creating/mutating any NSStatusItem so failures leave zero partial state. */
      NveDmAppleOwnedMenu* builtMenu = nil;
      if (spec->menu_item_count > 0u) {
        int32_t build_status = NVE_DM_APPLE_OK;
        builtMenu = nve_dm_build_menu_on_main(
            spec->menu_items, spec->menu_item_count, NVE_DM_SOURCE_TRAY_MENU, 0u, st->target,
            &build_status);
        if (build_status != NVE_DM_APPLE_OK) {
          pthread_mutex_unlock(&st->mu);
          status = build_status;
          return;
        }
      }

      NSNumber* key = @(spec->tray_id);
      NveDmAppleOwnedTray* tray = st->trays[key];
      if (tray == nil) {
        NSStatusItem* si =
            [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
        if (si == nil) {
          [builtMenu clearWithTarget:st->target];
          pthread_mutex_unlock(&st->mu);
          status = NVE_DM_APPLE_UNSUPPORTED;
          return;
        }
        tray = [[NveDmAppleOwnedTray alloc] init];
        tray.statusItem = si;
        st->trays[key] = tray;
      }
      [tray.menu clearWithTarget:st->target];
      tray.menu = builtMenu;
      tray.menuOnLeftClick = (spec->menu_on_left_click != 0u) ? YES : NO;
      tray.hasCustomA11y = (spec->accessible_label_len > 0u) ? YES : NO;

      NSStatusBarButton* btn = tray.statusItem.button;
      if (btn != nil) {
        NSString* tipStr = nve_dm_nsstring(spec->tooltip, spec->tooltip_len);
        NSString* titleStr = nve_dm_nsstring(spec->title, spec->title_len);
        btn.toolTip = tipStr;
        btn.tag = (NSInteger)spec->tray_id;
        btn.image = nve_dm_image_from_frames(spec->frames, spec->frame_count, spec->is_template);
        nve_dm_apply_button_title_and_pos(btn, titleStr);

        if (tray.hasCustomA11y) {
          [btn setAccessibilityLabel:nve_dm_nsstring(spec->accessible_label,
                                                     spec->accessible_label_len)];
        } else if (tipStr.length > 0u) {
          [btn setAccessibilityLabel:tipStr];
        } else {
          [btn setAccessibilityLabel:nil];
        }

        if (tray.menuOnLeftClick && tray.menu != nil && tray.menu.root != nil) {
          btn.target = nil;
          btn.action = nil;
          tray.statusItem.menu = tray.menu.root;
        } else {
          /* Keep statusItem.menu nil so left-clicks emit LeftClick while right-click / Ctrl+LeftClick
           * manually pops tray.menu.root. */
          tray.statusItem.menu = nil;
          btn.target = st->target;
          btn.action = @selector(onTrayButton:);
          [btn sendActionOn:(NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp |
                             NSEventMaskOtherMouseUp)];
        }
      }
      tray.statusItem.visible = (spec->visible != 0u) ? YES : NO;
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nve_dm_apple_update_tray_icon(NveDmAppleHost* host, const NveDmAppleTrayPatch* patch) {
  int32_t v = nve_dm_c_validate_tray_patch((const NveDmCTrayPatchView*)patch);
  if (v != NVE_DM_OK) return v;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NVE_DM_APPLE_INVALID_ARG;

  __block int32_t status = NVE_DM_APPLE_OK;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_CANCELLED;
        return;
      }
      NveDmAppleOwnedTray* tray = st->trays[@(patch->tray_id)];
      if (tray == nil || tray.statusItem == nil) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_NOT_FOUND;
        return;
      }
      NSStatusBarButton* btn = tray.statusItem.button;
      if (btn != nil) {
        if (patch->has_title != 0u) {
          nve_dm_apply_button_title_and_pos(btn, nve_dm_nsstring(patch->title, patch->title_len));
        }
        if (patch->has_tooltip != 0u) {
          NSString* tipStr = nve_dm_nsstring(patch->tooltip, patch->tooltip_len);
          btn.toolTip = tipStr;
          if (!tray.hasCustomA11y) {
            [btn setAccessibilityLabel:(tipStr.length > 0u ? tipStr : nil)];
          }
        }
      }
      if (patch->has_visible != 0u) {
        tray.statusItem.visible = (patch->visible != 0u) ? YES : NO;
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nve_dm_apple_remove_tray_icon(NveDmAppleHost* host, uint32_t tray_id) {
  if (tray_id == 0u) return NVE_DM_APPLE_INVALID_ARG;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NVE_DM_APPLE_INVALID_ARG;

  __block int32_t status = NVE_DM_APPLE_OK;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_CANCELLED;
        return;
      }
      NSNumber* key = @(tray_id);
      NveDmAppleOwnedTray* tray = st->trays[key];
      if (tray == nil) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_NOT_FOUND;
        return;
      }
      [st->trays removeObjectForKey:key];
      [tray.menu clearWithTarget:st->target];
      if (tray.statusItem != nil) {
        NSStatusBarButton* btn = tray.statusItem.button;
        if (btn != nil) {
          btn.target = nil;
          btn.action = nil;
        }
        tray.statusItem.menu = nil;
        [[NSStatusBar systemStatusBar] removeStatusItem:tray.statusItem];
        tray.statusItem = nil;
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return status;
}

int32_t nve_dm_apple_get_tray_anchor_rect(
    const NveDmAppleHost* host,
    uint32_t tray_id,
    NveDmAppleTrayAnchorRect* out_rect) {
  if (tray_id == 0u || out_rect == NULL) return NVE_DM_APPLE_INVALID_ARG;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NVE_DM_APPLE_INVALID_ARG;

  __block int32_t status = NVE_DM_APPLE_OK;
  __block NveDmAppleTrayAnchorRect rect;
  memset(&rect, 0, sizeof(rect));
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      if (!st->alive) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_CANCELLED;
        return;
      }
      NveDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      if (tray == nil || tray.statusItem == nil) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_NOT_FOUND;
        return;
      }
      if (!tray.statusItem.visible || tray.statusItem.button == nil ||
          tray.statusItem.button.window == nil) {
        pthread_mutex_unlock(&st->mu);
        status = NVE_DM_APPLE_OK_NONE;
        return;
      }
      rect = nve_dm_compute_tray_anchor_on_main(tray.statusItem.button);
      pthread_mutex_unlock(&st->mu);
      status = (rect.is_exact != 0u) ? NVE_DM_APPLE_OK : NVE_DM_APPLE_OK_NONE;
    }
  });
  if (status == NVE_DM_APPLE_OK) {
    *out_rect = rect;
  }
  return status;
}

void* nve_dm_apple_app_menu_handle(const NveDmAppleHost* host) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NULL;
  pthread_mutex_lock(&st->mu);
  void* ptr = (__bridge void*)st->appMenu.root;
  pthread_mutex_unlock(&st->mu);
  return ptr;
}

void* nve_dm_apple_item_handle(const NveDmAppleHost* host, uint32_t item_id) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NULL;
  pthread_mutex_lock(&st->mu);
  void* ptr = (__bridge void*)nve_dm_find_first_item_locked(st, item_id);
  pthread_mutex_unlock(&st->mu);
  return ptr;
}

void* nve_dm_apple_tray_item_handle(const NveDmAppleHost* host, uint32_t tray_id) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return NULL;
  pthread_mutex_lock(&st->mu);
  NveDmAppleOwnedTray* tray = st->trays[@(tray_id)];
  void* ptr = tray != nil ? (__bridge void*)tray.statusItem : NULL;
  pthread_mutex_unlock(&st->mu);
  return ptr;
}

uint8_t nve_dm_apple_inspect_item(
    const NveDmAppleHost* host,
    uint32_t item_id,
    uint8_t* out_enabled,
    uint8_t* out_checked,
    uint64_t* out_mod_mask,
    nve_dm_apple_str_cb on_title,
    void* title_ctx,
    nve_dm_apple_str_cb on_key_eq,
    void* key_ctx) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t found = 0u;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      NSMenuItem* item = nve_dm_find_first_item_locked(st, item_id);
      if (item != nil) {
        found = 1u;
        if (out_enabled != NULL) *out_enabled = item.enabled ? 1u : 0u;
        if (out_checked != NULL) *out_checked = (item.state == NSControlStateValueOn) ? 1u : 0u;
        if (out_mod_mask != NULL) *out_mod_mask = (uint64_t)item.keyEquivalentModifierMask;
        nve_dm_emit_nsstring(item.title, on_title, title_ctx);
        nve_dm_emit_nsstring(item.keyEquivalent, on_key_eq, key_ctx);
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return found;
}

uint8_t nve_dm_apple_inspect_tray(
    const NveDmAppleHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    uint8_t* out_has_status_item_menu,
    size_t* out_rep_count,
    nve_dm_apple_str_cb on_title,
    void* title_ctx,
    nve_dm_apple_str_cb on_tooltip,
    void* tooltip_ctx) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t found = 0u;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      NveDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      if (tray != nil && tray.statusItem != nil) {
        found = 1u;
        NSStatusBarButton* btn = tray.statusItem.button;
        if (out_visible != NULL) *out_visible = tray.statusItem.visible ? 1u : 0u;
        if (out_menu_on_left_click != NULL) {
          *out_menu_on_left_click = tray.menuOnLeftClick ? 1u : 0u;
        }
        if (out_has_status_item_menu != NULL) {
          *out_has_status_item_menu = (tray.statusItem.menu != nil) ? 1u : 0u;
        }
        if (out_rep_count != NULL) {
          *out_rep_count = (btn != nil && btn.image != nil) ? btn.image.representations.count : 0u;
        }
        nve_dm_emit_nsstring(btn != nil ? btn.title : @"", on_title, title_ctx);
        nve_dm_emit_nsstring(btn != nil ? btn.toolTip : @"", on_tooltip, tooltip_ctx);
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return found;
}

uint8_t nve_dm_apple_inspect_tray_image_size(
    const NveDmAppleHost* host,
    uint32_t tray_id,
    double* out_width,
    double* out_height) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t found = 0u;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      pthread_mutex_lock(&st->mu);
      NveDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      NSImage* img = tray != nil ? tray.statusItem.button.image : nil;
      if (img != nil) {
        found = 1u;
        if (out_width != NULL) *out_width = (double)img.size.width;
        if (out_height != NULL) *out_height = (double)img.size.height;
      }
      pthread_mutex_unlock(&st->mu);
    }
  });
  return found;
}

uint8_t nve_dm_apple_has_tray_icon(const NveDmAppleHost* host, uint32_t tray_id) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return 0u;
  pthread_mutex_lock(&st->mu);
  uint8_t has = (st->trays[@(tray_id)] != nil) ? 1u : 0u;
  pthread_mutex_unlock(&st->mu);
  return has;
}

uint8_t nve_dm_apple_perform_item_action(NveDmAppleHost* host, uint32_t item_id) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t fired = 0u;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      NSMenuItem* item = nil;
      NveDmAppleTarget* tgt = nil;
      pthread_mutex_lock(&st->mu);
      item = nve_dm_find_first_item_locked(st, item_id);
      tgt = st->target;
      pthread_mutex_unlock(&st->mu);
      if (item != nil && item.enabled && tgt != nil && item.target == tgt &&
          item.action == @selector(onMenuItem:)) {
        [tgt onMenuItem:item];
        fired = 1u;
      }
    }
  });
  return fired;
}

uint8_t nve_dm_apple_perform_tray_click(
    NveDmAppleHost* host,
    uint32_t tray_id,
    uint8_t trigger) {
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t fired = 0u;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      NSStatusBarButton* btn = nil;
      NveDmAppleTarget* tgt = nil;
      BOOL blockedByMenu = NO;
      pthread_mutex_lock(&st->mu);
      NveDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      if (tray != nil && tray.statusItem != nil) {
        btn = tray.statusItem.button;
        tgt = st->target;
        if (tray.statusItem.menu != nil) {
          blockedByMenu = YES;
        }
      }
      pthread_mutex_unlock(&st->mu);
      if (btn == nil || tgt == nil || blockedByMenu) return;
      if (btn.target != tgt || btn.action != @selector(onTrayButton:)) return;
      NveDmAppleTrayAnchorRect anchor = nve_dm_compute_tray_anchor_on_main(btn);
      [st emitTrayActivatedSurfaceId:tgt.surfaceId
                           reloadGen:tgt.reloadGen
                              trayId:tray_id
                             trigger:trigger
                              anchor:anchor];
      fired = 1u;
    }
  });
  return fired;
}

uint8_t nve_dm_apple_dispatch_tray_event_for_test(
    NveDmAppleHost* host,
    uint32_t tray_id,
    void* ns_event,
    uint8_t* out_would_pop_menu) {
  if (out_would_pop_menu != NULL) *out_would_pop_menu = 0u;
  NveDmAppleHostState* st = nve_dm_state(host);
  if (st == nil) return 0u;
  __block uint8_t handled = 0u;
  __block uint8_t would_pop = 0u;
  nve_dm_run_on_main_sync(^{
    @autoreleasepool {
      NSStatusBarButton* btn = nil;
      NveDmAppleTarget* tgt = nil;
      BOOL blockedByMenu = NO;
      pthread_mutex_lock(&st->mu);
      NveDmAppleOwnedTray* tray = st->trays[@(tray_id)];
      if (tray != nil && tray.statusItem != nil) {
        btn = tray.statusItem.button;
        tgt = st->target;
        if (tray.statusItem.menu != nil) {
          blockedByMenu = YES;
        }
      }
      pthread_mutex_unlock(&st->mu);
      if (btn == nil || tgt == nil || blockedByMenu) return;
      BOOL pop = NO;
      NSEvent* ev = ns_event != NULL ? (__bridge NSEvent*)ns_event : nil;
      if ([tgt dispatchTrayButton:btn event:ev allowPopup:NO wouldPopMenu:&pop]) {
        handled = 1u;
        would_pop = pop ? 1u : 0u;
      }
    }
  });
  if (out_would_pop_menu != NULL) *out_would_pop_menu = would_pop;
  return handled;
}

#else /* !TARGET_OS_OSX (iOS / tvOS / watchOS / visionOS) */

struct NveDmAppleHost {
  uint8_t dummy;
};

NveDmAppleHost* nve_dm_apple_host_create(uint8_t apply_to_nsapp, NveDmAppleCallbacks callbacks) {
  (void)apply_to_nsapp;
  if (callbacks.on_tray_availability_changed != NULL) {
    callbacks.on_tray_availability_changed(callbacks.ctx, 0u);
  }
  return (NveDmAppleHost*)calloc(1u, sizeof(NveDmAppleHost));
}

void nve_dm_apple_host_set_callbacks(NveDmAppleHost* host, NveDmAppleCallbacks callbacks) {
  (void)host;
  if (callbacks.on_tray_availability_changed != NULL) {
    callbacks.on_tray_availability_changed(callbacks.ctx, 0u);
  }
}

void nve_dm_apple_host_shutdown(NveDmAppleHost* host) {
  (void)host;
}

void nve_dm_apple_host_destroy(NveDmAppleHost* host) {
  free(host);
}

void nve_dm_apple_bind_window(NveDmAppleHost* host, uint32_t surface_id, void* ns_window) {
  (void)host;
  (void)surface_id;
  (void)ns_window;
}

void nve_dm_apple_unbind_window(NveDmAppleHost* host, uint32_t surface_id) {
  (void)host;
  (void)surface_id;
}

int32_t nve_dm_apple_set_app_menu(
    NveDmAppleHost* host,
    const NveDmAppleItem* items,
    size_t item_count) {
  (void)host;
  int32_t v = nve_dm_c_validate_items((const NveDmCItemView*)items, item_count);
  return v != NVE_DM_OK ? v : NVE_DM_APPLE_UNSUPPORTED;
}

int32_t nve_dm_apple_set_window_menu(
    NveDmAppleHost* host,
    uint32_t surface_id,
    const NveDmAppleItem* items,
    size_t item_count) {
  (void)host;
  (void)surface_id;
  int32_t v = nve_dm_c_validate_items((const NveDmCItemView*)items, item_count);
  return v != NVE_DM_OK ? v : NVE_DM_APPLE_UNSUPPORTED;
}

int32_t nve_dm_apple_update_item(NveDmAppleHost* host, const NveDmApplePatch* patch) {
  (void)host;
  if (patch == NULL) return NVE_DM_APPLE_INVALID_ARG;
  int32_t v =
      nve_dm_c_validate_patch(patch->item_id, patch->has_label, patch->label, patch->label_len);
  return v != NVE_DM_OK ? v : NVE_DM_APPLE_UNSUPPORTED;
}

int32_t nve_dm_apple_show_context_menu(
    NveDmAppleHost* host,
    const NveDmAppleContextMenuReq* req) {
  (void)host;
  if (req == NULL) return NVE_DM_APPLE_INVALID_ARG;
  int32_t v = nve_dm_c_validate_context_menu(
      req->request_id, req->x, req->y, (const NveDmCItemView*)req->items, req->item_count);
  return v != NVE_DM_OK ? v : NVE_DM_APPLE_UNSUPPORTED;
}

int32_t nve_dm_apple_set_tray_icon(NveDmAppleHost* host, const NveDmAppleTraySpec* spec) {
  (void)host;
  if (spec == NULL) return NVE_DM_APPLE_INVALID_ARG;
  int32_t v = nve_dm_c_validate_tray_spec(
      spec->tray_id, spec->title, spec->title_len, spec->tooltip, spec->tooltip_len,
      spec->accessible_label, spec->accessible_label_len,
      (const NveDmCTrayFrameView*)spec->frames, spec->frame_count,
      (const NveDmCItemView*)spec->menu_items, spec->menu_item_count);
  return v != NVE_DM_OK ? v : NVE_DM_APPLE_UNSUPPORTED;
}

int32_t nve_dm_apple_update_tray_icon(NveDmAppleHost* host, const NveDmAppleTrayPatch* patch) {
  (void)host;
  int32_t v = nve_dm_c_validate_tray_patch((const NveDmCTrayPatchView*)patch);
  return v != NVE_DM_OK ? v : NVE_DM_APPLE_UNSUPPORTED;
}

int32_t nve_dm_apple_remove_tray_icon(NveDmAppleHost* host, uint32_t tray_id) {
  (void)host;
  return tray_id == 0u ? NVE_DM_APPLE_INVALID_ARG : NVE_DM_APPLE_UNSUPPORTED;
}

int32_t nve_dm_apple_get_tray_anchor_rect(
    const NveDmAppleHost* host,
    uint32_t tray_id,
    NveDmAppleTrayAnchorRect* out_rect) {
  (void)host;
  if (tray_id == 0u || out_rect == NULL) return NVE_DM_APPLE_INVALID_ARG;
  return NVE_DM_APPLE_UNSUPPORTED;
}

void* nve_dm_apple_app_menu_handle(const NveDmAppleHost* host) {
  (void)host;
  return NULL;
}

void* nve_dm_apple_item_handle(const NveDmAppleHost* host, uint32_t item_id) {
  (void)host;
  (void)item_id;
  return NULL;
}

void* nve_dm_apple_tray_item_handle(const NveDmAppleHost* host, uint32_t tray_id) {
  (void)host;
  (void)tray_id;
  return NULL;
}

uint8_t nve_dm_apple_inspect_item(
    const NveDmAppleHost* host,
    uint32_t item_id,
    uint8_t* out_enabled,
    uint8_t* out_checked,
    uint64_t* out_mod_mask,
    nve_dm_apple_str_cb on_title,
    void* title_ctx,
    nve_dm_apple_str_cb on_key_eq,
    void* key_ctx) {
  (void)host;
  (void)item_id;
  (void)out_enabled;
  (void)out_checked;
  (void)out_mod_mask;
  (void)on_title;
  (void)title_ctx;
  (void)on_key_eq;
  (void)key_ctx;
  return 0u;
}

uint8_t nve_dm_apple_inspect_tray(
    const NveDmAppleHost* host,
    uint32_t tray_id,
    uint8_t* out_visible,
    uint8_t* out_menu_on_left_click,
    uint8_t* out_has_status_item_menu,
    size_t* out_rep_count,
    nve_dm_apple_str_cb on_title,
    void* title_ctx,
    nve_dm_apple_str_cb on_tooltip,
    void* tooltip_ctx) {
  (void)host;
  (void)tray_id;
  (void)out_visible;
  (void)out_menu_on_left_click;
  (void)out_has_status_item_menu;
  (void)out_rep_count;
  (void)on_title;
  (void)title_ctx;
  (void)on_tooltip;
  (void)tooltip_ctx;
  return 0u;
}

uint8_t nve_dm_apple_inspect_tray_image_size(
    const NveDmAppleHost* host,
    uint32_t tray_id,
    double* out_width,
    double* out_height) {
  (void)host;
  (void)tray_id;
  (void)out_width;
  (void)out_height;
  return 0u;
}

uint8_t nve_dm_apple_has_tray_icon(const NveDmAppleHost* host, uint32_t tray_id) {
  (void)host;
  (void)tray_id;
  return 0u;
}

uint8_t nve_dm_apple_perform_item_action(NveDmAppleHost* host, uint32_t item_id) {
  (void)host;
  (void)item_id;
  return 0u;
}

uint8_t nve_dm_apple_perform_tray_click(
    NveDmAppleHost* host,
    uint32_t tray_id,
    uint8_t trigger) {
  (void)host;
  (void)tray_id;
  (void)trigger;
  return 0u;
}

void nve_dm_apple_flip_screen_rect(
    double origin_x,
    double origin_y,
    double width,
    double height,
    double primary_height,
    float* out_x,
    float* out_y,
    float* out_w,
    float* out_h) {
  if (out_x != NULL) *out_x = (float)origin_x;
  if (out_y != NULL) *out_y = (float)(primary_height - (origin_y + height));
  if (out_w != NULL) *out_w = (float)width;
  if (out_h != NULL) *out_h = (float)height;
}

uint8_t nve_dm_apple_dispatch_tray_event_for_test(
    NveDmAppleHost* host,
    uint32_t tray_id,
    void* ns_event,
    uint8_t* out_would_pop_menu) {
  (void)host;
  (void)tray_id;
  (void)ns_event;
  if (out_would_pop_menu != NULL) *out_would_pop_menu = 0u;
  return 0u;
}

#endif /* TARGET_OS_OSX */
