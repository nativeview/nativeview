#pragma once

#import <UIKit/UIKit.h>

#import "RCTNvComponentView.h"

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

@class NvIosAppDelegate;
@class NvIosSceneDelegate;

uint32_t NvAllocateIosSurfaceId(void);
bool NvIsPairURL(NSURL * _Nullable url);
bool NvShouldUseCompanionForLaunch(void);

@interface NvIosRootViewController : UIViewController
@property (nonatomic, assign) uint32_t surfaceId;
@property (nonatomic, strong) RCTNvComponentView *componentView;
@property (nonatomic, strong, nullable) UIStackView *errorStack;
@property (nonatomic, strong, nullable) UITextView *errorTextView;
@property (nonatomic, copy, nullable) NSString *pairEndpoint;
@property (nonatomic, copy, nullable) NSString *pairToken;
@property (nonatomic, copy, nullable) NSString *pairTransport;
@property (nonatomic, assign) CGSize initialViewportSize;
@property (nonatomic, assign) UIEdgeInsets initialSafeAreaInsets;
@property (nonatomic, assign) CGFloat initialDisplayScale;
@property (nonatomic, assign) BOOL initialDarkMode;
@property (nonatomic, copy, nullable) NSString *initialContentSizeCategory;
@property (nonatomic, assign) BOOL didAttemptLoad;
- (instancetype)initWithSurfaceId:(uint32_t)surfaceId;
- (void)applyPairURL:(NSURL *)url;
- (void)disconnectPairedIfNeeded;
- (void)saveFrame0IfNeeded;
- (void)teardownSurface;
@end

@interface NvIosSceneDelegate : UIResponder <UIWindowSceneDelegate>
@property (nonatomic, strong, nullable) UIWindow *window;
@property (nonatomic, assign, readonly) uint32_t surfaceId;
@end

@interface NvIosAppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, readonly) NSUInteger activeSceneCount;
- (uint32_t)registerSceneDelegate:(NvIosSceneDelegate *)sceneDelegate
                       forSession:(UISceneSession *)session;
- (void)unregisterSceneForSurfaceId:(uint32_t)surfaceId session:(UISceneSession *)session;
- (nullable NvIosSceneDelegate *)sceneDelegateForSurfaceId:(uint32_t)surfaceId;
- (NSArray<NSNumber *> *)activeSurfaceIds;
- (nullable NvModuleHandle)resolvePreloadedModule;
@end

NS_ASSUME_NONNULL_END
