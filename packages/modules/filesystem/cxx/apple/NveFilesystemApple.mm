#import "NveFilesystemApple.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <dispatch/dispatch.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

#include <nve/filesystem/filesystem_helpers.hpp>

#include <functional>
#include <mutex>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

#if TARGET_OS_IPHONE
@interface NveAppleDocumentPickerDelegate : NSObject <UIDocumentPickerDelegate>
- (instancetype)initWithOnPick:(std::function<void(NSArray<NSURL *> *)>)onPick
                      onCancel:(std::function<void()>)onCancel;
@end

@implementation NveAppleDocumentPickerDelegate {
  std::function<void(NSArray<NSURL *> *)> _onPick;
  std::function<void()> _onCancel;
}

- (instancetype)initWithOnPick:(std::function<void(NSArray<NSURL *> *)>)onPick
                      onCancel:(std::function<void()>)onCancel {
  if ((self = [super init])) {
    _onPick = std::move(onPick);
    _onCancel = std::move(onCancel);
  }
  return self;
}

- (void)documentPicker:(UIDocumentPickerViewController *)controller didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
  (void)controller;
  if (_onPick) _onPick(urls);
}

- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)controller {
  (void)controller;
  if (_onCancel) _onCancel();
}
@end
#endif

namespace nve::filesystem::apple {

namespace {

NSString *nsstring_from_sv(std::string_view sv) {
  if (sv.empty()) return @"";
  NSString *s = [[NSString alloc] initWithBytes:sv.data() length:sv.size() encoding:NSUTF8StringEncoding];
  return s ?: @"";
}

std::string utf8_from_nsstring(NSString *s) {
  if (s == nil || s.length == 0u) return {};
  NSData *data = [s dataUsingEncoding:NSUTF8StringEncoding];
  if (data == nil || data.length == 0u) return {};
  return std::string(static_cast<const char *>(data.bytes), data.length);
}

std::string strip_trailing_slash(std::string path) {
  while (path.size() > 1u && path.back() == '/') {
    path.pop_back();
  }
  return path;
}

NSArray<UTType *> *content_types_from_filters(const std::vector<nve::hybrid::FileFilter> &filters) {
  NSMutableArray<UTType *> *types = [NSMutableArray array];
  for (const auto &filter : filters) {
    for (const auto &raw_ext : filter.extensions) {
      const std::string ext = nve::filesystem_cxx::sanitize_extension(raw_ext);
      if (ext.empty()) continue;
      UTType *ut = [UTType typeWithFilenameExtension:nsstring_from_sv(ext)];
      if (ut != nil && ![types containsObject:ut]) {
        [types addObject:ut];
      }
    }
  }
  return types;
}

#if TARGET_OS_IPHONE
UIViewController *active_presenting_view_controller() {
  UIWindow *key_window = nil;
  for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
    if (![scene isKindOfClass:[UIWindowScene class]]) continue;
    UIWindowScene *ws = (UIWindowScene *)scene;
    for (UIWindow *w in ws.windows) {
      if (w.isKeyWindow) {
        key_window = w;
        break;
      }
      if (key_window == nil && !w.hidden) {
        key_window = w;
      }
    }
    if (key_window != nil && key_window.isKeyWindow) break;
  }
  UIViewController *vc = key_window.rootViewController;
  while (vc.presentedViewController != nil) {
    vc = vc.presentedViewController;
  }
  return vc;
}

NSString *sanitize_filename(const std::optional<std::string> &raw_name) {
  if (!raw_name.has_value() || raw_name->empty()) return @"untitled";
  NSString *name = nsstring_from_sv(*raw_name);
  NSString *base = [name lastPathComponent];
  if (base.length == 0u || [base isEqualToString:@"."] || [base isEqualToString:@".."] ||
      [base isEqualToString:@"/"]) {
    return @"untitled";
  }
  return base;
}
#endif

}  // namespace

struct AppleFilesystemHost::State {
  struct PendingOp {
#if TARGET_OS_IPHONE
    __weak UIDocumentPickerViewController *picker = nil;
    NveAppleDocumentPickerDelegate *delegate = nil;
    NSString *tempDir = nil;
#else
    __weak NSSavePanel *panel = nil;
#endif
    std::function<void()> on_cancel;
  };

  std::mutex mu;
  std::unordered_map<uint64_t, PendingOp> pending;

  bool is_pending(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu);
    return pending.find(request_id) != pending.end();
  }

  std::optional<PendingOp> take_pending(uint64_t request_id) {
    std::lock_guard<std::mutex> lock(mu);
    auto it = pending.find(request_id);
    if (it == pending.end()) return std::nullopt;
    PendingOp op = std::move(it->second);
    pending.erase(it);
    return op;
  }
};

AppleFilesystemHost::AppleFilesystemHost() : state_(std::make_shared<State>()) {}

AppleFilesystemHost::~AppleFilesystemHost() {
  std::vector<State::PendingOp> ops;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    ops.reserve(state_->pending.size());
    for (auto &kv : state_->pending) {
      ops.push_back(std::move(kv.second));
    }
    state_->pending.clear();
  }
  for (auto &op : ops) {
    if (op.on_cancel) {
      auto cb = std::move(op.on_cancel);
      try {
        cb();
      } catch (...) {
      }
    }
  }
  if (!ops.empty()) {
    auto shared_ops = std::make_shared<std::vector<State::PendingOp>>(std::move(ops));
    dispatch_async(dispatch_get_main_queue(), ^{
      for (const auto &op : *shared_ops) {
#if TARGET_OS_IPHONE
        if (op.picker != nil) [op.picker dismissViewControllerAnimated:NO completion:nil];
        if (op.tempDir.length > 0u) [NSFileManager.defaultManager removeItemAtPath:op.tempDir error:nil];
#else
        if (op.panel != nil) [op.panel cancel:nil];
#endif
      }
    });
  }
}

std::string AppleFilesystemHost::standardPath(NveSurfaceToken /*surface*/, nve::hybrid::StandardPathKind kind) {
  @autoreleasepool {
    using nve::hybrid::StandardPathKind;
    NSFileManager *fm = [NSFileManager defaultManager];
    if (kind == StandardPathKind::Temp) {
      NSString *tmp = NSTemporaryDirectory();
      if (tmp.length == 0u) {
        throw nve::host::DirectError(NVE_MOD_IO_ERROR, "NSTemporaryDirectory unavailable");
      }
      return strip_trailing_slash(utf8_from_nsstring(tmp));
    }

    NSSearchPathDirectory dir = NSApplicationSupportDirectory;
    switch (kind) {
      case StandardPathKind::Data:
        dir = NSApplicationSupportDirectory;
        break;
      case StandardPathKind::Cache:
        dir = NSCachesDirectory;
        break;
      case StandardPathKind::Config:
        dir = NSLibraryDirectory;
        break;
      case StandardPathKind::Documents:
        dir = NSDocumentDirectory;
        break;
      case StandardPathKind::Downloads:
#if TARGET_OS_IPHONE
        throw nve::host::DirectError(
            NVE_MOD_UNSUPPORTED, "iOS sandbox does not provide a shared Downloads directory");
#else
        dir = NSDownloadsDirectory;
        break;
#endif
      case StandardPathKind::Temp:
        break;
    }

    NSArray<NSURL *> *urls = [fm URLsForDirectory:dir inDomains:NSUserDomainMask];
    NSURL *url = urls.firstObject;
    if (url == nil || url.path.length == 0u) {
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, "NSFileManager returned no standard directory URL");
    }
    if (kind == StandardPathKind::Config) {
      url = [url URLByAppendingPathComponent:@"Preferences" isDirectory:YES];
    }
    return strip_trailing_slash(utf8_from_nsstring(url.path));
  }
}

void AppleFilesystemHost::pickFiles(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::FilePickerOptions &opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  auto state = state_;
  auto opts_copy = opts;
  auto done = std::make_shared<std::function<void(int32_t, std::vector<std::string>)>>(std::move(on_done));
  {
    std::lock_guard<std::mutex> lock(state->mu);
    State::PendingOp op{};
    op.on_cancel = [done]() { (*done)(NVE_MOD_CANCELLED, {}); };
    state->pending[request_id] = std::move(op);
  }

  dispatch_async(dispatch_get_main_queue(), ^{
    @autoreleasepool {
      if (!state->is_pending(request_id)) return;
#if TARGET_OS_IPHONE
      UIViewController *presenter = active_presenting_view_controller();
      if (presenter == nil) {
        if (state->take_pending(request_id).has_value()) {
          (*done)(NVE_MOD_UNSUPPORTED, {});
        }
        return;
      }
      NSArray<UTType *> *types = nil;
      if (opts_copy.pickDirectories) {
        types = @[ UTTypeFolder ];
      } else {
        NSArray<UTType *> *filtered = content_types_from_filters(opts_copy.filters);
        types = filtered.count > 0u ? filtered : @[ UTTypeItem ];
      }
      // Open files with `asCopy:YES` so iOS copies outside-sandbox files into an app-readable temp URL;
      // directories require `asCopy:NO`.
      UIDocumentPickerViewController *picker =
          [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:types
                                                                      asCopy:opts_copy.pickDirectories ? NO : YES];
      picker.allowsMultipleSelection = (opts_copy.allowMultiple && !opts_copy.pickDirectories) ? YES : NO;
      if (opts_copy.initialDir.has_value() && !opts_copy.initialDir->empty()) {
        picker.directoryURL = [NSURL fileURLWithPath:nsstring_from_sv(*opts_copy.initialDir) isDirectory:YES];
      }
      NveAppleDocumentPickerDelegate *delegate = [[NveAppleDocumentPickerDelegate alloc]
          initWithOnPick:[state, request_id, done](NSArray<NSURL *> *urls) {
            if (!state->take_pending(request_id).has_value()) return;
            std::vector<std::string> out;
            out.reserve(urls.count);
            for (NSURL *u in urls) {
              if (u.path.length > 0u) out.push_back(utf8_from_nsstring(u.path));
            }
            (*done)(NVE_MOD_OK, std::move(out));
          }
          onCancel:[state, request_id, done]() {
            if (!state->take_pending(request_id).has_value()) return;
            (*done)(NVE_MOD_OK, {});
          }];
      picker.delegate = delegate;
      {
        std::lock_guard<std::mutex> lock(state->mu);
        auto it = state->pending.find(request_id);
        if (it == state->pending.end()) return;
        it->second.picker = picker;
        it->second.delegate = delegate;
      }
      [presenter presentViewController:picker animated:YES completion:nil];
#else
      NSOpenPanel *panel = [NSOpenPanel openPanel];
      if (opts_copy.title.has_value() && !opts_copy.title->empty()) {
        panel.title = nsstring_from_sv(*opts_copy.title);
      }
      if (opts_copy.initialDir.has_value() && !opts_copy.initialDir->empty()) {
        panel.directoryURL = [NSURL fileURLWithPath:nsstring_from_sv(*opts_copy.initialDir) isDirectory:YES];
      }
      panel.allowsMultipleSelection = opts_copy.allowMultiple ? YES : NO;
      panel.canChooseFiles = opts_copy.pickDirectories ? NO : YES;
      panel.canChooseDirectories = opts_copy.pickDirectories ? YES : NO;
      NSArray<UTType *> *types = content_types_from_filters(opts_copy.filters);
      if (types.count > 0u && !opts_copy.pickDirectories) {
        panel.allowedContentTypes = types;
      }
      {
        std::lock_guard<std::mutex> lock(state->mu);
        auto it = state->pending.find(request_id);
        if (it == state->pending.end()) return;
        it->second.panel = panel;
      }
      [panel beginWithCompletionHandler:^(NSModalResponse response) {
        if (!state->take_pending(request_id).has_value()) return;
        std::vector<std::string> out;
        if (response == NSModalResponseOK) {
          out.reserve(panel.URLs.count);
          for (NSURL *u in panel.URLs) {
            if (u.path.length > 0u) out.push_back(utf8_from_nsstring(u.path));
          }
        }
        (*done)(NVE_MOD_OK, std::move(out));
      }];
#endif
    }
  });
}

void AppleFilesystemHost::saveFile(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::SaveFileOptions &opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  auto state = state_;
  auto opts_copy = opts;
  auto done = std::make_shared<std::function<void(int32_t, std::optional<std::string>)>>(std::move(on_done));
  {
    std::lock_guard<std::mutex> lock(state->mu);
    State::PendingOp op{};
    op.on_cancel = [done]() { (*done)(NVE_MOD_CANCELLED, std::nullopt); };
    state->pending[request_id] = std::move(op);
  }

  dispatch_async(dispatch_get_main_queue(), ^{
    @autoreleasepool {
      if (!state->is_pending(request_id)) return;
#if TARGET_OS_IPHONE
      UIViewController *presenter = active_presenting_view_controller();
      if (presenter == nil) {
        if (state->take_pending(request_id).has_value()) {
          (*done)(NVE_MOD_UNSUPPORTED, std::nullopt);
        }
        return;
      }
      NSString *tmp_dir = [NSTemporaryDirectory()
          stringByAppendingPathComponent:[NSString stringWithFormat:@"nve-save-%llu",
                                                                    static_cast<unsigned long long>(request_id)]];
      NSError *fs_err = nil;
      if (![NSFileManager.defaultManager createDirectoryAtPath:tmp_dir
                                   withIntermediateDirectories:YES
                                                    attributes:nil
                                                         error:&fs_err]) {
        if (state->take_pending(request_id).has_value()) {
          (*done)(NVE_MOD_IO_ERROR, std::nullopt);
        }
        return;
      }
      NSString *tmp_file = [tmp_dir stringByAppendingPathComponent:sanitize_filename(opts_copy.defaultName)];
      if (![NSFileManager.defaultManager createFileAtPath:tmp_file contents:[NSData data] attributes:nil]) {
        [NSFileManager.defaultManager removeItemAtPath:tmp_dir error:nil];
        if (state->take_pending(request_id).has_value()) {
          (*done)(NVE_MOD_IO_ERROR, std::nullopt);
        }
        return;
      }
      NSURL *tmp_url = [NSURL fileURLWithPath:tmp_file];
      UIDocumentPickerViewController *picker =
          [[UIDocumentPickerViewController alloc] initForExportingURLs:@[ tmp_url ] asCopy:YES];
      if (opts_copy.initialDir.has_value() && !opts_copy.initialDir->empty()) {
        picker.directoryURL = [NSURL fileURLWithPath:nsstring_from_sv(*opts_copy.initialDir) isDirectory:YES];
      }
      NveAppleDocumentPickerDelegate *delegate = [[NveAppleDocumentPickerDelegate alloc]
          initWithOnPick:[state, request_id, done](NSArray<NSURL *> *urls) {
            auto op = state->take_pending(request_id);
            if (!op.has_value()) return;
            if (op->tempDir.length > 0u) [NSFileManager.defaultManager removeItemAtPath:op->tempDir error:nil];
            NSURL *first = urls.firstObject;
            if (first != nil && first.path.length > 0u) {
              (*done)(NVE_MOD_OK, utf8_from_nsstring(first.path));
            } else {
              (*done)(NVE_MOD_OK, std::nullopt);
            }
          }
          onCancel:[state, request_id, done]() {
            auto op = state->take_pending(request_id);
            if (!op.has_value()) return;
            if (op->tempDir.length > 0u) [NSFileManager.defaultManager removeItemAtPath:op->tempDir error:nil];
            (*done)(NVE_MOD_OK, std::nullopt);
          }];
      picker.delegate = delegate;
      {
        std::lock_guard<std::mutex> lock(state->mu);
        auto it = state->pending.find(request_id);
        if (it == state->pending.end()) {
          [NSFileManager.defaultManager removeItemAtPath:tmp_dir error:nil];
          return;
        }
        it->second.picker = picker;
        it->second.delegate = delegate;
        it->second.tempDir = tmp_dir;
      }
      [presenter presentViewController:picker animated:YES completion:nil];
#else
      NSSavePanel *panel = [NSSavePanel savePanel];
      if (opts_copy.title.has_value() && !opts_copy.title->empty()) {
        panel.title = nsstring_from_sv(*opts_copy.title);
      }
      if (opts_copy.defaultName.has_value() && !opts_copy.defaultName->empty()) {
        panel.nameFieldStringValue = nsstring_from_sv(*opts_copy.defaultName);
      }
      if (opts_copy.initialDir.has_value() && !opts_copy.initialDir->empty()) {
        panel.directoryURL = [NSURL fileURLWithPath:nsstring_from_sv(*opts_copy.initialDir) isDirectory:YES];
      }
      NSArray<UTType *> *types = content_types_from_filters(opts_copy.filters);
      if (types.count > 0u) {
        panel.allowedContentTypes = types;
      }
      {
        std::lock_guard<std::mutex> lock(state->mu);
        auto it = state->pending.find(request_id);
        if (it == state->pending.end()) return;
        it->second.panel = panel;
      }
      [panel beginWithCompletionHandler:^(NSModalResponse response) {
        if (!state->take_pending(request_id).has_value()) return;
        if (response == NSModalResponseOK && panel.URL != nil && panel.URL.path.length > 0u) {
          (*done)(NVE_MOD_OK, utf8_from_nsstring(panel.URL.path));
        } else {
          (*done)(NVE_MOD_OK, std::nullopt);
        }
      }];
#endif
    }
  });
}

void AppleFilesystemHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  auto op = state_->take_pending(request_id);
  if (!op.has_value()) return;
  if (op->on_cancel) {
    auto cb = std::move(op->on_cancel);
    cb();
  }
  auto shared_op = std::make_shared<State::PendingOp>(std::move(*op));
  dispatch_async(dispatch_get_main_queue(), ^{
    @autoreleasepool {
#if TARGET_OS_IPHONE
      if (shared_op->picker != nil) {
        [shared_op->picker dismissViewControllerAnimated:YES completion:nil];
      }
      if (shared_op->tempDir.length > 0u) {
        [NSFileManager.defaultManager removeItemAtPath:shared_op->tempDir error:nil];
      }
#else
      if (shared_op->panel != nil) {
        [shared_op->panel cancel:nil];
      }
#endif
    }
  });
}

}  // namespace nve::filesystem::apple
