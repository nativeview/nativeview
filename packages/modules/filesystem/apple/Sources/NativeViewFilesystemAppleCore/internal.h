/* Private header shared between `NativeViewFilesystemAppleCore` `core.m` and `dialogs.m`. */
#ifndef NV_FILESYSTEM_APPLE_CORE_INTERNAL_H
#define NV_FILESYSTEM_APPLE_CORE_INTERNAL_H

#import "nv/filesystem/apple/core.h"
#include "../../../cxx/include/nv/filesystem/helpers_c.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
#import <UIKit/UIKit.h>
#endif

#if !__has_feature(objc_arc)
#error "NativeViewFilesystemAppleCore requires ARC (-fobjc-arc)"
#endif

#ifdef NV_FILESYSTEM_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names and internal C symbols distinct when a host loads
 * both a Rust cdylib (compiled via build.rs) and native Apple host targets in one process. */
#define NvFsAppleDocPickerDelegate NvFsAppleRustDocPickerDelegate
#define NvFsApplePendingOp NvFsAppleRustPendingOp
#define NvFsAppleScopedGrant NvFsAppleRustScopedGrant
#define NvFsAppleHostImpl NvFsAppleRustHostImpl
#define nv_fs_nsstring_utf8 nv_fs_rs_nsstring_utf8
#define nv_fs_emit_nsstring_path nv_fs_rs_emit_nsstring_path
#define nv_fs_content_types_from_filters nv_fs_rs_content_types_from_filters
#define nv_fs_invoke_pick_urls nv_fs_rs_invoke_pick_urls
#define nv_fs_invoke_save_url nv_fs_rs_invoke_save_url
#define nv_fs_active_presenter nv_fs_rs_active_presenter
#define nv_fs_sanitize_ios_filename nv_fs_rs_sanitize_ios_filename
#define nv_fs_configure_open_panel nv_fs_rs_configure_open_panel
#define nv_fs_configure_save_panel nv_fs_rs_configure_save_panel
#endif

#if TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
@interface NvFsAppleDocPickerDelegate : NSObject <UIDocumentPickerDelegate>
- (instancetype)initWithOnPick:(void (^)(NSArray<NSURL*>*))onPick
                      onCancel:(void (^)(void))onCancel;
@end

UIViewController* nv_fs_active_presenter(void);
NSString* nv_fs_sanitize_ios_filename(NSString* raw_name);
#endif

@interface NvFsApplePendingOp : NSObject
@property(nonatomic, assign) BOOL isSave;
@property(nonatomic, assign) nv_fs_apple_pick_done_cb pickCb;
@property(nonatomic, assign) nv_fs_apple_save_done_cb saveCb;
@property(nonatomic, assign) void* ctx;
#if TARGET_OS_OSX
@property(nonatomic, weak) NSSavePanel* panel;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
@property(nonatomic, weak) UIDocumentPickerViewController* picker;
@property(nonatomic, strong) NvFsAppleDocPickerDelegate* delegate;
@property(nonatomic, copy) NSString* tempDir;
#endif
- (void)invokeCancelled;
- (void)dismissOnMainAnimated:(BOOL)animated;
@end

@interface NvFsAppleScopedGrant : NSObject
@property(nonatomic, strong) NSURL* url;
@property(nonatomic, copy) NSString* canonicalPath;
@property(nonatomic, copy) NSString* resolvedPath;
@property(nonatomic, assign) BOOL startedAccess;
@end

@interface NvFsAppleHostImpl : NSObject {
 @public
  pthread_mutex_t _mu;
  NSMutableDictionary<NSNumber*, NvFsApplePendingOp*>* _pending;
  NSMutableDictionary<NSString*, NSURL*>* _scopedByPath;
  NSMutableDictionary<NSString*, NvFsAppleScopedGrant*>* _activeGrants;
  NSMutableSet<NSNumber*>* _cancelledIo;
  BOOL _destroyed;
}
- (BOOL)isPendingOp:(NvFsApplePendingOp*)op forRequestId:(uint64_t)request_id;
- (NvFsApplePendingOp*)takePendingOp:(NvFsApplePendingOp*)expected forRequestId:(uint64_t)request_id;
- (void)retainPickedURLs:(NSArray<NSURL*>*)urls;
- (NSURL*)retainedURLForPath:(NSString*)path;
- (void)trackGrantURL:(NSURL*)url forToken:(NSString*)token startedAccess:(BOOL)started;
- (BOOL)releaseGrantForToken:(NSString*)token;
@end

NSString* nv_fs_nsstring_utf8(const char* ptr, size_t len);
void nv_fs_emit_nsstring_path(
    NSString* path,
    BOOL strip_slash,
    nv_fs_apple_str_cb on_path,
    void* ctx);
NSArray<UTType*>* nv_fs_content_types_from_filters(
    const NvFsAppleFilter* filters,
    size_t filter_count);
void nv_fs_invoke_pick_urls(
    NSArray<NSURL*>* urls,
    nv_fs_apple_pick_done_cb on_done,
    void* ctx);
void nv_fs_invoke_save_url(
    NSURL* url,
    nv_fs_apple_save_done_cb on_done,
    void* ctx);

#if TARGET_OS_OSX
NSOpenPanel* nv_fs_configure_open_panel(
    NSString* title,
    NSString* initialDir,
    NSArray<UTType*>* types,
    BOOL allowMultiple,
    BOOL pickDirs);
NSSavePanel* nv_fs_configure_save_panel(
    NSString* title,
    NSString* defaultName,
    NSString* initialDir,
    NSArray<UTType*>* types);
#endif

#endif /* NV_FILESYSTEM_APPLE_CORE_INTERNAL_H */
