#import "internal.h"

#if !TARGET_OS_OSX

#import <UIKit/UIKit.h>
#import <nv/apple/uikit_surface_view.h>

namespace {
constexpr uint32_t kDevSheetSurfaceId = 2u;
}  // namespace

/// Secondary host-owned UIKit surface view with dedicated `surfaceId = 2` for `DevSheetApp`.
@interface NvCompanionIosDevSheetView : NvUiKitSurfaceView
@end

@implementation NvCompanionIosDevSheetView
- (uint32_t)nvInitialSurfaceId {
  return kDevSheetSurfaceId;
}
@end

@interface NvCompanionIosDevSheetViewController : UIViewController <UISheetPresentationControllerDelegate>
@property (nonatomic, strong, nullable) NvCompanionIosDevSheetView *surfaceView;
@property (nonatomic, assign) BOOL attached;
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
    self.attached = YES;
    [self _attachDevSheetRuntime];
  }
}

- (void)viewSafeAreaInsetsDidChange {
  [super viewSafeAreaInsetsDidChange];
  [self.surfaceView setNeedsLayout];
}

- (void)_attachDevSheetRuntime {
  using namespace nv::companion::apple;
  BridgeState &st = state();
  if (st.handle == nullptr || self.surfaceView == nil) return;
  NvAppleComponentHost *devHost = self.surfaceView.nvHost;
  if (devHost == nil || devHost.runtimeHandle == nullptr) return;

  const int32_t rc = nv_companion_attach_dev_sheet(st.handle, devHost.runtimeHandle);
  if (rc != NV_RUNTIME_OK) {
    log_companion_error("nv_companion_attach_dev_sheet", rc);
    return;
  }
  devHost.onBeforeFrame = ^{
    (void)poll_and_sync(true);
  };
  [devHost adoptExternalSurfaceId:kDevSheetSurfaceId attached:YES];
}

- (void)detachAndTeardown {
  using namespace nv::companion::apple;
  BridgeState &st = state();
  if (st.handle != nullptr) {
    (void)nv_companion_attach_dev_sheet(st.handle, nullptr);
  }
  if (self.surfaceView != nil) {
    NvAppleComponentHost *devHost = self.surfaceView.nvHost;
    devHost.onBeforeFrame = nil;
    devHost.onAfterFrame = nil;
    [devHost teardownSession];
    self.surfaceView = nil;
  }
  self.attached = NO;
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
  [self detachAndTeardown];
}

@end

namespace nv::companion::apple {
namespace {

struct IosSheetState {
  __weak UIViewController *presenting_vc = nil;
  __weak NvCompanionIosDevSheetViewController *active_sheet = nil;
};

IosSheetState &ios_state() noexcept {
  static IosSheetState s;
  return s;
}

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
  ios_state().active_sheet = nil;
  ios_state().presenting_vc = nil;
  if (sheet != nil) {
    [sheet detachAndTeardown];
    if (sheet.presentingViewController != nil) {
      [sheet dismissViewControllerAnimated:NO completion:nil];
    }
  }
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

bool nv_companion_apple_ios_handle_motion(int64_t motion_subtype, void *presenting_vc) {
  if (motion_subtype != static_cast<int64_t>(UIEventSubtypeMotionShake)) return false;
  nv_companion_apple_ios_toggle_dev_sheet(presenting_vc);
  return true;
}

void nv_companion_apple_ios_toggle_dev_sheet(void *presenting_vc) {
  using namespace nv::companion::apple;
  if (state().handle == nullptr) return;

  NvCompanionIosDevSheetViewController *existing = ios_state().active_sheet;
  if (existing != nil && existing.presentingViewController != nil) {
    [existing dismissViewControllerAnimated:YES completion:^{
      [existing detachAndTeardown];
    }];
    return;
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
  sheetVC.onDidDismiss = ^{
    ios_state().active_sheet = nil;
  };
  ios_state().active_sheet = sheetVC;
  [presenter presentViewController:sheetVC animated:YES completion:nil];
}

}  // extern "C"

#endif
