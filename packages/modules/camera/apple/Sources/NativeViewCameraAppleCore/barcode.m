/* Native Apple `AVCaptureMetadataOutput` barcode/QR scanning with per-code throttling,
 * format filtering, UTF-8 byte capping, and Direct-FFI `barcode_detected` emission. */
#import "internal.h"

#include <mach/mach_time.h>
#include <math.h>
#include <string.h>

static uint64_t nv_barcode_monotonic_ms(void) {
  static mach_timebase_info_data_t tb = {0u, 0u};
  if (tb.denom == 0u) {
    mach_timebase_info(&tb);
  }
  const uint64_t t = mach_absolute_time();
  return (uint64_t)(((__uint128_t)t * tb.numer) / ((__uint128_t)tb.denom * 1000000u));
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
    _session = session;
    _allowedFormatsMask = allowedMask;
    _throttleMs = throttleMs > 0u ? throttleMs : NV_CAMERA_DEFAULT_BARCODE_THROTTLE_MS;
    _recentMs = [NSMutableDictionary dictionaryWithCapacity:16u];
    _metadataQueue = dispatch_queue_create("nv.camera.metadata", DISPATCH_QUEUE_SERIAL);
  }
  return self;
}

- (bool)emitFormat:(NvHybridBarcodeFormat)fmt
             value:(NSString*)value
            bounds:(CGRect)bounds
             nowMs:(uint64_t)nowMs {
  NvCameraAppleSessionObj* sess = self.session;
  if (sess == nil || nv_session_is_closed(sess) || sess.sessionId == 0u) return false;
  if (value == nil || value.length == 0u) return false;
  if (self.allowedFormatsMask != 0u &&
      (self.allowedFormatsMask & (1u << (uint32_t)fmt)) == 0u) {
    return false;
  }

  const char* utf8 = value.UTF8String;
  if (utf8 == NULL) return false;
  const size_t rawLen = strlen(utf8);
  const size_t cappedLen = nv_utf8_truncate_len(utf8, rawLen, NV_CAMERA_MAX_BARCODE_VALUE_BYTES);
  if (cappedLen == 0u) return false;

  NSString* key = [NSString stringWithFormat:@"%u:%.*s", (unsigned)fmt, (int)cappedLen, utf8];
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
  ev.value = (NvC11StrView){(const uint8_t*)utf8, cappedLen};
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
  NvCameraAppleSessionObj* sess = self.session;
  if (sess == nil || nv_session_is_closed(sess) || metadataObjects.count == 0u) return;
  const uint64_t nowMs = nv_barcode_monotonic_ms();
  for (AVMetadataObject* obj in metadataObjects) {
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

void nv_cam_apple_barcode_detach_output(NvCameraAppleSessionObj* session, AVCaptureSession* cs) {
  if (session == nil) return;
  os_unfair_lock_lock(&session->_stateLock);
  NvCameraAppleBarcodeDelegate* del = session.barcodeDelegate;
  session.barcodeDelegate = nil;
  os_unfair_lock_unlock(&session->_stateLock);
  if (del != nil && del.metadataOutput != nil) {
    [del.metadataOutput setMetadataObjectsDelegate:nil queue:NULL];
    if (cs != nil) [cs removeOutput:del.metadataOutput];
    del.metadataOutput = nil;
  }
}

void nv_cam_apple_barcode_drain(NvCameraAppleSessionObj* session) {
  if (session == nil) return;
  os_unfair_lock_lock(&session->_stateLock);
  NvCameraAppleBarcodeDelegate* del = session.barcodeDelegate;
  session.barcodeDelegate = nil;
  os_unfair_lock_unlock(&session->_stateLock);
  if (del != nil) {
    if (del.metadataOutput != nil) {
      [del.metadataOutput setMetadataObjectsDelegate:nil queue:NULL];
      del.metadataOutput = nil;
    }
    if (del.metadataQueue != nil) {
      dispatch_sync(del.metadataQueue, ^{});
    }
  }
}

void nv_cam_apple_barcode_configure_output(
    NvCameraAppleSessionObj* session,
    AVCaptureSession* cs,
    const NvHybridCameraSessionConfigDecodeView* cfg) {
  if (session == nil || cs == nil || cfg == NULL) return;
  if (!cfg->barcode_scan.enabled) {
    nv_cam_apple_barcode_detach_output(session, cs);
    return;
  }
  const uint32_t mask = nv_cam_apple_barcode_formats_mask(&cfg->barcode_scan);
  NvCameraAppleBarcodeDelegate* del =
      [[NvCameraAppleBarcodeDelegate alloc] initWithSession:session
                                         allowedFormatsMask:mask
                                                 throttleMs:cfg->barcode_scan.throttle_ms];
  AVCaptureMetadataOutput* mout = [[AVCaptureMetadataOutput alloc] init];
  if (![cs canAddOutput:mout]) return;
  [cs addOutput:mout];
  [mout setMetadataObjectsDelegate:del queue:del.metadataQueue];

  NSSet<AVMetadataObjectType>* avail = [NSSet setWithArray:mout.availableMetadataObjectTypes ?: @[]];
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
  }
  del.metadataOutput = mout;
  os_unfair_lock_lock(&session->_stateLock);
  session.barcodeDelegate = del;
  os_unfair_lock_unlock(&session->_stateLock);
}

bool nv_camera_apple_barcode_format_supported(NvHybridBarcodeFormat fmt) {
  return nv_barcode_format_to_av_type(fmt) != nil;
}

int32_t nv_camera_apple_core_configure_headless_barcode(
    NativeViewCameraAppleCore* core,
    uint32_t session_id,
    bool enabled,
    uint32_t formats_mask,
    uint32_t throttle_ms) {
  NvCameraAppleCoreObj* coreObj = nv_cam_apple_core_obj(core);
  if (coreObj == nil) return NV_MOD_INVALID_ARG;
  NvCameraAppleSessionObj* sess = nv_cam_apple_session_lookup(coreObj, session_id);
  if (sess == nil) return NV_MOD_NOT_FOUND;
  if (!enabled) {
    os_unfair_lock_lock(&sess->_stateLock);
    sess.barcodeDelegate = nil;
    os_unfair_lock_unlock(&sess->_stateLock);
    return NV_MOD_OK;
  }
  NvCameraAppleBarcodeDelegate* del =
      [[NvCameraAppleBarcodeDelegate alloc] initWithSession:sess
                                         allowedFormatsMask:formats_mask
                                                 throttleMs:throttle_ms];
  os_unfair_lock_lock(&sess->_stateLock);
  sess.barcodeDelegate = del;
  os_unfair_lock_unlock(&sess->_stateLock);
  return NV_MOD_OK;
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
  return [del emitFormat:format value:val bounds:CGRectMake(x, y, width, height) nowMs:now_ms];
}
