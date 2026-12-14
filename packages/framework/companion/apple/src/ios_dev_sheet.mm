#import "internal.h"

#if !TARGET_OS_OSX

#import <UIKit/UIKit.h>
#import <nv/apple/support.h>
#import <nv/apple/uikit_surface_view.h>

@class NvCompanionIosDevSheetViewController;

namespace nv::companion::apple {
namespace {

struct IosSheetState {
  __weak UIViewController *presenting_vc = nil;
  __weak NvCompanionIosDevSheetViewController *active_sheet = nil;
  uintptr_t bound_sheet_token = 0;
};

IosSheetState &ios_state() noexcept {
  static IosSheetState s;
  return s;
}

}  // namespace
}  // namespace nv::companion::apple

/// Secondary host-owned UIKit surface view with dedicated reserved `surfaceId` for `DevSheetApp`.
@interface NvCompanionIosDevSheetView : NvUiKitSurfaceView
@end

@implementation NvCompanionIosDevSheetView
- (uint32_t)nvInitialSurfaceId {
  return nv::companion::apple::kDevSheetSurfaceId;
}
@end

@interface NvCompanionIosDevSheetViewController : UIViewController <UISheetPresentationControllerDelegate>
@property (nonatomic, strong, nullable) NvCompanionIosDevSheetView *surfaceView;
@property (nonatomic, assign) BOOL attached;
@property (nonatomic, assign) BOOL devSheetBound;
@property (nonatomic, copy, nullable) void (^onDidDismiss)(void);
- (void)detachAndTeardown;
@end

@implementation NvCompanionIosDevSheetViewController

- (void)viewDidLoad {
  [super viewDidLoad];
  self.view.backgroundColor = UIColor.systemBackgroundColor;

  NvCompanionIosDevSheetView *surfaceView = [[NvCompanionIosDevSheetView alloc] initWithFrame:CGRectZero];
  surfaceView.translatesAutoresizingMaskIntoConstraints = NO;
  surfaceView.backgroundColor = UIColor.systemBackgroundColor;

  auto &st = nv::companion::apple::state();
  if (st.register_plugins != nullptr) {
    st.register_plugins((__bridge void *)surfaceView, st.register_ctx);
  }

  [self.view addSubview:surfaceView];
  [NSLayoutConstraint activateConstraints:@[
    [surfaceView.topAnchor constraintEqualToAnchor:self.view.topAnchor],
    [surfaceView.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
    [surfaceView.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
    [surfaceView.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
  ]];
  self.surfaceView = surfaceView;
}

- (void)viewDidLayoutSubviews {
  [super viewDidLayoutSubviews];
  if (!self.attached && self.surfaceView != nil &&
      CGRectGetWidth(self.surfaceView.bounds) > 0.0 &&
      CGRectGetHeight(self.surfaceView.bounds) > 0.0) {
    if ([self _attachDevSheetRuntime]) {
      self.attached = YES;
    }
  }
}

- (void)viewSafeAreaInsetsDidChange {
  [super viewSafeAreaInsetsDidChange];
  [self.surfaceView setNeedsLayout];
}

- (BOOL)_attachDevSheetRuntime {
  using namespace nv::companion::apple;
  BridgeState &st = state();
  if (st.handle == nullptr || self.surfaceView == nil) return NO;
  NvAppleComponentHost *devHost = self.surfaceView.nvHost;
  if (devHost == nil || devHost.runtimeHandle == nullptr) return NO;

  const int32_t rc = nv_companion_attach_dev_sheet(st.handle, devHost.runtimeHandle);
  if (rc != NV_RUNTIME_OK) {
    log_companion_error("nv_companion_attach_dev_sheet", rc);
    return NO;
  }
  _devSheetBound = YES;
  ios_state().bound_sheet_token = reinterpret_cast<uintptr_t>((__bridge const void *)self);
  devHost.onBeforeFrame = ^{
    (void)poll_and_sync(true);
  };
  [devHost adoptExternalSurfaceId:kDevSheetSurfaceId attached:YES];
  return YES;
}

- (void)detachAndTeardown {
  using namespace nv::companion::apple;
  if (_devSheetBound) {
    _devSheetBound = NO;
    const uintptr_t selfToken = reinterpret_cast<uintptr_t>((__bridge const void *)self);
    if (ios_state().bound_sheet_token == selfToken) {
      ios_state().bound_sheet_token = 0;
      BridgeState &st = state();
      if (st.handle != nullptr) {
        (void)nv_companion_attach_dev_sheet(st.handle, nullptr);
      }
    }
  }
  if (self.surfaceView != nil) {
    NvAppleComponentHost *devHost = self.surfaceView.nvHost;
    devHost.onBeforeFrame = nil;
    devHost.onAfterFrame = nil;
    [devHost teardownSession];
    self.surfaceView = nil;
  }
  self.attached = NO;
  if (ios_state().active_sheet == self) {
    ios_state().active_sheet = nil;
  }
  void (^cb)(void) = self.onDidDismiss;
  self.onDidDismiss = nil;
  if (cb != nil) cb();
}

- (void)presentationControllerDidDismiss:(UIPresentationController *)presentationController {
  (void)presentationController;
  [self detachAndTeardown];
}

- (void)viewDidDisappear:(BOOL)animated {
  [super viewDidDisappear:animated];
  if (self.isBeingDismissed) {
    [self detachAndTeardown];
  }
}

- (void)dealloc {
  if ([NSThread isMainThread]) {
    [self detachAndTeardown];
    return;
  }
  const BOOL wasBound = _devSheetBound;
  _devSheetBound = NO;
  _attached = NO;
  const uintptr_t selfToken = reinterpret_cast<uintptr_t>((__bridge const void *)self);
  NvCompanionIosDevSheetView *surfaceView = _surfaceView;
  _surfaceView = nil;
  void (^cb)(void) = _onDidDismiss;
  _onDidDismiss = nil;
  dispatch_async(dispatch_get_main_queue(), ^{
    using namespace nv::companion::apple;
    if (wasBound && ios_state().bound_sheet_token == selfToken) {
      ios_state().bound_sheet_token = 0;
      BridgeState &st = state();
      if (st.handle != nullptr) {
        (void)nv_companion_attach_dev_sheet(st.handle, nullptr);
      }
    }
    if (surfaceView != nil) {
      NvAppleComponentHost *devHost = surfaceView.nvHost;
      devHost.onBeforeFrame = nil;
      devHost.onAfterFrame = nil;
      [devHost teardownSession];
    }
    if (cb != nil) cb();
  });
}

@end

namespace nv::companion::apple {
namespace {

UIViewController *resolve_presenter(void *explicit_vc) {
  UIViewController *base =
      explicit_vc != nullptr ? (__bridge UIViewController *)explicit_vc : ios_state().presenting_vc;
  while (base.presentedViewController != nil && !base.presentedViewController.isBeingDismissed) {
    if ([base.presentedViewController isKindOfClass:[NvCompanionIosDevSheetViewController class]]) {
      break;
    }
    base = base.presentedViewController;
  }
  return base;
}

}  // namespace

void ios_set_presenting_vc(void *presenting_vc) noexcept {
  if (presenting_vc != nullptr) {
    ios_state().presenting_vc = (__bridge UIViewController *)presenting_vc;
  }
}

bool ios_is_dev_sheet_open() noexcept {
  return ios_state().active_sheet != nil && ios_state().active_sheet.presentingViewController != nil;
}

void ios_teardown_dev_sheet() noexcept {
  NvCompanionIosDevSheetViewController *sheet = ios_state().active_sheet;
  ios_state().presenting_vc = nil;
  if (sheet != nil) {
    [sheet detachAndTeardown];
    if (sheet.presentingViewController != nil) {
      [sheet dismissViewControllerAnimated:NO completion:nil];
    }
  }
  ios_state().active_sheet = nil;
  ios_state().bound_sheet_token = 0;
}

}  // namespace nv::companion::apple

extern "C" {

bool nv_companion_apple_ios_attach(void *root_view,
                                   uint32_t surface_id,
                                   void *presenting_vc,
                                   NvCompanionAppleRegisterPluginsFn register_plugins,
                                   void *register_ctx) {
  if (root_view == nullptr) return false;
  nv::companion::apple::ios_set_presenting_vc(presenting_vc);
  NvAppleComponentViewBase *view = (__bridge NvAppleComponentViewBase *)root_view;
  return nv::companion::apple::bind_primary_surface(view, surface_id, register_plugins, register_ctx);
}

bool nv_companion_apple_ios_try_attach(void *root_view,
                                       uint32_t surface_id,
                                       void *presenting_vc,
                                       NSString *pair_endpoint,
                                       NSString *pair_transport,
                                       NvCompanionAppleRegisterPluginsFn register_plugins,
                                       void *register_ctx) {
  const bool had_cold_launch = nv_companion_apple_has_pending_urls();
  if (!nv_companion_apple_should_attach_for_pair(pair_endpoint)) return false;
  if (!nv_companion_apple_ios_attach(root_view, surface_id, presenting_vc, register_plugins, register_ctx)) {
    return false;
  }
  if (!had_cold_launch && pair_endpoint.length > 0 && nv_companion_apple_is_pair_url(pair_endpoint)) {
    NSString *resolved = pair_endpoint;
    if (pair_transport.length > 0) {
      if (const auto rewritten = nv::apple::apply_pair_transport(
              resolved.UTF8String ?: "", pair_transport.UTF8String ?: "")) {
        resolved = [NSString stringWithUTF8String:rewritten->c_str()];
      }
    }
    (void)nv_companion_apple_open_url(resolved);
  }
  return true;
}

bool nv_companion_apple_ios_handle_motion(int64_t motion_subtype, void *presenting_vc) {
  if (motion_subtype != static_cast<int64_t>(UIEventSubtypeMotionShake)) return false;
  if (!nv_companion_apple_is_attached()) return false;
  nv_companion_apple_ios_toggle_dev_sheet(presenting_vc);
  return true;
}

void nv_companion_apple_ios_toggle_dev_sheet(void *presenting_vc) {
  using namespace nv::companion::apple;
  if (state().handle == nullptr) return;

  NvCompanionIosDevSheetViewController *existing = ios_state().active_sheet;
  if (existing != nil && existing.presentingViewController != nil) {
    if (!existing.isBeingDismissed) {
      [existing dismissViewControllerAnimated:YES completion:^{
        [existing detachAndTeardown];
      }];
    }
    return;
  }
  if (existing != nil) {
    [existing detachAndTeardown];
  }

  UIViewController *presenter = resolve_presenter(presenting_vc);
  if (presenter == nil) return;

  NvCompanionIosDevSheetViewController *sheetVC = [[NvCompanionIosDevSheetViewController alloc] init];
  sheetVC.modalPresentationStyle = UIModalPresentationPageSheet;
  if (@available(iOS 15.0, *)) {
    UISheetPresentationController *sheet = sheetVC.sheetPresentationController;
    if (sheet != nil) {
      sheet.detents = @[
        [UISheetPresentationControllerDetent mediumDetent],
        [UISheetPresentationControllerDetent largeDetent],
      ];
      sheet.prefersGrabberVisible = YES;
      sheet.prefersScrollingExpandsWhenScrolledToEdge = YES;
      sheet.delegate = sheetVC;
    }
  } else {
    sheetVC.presentationController.delegate = sheetVC;
  }
  __weak NvCompanionIosDevSheetViewController *weakSheet = sheetVC;
  sheetVC.onDidDismiss = ^{
    NvCompanionIosDevSheetViewController *strongSheet = weakSheet;
    if (strongSheet != nil && ios_state().active_sheet == strongSheet) {
      ios_state().active_sheet = nil;
    }
  };
  ios_state().active_sheet = sheetVC;
  [presenter presentViewController:sheetVC animated:YES completion:nil];
}

}  // extern "C"

#endif
