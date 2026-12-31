#pragma once

#import <nv/apple/component_host.h>
#import "KeyboardHolder.h"

#include <nv/host/clock.hpp>
#include <nv/host/close_key_press.hpp>
#include <nv/host/focus_press.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/host/session.hpp>
#include <nv/host/top_layer_policy.hpp>
#include <nv/host/value_tree.hpp>

#include <atomic>
#include <optional>
#include <string>
#include <vector>

namespace nv::apple {

struct PendingScrollEvent {
  NvScrollEvent kind{NV_SCROLL_EVENT_SCROLL};
  uint32_t node_id{0u};
  float x{0.0f};
  float y{0.0f};
  float cw{0.0f};
  float ch{0.0f};
  uint32_t item_index_plus_one{0u};
};

/// A contact that ended while views were being reconciled.
struct PendingPointerCancel {
  CGPoint point;
  uint32_t pointer_id;
  uint8_t pointer_type;
};

}  // namespace nv::apple

NS_ASSUME_NONNULL_BEGIN

/// Weak host box handed to runtime wake/invalidation callbacks (only dereferenced on main queue).
@interface NvAppleHostWakeBox : NSObject {
 @package
  std::atomic<bool> _intrinsicInvalidationPosted;
  std::atomic<bool> _pumpPosted;
}
@property (nonatomic, weak) NvAppleComponentHost *host;
- (void)onDisplayLink:(id)sender;
@end

#if !TARGET_OS_OSX
@class NvAppleAmbientTraitView;
#endif

@interface NvAppleComponentHost () {
 @package
  __weak id<NvAppleComponentViewAdapter> _adapter;
  NSString *_errorDomain;
  NvAppleSceneReconciler *_reconciler;
  nv::host::RuntimeSession _session;
  uint32_t _surfaceId;
  void *_Nullable _wakeCtx;
  void (^_Nullable _onIntrinsicSizeInvalidated)(void);
  void (^_Nullable _onBeforeFrame)(void);
  void (^_Nullable _onAfterFrame)(void);
  BOOL _inFrameHook;
  /// The in-flight close-key press's consumption, decided on its first DOWN.
  nv::host::CloseKeyPress _closeKeyPress;
  /// Reused event batches of a forwarded key, light-dismiss closes, raw pointer samples, and drained outbound events.
  nv::host::OwnedEvents _keyEvents;
  nv::host::OwnedEvents _pressCloses;
  nv::host::OwnedEvents _rawPointerEvents;
  nv::host::OwnedEvents _emittedEvents;
  std::vector<nv::apple::PendingPointerCancel> _pendingPointerCancels;
  BOOL _rawPointerHandledRelease;
  BOOL _suppressPopoverClickUp;
  uint64_t _rawReleaseGen;
  uint16_t _mouseButtonsMask;
  /// Trackpad gestures begun over the surface and not yet ended (bit 0 magnify, bit 1 rotate).
  uint8_t _trackpadActive;
  /// The focal point of the last forwarded trackpad sample (a cancel reports it).
  CGPoint _trackpadLastPoint;
  BOOL _appAttached;
  BOOL _pairRequested;
  BOOL _hasReplayedFrame0;
  BOOL _pumpScheduled;
  BOOL _hasViewport;
  uint64_t _viewportGen;
  float _lastViewportWidth;
  float _lastViewportHeight;
  float _lastViewportScale;
  dispatch_source_t _Nullable _tickTimer;
  id _Nullable _displayLink;
  /// `YES` while views are being reconciled: UIKit / AppKit callbacks fired by view updates
  /// (text, focus) defer to the next turn, while scroll/prepare/snap events coalesce into
  /// `_pendingScrollEvents` and drain synchronously inline inside the same `CATransaction`.
  BOOL _reconciling;
  /// Finds the press that moves the focus among the samples of all contacts.
  nv::host::FocusPress _focusPress;
  /// `YES` from when a press on a native control has moved the focus until the control had the event: frames wait, so that the
  /// control is still there.
  BOOL _isLayoutHeld;
#if !TARGET_OS_OSX
  /// Has the keyboard from when a press ends an edit until the app has answered it.
  NvAppleKeyboardHolder *_keyboardHolder;
#endif
  /// Coalesced scroll / prepare / snap events queued during `_reconciling == YES` (per `(kind, nodeId)`).
  std::vector<nv::apple::PendingScrollEvent> _pendingScrollEvents;
  /// Reused scratch buffers for `_drainPendingScrollEvents` (capacity retained across drains).
  std::vector<nv::apple::PendingScrollEvent> _drainScrollScratch;
  nv::host::OwnedEvents _drainScrollBatch;
  BOOL _drainingPendingScrolls;
  uint32_t _renderFrameDepth;
  BOOL _hasCurrentTickOutcome;
  NSDictionary<NSString *, id> *_Nullable _pendingInitialProps;
  NvTickOutcome _currentTickOutcome;
  /// Monotonic counter incremented on every completed `syncNativeViewsFromHost` pass.
  uint64_t _syncGeneration;
  /// `YES` once `teardownSession` begins: suppresses deferred events and main-queue pumps.
  BOOL _tornDown;
  /// The scene guard held during reconcile (`resource_payload` borrows from it).
  const nv::host::RuntimeSceneGuard *_Nullable _activeScene;
  nv::apple::ValueArena _arena;
  nv::host::NvValueTree _propsTree;
  uint32_t _trackedFocusedNodeId;
  uint32_t _virtualFocusedNodeId;
  NSArray<id<NSObject>> *_systemObservers;
#if TARGET_OS_OSX
  // Never retains the owning ancestor. The view unbinds before either owner moves or
  // deallocates, including while weak references to a closing window are already nil.
  __unsafe_unretained NSObject<NSAppearanceCustomization> *_Nullable _appearanceSource;
#else
  __weak UIView *_Nullable _appearanceSource;
  NvAppleAmbientTraitView *_Nullable _ambientTraitView;
  id<UITraitChangeRegistration> _Nullable _appearanceRegistration API_AVAILABLE(ios(17.0), tvos(17.0), visionos(1.0));
#endif
  CFRunLoopObserverRef _Nullable _idlePreallocObserver;
  uint64_t _lastFrameStartNs;
  uint64_t _lastFrameEndNs;
#if TARGET_OS_OSX
  dispatch_source_t _memoryPressureSource;
  /// App-local event monitors: top-layer press on pointer DOWN, Tab trapped in the topmost modal.
  id _topLayerPressMonitor;
  id _topLayerTabMonitor;
  /// `NSWindowDidResignKeyNotification` observer cancelling active trackpad gestures.
  id _trackpadResignObserver;
  BOOL _hasLastInterceptedKey;
  __weak NSEvent *_Nullable _lastInterceptedKeyEvent;
  NSTimeInterval _lastInterceptedKeyTimestamp;
  unsigned short _lastInterceptedKeyCode;
  BOOL _lastInterceptedKeyConsumed;
#else
  UIGestureRecognizer *_topLayerPressRecognizer;
#endif
  /// Openers focus returns to when their modal closes.
  nv::host::OverlayFocusRestore _modalFocus;
  /// Plugins registered as runtime leaf measurers (kept alive until cleared on teardown).
  std::vector<std::shared_ptr<nv::apple::ComponentPlugin>> _leafMeasurerPlugins;
  /// Table keys registered with stateless lazy C leaf measurers (cleared on teardown).
  std::vector<uint64_t> _lazyLeafMeasurerKeys;
}

/// Attaches `getInterface` (an in-process app; `NULL` detaches), replacing any app or pairing, and pumps.
- (BOOL)_attachGetInterface:(NvGetInterfaceFn)getInterface
                  surfaceId:(uint32_t)surfaceId
                      error:(NSError *_Nullable *_Nullable)error;
/// Loads the app `.dylib` at `path` through the runtime (`load_app_module`; `carry` restores the
/// running app's state into it), replacing any app or pairing, and pumps.
- (BOOL)_loadAppModule:(NSString *)path carryState:(BOOL)carry error:(NSError *_Nullable *_Nullable)error;
- (NSError *)_errorWithCode:(NSInteger)code description:(NSString *)description;
- (NSError *)_runtimeError:(NSString *)what status:(NvRuntimeStatus)status;
- (NSError *)_frame0Error:(NSString *)what status:(NvRuntimeStatus)status;
/// Runs `block` with this host on the next main-queue turn, unless the host is gone by then (the
/// block never retains it). For calls made during reconcile, which must not re-enter the runtime.
- (void)_deferToNextTurn:(void (^)(NvAppleComponentHost *host))block;
/// Schedules a coalesced single-hop `renderFrame` on the next main-queue turn.
- (void)_schedulePump;
/// Ticks the runtime synchronously after an inline mid-reconcile scroll drain and reconciles any
/// newly published scene inside the same `CATransaction`.
- (void)_pumpInlineAfterScrollDrain;

@end

@interface NvAppleComponentHost (DispatchInternal)
- (uint32_t)_dispatchBatch:(NvEventBatch)batch;
- (BOOL)isSubtreeDisabledForNodeId:(uint32_t)nodeId;
- (void)_drainPendingScrollEvents;
@end

@interface NvAppleComponentHost (SessionInternal)
- (BOOL)_canDispatchScrollKind:(NvScrollEvent)kind nodeId:(uint32_t)nodeId;
- (BOOL)_scrollNodeLive:(uint32_t)nodeId wantsScrollEvent:(BOOL *_Nullable)outWantsScroll;
- (void)_syncIntrinsicSizeCallback;
- (void)_cancelTickPacing;
- (void)_syncTickPacing:(NvTickOutcome)outcome;
- (void)_clearVirtualFocus;
- (BOOL)_focusVirtualNodeId:(uint32_t)targetId;
/// Focuses the native view of `nodeId`, or the node itself when it has none (a link inside a text).
- (BOOL)_focusNodeId:(uint32_t)nodeId;
- (void)_pruneStaleVirtualFocus;
- (BOOL)_registerPluginLeafMeasurer:(std::shared_ptr<nv::apple::ComponentPlugin>)plugin;
- (BOOL)_registerLazyLeafMeasurer:(uint64_t)tableKey fn:(NvRuntimeMeasureLeafFn _Nullable)fn;
- (void)_clearPluginLeafMeasurers;
- (void)_consumePendingInitialProps;
@end

/// OS memory pressure notifies registered component plugins (`+MemoryPressure`).
@interface NvAppleComponentHost (MemoryPressureInternal)
- (void)_unbindWindowAppearance;
- (void)_bindWindowAppearance;
- (void)_installMemoryPressureObservers;
- (void)_removeMemoryPressureObservers;
- (void)_armIdlePreallocObserver;
- (void)_disarmIdlePreallocObserver;
@end

/// What the window tells the app about its looks, implemented by `NvAppleComponentHost (Appearance)`.
@interface NvAppleComponentHost (AppearanceInternal)
- (void)_syncTextScale;
@end

/// Top-layer input and focus hooks, implemented by `NvAppleComponentHost (TopLayer)`.
@interface NvAppleComponentHost (TopLayerInternal)
/// Gives `view` the focus and brings VoiceOver there. `nil` takes the focus away.
- (BOOL)_focusView:(nullable NvPlatformView *)view;
/// The same, and VoiceOver stays where it is.
- (BOOL)_giveFocusToView:(nullable NvPlatformView *)view;
- (uint32_t)_nodeIdAtOrAbove:(nullable NvPlatformView *)view;
#if !TARGET_OS_OSX
/// Records the focused node that no plugin reports by itself, and tells the app.
- (void)_setTrackedFocusNodeId:(uint32_t)nodeId;
#endif
/// YES when any top-layer overlay (modal or non-modal light-dismiss) is open.
- (BOOL)hasOpenTopLayerOverlay;
/// Installs zoom-transition and docked-sheet portal callbacks on `_reconciler`.
- (void)_installTransitionCallbacks;
/// Installs / removes the top-layer press and Tab-trap input hooks.
- (void)_installTopLayerInput;
- (void)_removeTopLayerInput;
/// Node id of the focused native view (or its nearest node ancestor), 0 when none.
- (uint32_t)_focusedNodeId;
/// After a sync: hands focus back to a closed modal's opener, moves it into an opened modal, or follows a focus move of the
/// engine.
- (void)_settleOverlayFocusFrom:(uint32_t)focusedBefore;
/// The surface came into a window: applies the focus moves of the frames before that.
- (void)settleFocusInWindow;
#if TARGET_OS_OSX
/// YES when `_interceptTextFieldKeyDown:` already dispatched `event` in this turn.
- (BOOL)wasKeyDownAlreadyDispatched:(NSEvent *)event consumed:(BOOL *_Nullable)outConsumed;
#endif
/// Emits a non-bubbling `"close"` custom event to `nodeId` when an OS popover dismisses.
- (void)_handleNativePopoverOsLightDismissForNodeId:(uint32_t)nodeId;
/// Forwards the generated close-back key when an iOS 18+ zoom transition is interactively dismissed.
- (void)_handleZoomTransitionOsDismissForNodeId:(uint32_t)nodeId;
/// Emits a non-bubbling `"dock"` or `"close"` custom event when a native iOS docked sheet dismisses.
- (void)_handleDockedSheetOsDismissForNodeId:(uint32_t)nodeId docked:(BOOL)docked;
@end

/// The press that moves the focus, implemented by `NvAppleComponentHost (PressFocus)`.
@interface NvAppleComponentHost (PressFocusInternal)
/// Runs `send`, which gives `sample` to the core (`nil`: only a native control gets it), and moves the focus if this is the
/// press that does. `view` is what the OS hit. Returns the answer of `send`.
- (uint32_t)_dispatchFocusPress:(const nv::host::FocusPress::Sample &)sample
                         inView:(nullable NvPlatformView *)view
                           send:(uint32_t (^_Nullable)(void))send;
/// A sample on a native control that handles its pointers itself, so that the core does not get it.
- (void)_noteNativePointerKind:(NvInteractionEvent)kind
                         point:(CGPoint)point
                        inView:(nullable NvPlatformView *)view
                     pointerId:(uint32_t)pointerId
                   pointerType:(uint8_t)pointerType
                   timestampUs:(uint64_t)timestampUs;
#if !TARGET_OS_OSX
/// Makes `view` the first responder. While the keyboard is held, it becomes that only when the app has answered the press.
- (BOOL)_makeFirstResponder:(UIView *)view;
#endif
@end

/// Raw pointer hooks, implemented by `NvAppleComponentHost (Pointer)`.
@interface NvAppleComponentHost (PointerInternal)
/// Dispatches one untargeted OS pointer sample (`RAW_POINTER`) to the core pointer stage and
/// returns `NV_POINTER_OUTCOME_*` bits. `view` is what the OS hit.
- (uint32_t)_dispatchPointerRawKind:(NvInteractionEvent)kind
                              point:(CGPoint)point
                             inView:(nullable NvPlatformView *)view
                          pointerId:(uint32_t)pointerId
                        pointerType:(uint8_t)pointerType
                             button:(uint8_t)button
                            buttons:(uint16_t)buttons
                           pressure:(float)pressure
                        timestampUs:(uint64_t)timestampUs;
/// Dispatches `_rawPointerEvents` to the runtime; `NO` when the runtime refused the batch.
- (BOOL)_dispatchRawEvents:(uint32_t *)outcome changed:(bool *)changed;
- (void)_finishRawDispatch:(bool)changed outcome:(uint32_t)outcome;
/// Mirrors a changed scene and drains the emitted events after `_dispatchRawEvents:changed:`.
- (void)_finishRawDispatch:(bool)changed;
/// Consumes and returns whether the immediately preceding raw pointer release already targeted a node.
- (BOOL)_consumeRawPointerRelease;
/// Ends the contacts that ended during a reconcile, before core sees any newer sample.
- (void)_drainPendingPointerCancels;
#if TARGET_OS_OSX
/// W3C `KeyboardEvent.code` of a macOS virtual key code (`kVK_*`, layout independent), `nil` outside the table.
NSString *_Nullable NvAppleW3cCode(unsigned short keyCode);
/// Forwards one AppKit mouse or trackpad gesture event through the raw pointer pipeline.
- (BOOL)_forwardMouseEvent:(NSEvent *)event;
/// Cancels the trackpad gestures in progress at their last focal point (window resign-key, teardown).
- (void)_cancelTrackpadGestures;
#else
/// Creates the UIKit raw pointer / top-layer touch recognizer bound to this host.
- (UIGestureRecognizer *)_makeTopLayerPressRecognizer;
/// Creates a UIKit touch recognizer bound to this host with a surface-viewport origin offset
/// (for native `UIPopoverPresentationController` content views).
- (UIGestureRecognizer *)_makeTopLayerPressRecognizerWithOffset:(CGPoint)offset;
/// Updates the surface-viewport origin offset of a recognizer returned by
/// `_makeTopLayerPressRecognizerWithOffset:`.
- (void)_updateTopLayerPressRecognizer:(UIGestureRecognizer *)recognizer offset:(CGPoint)offset;
#endif
@end

NS_ASSUME_NONNULL_END