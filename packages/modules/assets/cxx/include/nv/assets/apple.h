/* Header-only Apple (macOS + iOS) `asset://<rel>` resolver shared by the `nativeview-assets`
 * Apple core (Rust `BundleAssetSource` root) and the Apple image leaf decoder, so both read the
 * same root with the same rules as `nativeview_resources::read_contained_file`. Objective-C only. */
#ifndef NV_ASSET_APPLE_H
#define NV_ASSET_APPLE_H

#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#include <TargetConditionals.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include "path.h"

/* The `asset://` root of an `.app`: macOS `Contents/Resources`, iOS `<bundle>/assets`, or
 * `<executable dir>/assets` when unbundled. */
static inline NSString *nv_asset_apple_root(void) {
  NSBundle *bundle = NSBundle.mainBundle;
  if ([bundle.bundlePath.pathExtension caseInsensitiveCompare:@"app"] == NSOrderedSame && bundle.resourcePath.length) {
#if TARGET_OS_OSX
    return bundle.resourcePath;
#else
    return [bundle.resourcePath stringByAppendingPathComponent:@"assets"];
#endif
  }
  NSString *exe = bundle.executablePath ?: NSProcessInfo.processInfo.arguments.firstObject;
  return exe.length ? [exe.stringByDeletingLastPathComponent stringByAppendingPathComponent:@"assets"] : nil;
}

static inline NvAssetStatus nv_asset_errno_status(int err) { return (err == ENOENT || err == ENOTDIR) ? NV_ASSET_NOT_FOUND : NV_ASSET_IO; }

typedef NSData *(*NvAssetAppleOverrideFn)(const char *, size_t, uint64_t, NvAssetStatus *, uint64_t *);

static inline void nv_asset_apple_set_override_resolver(NvAssetAppleOverrideFn fn) {
  NSProcessInfo *pi = NSProcessInfo.processInfo;
  const void *key = (const void *)sel_registerName("nv_asset_apple_override_resolver");
  @synchronized(pi) {
    NSValue *boxed = fn != NULL ? [NSValue valueWithPointer:(const void *)fn] : nil;
    objc_setAssociatedObject(pi, key, boxed, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
}

static inline NSData *nv_asset_apple_try_override(const char *uri, size_t len, uint64_t max_bytes,
                                                  NvAssetStatus *status, uint64_t *size_out) {
  NSProcessInfo *pi = NSProcessInfo.processInfo;
  const void *key = (const void *)sel_registerName("nv_asset_apple_override_resolver");
  NvAssetAppleOverrideFn fn = NULL;
  @synchronized(pi) {
    NSValue *val = objc_getAssociatedObject(pi, key);
    if (val != nil) {
      fn = (NvAssetAppleOverrideFn)val.pointerValue;
    }
  }
  if (fn == NULL) {
    if (status != NULL) *status = NV_ASSET_NOT_HANDLED;
    return nil;
  }
  return fn(uri, len, max_bytes, status, size_out);
}

static inline NSData *nv_asset_apple_read_in_root(NSString *root, const char *uri, size_t len, uint64_t max_bytes,
                                                  NvAssetStatus *status, uint64_t *size_out) {
  NvAssetStatus ignored; uint64_t ignored_size;
  if (status == NULL) status = &ignored;
  if (size_out == NULL) size_out = &ignored_size;
  size_t rel_len = 0u;
  const char *rel = nv_asset_strip_scheme(uri, len, &rel_len);
  if (rel == NULL) { *status = NV_ASSET_NOT_HANDLED; return nil; }
  NvAssetStatus ov_status = NV_ASSET_NOT_HANDLED; uint64_t ov_size = 0u;
  NSData *ov_data = nv_asset_apple_try_override(uri, len, max_bytes, &ov_status, &ov_size);
  if (ov_status == NV_ASSET_OK && ov_data != nil) { *status = NV_ASSET_OK; return ov_data; }
  if (ov_status != NV_ASSET_NOT_FOUND && ov_status != NV_ASSET_NOT_HANDLED) { *status = ov_status; *size_out = ov_size; return nil; }
  char *decoded = (char *)malloc(rel_len + 1u);
  if (decoded == NULL) { *status = NV_ASSET_IO; return nil; }
  *status = nv_asset_decode_relative(rel, rel_len, decoded, rel_len + 1u);
  NSString *rel_str = *status == NV_ASSET_OK ? [NSString stringWithUTF8String:decoded] : nil;
  free(decoded);
  if (*status != NV_ASSET_OK) return nil;
  if (root.length == 0u || rel_str == nil) { *status = NV_ASSET_NOT_FOUND; return nil; }
  char root_real[PATH_MAX], target_real[PATH_MAX];
  if (realpath(root.fileSystemRepresentation, root_real) == NULL) { *status = nv_asset_errno_status(errno); return nil; }
  NSString *joined = [root stringByAppendingPathComponent:rel_str];
  if (realpath(joined.fileSystemRepresentation, target_real) == NULL) { *status = nv_asset_errno_status(errno); return nil; }
  const size_t root_len = strlen(root_real);
  const bool root_is_fs_root = root_len == 1u && root_real[0] == '/';
  if (strncmp(target_real, root_real, root_len) != 0 || (!root_is_fs_root && target_real[root_len] != '/' && target_real[root_len] != '\0')) {
    *status = NV_ASSET_PATH_TRAVERSAL; return nil;
  }
  struct stat st;
  if (stat(target_real, &st) != 0) { *status = nv_asset_errno_status(errno); return nil; }
  if (!S_ISREG(st.st_mode)) { *status = NV_ASSET_NOT_REGULAR_FILE; return nil; }
  if ((uint64_t)st.st_size > max_bytes) { *size_out = (uint64_t)st.st_size; *status = NV_ASSET_TOO_LARGE; return nil; }
  /* O_NONBLOCK: a FIFO swapped in after `stat` cannot block the open. */
  const int fd = open(target_real, O_RDONLY | O_NONBLOCK | O_CLOEXEC | O_NOFOLLOW);
  if (fd < 0) { *status = nv_asset_errno_status(errno); return nil; }
  struct stat fst;
  if (fstat(fd, &fst) != 0 || !S_ISREG(fst.st_mode)) { close(fd); *status = NV_ASSET_NOT_REGULAR_FILE; return nil; }
  if ((uint64_t)fst.st_size > max_bytes) { close(fd); *size_out = (uint64_t)fst.st_size; *status = NV_ASSET_TOO_LARGE; return nil; }
  NSMutableData *data = [NSMutableData dataWithLength:(NSUInteger)fst.st_size];
  size_t filled = 0u;
  for (;;) {
    if (filled == data.length) {
      if ((uint64_t)filled >= max_bytes) {
        unsigned char probe;
        if (read(fd, &probe, 1u) > 0) { close(fd); *size_out = (uint64_t)filled + 1u; *status = NV_ASSET_TOO_LARGE; return nil; }
        break;
      }
      const uint64_t grown = (uint64_t)data.length * 2u + 4096u;
      data.length = (NSUInteger)(grown > max_bytes ? max_bytes : grown);
    }
    const ssize_t n = read(fd, (unsigned char *)data.mutableBytes + filled, data.length - filled);
    if (n < 0) { if (errno == EINTR) continue; close(fd); *status = NV_ASSET_IO; return nil; }
    if (n == 0) break;
    filled += (size_t)n;
  }
  close(fd); data.length = filled; *status = NV_ASSET_OK;
  return data;
}

#endif /* NV_ASSET_APPLE_H */
