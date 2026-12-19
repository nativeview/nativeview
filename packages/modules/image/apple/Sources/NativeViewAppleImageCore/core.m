#import "nv/image/apple/core.h"

#include <nv/image/nv_image_cache_policy.generated.h>

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <stdlib.h>

#if (TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#endif

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

enum { kNvWorkers = 4u, kNvMaxDims = 1024u, kNvMaxFailed = 256u, kNvMaxParked = 1024u };

@interface NvImgWaiter : NSObject { @public NvAppleImageReadyFn fn; void *ctx; NvAppleImageCtxDestroyFn destroy; }
@end
@implementation NvImgWaiter
- (void)dealloc { if (destroy) destroy(ctx); }
@end

@interface NvImgNode : NSObject {
 @public
  NSString *key, *srcKey;
  uint16_t bucket;
  CGImageRef img;
  CGSize nat;
  size_t bytes;
  bool isNat, oversized;
  __unsafe_unretained NvImgNode *prev;
  NvImgNode *next;
}
@end
@implementation NvImgNode
- (void)dealloc { if (img) CGImageRelease(img); }
@end

@interface NvImgSlot : NSObject { @public uint64_t gen; NSMutableArray<NvImgWaiter *> *waiters; }
@end
@implementation NvImgSlot
@end

@interface NvImgCacheState : NSObject {
 @public
  NSLock *_lock;
  size_t _maxEntries, _maxBytes, _totalBytes, _pendingJobs, _runningJobs;
  uint64_t _generation, _decodeCount;
  bool _destroyed, _registeredGlobal;
  NSMutableDictionary<NSString *, NvImgNode *> *_nodes;
  NSMutableDictionary<NSString *, NSMutableSet<NSNumber *> *> *_bySrc;
  NvImgNode *_head, *_tail;
  NSMutableDictionary<NSString *, NSValue *> *_dims;
  NSMutableArray<NSString *> *_dimOrder;
  NSMutableDictionary<NSString *, NSNumber *> *_failed;
  NSMutableSet<NSString *> *_retryWakes;
  NSMutableDictionary<NSString *, NvImgSlot *> *_inFlight;
  NSMutableArray<NvImgWaiter *> *_parked;
  NSOperationQueue *_queue;
  NvAppleImageClockNowFn _clockNow;
  NvAppleImageClockScheduleFn _clockSchedule;
  void *_clockCtx, *_gateCtx;
  NvAppleImageCtxDestroyFn _clockDestroy, _gateDestroy;
  NvAppleImageDecodeGateFn _decodeGate;
#if TARGET_OS_OSX
  dispatch_source_t _pressureSource;
#endif
  NSMutableArray<id<NSObject>> *_obs;
}
- (void)trim:(NvAppleMemoryPressureLevel)level;
@end

@interface NvRetryBox : NSObject { @public __weak NvImgCacheState *state; NSString *reqKey; NvImgWaiter *waiter; }
@end
@implementation NvRetryBox
@end

static NSLock *nv_reg_lock(void) { static NSLock *l; static dispatch_once_t o; dispatch_once(&o, ^{ l = [NSLock new]; }); return l; }
static NSHashTable<NvImgCacheState *> *nv_reg_table(void) {
  static NSHashTable<NvImgCacheState *> *t; static dispatch_once_t o; dispatch_once(&o, ^{ t = [NSHashTable weakObjectsHashTable]; }); return t;
}
static NSString *nv_ckey(NSString *s, int32_t b) { return b == 0 ? s : [NSString stringWithFormat:@"%@#b%d", s, b]; }
static bool nv_give(NvAppleDecodedImage * _Nullable dst, NvAppleDecodedImage src, bool has) {
  if (dst) *dst = src; else if (src.image) CGImageRelease(src.image); return has;
}
static void nv_fire_retry(void *raw) {
  if (!raw) return;
  @autoreleasepool {
    NvRetryBox *b = (__bridge_transfer NvRetryBox *)raw;
    NvImgCacheState *st = b->state; if (!st) return;
    [st->_lock lock]; [st->_retryWakes removeObject:b->reqKey]; const bool live = !st->_destroyed; [st->_lock unlock];
    if (live && b->waiter->fn) b->waiter->fn(b->waiter->ctx, NV_APPLE_IMAGE_READY_RETRY, NULL);
  }
}

@implementation NvImgCacheState
- (instancetype)initWithConfig:(const NvAppleImageCacheConfig *)c {
  if ((self = [super init])) {
    _lock = [NSLock new]; _generation = 1u;
    _maxEntries = (c && c->max_entries) ? c->max_entries : 128u;
    _maxBytes = (c && c->max_bytes) ? c->max_bytes : nv_apple_image_cache_default_max_bytes();
    _nodes = [NSMutableDictionary new]; _bySrc = [NSMutableDictionary new]; _dims = [NSMutableDictionary new];
    _dimOrder = [NSMutableArray new]; _failed = [NSMutableDictionary new]; _retryWakes = [NSMutableSet new];
    _inFlight = [NSMutableDictionary new]; _parked = [NSMutableArray new]; _obs = [NSMutableArray new];
    _queue = [NSOperationQueue new]; _queue.name = @"io.github.nativeview.apple.image-decode";
    _queue.maxConcurrentOperationCount = kNvWorkers; _queue.qualityOfService = NSQualityOfServiceUserInitiated;
    if (c) {
      _clockNow = c->clock_now; _clockSchedule = c->clock_schedule; _clockCtx = c->clock_ctx; _clockDestroy = c->clock_destroy;
      _decodeGate = c->decode_gate; _gateCtx = c->gate_ctx; _gateDestroy = c->gate_destroy; _registeredGlobal = c->register_global;
      if (_registeredGlobal) { [nv_reg_lock() lock]; [nv_reg_table() addObject:self]; [nv_reg_lock() unlock]; }
      if (c->observe_system_pressure) [self installObs];
    }
  }
  return self;
}

- (void)installObs {
  __weak NvImgCacheState *ws = self;
#if TARGET_OS_OSX
  dispatch_source_t s = dispatch_source_create(DISPATCH_SOURCE_TYPE_MEMORYPRESSURE, 0,
      DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL, dispatch_get_global_queue(QOS_CLASS_UTILITY, 0));
  if (s) {
    dispatch_source_set_event_handler(s, ^{
      NvImgCacheState *st = ws; if (!st) return;
      const unsigned long f = dispatch_source_get_data(s);
      if (f & DISPATCH_MEMORYPRESSURE_CRITICAL) [st trim:NV_APPLE_MEMORY_PRESSURE_CRITICAL];
      else if (f & DISPATCH_MEMORYPRESSURE_WARN) [st trim:NV_APPLE_MEMORY_PRESSURE_MODERATE];
    });
    _pressureSource = s; dispatch_resume(s);
  }
#elif (TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION) && !TARGET_OS_WATCH
  NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
  [_obs addObject:[nc addObserverForName:UIApplicationDidReceiveMemoryWarningNotification object:nil queue:nil usingBlock:^(__unused NSNotification *n) { [ws trim:NV_APPLE_MEMORY_PRESSURE_CRITICAL]; }]];
  [_obs addObject:[nc addObserverForName:UIApplicationDidEnterBackgroundNotification object:nil queue:nil usingBlock:^(__unused NSNotification *n) { [ws trim:NV_APPLE_MEMORY_PRESSURE_BACKGROUND]; }]];
#else
  (void)ws;
#endif
}

- (void)removeObs {
#if TARGET_OS_OSX
  if (_pressureSource) { dispatch_source_cancel(_pressureSource); _pressureSource = nil; }
#endif
  for (id tok in _obs) [NSNotificationCenter.defaultCenter removeObserver:tok];
  [_obs removeAllObjects];
}

- (void)dealloc { [self removeObs]; [self lruClear]; if (_clockDestroy) _clockDestroy(_clockCtx); if (_gateDestroy) _gateDestroy(_gateCtx); }
- (double)nowSec { return _clockNow ? _clockNow(_clockCtx) : NSProcessInfo.processInfo.systemUptime; }
- (void)lruPush:(NvImgNode *)n { n->prev = nil; n->next = _head; if (_head) _head->prev = n; _head = n; if (!_tail) _tail = n; }
- (void)lruUnlink:(NvImgNode *)n {
  if (n->prev) n->prev->next = n->next; if (n->next) n->next->prev = n->prev;
  if (_head == n) _head = n->next; if (_tail == n) _tail = n->prev; n->prev = nil; n->next = nil;
}
- (void)lruRemove:(NvImgNode *)n {
  [self lruUnlink:n]; [_nodes removeObjectForKey:n->key];
  _totalBytes = _totalBytes >= n->bytes ? (_totalBytes - n->bytes) : 0u;
  NSMutableSet<NSNumber *> *set = _bySrc[n->srcKey];
  if (set) { [set removeObject:@(n->bucket)]; if (!set.count) [_bySrc removeObjectForKey:n->srcKey]; }
}
- (NvImgNode *)lruTouch:(NSString *)k { NvImgNode *n = _nodes[k]; if (n && n != _head) { [self lruUnlink:n]; [self lruPush:n]; } return n; }
- (void)lruClear {
  for (NvImgNode *c = _head; c;) { NvImgNode *nxt = c->next; c->prev = nil; c->next = nil; c = nxt; }
  _head = nil; _tail = nil; [_nodes removeAllObjects]; [_bySrc removeAllObjects]; _totalBytes = 0u;
}
- (void)lruTrim:(size_t)target {
  for (NvImgNode *c = _tail; _totalBytes > target && c;) { NvImgNode *p = c->prev; if (c->oversized) [self lruRemove:c]; c = p; }
  while (_totalBytes > target && _tail) [self lruRemove:_tail];
}

- (void)recordDim:(NSString *)srcKey nat:(CGSize)nat {
  const bool ok = nat.width > 0.0 && nat.height > 0.0;
  if (!ok && _dims[srcKey]) return;
  const bool added = (_dims[srcKey] == nil);
  const CGSize v = ok ? nat : CGSizeZero;
  _dims[srcKey] = [NSValue valueWithBytes:&v objCType:@encode(CGSize)];
  if (added) { [_dimOrder addObject:srcKey]; if (_dimOrder.count > kNvMaxDims) { [_dims removeObjectForKey:_dimOrder[0]]; [_dimOrder removeObjectAtIndex:0]; } }
}

- (bool)lruInsert:(NSString *)srcKey decoded:(const NvAppleDecodedImage *)d {
  if (!d->image) return false;
  [self recordDim:srcKey nat:d->natural_size];
  const uint16_t eb = d->is_natural_size ? 0u : d->bucket_px;
  NSString *k = nv_ckey(srcKey, (int32_t)eb);
  if (_nodes[k]) [self lruRemove:_nodes[k]];
  const size_t bytes = d->byte_count ? d->byte_count : 1u;
  if (bytes > _maxBytes) return false;
  while ((_nodes.count >= _maxEntries || _totalBytes + bytes > _maxBytes) && _tail) [self lruRemove:_tail];
  NvImgNode *n = [NvImgNode new];
  n->key = k; n->srcKey = srcKey; n->bucket = eb; n->img = CGImageRetain(d->image);
  n->nat = d->natural_size; n->bytes = bytes; n->isNat = d->is_natural_size;
  [self lruPush:n]; _nodes[k] = n;
  NSMutableSet<NSNumber *> *set = _bySrc[srcKey] ?: (_bySrc[srcKey] = [NSMutableSet new]);
  [set addObject:@(eb)]; _totalBytes += bytes; return true;
}

- (void)recordFail:(NSString *)reqKey { if (_failed.count >= kNvMaxFailed) [_failed removeAllObjects]; _failed[reqKey] = @([self nowSec]); }

- (NvImgNode *)lookupBest:(NSString *)srcKey needed:(uint16_t)needed isHit:(bool *)hit {
  *hit = false;
  NSSet<NSNumber *> *bs = _bySrc[srcKey];
  if (!bs.count) return nil;
  if ([bs containsObject:@(0)]) { NvImgNode *n = [self lruTouch:nv_ckey(srcKey, 0)]; if (n) { *hit = true; return n; } }
  if (!needed) {
    uint16_t mx = 0u; for (NSNumber *x in bs) if (x.unsignedShortValue > mx) mx = x.unsignedShortValue;
    return mx ? [self lruTouch:nv_ckey(srcKey, (int32_t)mx)] : nil;
  }
  if ([bs containsObject:@(needed)]) { NvImgNode *n = [self lruTouch:nv_ckey(srcKey, (int32_t)needed)]; if (n) { n->oversized = false; *hit = true; return n; } }
  const uint32_t maxH = (uint32_t)needed * 2u; uint16_t bh = 0u, bo = 0u, bp = 0u;
  for (NSNumber *x in bs) {
    const uint16_t b = x.unsignedShortValue; if (!b) continue;
    if (b >= needed && (uint32_t)b <= maxH) { if (!bh || b < bh) bh = b; }
    else if ((uint32_t)b > maxH) { if (!bo || b < bo) bo = b; }
    else if (b > bp) bp = b;
  }
  if (bh) { NvImgNode *n = [self lruTouch:nv_ckey(srcKey, (int32_t)bh)]; if (n) { n->oversized = false; *hit = true; return n; } }
  if (bo) { NvImgNode *n = [self lruTouch:nv_ckey(srcKey, (int32_t)bo)]; if (n) { n->oversized = true; return n; } }
  return bp ? [self lruTouch:nv_ckey(srcKey, (int32_t)bp)] : nil;
}

- (bool)resolve:(NSString *)srcKey payload:(const void *)payload plen:(size_t)plen ownedData:(NSData * _Nullable)ownedData encoded:(bool)encoded
         target:(CGSize)target fit:(NvAppleImageFit)fit async:(bool)async
         waiter:(NvImgWaiter *)waiter out:(NvAppleDecodedImage *)outImm {
  uint16_t needed = 0u; int32_t expB = -1; uint64_t gen = 1u; double deadline = 0.0;
  bool inBackoff = false, isHit = false, hasImm = false, needDim = false; NvAppleDecodedImage imm = {0};

  [_lock lock];
  if (_destroyed) { [_lock unlock]; return false; }
  gen = _generation;
  NSValue *dv = _dims[srcKey];
  if (dv) {
    CGSize nat = CGSizeZero; [dv getValue:&nat];
    if (nat.width > 0.0 && nat.height > 0.0) { needed = nv_apple_image_clamp_bucket_to_budget(nat, nv_apple_image_compute_target_bucket(nat, target, fit), _maxBytes); expB = (int32_t)needed; }
  } else if (encoded) {
    needDim = true;
  }
  if (!needDim) {
    if (expB < 0 && fit != NV_APPLE_IMAGE_FIT_NONE && target.width > 0.0 && target.height > 0.0) needed = nv_apple_image_quantize_bucket((uint32_t)ceil(fmax(target.width, target.height)));
    NvImgNode *found = [self lookupBest:srcKey needed:needed isHit:&isHit];
    if (found) { imm = (NvAppleDecodedImage){found->img ? CGImageRetain(found->img) : NULL, found->nat, found->bytes, found->bucket, found->isNat}; hasImm = true; }
    if (isHit) { [_lock unlock]; return nv_give(outImm, imm, hasImm); }
  }
  [_lock unlock];

  if (needDim) {
    const CGSize nat = nv_apple_image_encoded_natural_size((const uint8_t *)payload, plen);
    [_lock lock];
    if (_destroyed) { [_lock unlock]; return false; }
    [self recordDim:srcKey nat:nat];
    gen = _generation;
    if (nat.width > 0.0 && nat.height > 0.0) { needed = nv_apple_image_clamp_bucket_to_budget(nat, nv_apple_image_compute_target_bucket(nat, target, fit), _maxBytes); expB = (int32_t)needed; }
    if (expB < 0 && fit != NV_APPLE_IMAGE_FIT_NONE && target.width > 0.0 && target.height > 0.0) needed = nv_apple_image_quantize_bucket((uint32_t)ceil(fmax(target.width, target.height)));
    NvImgNode *found = [self lookupBest:srcKey needed:needed isHit:&isHit];
    if (found) { imm = (NvAppleDecodedImage){found->img ? CGImageRetain(found->img) : NULL, found->nat, found->bytes, found->bucket, found->isNat}; hasImm = true; }
    if (isHit) { [_lock unlock]; return nv_give(outImm, imm, hasImm); }
    [_lock unlock];
  }

  NSString *reqKey = nv_ckey(srcKey, expB < 0 ? -1 : (int32_t)needed);
  [_lock lock];
  if (_destroyed) { [_lock unlock]; return nv_give(outImm, imm, hasImm); }
  NSNumber *failAt = _failed[reqKey];
  if (failAt) { deadline = failAt.doubleValue + (double)NV_FAILED_DECODE_RETRY_MS / 1000.0; inBackoff = ([self nowSec] < deadline); }
  [_lock unlock];

  if (inBackoff) {
    if (async && waiter) {
      [_lock lock]; const bool sched = !_destroyed && ![_retryWakes containsObject:reqKey]; if (sched) [_retryWakes addObject:reqKey]; [_lock unlock];
      if (sched) {
        NvRetryBox *rb = [NvRetryBox new]; rb->state = self; rb->reqKey = [reqKey copy]; rb->waiter = waiter;
        void *raw = (__bridge_retained void *)rb;
        if (_clockSchedule) _clockSchedule(_clockCtx, deadline, &nv_fire_retry, raw);
        else dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(fmax(0.0, deadline - [self nowSec]) * (double)NSEC_PER_SEC)), dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{ nv_fire_retry(raw); });
      }
    }
    return nv_give(outImm, imm, hasImm);
  }
  const bool tiny = encoded ? nv_apple_image_is_tiny_encoded((const uint8_t *)payload, plen)
                            : nv_apple_image_is_tiny_inline_source((const char *)payload, plen);
  if (!async || !waiter || tiny) {
    NvAppleDecodedImage dec = {0};
    const bool ok = encoded ? (ownedData ? nv_apple_image_decode_cfdata((__bridge CFDataRef)[ownedData copy], target, fit, expB, &dec)
                                         : nv_apple_image_decode_data((const uint8_t *)payload, plen, target, fit, expB, &dec))
                            : nv_apple_image_decode_source((const char *)payload, plen, target, fit, expB, &dec);
    [_lock lock];
    if (!ok || !dec.image) { [self recordFail:reqKey]; [_lock unlock]; return nv_give(outImm, imm, hasImm); }
    _decodeCount += 1u; if (![self lruInsert:srcKey decoded:&dec]) [self recordFail:reqKey];
    [_lock unlock];
    if (imm.image) CGImageRelease(imm.image); return nv_give(outImm, dec, true);
  }

  [_lock lock];
  if (_destroyed) { [_lock unlock]; return nv_give(outImm, imm, hasImm); }
  if (_generation != gen) { [_lock unlock]; if (waiter->fn) waiter->fn(waiter->ctx, NV_APPLE_IMAGE_READY_RETRY, NULL); return nv_give(outImm, imm, hasImm); }
  NvImgSlot *slot = _inFlight[reqKey];
  if (slot && slot->gen >= gen) { [slot->waiters addObject:waiter]; [_lock unlock]; return nv_give(outImm, imm, hasImm); }
  if (_pendingJobs >= NV_MAX_PENDING_DECODE_JOBS) {
    if (_parked.count >= kNvMaxParked) [_parked removeObjectAtIndex:0];
    [_parked addObject:waiter]; [_lock unlock]; return nv_give(outImm, imm, hasImm);
  }
  NvImgSlot *ns = [NvImgSlot new]; ns->gen = gen; ns->waiters = [NSMutableArray arrayWithObject:waiter];
  _inFlight[reqKey] = ns; _pendingJobs += 1u; [_lock unlock];

  /* When caller already owns an immutable NSData, `[ownedData copy]` is an O(1) retain (0 copies). */
  NSData *copy = ownedData ? [ownedData copy] : [NSData dataWithBytes:payload length:plen];
  __weak NvImgCacheState *ws = self;
  [_queue addOperationWithBlock:^{
    NvImgCacheState *st = ws; if (!st) return;
    [st->_lock lock];
    if (st->_destroyed) { [st->_lock unlock]; return; }
    st->_runningJobs += 1u; NvAppleImageDecodeGateFn gate = st->_decodeGate; void *gctx = st->_gateCtx;
    [st->_lock unlock];
    if (gate) gate(gctx);

    [st->_lock lock]; const bool skip = st->_destroyed || (st->_generation != gen); [st->_lock unlock];
    NvAppleDecodedImage dec = {0};
    const bool ok = !skip && (encoded ? nv_apple_image_decode_cfdata((__bridge CFDataRef)copy, target, fit, expB, &dec)
                                      : nv_apple_image_decode_source((const char *)copy.bytes, copy.length, target, fit, expB, &dec));
    NSArray<NvImgWaiter *> *waiters = nil, *woken = nil; NvAppleImageReadyStatus status = NV_APPLE_IMAGE_READY_FAILED; bool notify = false;
    [st->_lock lock];
    if (st->_inFlight[reqKey] == ns) [st->_inFlight removeObjectForKey:reqKey];
    if (st->_pendingJobs) st->_pendingJobs -= 1u;
    if (st->_runningJobs) st->_runningJobs -= 1u;
    waiters = [ns->waiters copy]; [ns->waiters removeAllObjects];
    if (!st->_destroyed) {
      notify = true;
      if (st->_generation != gen) status = NV_APPLE_IMAGE_READY_RETRY;
      else if (ok && dec.image) { st->_decodeCount += 1u; if (![st lruInsert:srcKey decoded:&dec]) [st recordFail:reqKey]; status = NV_APPLE_IMAGE_READY_OK; }
      else [st recordFail:reqKey];
      const size_t freeS = st->_pendingJobs < NV_MAX_PENDING_DECODE_JOBS ? (NV_MAX_PENDING_DECODE_JOBS - st->_pendingJobs) : 0u;
      const NSUInteger wc = !st->_pendingJobs ? st->_parked.count : (NSUInteger)(st->_parked.count < freeS ? st->_parked.count : freeS);
      if (wc) { const NSRange r = NSMakeRange(st->_parked.count - wc, wc); woken = [st->_parked subarrayWithRange:r]; [st->_parked removeObjectsInRange:r]; }
    }
    [st->_lock unlock];

    if (notify) { const NvAppleDecodedImage *arg = status == NV_APPLE_IMAGE_READY_OK ? &dec : NULL; for (NvImgWaiter *w in waiters) if (w->fn) w->fn(w->ctx, status, arg); }
    if (dec.image) CGImageRelease(dec.image);
    for (NvImgWaiter *w in woken) if (w->fn) w->fn(w->ctx, NV_APPLE_IMAGE_READY_RETRY, NULL);
  }];
  return nv_give(outImm, imm, hasImm);
}

- (void)trim:(NvAppleMemoryPressureLevel)level {
  [_lock lock];
  if (level == NV_APPLE_MEMORY_PRESSURE_MODERATE) [self lruTrim:_maxBytes / 2u];
  else if (level == NV_APPLE_MEMORY_PRESSURE_BACKGROUND) [self lruTrim:TARGET_OS_OSX ? (_maxBytes / 4u) : 0u];
  else { _generation += 1u; [_failed removeAllObjects]; [self lruClear]; }
  [_lock unlock];
}
@end

struct NvAppleImageCacheCore { void *state; };
static NvImgCacheState *nv_st(const NvAppleImageCacheCore *c) { return (__bridge NvImgCacheState *)c->state; }

static bool nv_lookup_common(
    NvAppleImageCacheCore *c, const char *key, size_t klen, const void *payload, size_t plen, NSData * _Nullable ownedData, bool encoded,
    CGSize target, NvAppleImageFit fit, bool async, NvAppleImageReadyFn fn, void *ctx, NvAppleImageCtxDestroyFn destroy, NvAppleDecodedImage *outImm) {
  @autoreleasepool {
    NvImgWaiter *w = (fn || destroy) ? [NvImgWaiter new] : nil;
    if (w) { w->fn = fn; w->ctx = ctx; w->destroy = destroy; }
    if (!key || !klen || !payload || !plen) return false;
    NSString *k = [[NSString alloc] initWithBytes:key length:klen encoding:NSUTF8StringEncoding];
    if (!k.length) return false;
    return [nv_st(c) resolve:k payload:payload plen:plen ownedData:ownedData encoded:encoded target:target fit:fit async:async waiter:fn ? w : nil out:outImm];
  }
}

size_t nv_apple_image_cache_default_max_bytes(void) { return (TARGET_OS_OSX ? 128u : 48u) * 1024u * 1024u; }
NvAppleImageCacheCore *nv_apple_image_cache_create(const NvAppleImageCacheConfig *cfg) {
  @autoreleasepool { NvAppleImageCacheCore *h = (NvAppleImageCacheCore *)calloc(1u, sizeof(*h)); h->state = (__bridge_retained void *)[[NvImgCacheState alloc] initWithConfig:cfg]; return h; }
}
void nv_apple_image_cache_destroy(NvAppleImageCacheCore *c) {
  if (!c) return;
  @autoreleasepool {
    NvImgCacheState *st = (__bridge_transfer NvImgCacheState *)c->state; c->state = NULL; free(c); if (!st) return;
    if (st->_registeredGlobal) { [nv_reg_lock() lock]; [nv_reg_table() removeObject:st]; [nv_reg_lock() unlock]; }
    [st removeObs];
    [st->_lock lock]; st->_destroyed = true; [st->_inFlight removeAllObjects]; [st->_parked removeAllObjects]; [st->_retryWakes removeAllObjects]; [st lruClear]; [st->_lock unlock];
    [st->_queue cancelAllOperations];
  }
}
static void nv_prefetch_noop(void *ctx, NvAppleImageReadyStatus st, const NvAppleDecodedImage *img) {
  (void)ctx; (void)st; (void)img;
}

bool nv_apple_image_cache_lookup_or_load_source(
    NvAppleImageCacheCore *c, const char *src, size_t len, CGSize target, NvAppleImageFit fit, bool async,
    NvAppleImageReadyFn fn, void *ctx, NvAppleImageCtxDestroyFn destroy, NvAppleDecodedImage *outImm) {
  return nv_lookup_common(c, src, len, src, len, nil, false, target, fit, async, fn, ctx, destroy, outImm);
}
void nv_apple_image_cache_prefetch_source(
    NvAppleImageCacheCore *c, const char *src, size_t len, CGSize target, NvAppleImageFit fit, float mult) {
  if (!c || !src || !len) return;
  const CGFloat m = (CGFloat)nv_apple_image_clamp_resize_multiplier(mult);
  const CGSize scaled = CGSizeMake(target.width * m, target.height * m);
  (void)nv_lookup_common(c, src, len, src, len, nil, false, scaled, fit, true, &nv_prefetch_noop, NULL, NULL, NULL);
}
bool nv_apple_image_cache_lookup_or_load_encoded(
    NvAppleImageCacheCore *c, const char *key, size_t klen, const uint8_t *bytes, size_t blen, CGSize target, NvAppleImageFit fit,
    bool async, NvAppleImageReadyFn fn, void *ctx, NvAppleImageCtxDestroyFn destroy, NvAppleDecodedImage *outImm) {
  return nv_lookup_common(c, key, klen, bytes, blen, nil, true, target, fit, async, fn, ctx, destroy, outImm);
}
bool nv_apple_image_cache_lookup_or_load_encoded_cfdata(
    NvAppleImageCacheCore *c, const char *key, size_t klen, CFDataRef data, CGSize target, NvAppleImageFit fit,
    bool async, NvAppleImageReadyFn fn, void *ctx, NvAppleImageCtxDestroyFn destroy, NvAppleDecodedImage *outImm) {
  if (!data) return nv_lookup_common(c, key, klen, NULL, 0u, nil, true, target, fit, async, fn, ctx, destroy, outImm);
  NSData *nsData = (__bridge NSData *)data;
  return nv_lookup_common(c, key, klen, nsData.bytes, nsData.length, nsData, true, target, fit, async, fn, ctx, destroy, outImm);
}
void nv_apple_image_cache_trim(NvAppleImageCacheCore *c, NvAppleMemoryPressureLevel lvl) { @autoreleasepool { [nv_st(c) trim:lvl]; } }
void nv_apple_image_cache_clear(NvAppleImageCacheCore *c) {
  @autoreleasepool { NvImgCacheState *st = nv_st(c); [st->_lock lock]; st->_generation += 1u; [st->_failed removeAllObjects]; [st lruClear]; [st->_dims removeAllObjects]; [st->_dimOrder removeAllObjects]; [st->_lock unlock]; }
}
void nv_apple_image_cache_set_held(NvAppleImageCacheCore *c, bool held) { nv_st(c)->_queue.suspended = held ? YES : NO; }
bool nv_apple_image_cache_drain(NvAppleImageCacheCore *c) {
  NvImgCacheState *st = nv_st(c);
  [st->_lock lock]; const bool dead = st->_queue.isSuspended && (st->_pendingJobs > st->_runningJobs); [st->_lock unlock];
  if (dead) return false; [st->_queue waitUntilAllOperationsAreFinished]; return true;
}
NvAppleImageCacheStats nv_apple_image_cache_stats(const NvAppleImageCacheCore *c) {
  NvImgCacheState *st = nv_st(c);
  [st->_lock lock]; const NvAppleImageCacheStats s = {st->_nodes.count, st->_totalBytes, st->_maxEntries, st->_maxBytes, st->_generation, st->_decodeCount}; [st->_lock unlock];
  return s;
}
bool nv_apple_image_cache_contains(const NvAppleImageCacheCore *c, const char *key, size_t len) {
  if (!key || !len) return false;
  @autoreleasepool {
    NSString *k = [[NSString alloc] initWithBytes:key length:len encoding:NSUTF8StringEncoding]; if (!k) return false;
    NvImgCacheState *st = nv_st(c); [st->_lock lock]; const bool hit = (st->_nodes[k] != nil) || (st->_bySrc[k].count > 0u); [st->_lock unlock]; return hit;
  }
}
void nv_apple_image_cache_trim_all(NvAppleMemoryPressureLevel lvl) {
  @autoreleasepool { [nv_reg_lock() lock]; NSArray<NvImgCacheState *> *live = [nv_reg_table() allObjects]; [nv_reg_lock() unlock]; for (NvImgCacheState *st in live) [st trim:lvl]; }
}
size_t nv_apple_image_cache_live_count(void) {
  @autoreleasepool { [nv_reg_lock() lock]; const size_t n = [nv_reg_table() allObjects].count; [nv_reg_lock() unlock]; return n; }
}
