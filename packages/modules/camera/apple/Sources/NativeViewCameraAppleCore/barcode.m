/* Native Apple `AVCaptureMetadataOutput` barcode/QR scanning with per-code throttling,
 * format filtering, UTF-8 byte capping, and Direct-FFI `barcode_detected` emission. */
#import "internal.h"

#if NV_CAMERA_APPLE_HAS_AVCAPTURE

#include <math.h>
#include <string.h>
#include <time.h>

static const void* const kNvCamAppleMetadataQueueKey = &kNvCamAppleMetadataQueueKey;

static uint64_t nv_barcode_monotonic_ms(void) {
  return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ULL;
}

static float nv_clamp_unit(float v, float lo, float hi) {
  if (!isfinite(v)) return lo;
  if (v < lo) return lo;
  if (v > hi) return hi;
  return v;
}

static size_t nv_utf8_truncate_len(const char* utf8, size_t len, size_t max_bytes) {
  if (utf8 == NULL || len <= max_bytes) return len;
  size_t end = max_bytes;
  while (end > 0u && (((uint8_t)utf8[end]) & 0xC0u) == 0x80u) {
    end -= 1u;
  }
  return end;
}

NV_CAMERA_APPLE_AVCAPTURE_API
static AVMetadataObjectType nv_barcode_format_to_av_type(NvHybridBarcodeFormat fmt) {
  switch (fmt) {
    case NV_HYBRID_BARCODE_FORMAT_QR: return AVMetadataObjectTypeQRCode;
    case NV_HYBRID_BARCODE_FORMAT_AZTEC: return AVMetadataObjectTypeAztecCode;
    case NV_HYBRID_BARCODE_FORMAT_DATA_MATRIX: return AVMetadataObjectTypeDataMatrixCode;
    case NV_HYBRID_BARCODE_FORMAT_EAN13: return AVMetadataObjectTypeEAN13Code;
    case NV_HYBRID_BARCODE_FORMAT_EAN8: return AVMetadataObjectTypeEAN8Code;
    case NV_HYBRID_BARCODE_FORMAT_UPC_A: return AVMetadataObjectTypeEAN13Code;
    case NV_HYBRID_BARCODE_FORMAT_UPC_E: return AVMetadataObjectTypeUPCECode;
    case NV_HYBRID_BARCODE_FORMAT_CODE128: return AVMetadataObjectTypeCode128Code;
    case NV_HYBRID_BARCODE_FORMAT_CODE39: return AVMetadataObjectTypeCode39Code;
    case NV_HYBRID_BARCODE_FORMAT_PDF417: return AVMetadataObjectTypePDF417Code;
    default: return nil;
  }
}

NV_CAMERA_APPLE_AVCAPTURE_API
static bool nv_av_type_to_barcode_format(
    AVMetadataObjectType avType,
    uint32_t allowedMask,
    NSString* __strong* ioValue,
    NvHybridBarcodeFormat* outFmt) {
  if (avType == nil || outFmt == NULL) return false;
  if ([avType isEqualToString:AVMetadataObjectTypeQRCode]) {
    *outFmt = NV_HYBRID_BARCODE_FORMAT_QR;
    return true;
  }
  if ([avType isEqualToString:AVMetadataObjectTypeAztecCode]) {
    *outFmt = NV_HYBRID_BARCODE_FORMAT_AZTEC;
    return true;
  }
  if ([avType isEqualToString:AVMetadataObjectTypeDataMatrixCode]) {
    *outFmt = NV_HYBRID_BARCODE_FORMAT_DATA_MATRIX;
    return true;
  }
  if ([avType isEqualToString:AVMetadataObjectTypeEAN13Code]) {
    /* AVFoundation delivers 12-digit UPC-A codes as 13-digit EAN-13 with a leading '0'. */
    const bool wantsUpcA = (allowedMask & (1u << NV_HYBRID_BARCODE_FORMAT_UPC_A)) != 0u;
    const bool wantsEan13 = (allowedMask & (1u << NV_HYBRID_BARCODE_FORMAT_EAN13)) != 0u;
    if (wantsUpcA && !wantsEan13 && ioValue != NULL && *ioValue != nil &&
        (*ioValue).length == 13u && [*ioValue hasPrefix:@"0"]) {
      *ioValue = [*ioValue substringFromIndex:1u];
      *outFmt = NV_HYBRID_BARCODE_FORMAT_UPC_A;
      return true;
    }
    *outFmt = NV_HYBRID_BARCODE_FORMAT_EAN13;
    return true;
  }
  if ([avType isEqualToString:AVMetadataObjectTypeEAN8Code]) {
    *outFmt = NV_HYBRID_BARCODE_FORMAT_EAN8;
    return true;
  }
  if ([avType isEqualToString:AVMetadataObjectTypeUPCECode]) {
    *outFmt = NV_HYBRID_BARCODE_FORMAT_UPC_E;
    return true;
  }
  if ([avType isEqualToString:AVMetadataObjectTypeCode128Code]) {
    *outFmt = NV_HYBRID_BARCODE_FORMAT_CODE128;
    return true;
  }
  if ([avType isEqualToString:AVMetadataObjectTypeCode39Code]) {
    *outFmt = NV_HYBRID_BARCODE_FORMAT_CODE39;
    return true;
  }
  if ([avType isEqualToString:AVMetadataObjectTypePDF417Code]) {
    *outFmt = NV_HYBRID_BARCODE_FORMAT_PDF417;
    return true;
  }
  return false;
}

uint32_t nv_cam_apple_barcode_formats_mask(const NvHybridBarcodeScanConfigDecodeView* scan) {
  if (scan == NULL) return 0u;
  uint32_t mask = 0u;
  NvC11WireReader r;
  uint32_t count = 0u;
  if (nv_hybrid_camera_barcode_scan_config_formats_iter_init(scan, &r, &count)) {
    for (uint32_t i = 0u; i < count; ++i) {
      NvHybridBarcodeFormat fmt = NV_HYBRID_BARCODE_FORMAT_QR;
      if (nv_hybrid_camera_barcode_scan_config_formats_iter_next(&r, &fmt) && fmt < 32u) {
        mask |= (1u << (uint32_t)fmt);
      }
    }
  }
  return mask;
}

NV_CAMERA_APPLE_AVCAPTURE_API
@interface NvCameraAppleBarcodeDelegate ()
@property(nonatomic, weak) NvCameraAppleSessionObj* session;
@property(nonatomic, assign) uint32_t allowedFormatsMask;
@property(nonatomic, assign) uint32_t throttleMs;
@property(nonatomic, strong) NSMutableDictionary<NSString*, NSNumber*>* recentMs;
- (bool)emitFormat:(NvHybridBarcodeFormat)fmt
             value:(NSString*)value
            bounds:(CGRect)bounds
             nowMs:(uint64_t)nowMs;
@end

@implementation NvCameraAppleBarcodeDelegate

- (instancetype)initWithSession:(NvCameraAppleSessionObj*)session
             allowedFormatsMask:(uint32_t)allowedMask
                     throttleMs:(uint32_t)throttleMs {
  self = [super init];
  if (self != nil) {
    atomic_init(&_invalidated, false);
    _session = session;
    _allowedFormatsMask = allowedMask;
    _throttleMs = throttleMs > 0u ? throttleMs : NV_CAMERA_DEFAULT_BARCODE_THROTTLE_MS;
    _recentMs = [NSMutableDictionary dictionaryWithCapacity:16u];
    _metadataQueue = dispatch_queue_create("nv.camera.metadata", DISPATCH_QUEUE_SERIAL);
    if (_metadataQueue != nil) {
      dispatch_queue_set_specific(
          _metadataQueue, kNvCamAppleMetadataQueueKey, (__bridge void*)_metadataQueue, NULL);
    }
  }
  return self;
}

- (bool)emitFormat:(NvHybridBarcodeFormat)fmt
             value:(NSString*)value
            bounds:(CGRect)bounds
             nowMs:(uint64_t)nowMs {
  if (atomic_load_explicit(&_invalidated, memory_order_acquire)) return false;
  NvCameraAppleSessionObj* sess = self.session;
  if (sess == nil || nv_session_is_closed(sess) || sess.sessionId == 0u) return false;
  if (value == nil || value.length == 0u) return false;
  if (self.allowedFormatsMask != 0u &&
      (self.allowedFormatsMask & (1u << (uint32_t)fmt)) == 0u) {
    return false;
  }

  __attribute__((objc_precise_lifetime)) NSData* utf8Data =
      [value dataUsingEncoding:NSUTF8StringEncoding];
  if (utf8Data == nil || utf8Data.length == 0u) return false;
  const uint8_t* utf8Bytes = (const uint8_t*)utf8Data.bytes;
  const size_t cappedLen = nv_utf8_truncate_len(
      (const char*)utf8Bytes, utf8Data.length, NV_CAMERA_MAX_BARCODE_VALUE_BYTES);
  if (cappedLen == 0u) return false;

  NSString* cappedStr = [[NSString alloc] initWithBytes:utf8Bytes
                                                 length:cappedLen
                                               encoding:NSUTF8StringEncoding];
  if (cappedStr == nil) return false;
  NSString* key = [NSString stringWithFormat:@"%u:%@", (unsigned)fmt, cappedStr];
  @synchronized(self.recentMs) {
    NSNumber* prev = self.recentMs[key];
    if (prev != nil) {
      const uint64_t prevMs = prev.unsignedLongLongValue;
      if (nowMs >= prevMs && (nowMs - prevMs) < (uint64_t)self.throttleMs) {
        return false;
      }
    }
    if (self.recentMs.count >= 64u && prev == nil) {
      NSString* oldestKey = nil;
      uint64_t oldestTs = UINT64_MAX;
      for (NSString* k in self.recentMs) {
        const uint64_t ts = self.recentMs[k].unsignedLongLongValue;
        if (ts < oldestTs) {
          oldestTs = ts;
          oldestKey = k;
        }
      }
      if (oldestKey != nil) [self.recentMs removeObjectForKey:oldestKey];
    }
    self.recentMs[key] = @(nowMs);
  }

  const float x = nv_clamp_unit((float)bounds.origin.x, 0.0f, 1.0f);
  const float y = nv_clamp_unit((float)bounds.origin.y, 0.0f, 1.0f);
  const float w = nv_clamp_unit((float)bounds.size.width, 0.0f, 1.0f - x);
  const float h = nv_clamp_unit((float)bounds.size.height, 0.0f, 1.0f - y);

  NvCameraAppleCoreObj* coreObj = sess.coreObj;
  if (coreObj == nil) return false;
  NvDirectEventSink sink;
  if (!nv_cam_apple_begin_sink_cb(coreObj, &sink)) return false;

  NvHybridBarcodeDetectedView ev;
  ev.session_id = sess.sessionId;
  ev.format = fmt;
  ev.value = (NvC11StrView){utf8Bytes, cappedLen};
  ev.x = x;
  ev.y = y;
  ev.width = w;
  ev.height = h;
  (void)nv_mod_camera_push_barcode_detected(sink, sess.surface, &ev);
  nv_cam_apple_end_sink_cb(coreObj);
  return true;
}

- (void)captureOutput:(AVCaptureOutput*)output
    didOutputMetadataObjects:(NSArray<__kindof AVMetadataObject*>*)metadataObjects
              fromConnection:(AVCaptureConnection*)connection {
  (void)output;
  (void)connection;
  if (atomic_load_explicit(&_invalidated, memory_order_acquire)) return;
  NvCameraAppleSessionObj* sess = self.session;
  if (sess == nil || nv_session_is_closed(sess) || metadataObjects.count == 0u) return;
  const uint64_t nowMs = nv_barcode_monotonic_ms();
  for (AVMetadataObject* obj in metadataObjects) {
    if (atomic_load_explicit(&_invalidated, memory_order_acquire)) return;
    if (![obj isKindOfClass:[AVMetadataMachineReadableCodeObject class]]) continue;
    AVMetadataMachineReadableCodeObject* code = (AVMetadataMachineReadableCodeObject*)obj;
    NSString* val = code.stringValue;
    if (val == nil || val.length == 0u) continue;
    NvHybridBarcodeFormat fmt = NV_HYBRID_BARCODE_FORMAT_QR;
    if (!nv_av_type_to_barcode_format(code.type, self.allowedFormatsMask, &val, &fmt)) {
      continue;
    }
    (void)[self emitFormat:fmt value:val bounds:code.bounds nowMs:nowMs];
  }
}

@end

NV_CAMERA_APPLE_AVCAPTURE_API
static void nv_cam_apple_barcode_drain_delegate(NvCameraAppleBarcodeDelegate* del) {
  if (del == nil) return;
  atomic_store_explicit(&del->_invalidated, true, memory_order_release);
  if (del.metadataOutput != nil) {
    [del.metadataOutput setMetadataObjectsDelegate:nil queue:NULL];
    del.metadataOutput = nil;
  }
  dispatch_queue_t q = del.metadataQueue;
  if (q != nil && dispatch_get_specific(kNvCamAppleMetadataQueueKey) != (__bridge void*)q) {
    dispatch_sync(q, ^{});
  }
}

NvCameraAppleBarcodeDelegate* nv_cam_apple_barcode_detach_output(
    NvCameraAppleSessionObj* session, AVCaptureSession* cs) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  NvCameraAppleBarcodeDelegate* del = session.barcodeDelegate;
  session.barcodeDelegate = nil;
  if (del != nil) {
    [session.retiringBarcodeDelegates addObject:del];
  }
  os_unfair_lock_unlock(&session->_stateLock);
  if (del != nil) {
    atomic_store_explicit(&del->_invalidated, true, memory_order_release);
    if (del.metadataOutput != nil) {
      [del.metadataOutput setMetadataObjectsDelegate:nil queue:NULL];
      if (cs != nil) [cs removeOutput:del.metadataOutput];
      del.metadataOutput = nil;
    }
  }
  return del;
}

void nv_cam_apple_barcode_drain(NvCameraAppleSessionObj* session) {
  if (session == nil) return;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    os_unfair_lock_lock(&session->_stateLock);
    NvCameraAppleBarcodeDelegate* del = session.barcodeDelegate;
    session.barcodeDelegate = nil;
    NSArray<NvCameraAppleBarcodeDelegate*>* retiring = [session.retiringBarcodeDelegates copy];
    [session.retiringBarcodeDelegates removeAllObjects];
    os_unfair_lock_unlock(&session->_stateLock);
    nv_cam_apple_barcode_drain_delegate(del);
    for (NvCameraAppleBarcodeDelegate* oldDel in retiring) {
      nv_cam_apple_barcode_drain_delegate(oldDel);
    }
  }
}

void nv_cam_apple_barcode_complete_after_drain(
    NvCameraAppleSessionObj* session,
    NvCameraAppleBarcodeDelegate* detached,
    dispatch_block_t completion) {
  if (completion == nil) return;
  dispatch_queue_t q = detached != nil ? detached.metadataQueue : nil;
  if (q == nil || dispatch_get_specific(kNvCamAppleMetadataQueueKey) == (__bridge void*)q) {
    if (session != nil && detached != nil) {
      os_unfair_lock_lock(&session->_stateLock);
      [session.retiringBarcodeDelegates removeObjectIdenticalTo:detached];
      os_unfair_lock_unlock(&session->_stateLock);
    }
    completion();
    return;
  }
  dispatch_async(q, ^{
    @autoreleasepool {
      if (session != nil) {
        os_unfair_lock_lock(&session->_stateLock);
        [session.retiringBarcodeDelegates removeObjectIdenticalTo:detached];
        os_unfair_lock_unlock(&session->_stateLock);
      }
      completion();
    }
  });
}

void nv_cam_apple_barcode_attach_output(
    NvCameraAppleSessionObj* session,
    AVCaptureSession* cs,
    const NvHybridCameraSessionConfigDecodeView* cfg) {
  if (session == nil || cs == nil || cfg == NULL) return;
  if (!cfg->barcode_scan.enabled) return;
  const uint32_t mask = nv_cam_apple_barcode_formats_mask(&cfg->barcode_scan);
  NvCameraAppleBarcodeDelegate* del =
      [[NvCameraAppleBarcodeDelegate alloc] initWithSession:session
                                         allowedFormatsMask:mask
                                                 throttleMs:cfg->barcode_scan.throttle_ms];
  AVCaptureMetadataOutput* mout = [[AVCaptureMetadataOutput alloc] init];
  if (![cs canAddOutput:mout]) return;
  [cs addOutput:mout];
  [mout setMetadataObjectsDelegate:del queue:del.metadataQueue];
  del.metadataOutput = mout;
  os_unfair_lock_lock(&session->_stateLock);
  session.barcodeDelegate = del;
  os_unfair_lock_unlock(&session->_stateLock);
}

void nv_cam_apple_barcode_apply_types(NvCameraAppleSessionObj* session, AVCaptureSession* cs) {
  if (session == nil || cs == nil) return;
  os_unfair_lock_lock(&session->_stateLock);
  NvCameraAppleBarcodeDelegate* del = session.barcodeDelegate;
  os_unfair_lock_unlock(&session->_stateLock);
  if (del == nil || atomic_load_explicit(&del->_invalidated, memory_order_acquire)) return;
  AVCaptureMetadataOutput* mout = del.metadataOutput;
  if (mout == nil) return;

  /* `availableMetadataObjectTypes` is populated only AFTER `commitConfiguration` creates the
   * output connection; query it here and detach the output if no requested symbologies exist. */
  NSSet<AVMetadataObjectType>* avail =
      [NSSet setWithArray:mout.availableMetadataObjectTypes ?: @[]];
  const uint32_t mask = del.allowedFormatsMask;
  NSMutableArray<AVMetadataObjectType>* types = [NSMutableArray arrayWithCapacity:10u];
  for (uint32_t i = 0u; i <= (uint32_t)NV_HYBRID_BARCODE_FORMAT_PDF417; ++i) {
    if (mask != 0u && (mask & (1u << i)) == 0u) continue;
    AVMetadataObjectType t = nv_barcode_format_to_av_type((NvHybridBarcodeFormat)i);
    if (t != nil && [avail containsObject:t] && ![types containsObject:t]) {
      [types addObject:t];
    }
  }
  if (types.count > 0u) {
    mout.metadataObjectTypes = types;
  } else {
    [cs beginConfiguration];
    (void)nv_cam_apple_barcode_detach_output(session, cs);
    [cs commitConfiguration];
  }
}

bool nv_camera_apple_barcode_format_supported(NvHybridBarcodeFormat fmt) {
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    return nv_barcode_format_to_av_type(fmt) != nil;
  }
  return false;
}

int32_t nv_camera_apple_core_configure_headless_barcode(
    NativeViewCameraAppleCore* core,
    uint32_t session_id,
    bool enabled,
    uint32_t formats_mask,
    uint32_t throttle_ms) {
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* coreObj = nv_cam_apple_core_obj(core);
    if (coreObj == nil) return NV_MOD_INVALID_ARG;
    NvCameraAppleSessionObj* sess = nv_cam_apple_session_lookup(coreObj, session_id);
    if (sess == nil) return NV_MOD_NOT_FOUND;
    NvCameraAppleBarcodeDelegate* prev = nil;
    if (!enabled) {
      os_unfair_lock_lock(&sess->_stateLock);
      prev = sess.barcodeDelegate;
      sess.barcodeDelegate = nil;
      os_unfair_lock_unlock(&sess->_stateLock);
      nv_cam_apple_barcode_drain_delegate(prev);
      return NV_MOD_OK;
    }
    NvCameraAppleBarcodeDelegate* del =
        [[NvCameraAppleBarcodeDelegate alloc] initWithSession:sess
                                           allowedFormatsMask:formats_mask
                                                   throttleMs:throttle_ms];
    os_unfair_lock_lock(&sess->_stateLock);
    prev = sess.barcodeDelegate;
    sess.barcodeDelegate = del;
    os_unfair_lock_unlock(&sess->_stateLock);
    nv_cam_apple_barcode_drain_delegate(prev);
    return NV_MOD_OK;
  }
  return NV_MOD_UNSUPPORTED;
}

bool nv_camera_apple_core_emit_barcode_for_test(
    NativeViewCameraAppleCore* core,
    uint32_t session_id,
    NvHybridBarcodeFormat format,
    const char* value_utf8,
    float x,
    float y,
    float width,
    float height,
    uint64_t now_ms) {
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleCoreObj* coreObj = nv_cam_apple_core_obj(core);
    if (coreObj == nil || value_utf8 == NULL) return false;
    NvCameraAppleSessionObj* sess = nv_cam_apple_session_lookup(coreObj, session_id);
    if (sess == nil) return false;
    os_unfair_lock_lock(&sess->_stateLock);
    NvCameraAppleBarcodeDelegate* del = sess.barcodeDelegate;
    os_unfair_lock_unlock(&sess->_stateLock);
    if (del == nil) return false;
    NSString* val = [NSString stringWithUTF8String:value_utf8];
    if (val == nil) return false;
    const CGRect bounds = CGRectMake(x, y, width, height);
    dispatch_queue_t q = del.metadataQueue;
    if (q != nil && dispatch_get_specific(kNvCamAppleMetadataQueueKey) != (__bridge void*)q) {
      __block bool emitted = false;
      dispatch_sync(q, ^{
        @autoreleasepool {
          emitted = [del emitFormat:format value:val bounds:bounds nowMs:now_ms];
        }
      });
      return emitted;
    }
    return [del emitFormat:format value:val bounds:bounds nowMs:now_ms];
  }
  return false;
}

#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
