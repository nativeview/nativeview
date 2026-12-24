#import "internal.h"

void nv_fs_apple_pick_files_async(
    NvFsAppleHost* host,
    uint64_t request_id,
    const NvFsApplePickOpts* opts,
    nv_fs_apple_pick_done_cb on_done,
    void* ctx) {
  if (host == NULL || opts == NULL) {
    if (on_done != NULL) on_done(ctx, NV_FS_APPLE_INVALID_ARG, NULL, NULL, 0u);
    return;
  }
#if !TARGET_OS_OSX && !(TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV)
  (void)request_id;
  if (on_done != NULL) on_done(ctx, NV_FS_APPLE_UNSUPPORTED, NULL, NULL, 0u);
  return;
#else
  @autoreleasepool {
    NvFsAppleHostImpl* impl = (__bridge NvFsAppleHostImpl*)host;
    NSString* title = nv_fs_nsstring_utf8(opts->title, opts->title_len);
    NSString* initialDir = nv_fs_nsstring_utf8(opts->initial_dir, opts->initial_dir_len);
    NSArray<UTType*>* types = nv_fs_content_types_from_filters(opts->filters, opts->filter_count);
    BOOL allowMultiple = opts->allow_multiple != 0u;
    BOOL pickDirs = opts->pick_directories != 0u;
    __weak id weakParent = opts->parent_handle != NULL ? (__bridge id)opts->parent_handle : nil;

    NvFsApplePendingOp* op = [[NvFsApplePendingOp alloc] init];
    op.isSave = NO;
    op.pickCb = on_done;
    op.ctx = ctx;

    NvFsApplePendingOp* displaced = nil;
    BOOL destroyed = NO;
    pthread_mutex_lock(&impl->_mu);
    if (impl->_destroyed) {
      destroyed = YES;
    } else {
      NSNumber* key = @(request_id);
      displaced = impl->_pending[key];
      impl->_pending[key] = op;
    }
    pthread_mutex_unlock(&impl->_mu);

    if (destroyed) {
      [op invokeCancelled];
      return;
    }
    if (displaced != nil) {
      [displaced invokeCancelled];
      dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
          [displaced dismissOnMainAnimated:NO];
        }
      });
    }

    dispatch_async(dispatch_get_main_queue(), ^{
      @autoreleasepool {
        if (![impl isPendingOp:op forRequestId:request_id]) return;
#if TARGET_OS_OSX
        NSOpenPanel* panel = nv_fs_configure_open_panel(title, initialDir, types, allowMultiple, pickDirs);
        pthread_mutex_lock(&impl->_mu);
        BOOL stillPending = (!impl->_destroyed && impl->_pending[@(request_id)] == op);
        if (stillPending) op.panel = panel;
        pthread_mutex_unlock(&impl->_mu);
        if (!stillPending) return;

        void (^handler)(NSModalResponse) = ^(NSModalResponse response) {
          if ([impl takePendingOp:op forRequestId:request_id] == nil) return;
          if (response == NSModalResponseOK) {
            [impl retainPickedURLs:panel.URLs];
            nv_fs_invoke_pick_urls(panel.URLs, op.pickCb, op.ctx);
          } else if (op.pickCb != NULL) {
            op.pickCb(op.ctx, NV_FS_APPLE_OK, NULL, NULL, 0u);
          }
        };
        id strongParent = weakParent;
        if (strongParent != nil && [strongParent isKindOfClass:[NSWindow class]] &&
            ((NSWindow*)strongParent).visible) {
          [panel beginSheetModalForWindow:(NSWindow*)strongParent completionHandler:handler];
        } else {
          [panel beginWithCompletionHandler:handler];
        }
#else
        (void)title;
        id strongParent = weakParent;
        UIViewController* presenter =
            (strongParent != nil && [strongParent isKindOfClass:[UIViewController class]])
                ? (UIViewController*)strongParent
                : nv_fs_active_presenter();
        if (presenter == nil) {
          if ([impl takePendingOp:op forRequestId:request_id] != nil && op.pickCb != NULL) {
            op.pickCb(op.ctx, NV_FS_APPLE_UNSUPPORTED, NULL, NULL, 0u);
          }
          return;
        }
        NSArray<UTType*>* contentTypes =
            pickDirs ? @[ UTTypeFolder ] : (types.count > 0u ? types : @[ UTTypeItem ]);
        UIDocumentPickerViewController* picker =
            [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:contentTypes
                                                                        asCopy:!pickDirs];
        picker.allowsMultipleSelection = (allowMultiple && !pickDirs);
        if (initialDir.length > 0u) {
          picker.directoryURL = [NSURL fileURLWithPath:initialDir isDirectory:YES];
        }
        NvFsAppleDocPickerDelegate* delegate = [[NvFsAppleDocPickerDelegate alloc]
            initWithOnPick:^(NSArray<NSURL*>* urls) {
              if ([impl takePendingOp:op forRequestId:request_id] == nil) return;
              [impl retainPickedURLs:urls];
              nv_fs_invoke_pick_urls(urls, op.pickCb, op.ctx);
            }
            onCancel:^{
              if ([impl takePendingOp:op forRequestId:request_id] == nil) return;
              if (op.pickCb != NULL) op.pickCb(op.ctx, NV_FS_APPLE_OK, NULL, NULL, 0u);
            }];
        picker.delegate = delegate;
        pthread_mutex_lock(&impl->_mu);
        BOOL stillPending = (!impl->_destroyed && impl->_pending[@(request_id)] == op);
        if (stillPending) {
          op.picker = picker;
          op.delegate = delegate;
        }
        pthread_mutex_unlock(&impl->_mu);
        if (!stillPending) return;
        [presenter presentViewController:picker animated:YES completion:nil];
#endif
      }
    });
  }
#endif
}

void nv_fs_apple_save_file_async(
    NvFsAppleHost* host,
    uint64_t request_id,
    const NvFsAppleSaveOpts* opts,
    nv_fs_apple_save_done_cb on_done,
    void* ctx) {
  if (host == NULL || opts == NULL) {
    if (on_done != NULL) on_done(ctx, NV_FS_APPLE_INVALID_ARG, NULL, 0u, 0u);
    return;
  }
#if !TARGET_OS_OSX && !(TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV)
  (void)request_id;
  if (on_done != NULL) on_done(ctx, NV_FS_APPLE_UNSUPPORTED, NULL, 0u, 0u);
  return;
#else
  @autoreleasepool {
    NvFsAppleHostImpl* impl = (__bridge NvFsAppleHostImpl*)host;
    NSString* title = nv_fs_nsstring_utf8(opts->title, opts->title_len);
    NSString* defaultName = nv_fs_nsstring_utf8(opts->default_name, opts->default_name_len);
    NSString* initialDir = nv_fs_nsstring_utf8(opts->initial_dir, opts->initial_dir_len);
    NSArray<UTType*>* types = nv_fs_content_types_from_filters(opts->filters, opts->filter_count);
    __weak id weakParent = opts->parent_handle != NULL ? (__bridge id)opts->parent_handle : nil;

    NvFsApplePendingOp* op = [[NvFsApplePendingOp alloc] init];
    op.isSave = YES;
    op.saveCb = on_done;
    op.ctx = ctx;

    NvFsApplePendingOp* displaced = nil;
    BOOL destroyed = NO;
    pthread_mutex_lock(&impl->_mu);
    if (impl->_destroyed) {
      destroyed = YES;
    } else {
      NSNumber* key = @(request_id);
      displaced = impl->_pending[key];
      impl->_pending[key] = op;
    }
    pthread_mutex_unlock(&impl->_mu);

    if (destroyed) {
      [op invokeCancelled];
      return;
    }
    if (displaced != nil) {
      [displaced invokeCancelled];
      dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
          [displaced dismissOnMainAnimated:NO];
        }
      });
    }

    dispatch_async(dispatch_get_main_queue(), ^{
      @autoreleasepool {
        if (![impl isPendingOp:op forRequestId:request_id]) return;
#if TARGET_OS_OSX
        NSSavePanel* panel = nv_fs_configure_save_panel(title, defaultName, initialDir, types);
        pthread_mutex_lock(&impl->_mu);
        BOOL stillPending = (!impl->_destroyed && impl->_pending[@(request_id)] == op);
        if (stillPending) op.panel = panel;
        pthread_mutex_unlock(&impl->_mu);
        if (!stillPending) return;

        void (^handler)(NSModalResponse) = ^(NSModalResponse response) {
          if ([impl takePendingOp:op forRequestId:request_id] == nil) return;
          if (response == NSModalResponseOK) {
            if (panel.URL != nil) [impl retainPickedURLs:@[ panel.URL ]];
            nv_fs_invoke_save_url(panel.URL, op.saveCb, op.ctx);
          } else if (op.saveCb != NULL) {
            op.saveCb(op.ctx, NV_FS_APPLE_OK, NULL, 0u, 0u);
          }
        };
        id strongParent = weakParent;
        if (strongParent != nil && [strongParent isKindOfClass:[NSWindow class]] &&
            ((NSWindow*)strongParent).visible) {
          [panel beginSheetModalForWindow:(NSWindow*)strongParent completionHandler:handler];
        } else {
          [panel beginWithCompletionHandler:handler];
        }
#else
        (void)title;
        (void)types;
        id strongParent = weakParent;
        UIViewController* presenter =
            (strongParent != nil && [strongParent isKindOfClass:[UIViewController class]])
                ? (UIViewController*)strongParent
                : nv_fs_active_presenter();
        if (presenter == nil) {
          if ([impl takePendingOp:op forRequestId:request_id] != nil && op.saveCb != NULL) {
            op.saveCb(op.ctx, NV_FS_APPLE_UNSUPPORTED, NULL, 0u, 0u);
          }
          return;
        }
        NSString* tmpDir = [NSTemporaryDirectory()
            stringByAppendingPathComponent:[NSString stringWithFormat:@"nv-save-%llu",
                                                                      (unsigned long long)request_id]];
        NSError* fsErr = nil;
        if (![NSFileManager.defaultManager createDirectoryAtPath:tmpDir
                                     withIntermediateDirectories:YES
                                                      attributes:nil
                                                           error:&fsErr]) {
          if ([impl takePendingOp:op forRequestId:request_id] != nil && op.saveCb != NULL) {
            op.saveCb(op.ctx, NV_FS_APPLE_IO_ERROR, NULL, 0u, 0u);
          }
          return;
        }
        NSString* tmpFile = [tmpDir stringByAppendingPathComponent:nv_fs_sanitize_ios_filename(defaultName)];
        if (![NSFileManager.defaultManager createFileAtPath:tmpFile contents:[NSData data] attributes:nil]) {
          [NSFileManager.defaultManager removeItemAtPath:tmpDir error:nil];
          if ([impl takePendingOp:op forRequestId:request_id] != nil && op.saveCb != NULL) {
            op.saveCb(op.ctx, NV_FS_APPLE_IO_ERROR, NULL, 0u, 0u);
          }
          return;
        }
        NSURL* tmpUrl = [NSURL fileURLWithPath:tmpFile];
        UIDocumentPickerViewController* picker =
            [[UIDocumentPickerViewController alloc] initForExportingURLs:@[ tmpUrl ] asCopy:YES];
        if (initialDir.length > 0u) {
          picker.directoryURL = [NSURL fileURLWithPath:initialDir isDirectory:YES];
        }
        NvFsAppleDocPickerDelegate* delegate = [[NvFsAppleDocPickerDelegate alloc]
            initWithOnPick:^(NSArray<NSURL*>* urls) {
              NvFsApplePendingOp* taken = [impl takePendingOp:op forRequestId:request_id];
              if (taken == nil) return;
              if (taken.tempDir.length > 0u) {
                [NSFileManager.defaultManager removeItemAtPath:taken.tempDir error:nil];
              }
              if (urls.firstObject != nil) [impl retainPickedURLs:@[ urls.firstObject ]];
              nv_fs_invoke_save_url(urls.firstObject, op.saveCb, op.ctx);
            }
            onCancel:^{
              NvFsApplePendingOp* taken = [impl takePendingOp:op forRequestId:request_id];
              if (taken == nil) return;
              if (taken.tempDir.length > 0u) {
                [NSFileManager.defaultManager removeItemAtPath:taken.tempDir error:nil];
              }
              if (op.saveCb != NULL) op.saveCb(op.ctx, NV_FS_APPLE_OK, NULL, 0u, 0u);
            }];
        picker.delegate = delegate;
        pthread_mutex_lock(&impl->_mu);
        BOOL stillPending = (!impl->_destroyed && impl->_pending[@(request_id)] == op);
        if (stillPending) {
          op.picker = picker;
          op.delegate = delegate;
          op.tempDir = tmpDir;
        }
        pthread_mutex_unlock(&impl->_mu);
        if (!stillPending) {
          [NSFileManager.defaultManager removeItemAtPath:tmpDir error:nil];
          return;
        }
        [presenter presentViewController:picker animated:YES completion:nil];
#endif
      }
    });
  }
#endif
}

void nv_fs_apple_cancel(NvFsAppleHost* host, uint64_t request_id) {
  if (host == NULL) return;
  @autoreleasepool {
    NvFsAppleHostImpl* impl = (__bridge NvFsAppleHostImpl*)host;
    NvFsApplePendingOp* op = [impl takePendingOp:nil forRequestId:request_id];
    if (op == nil) {
      if (request_id != 0u) {
        pthread_mutex_lock(&impl->_mu);
        if (!impl->_destroyed) {
          if (impl->_cancelledIo.count >= 256u) {
            [impl->_cancelledIo removeAllObjects];
          }
          [impl->_cancelledIo addObject:@(request_id)];
        }
        pthread_mutex_unlock(&impl->_mu);
      }
      return;
    }
    [op invokeCancelled];
    dispatch_async(dispatch_get_main_queue(), ^{
      @autoreleasepool {
        [op dismissOnMainAnimated:YES];
      }
    });
  }
}

uint8_t nv_fs_apple_io_consume_cancelled(NvFsAppleHost* host, uint64_t request_id) {
  if (host == NULL || request_id == 0u) return 0u;
  @autoreleasepool {
    NvFsAppleHostImpl* impl = (__bridge NvFsAppleHostImpl*)host;
    NSNumber* key = @(request_id);
    pthread_mutex_lock(&impl->_mu);
    BOOL cancelled = impl->_destroyed || [impl->_cancelledIo containsObject:key];
    if (cancelled) [impl->_cancelledIo removeObject:key];
    pthread_mutex_unlock(&impl->_mu);
    return cancelled ? 1u : 0u;
  }
}

int32_t nv_fs_apple_pick_files_sync(
    const NvFsApplePickOpts* opts,
    nv_fs_apple_pick_done_cb on_done,
    void* ctx) {
  if (opts == NULL) return NV_FS_APPLE_INVALID_ARG;
#if TARGET_OS_OSX
  @autoreleasepool {
    NSString* title = nv_fs_nsstring_utf8(opts->title, opts->title_len);
    NSString* initialDir = nv_fs_nsstring_utf8(opts->initial_dir, opts->initial_dir_len);
    NSArray<UTType*>* types = nv_fs_content_types_from_filters(opts->filters, opts->filter_count);
    BOOL allowMultiple = opts->allow_multiple != 0u;
    BOOL pickDirs = opts->pick_directories != 0u;
    void (^run)(void) = ^{
      @autoreleasepool {
        NSOpenPanel* panel = nv_fs_configure_open_panel(title, initialDir, types, allowMultiple, pickDirs);
        NSModalResponse resp = [panel runModal];
        if (resp == NSModalResponseOK) {
          nv_fs_invoke_pick_urls(panel.URLs, on_done, ctx);
        } else if (on_done != NULL) {
          on_done(ctx, NV_FS_APPLE_OK, NULL, NULL, 0u);
        }
      }
    };
    if ([NSThread isMainThread]) {
      run();
    } else {
      dispatch_sync(dispatch_get_main_queue(), run);
    }
    return NV_FS_APPLE_OK;
  }
#else
  if (on_done != NULL) on_done(ctx, NV_FS_APPLE_UNSUPPORTED, NULL, NULL, 0u);
  return NV_FS_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_fs_apple_save_file_sync(
    const NvFsAppleSaveOpts* opts,
    nv_fs_apple_save_done_cb on_done,
    void* ctx) {
  if (opts == NULL) return NV_FS_APPLE_INVALID_ARG;
#if TARGET_OS_OSX
  @autoreleasepool {
    NSString* title = nv_fs_nsstring_utf8(opts->title, opts->title_len);
    NSString* defaultName = nv_fs_nsstring_utf8(opts->default_name, opts->default_name_len);
    NSString* initialDir = nv_fs_nsstring_utf8(opts->initial_dir, opts->initial_dir_len);
    NSArray<UTType*>* types = nv_fs_content_types_from_filters(opts->filters, opts->filter_count);
    void (^run)(void) = ^{
      @autoreleasepool {
        NSSavePanel* panel = nv_fs_configure_save_panel(title, defaultName, initialDir, types);
        NSModalResponse resp = [panel runModal];
        if (resp == NSModalResponseOK) {
          nv_fs_invoke_save_url(panel.URL, on_done, ctx);
        } else if (on_done != NULL) {
          on_done(ctx, NV_FS_APPLE_OK, NULL, 0u, 0u);
        }
      }
    };
    if ([NSThread isMainThread]) {
      run();
    } else {
      dispatch_sync(dispatch_get_main_queue(), run);
    }
    return NV_FS_APPLE_OK;
  }
#else
  if (on_done != NULL) on_done(ctx, NV_FS_APPLE_UNSUPPORTED, NULL, 0u, 0u);
  return NV_FS_APPLE_UNSUPPORTED;
#endif
}
