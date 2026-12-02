/* Native `AVCaptureVideoPreviewLayer` attachment, layout, mirror, and orientation hooks. */
#import "nve_camera_apple_internal.h"

static CALayer* nve_resolve_host_layer(
    void* target_view_or_layer, bool is_layer, bool create_if_missing) {
  if (target_view_or_layer == NULL) return nil;
  if (is_layer) return (__bridge CALayer*)target_view_or_layer;
#if TARGET_OS_OSX
  __unsafe_unretained NSView* view = (__bridge NSView*)target_view_or_layer;
  if (create_if_missing) {
    view.wantsLayer = YES;
  } else if (!view.wantsLayer) {
    return nil;
  }
  return view.layer;
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
  (void)create_if_missing;
  __unsafe_unretained UIView* view = (__bridge UIView*)target_view_or_layer;
  return view.layer;
#else
  (void)create_if_missing;
  return nil;
#endif
}

void nve_cam_apple_apply_preview_props(
    AVCaptureVideoPreviewLayer* layer, uint8_t resize_mode, uint8_t mirror_mode,
    uint8_t orientation_lock, bool is_front_camera) {
  if (layer == nil) return;
  switch (resize_mode) {
    case 1u:
      layer.videoGravity = AVLayerVideoGravityResizeAspect;
      break;
    case 2u:
      layer.videoGravity = AVLayerVideoGravityResize;
      break;
    default:
      layer.videoGravity = AVLayerVideoGravityResizeAspectFill;
      break;
  }
  AVCaptureConnection* conn = layer.connection;
  if (conn == nil) return;
  if (conn.isVideoMirroringSupported) {
    conn.automaticallyAdjustsVideoMirroring = NO;
    if (mirror_mode == 1u) conn.videoMirrored = NO;
    else if (mirror_mode == 2u) conn.videoMirrored = YES;
    else conn.videoMirrored = is_front_camera ? YES : NO;
  }
  if (orientation_lock >= 1u && orientation_lock <= 4u) {
    static const CGFloat kAngles[5] = {0.0, 90.0, 0.0, 180.0, 270.0};
    if (@available(macOS 14.0, iOS 17.0, *)) {
      const CGFloat angle = kAngles[orientation_lock];
      if ([conn isVideoRotationAngleSupported:angle]) conn.videoRotationAngle = angle;
    }
  }
}

int32_t nve_camera_apple_core_objc_attach_preview(
    void* core_objc_handle, uint32_t session_id, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraAppleCoreObj* coreObj = (__bridge NveCameraAppleCoreObj*)core_objc_handle;
  if (nve_cam_apple_core_is_destroyed(coreObj)) return NVE_MOD_NOT_FOUND;
  nve_camera_apple_core_objc_detach_preview(core_objc_handle, target_view_or_layer, is_layer);
  if (session_id == 0u) return NVE_MOD_OK;

  NveCameraAppleSessionObj* session = nve_cam_apple_session_lookup(coreObj, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;

  __block int32_t rc = NVE_MOD_NOT_FOUND;
  dispatch_block_t attachBlock = ^{
    CALayer* hostLayer = nve_resolve_host_layer(target_view_or_layer, is_layer, true);
    if (hostLayer == nil || nve_session_is_closed(session)) return;
    os_unfair_lock_lock(&session->_stateLock);
    AVCaptureSession* cs = session.captureSession;
    const bool front = session.isFrontCamera;
    os_unfair_lock_unlock(&session->_stateLock);
    AVCaptureVideoPreviewLayer* preview = [AVCaptureVideoPreviewLayer layerWithSession:cs];
    preview.frame = hostLayer.bounds;
#if TARGET_OS_OSX
    preview.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
#endif
    nve_cam_apple_apply_preview_props(preview, resize_mode, mirror_mode, orientation_lock, front);
    [hostLayer insertSublayer:preview atIndex:0u];

    NveCameraApplePreviewBinding* binding = [[NveCameraApplePreviewBinding alloc] init];
    binding.hostLayer = hostLayer;
    binding.previewLayer = preview;
    binding.resizeMode = resize_mode;
    binding.mirrorMode = mirror_mode;
    binding.orientationLock = orientation_lock;
    os_unfair_lock_lock(&session->_stateLock);
    if (nve_session_is_closed(session)) {
      os_unfair_lock_unlock(&session->_stateLock);
      preview.session = nil;
      [preview removeFromSuperlayer];
      return;
    }
    AVCaptureSession* latestCs = session.captureSession;
    [session.previews addObject:binding];
    os_unfair_lock_unlock(&session->_stateLock);
    if (latestCs != cs) {
      preview.session = latestCs;
    }
    rc = NVE_MOD_OK;
  };
  if ([NSThread isMainThread]) attachBlock();
  else dispatch_sync(dispatch_get_main_queue(), attachBlock);
  return rc;
}

void nve_camera_apple_core_objc_detach_preview(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return;
  NveCameraAppleCoreObj* coreObj = (__bridge NveCameraAppleCoreObj*)core_objc_handle;
  if (nve_cam_apple_core_is_destroyed(coreObj)) return;
  dispatch_block_t detachBlock = ^{
    CALayer* hostLayer = nve_resolve_host_layer(target_view_or_layer, is_layer, false);
    if (hostLayer == nil) return;
    for (NveCameraAppleSessionObj* session in nve_cam_apple_core_all_sessions(coreObj)) {
      NSMutableArray<NveCameraApplePreviewBinding*>* removed = [NSMutableArray array];
      os_unfair_lock_lock(&session->_stateLock);
      for (NSInteger i = (NSInteger)session.previews.count - 1; i >= 0; --i) {
        NveCameraApplePreviewBinding* b = session.previews[(NSUInteger)i];
        if (b.hostLayer == nil || b.hostLayer == hostLayer) {
          [removed addObject:b];
          [session.previews removeObjectAtIndex:(NSUInteger)i];
        }
      }
      os_unfair_lock_unlock(&session->_stateLock);
      for (NveCameraApplePreviewBinding* b in removed) {
        b.previewLayer.session = nil;
        [b.previewLayer removeFromSuperlayer];
      }
    }
  };
  if ([NSThread isMainThread]) detachBlock();
  else dispatch_sync(dispatch_get_main_queue(), detachBlock);
}

void nve_camera_apple_core_objc_update_preview_layout(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return;
  NveCameraAppleCoreObj* coreObj = (__bridge NveCameraAppleCoreObj*)core_objc_handle;
  if (nve_cam_apple_core_is_destroyed(coreObj)) return;
  dispatch_block_t updateBlock = ^{
    CALayer* hostLayer = nve_resolve_host_layer(target_view_or_layer, is_layer, false);
    if (hostLayer == nil) return;
    for (NveCameraAppleSessionObj* session in nve_cam_apple_core_all_sessions(coreObj)) {
      os_unfair_lock_lock(&session->_stateLock);
      NSArray<NveCameraApplePreviewBinding*>* bindings = [session.previews copy];
      const bool front = session.isFrontCamera;
      os_unfair_lock_unlock(&session->_stateLock);
      for (NveCameraApplePreviewBinding* b in bindings) {
        if (b.hostLayer == hostLayer) {
          b.previewLayer.frame = hostLayer.bounds;
          b.resizeMode = resize_mode;
          b.mirrorMode = mirror_mode;
          b.orientationLock = orientation_lock;
          nve_cam_apple_apply_preview_props(
              b.previewLayer, resize_mode, mirror_mode, orientation_lock, front);
        }
      }
    }
  };
  if ([NSThread isMainThread]) updateBlock();
  else dispatch_sync(dispatch_get_main_queue(), updateBlock);
}

int32_t nve_camera_apple_core_attach_preview(
    NveCameraAppleCore* core, uint32_t session_id, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  return nve_camera_apple_core_objc_attach_preview(
      nve_camera_apple_core_objc_handle(core), session_id, target_view_or_layer, is_layer,
      resize_mode, mirror_mode, orientation_lock);
}

void nve_camera_apple_core_detach_preview(
    NveCameraAppleCore* core, void* target_view_or_layer, bool is_layer) {
  nve_camera_apple_core_objc_detach_preview(
      nve_camera_apple_core_objc_handle(core), target_view_or_layer, is_layer);
}

void nve_camera_apple_core_update_preview_layout(
    NveCameraAppleCore* core, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  nve_camera_apple_core_objc_update_preview_layout(
      nve_camera_apple_core_objc_handle(core), target_view_or_layer, is_layer,
      resize_mode, mirror_mode, orientation_lock);
}
