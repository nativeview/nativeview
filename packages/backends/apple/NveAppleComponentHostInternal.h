#pragma once

#import "NveAppleComponentHost.h"

#include <nve/host/close_key_press.hpp>
#include <nve/host/controlled_text.hpp>
#include <nve/host/owned_events.hpp>
#include <nve/host/host_session.hpp>
#include <nve/host/top_layer_policy.hpp>
#include <nve/host/value_tree.hpp>

#include <atomic>
#include <optional>
#include <string>
#include <unordered_map>
#include <vector>

namespace nve::apple {

struct TextEventSpec {
  NveTextInputEvent kind;
  std::string text;
};

struct AppleTextInputState {
  nve::host::ControlledText controlled;
  bool synced{false};
  bool composing{false};
  bool focused{false};
  uint32_t max_length{0u};
  std::string last_committed;
  std::string pre_comp;
  std::string comp_text;
  std::optional<std::string> pending_app;
};

}  // namespace nve::apple

NS_ASSUME_NONNULL_BEGIN

/// Weak host box handed to runtime wake/invalidation callbacks (only dereferenced on main queue).
@interface NveAppleHostWakeBox : NSObject {
 @package
  std::atomic<bool> _intrinsicInvalidationPosted;
}
@property (nonatomic, weak) NveAppleComponentHost *host;
@end

@interface NveAppleComponentHost () {
 @package
  __weak id<NveAppleComponentViewAdapter> _adapter;
  NSString *_errorDomain;
  NveAppleSceneReconciler *_reconciler;
  nve::host::RuntimeSession _session;
  uint32_t _surfaceId;
  void *_Nullable _wakeCtx;
  void (^_Nullable _onIntrinsicSizeInvalidated)(void);
  /// The in-flight close-key press's consumption, decided on its first DOWN.
  nve::host::CloseKeyPress _closeKeyPress;
  /// Reused event batches of a forwarded key, light-dismiss closes, and drained outbound events.
  nve::host::OwnedEvents _keyEvents;
  nve::host::OwnedEvents _pressCloses;
  nve::host::OwnedEvents _emittedEvents;
  BOOL _appAttached;
  BOOL _pairRequested;
  BOOL _hasReplayedFrame0;
  BOOL _pumpScheduled;
  /// `YES` while views are being reconciled: UIKit / AppKit callbacks fired by view updates
  /// (scrolling, text, focus) are deferred instead of re-entering the runtime.
  BOOL _reconciling;
  /// The scene guard held during reconcile (`resource_payload` borrows from it).
  const nve::host::RuntimeSceneGuard *_Nullable _activeScene;
  nve::apple::ValueArena _arena;
  nve::host::NveValueTree _propsTree;
  std::unordered_map<uint32_t, nve::apple::AppleTextInputState> _textInputs;
#if TARGET_OS_OSX
  dispatch_source_t _memoryPressureSource;
  /// App-local event monitors: top-layer press on pointer DOWN, Tab trapped in the topmost modal.
  id _topLayerPressMonitor;
  id _topLayerTabMonitor;
#else
  id<NSObject> _memoryWarningObserver;
  id<NSObject> _didEnterBackgroundObserver;
  UIGestureRecognizer *_topLayerPressRecognizer;
#endif
  /// Openers focus returns to when their modal closes.
  nve::host::OverlayFocusRestore _modalFocus;
  /// The topmost modal focus last settled for (0: none).
  uint32_t _focusModal;
  /// `YES` while `_settleOverlayFocusFrom:` moves focus (focus callbacks re-enter a render).
  BOOL _settlingFocus;
}

/// Attaches `getInterface` (an in-process app; `NULL` detaches), replacing any app or pairing, and pumps.
- (BOOL)_attachGetInterface:(NveGetInterfaceFn)getInterface
                  surfaceId:(uint32_t)surfaceId
                      error:(NSError *_Nullable *_Nullable)error;
/// Loads the app `.dylib` at `path` through the runtime (`load_app_module`; `carry` restores the
/// running app's state into it), replacing any app or pairing, and pumps.
- (BOOL)_loadAppModule:(NSString *)path carryState:(BOOL)carry error:(NSError *_Nullable *_Nullable)error;
- (NSError *)_errorWithCode:(NSInteger)code description:(NSString *)description;
- (NSError *)_runtimeError:(NSString *)what status:(NveRuntimeStatus)status;
- (NSError *)_frame0Error:(NSString *)what status:(NveRuntimeStatus)status;
- (void)_dispatchTextEvent:(NveTextInputEvent)kind nodeId:(uint32_t)nodeId text:(NSString *)text;
- (void)_dispatchTextEvents:(const std::vector<nve::apple::TextEventSpec> &)specs nodeId:(uint32_t)nodeId;
/// Runs `block` with this host on the next main-queue turn, unless the host is gone by then (the
/// block never retains it). For calls made during reconcile, which must not re-enter the runtime.
- (void)_deferToNextTurn:(void (^)(NveAppleComponentHost *host))block;
- (void)_dispatchBatch:(NveEventBatch)batch;

@end

@interface NveAppleComponentHost (SessionInternal)
- (void)_syncIntrinsicSizeCallback;
@end

/// OS memory pressure notifies registered component plugins (`+MemoryPressure`).
@interface NveAppleComponentHost (MemoryPressure)
- (void)_installMemoryPressureObservers;
- (void)_removeMemoryPressureObservers;
@end

/// Top-layer input and focus hooks, implemented by `NveAppleComponentHost (TopLayer)`.
@interface NveAppleComponentHost (TopLayerInternal)
/// Installs / removes the top-layer press and Tab-trap input hooks.
- (void)_installTopLayerInput;
- (void)_removeTopLayerInput;
/// Node id of the focused native view (or its nearest node ancestor), 0 when none.
- (uint32_t)_focusedNodeId;
/// After a sync: hands focus back to a closed modal's opener, or moves it into an opened modal.
- (void)_settleOverlayFocusFrom:(uint32_t)focusedBefore;
@end

NS_ASSUME_NONNULL_END