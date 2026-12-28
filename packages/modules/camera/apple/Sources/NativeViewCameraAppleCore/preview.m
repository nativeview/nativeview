/* Native `AVCaptureVideoPreviewLayer` attachment, layout, mirror, and orientation hooks. */
#import "internal.h"
#include <nv/media_fit/placement_c.h>

#if NV_CAMERA_APPLE_HAS_AVCAPTURE

static CALayer* nv_resolve_host_layer(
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
#elif TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION
  (void)create_if_missing;
  __unsafe_unretained UIView* view = (__bridge UIView*)target_view_or_layer;
  return view.layer;
#else
  (void)create_if_missing;
  return nil;
#endif
}

static inline NvCameraApplePreviewFraming nv_cam_plain_framing(void) {
  NvCameraApplePreviewFraming f = {0.5f, 0.5f, 0.0f, 0.0f, 1.0f, 1.0f};
  return f;
}

static inline uint32_t nv_cam_resize_to_image_fit(uint8_t resize_mode) {
  switch (resize_mode) {
    case 1u: return NV_IMAGE_FIT_CONTAIN;
    case 2u: return NV_IMAGE_FIT_FILL;
    case 3u: return NV_IMAGE_FIT_NONE;
    case 4u: return NV_IMAGE_FIT_SCALE_DOWN;
    case 0u:
    default: return NV_IMAGE_FIT_COVER;
  }
}

static void nv_cam_apply_preview_frame(
    CALayer* hostLayer, AVCaptureVideoPreviewLayer* preview, uint8_t resize_mode,
    NvCameraApplePreviewFraming f, uint32_t natW, uint32_t natH, uint8_t orientation_lock) {
  CALayer* clipLayer = (preview.superlayer != nil && preview.superlayer != hostLayer)
      ? preview.superlayer : hostLayer;
  const CGRect bounds = hostLayer.bounds;
  const float px = isfinite(f.position_x) ? f.position_x : 0.5f;
  const float py = isfinite(f.position_y) ? f.position_y : 0.5f;
  const BOOL finVb = isfinite(f.view_x) && isfinite(f.view_y) && isfinite(f.view_w) && isfinite(f.view_h);
  const BOOL full = !finVb || (f.view_x == 0.0f && f.view_y == 0.0f && f.view_w == 1.0f && f.view_h == 1.0f);
  const BOOL plain = full && px == 0.5f && py == 0.5f && resize_mode <= 2u;
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  if (plain || natW == 0u || natH == 0u || bounds.size.width <= 0.0 || bounds.size.height <= 0.0) {
    if (clipLayer != hostLayer) clipLayer.frame = bounds;
    preview.frame = clipLayer.bounds;
    [CATransaction commit];
    return;
  }
  hostLayer.masksToBounds = YES;
  if (clipLayer != hostLayer) clipLayer.masksToBounds = YES;
  const bool quarterTurn = (orientation_lock == 1u || orientation_lock == 4u);
  const float effW = quarterTurn ? (float)natH : (float)natW;
  const float effH = quarterTurn ? (float)natW : (float)natH;
  const NvMediaFitFraming cf = {
      nv_cam_resize_to_image_fit(resize_mode), f.position_x, f.position_y,
      f.view_x, f.view_y, f.view_w, f.view_h};
  NvMediaFitPlacement p;
  if (!nv_media_fit_compute_placement((float)bounds.origin.x, (float)bounds.origin.y,
                                      (float)bounds.size.width, (float)bounds.size.height,
                                      effW, effH, cf, &p)) {
    if (clipLayer != hostLayer) clipLayer.frame = CGRectZero;
    preview.frame = CGRectZero;
    [CATransaction commit];
    return;
  }
  if (clipLayer != hostLayer) {
    clipLayer.frame = CGRectMake(p.dst_x, p.dst_y, p.dst_w, p.dst_h);
    preview.videoGravity = AVLayerVideoGravityResize;
    preview.frame = CGRectMake(p.image_x - p.dst_x, p.image_y - p.dst_y, p.image_w, p.image_h);
  } else {
    preview.videoGravity = AVLayerVideoGravityResize;
    preview.frame = CGRectMake(p.image_x, p.image_y, p.image_w, p.image_h);
  }
  [CATransaction commit];
}

void nv_cam_apple_apply_preview_props(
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
    if (@available(macOS 14.0, iOS 17.0, tvOS 17.0, *)) {
      const CGFloat angle = kAngles[orientation_lock];
      if ([conn isVideoRotationAngleSupported:angle]) conn.videoRotationAngle = angle;
    }
  }
}

int32_t nv_camera_apple_core_objc_attach_preview(
    void* core_objc_handle, uint32_t session_id, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* coreObj = (__bridge NvCameraAppleCoreObj*)core_objc_handle;
    if (nv_cam_apple_core_is_destroyed(coreObj)) return NV_MOD_NOT_FOUND;
    nv_camera_apple_core_objc_detach_preview(core_objc_handle, target_view_or_layer, is_layer);
    if (session_id == 0u) return NV_MOD_OK;

    NvCameraAppleSessionObj* session = nv_cam_apple_session_lookup(coreObj, session_id);
    if (session == nil) return NV_MOD_NOT_FOUND;

    __block int32_t rc = NV_MOD_NOT_FOUND;
    dispatch_block_t attachBlock = ^{
      CALayer* hostLayer = nv_resolve_host_layer(target_view_or_layer, is_layer, true);
      if (hostLayer == nil || nv_session_is_closed(session)) return;
      os_unfair_lock_lock(&session->_stateLock);
      AVCaptureSession* cs = session.captureSession;
      const bool front = session.isFrontCamera;
      const uint32_t natW = session.activeWidth;
      const uint32_t natH = session.activeHeight;
      os_unfair_lock_unlock(&session->_stateLock);
      CALayer* clipLayer = [CALayer layer];
      clipLayer.masksToBounds = YES;
      clipLayer.frame = hostLayer.bounds;
      AVCaptureVideoPreviewLayer* preview = [AVCaptureVideoPreviewLayer layerWithSession:cs];
      preview.frame = clipLayer.bounds;
#if TARGET_OS_OSX
      clipLayer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
      preview.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
#endif
      [clipLayer addSublayer:preview];
      nv_cam_apple_apply_preview_props(preview, resize_mode, mirror_mode, orientation_lock, front);
      [hostLayer insertSublayer:clipLayer atIndex:0u];
      const NvCameraApplePreviewFraming plain = nv_cam_plain_framing();
      nv_cam_apply_preview_frame(hostLayer, preview, resize_mode, plain, natW, natH, orientation_lock);

      NvCameraApplePreviewBinding* binding = [[NvCameraApplePreviewBinding alloc] init];
      binding.hostLayer = hostLayer;
      binding.previewLayer = preview;
      binding.resizeMode = resize_mode;
      binding.mirrorMode = mirror_mode;
      binding.orientationLock = orientation_lock;
      binding.framing = plain;
      os_unfair_lock_lock(&session->_stateLock);
      if (nv_session_is_closed(session)) {
        os_unfair_lock_unlock(&session->_stateLock);
        preview.session = nil;
        [clipLayer removeFromSuperlayer];
        return;
      }
      AVCaptureSession* latestCs = session.captureSession;
      [session.previews addObject:binding];
      os_unfair_lock_unlock(&session->_stateLock);
      if (latestCs != cs) {
        preview.session = latestCs;
      }
      rc = NV_MOD_OK;
    };
    if ([NSThread isMainThread]) attachBlock();
    else dispatch_sync(dispatch_get_main_queue(), attachBlock);
    return rc;
  }
  return NV_MOD_UNSUPPORTED;
}

void nv_camera_apple_core_objc_detach_preview(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* coreObj = (__bridge NvCameraAppleCoreObj*)core_objc_handle;
    if (nv_cam_apple_core_is_destroyed(coreObj)) return;
    dispatch_block_t detachBlock = ^{
      CALayer* hostLayer = nv_resolve_host_layer(target_view_or_layer, is_layer, false);
      if (hostLayer == nil) return;
      for (NvCameraAppleSessionObj* session in nv_cam_apple_core_all_sessions(coreObj)) {
        NSMutableArray<NvCameraApplePreviewBinding*>* removed = [NSMutableArray array];
        os_unfair_lock_lock(&session->_stateLock);
        for (NSInteger i = (NSInteger)session.previews.count - 1; i >= 0; --i) {
          NvCameraApplePreviewBinding* b = session.previews[(NSUInteger)i];
          if (b.hostLayer == nil || b.hostLayer == hostLayer) {
            [removed addObject:b];
            [session.previews removeObjectAtIndex:(NSUInteger)i];
          }
        }
        os_unfair_lock_unlock(&session->_stateLock);
        for (NvCameraApplePreviewBinding* b in removed) {
          CALayer* parent = b.previewLayer.superlayer;
          b.previewLayer.session = nil;
          [b.previewLayer removeFromSuperlayer];
          if (parent != nil && parent != b.hostLayer) {
            [parent removeFromSuperlayer];
          }
        }
      }
    };
    if ([NSThread isMainThread]) detachBlock();
    else dispatch_sync(dispatch_get_main_queue(), detachBlock);
  }
}

void nv_camera_apple_core_objc_update_preview_framing(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock,
    const NvCameraApplePreviewFraming* framing) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return;
  const NvCameraApplePreviewFraming f = framing != NULL ? *framing : nv_cam_plain_framing();
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* coreObj = (__bridge NvCameraAppleCoreObj*)core_objc_handle;
    if (nv_cam_apple_core_is_destroyed(coreObj)) return;
    dispatch_block_t updateBlock = ^{
      CALayer* hostLayer = nv_resolve_host_layer(target_view_or_layer, is_layer, false);
      if (hostLayer == nil) return;
      for (NvCameraAppleSessionObj* session in nv_cam_apple_core_all_sessions(coreObj)) {
        os_unfair_lock_lock(&session->_stateLock);
        NSArray<NvCameraApplePreviewBinding*>* bindings = [session.previews copy];
        const bool front = session.isFrontCamera;
        const uint32_t natW = session.activeWidth;
        const uint32_t natH = session.activeHeight;
        os_unfair_lock_unlock(&session->_stateLock);
        for (NvCameraApplePreviewBinding* b in bindings) {
          if (b.hostLayer == hostLayer) {
            b.resizeMode = resize_mode;
            b.mirrorMode = mirror_mode;
            b.orientationLock = orientation_lock;
            b.framing = f;
            nv_cam_apple_apply_preview_props(
                b.previewLayer, resize_mode, mirror_mode, orientation_lock, front);
            nv_cam_apply_preview_frame(
                hostLayer, b.previewLayer, resize_mode, f, natW, natH, orientation_lock);
          }
        }
      }
    };
    if ([NSThread isMainThread]) updateBlock();
    else dispatch_sync(dispatch_get_main_queue(), updateBlock);
  }
}

void nv_camera_apple_core_objc_update_preview_layout(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  const NvCameraApplePreviewFraming plain = nv_cam_plain_framing();
  nv_camera_apple_core_objc_update_preview_framing(
      core_objc_handle, target_view_or_layer, is_layer,
      resize_mode, mirror_mode, orientation_lock, &plain);
}

int32_t nv_camera_apple_core_attach_preview(
    NativeViewCameraAppleCore* core, uint32_t session_id, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  return nv_camera_apple_core_objc_attach_preview(
      nv_camera_apple_core_objc_handle(core), session_id, target_view_or_layer, is_layer,
      resize_mode, mirror_mode, orientation_lock);
}

void nv_camera_apple_core_detach_preview(
    NativeViewCameraAppleCore* core, void* target_view_or_layer, bool is_layer) {
  nv_camera_apple_core_objc_detach_preview(
      nv_camera_apple_core_objc_handle(core), target_view_or_layer, is_layer);
}

void nv_camera_apple_core_update_preview_layout(
    NativeViewCameraAppleCore* core, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  nv_camera_apple_core_objc_update_preview_layout(
      nv_camera_apple_core_objc_handle(core), target_view_or_layer, is_layer,
      resize_mode, mirror_mode, orientation_lock);
}

void nv_camera_apple_core_update_preview_framing(
    NativeViewCameraAppleCore* core, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock,
    const NvCameraApplePreviewFraming* framing) {
  nv_camera_apple_core_objc_update_preview_framing(
      nv_camera_apple_core_objc_handle(core), target_view_or_layer, is_layer,
      resize_mode, mirror_mode, orientation_lock, framing);
}

#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
