#import <nv/apple/private_spi_core.h>

#include <mach/mach_time.h>
#include <math.h>
#include <nv/host/private_api.h>

uint64_t nv_apple_monotonic_uptime_ns(void) {
  static mach_timebase_info_data_t tb = {0u, 0u};
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    if (mach_timebase_info(&tb) != KERN_SUCCESS || tb.denom == 0u) {
      tb.numer = 1u;
      tb.denom = 1u;
    }
  });
  const uint64_t ticks = mach_absolute_time();
  if (tb.numer == tb.denom) return ticks;
  return (uint64_t)(((unsigned __int128)ticks * tb.numer) / tb.denom);
}

#if !NV_ALLOW_PRIVATE_APIS

bool nv_apple_ca_filter_spi_available(void) { return false; }
bool nv_apple_ca_filter_supports_type(const char *_Nullable filter_type) {
  (void)filter_type;
  return false;
}
bool nv_apple_backdrop_layer_spi_available(void) { return false; }
bool nv_apple_portal_view_spi_available(void) { return false; }

id _Nullable nv_apple_make_ca_filter(NSString *type) {
  (void)type;
  return nil;
}
id _Nullable nv_apple_make_ca_filter_variable_blur(CGFloat radius, CGImageRef _Nullable mask_image) {
  (void)radius;
  (void)mask_image;
  return nil;
}
id _Nullable nv_apple_make_ca_filter_luminance_curve_map(const float values[4], CGFloat amount) {
  (void)values;
  (void)amount;
  return nil;
}
id _Nullable nv_apple_make_ca_filter_color_saturate(CGFloat amount) {
  (void)amount;
  return nil;
}
#if TARGET_OS_WATCH
id _Nullable nv_apple_make_backdrop_layer(NSString *_Nullable name) {
  (void)name;
  return nil;
}
#else
CALayer *_Nullable nv_apple_make_backdrop_layer(NSString *_Nullable name) {
  (void)name;
  return nil;
}
#endif

#else

#import <objc/message.h>
#import <objc/runtime.h>

static Class _Nullable nv_probed_ca_filter_class(void) {
  static Class cls = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    Class c = NSClassFromString(@"CAFilter");
    SEL make = NSSelectorFromString(@"filterWithType:");
    SEL types = NSSelectorFromString(@"filterTypes");
    if (c == nil || ![c respondsToSelector:make] || ![c respondsToSelector:types]) return;
    cls = c;
  });
  return cls;
}

static NSSet<NSString *> *_Nullable nv_probed_ca_filter_types(void) {
  static NSSet<NSString *> *set = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    Class cls = nv_probed_ca_filter_class();
    if (cls == nil) return;
    NSArray *list = ((NSArray *(*)(id, SEL))objc_msgSend)(cls, NSSelectorFromString(@"filterTypes"));
    if ([list isKindOfClass:[NSArray class]]) {
      set = [NSSet setWithArray:list];
    }
  });
  return set;
}

static Class _Nullable nv_probed_backdrop_layer_class(void) {
  static Class cls = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    Class calayerCls = NSClassFromString(@"CALayer");
    Class c = NSClassFromString(@"CABackdropLayer");
    if (calayerCls == nil || c == nil || ![c isSubclassOfClass:calayerCls]) return;
    if (![c respondsToSelector:NSSelectorFromString(@"layer")]) return;
    cls = c;
  });
  return cls;
}

bool nv_apple_ca_filter_spi_available(void) {
  if (!nv_private_apis_allowed()) return false;
  NSSet<NSString *> *types = nv_probed_ca_filter_types();
  return types != nil && [types containsObject:@"gaussianBlur"] && [types containsObject:@"colorMatrix"];
}

bool nv_apple_ca_filter_supports_type(const char *_Nullable filter_type) {
  if (!nv_private_apis_allowed() || filter_type == NULL || filter_type[0] == '\0') return false;
  NSSet<NSString *> *types = nv_probed_ca_filter_types();
  if (types == nil) return false;
  NSString *key = [NSString stringWithUTF8String:filter_type];
  return key != nil && [types containsObject:key];
}

bool nv_apple_backdrop_layer_spi_available(void) {
  return nv_private_apis_allowed() && nv_probed_backdrop_layer_class() != nil;
}

id _Nullable nv_apple_make_ca_filter(NSString *type) {
  if (!nv_private_apis_allowed() || type == nil || type.length == 0u) return nil;
  Class cls = nv_probed_ca_filter_class();
  NSSet<NSString *> *types = nv_probed_ca_filter_types();
  if (cls == nil || types == nil || ![types containsObject:type]) return nil;
  return ((id (*)(id, SEL, NSString *))objc_msgSend)(cls, NSSelectorFromString(@"filterWithType:"), type);
}

id _Nullable nv_apple_make_ca_filter_variable_blur(CGFloat radius, CGImageRef _Nullable mask_image) {
  if (!isfinite((double)radius) || radius < 0.0 || mask_image == NULL) return nil;
  id filter = nv_apple_make_ca_filter(@"variableBlur");
  if (filter == nil) return nil;
  @try {
    [filter setValue:@(radius) forKey:@"inputRadius"];
    [filter setValue:(__bridge id)mask_image forKey:@"inputMaskImage"];
    [filter setValue:@YES forKey:@"inputNormalizeEdges"];
  } @catch (NSException *exc) {
    (void)exc;
    return nil;
  }
  return filter;
}

id _Nullable nv_apple_make_ca_filter_luminance_curve_map(const float values[4], CGFloat amount) {
  if (values == NULL || !isfinite((double)amount)) return nil;
  for (int i = 0; i < 4; ++i) {
    if (!isfinite(values[i])) return nil;
  }
  id filter = nv_apple_make_ca_filter(@"luminanceCurveMap");
  if (filter == nil) return nil;
  @try {
    [filter setValue:@[ @(values[0]), @(values[1]), @(values[2]), @(values[3]) ] forKey:@"inputValues"];
    [filter setValue:@(amount) forKey:@"inputAmount"];
  } @catch (NSException *exc) {
    (void)exc;
    return nil;
  }
  return filter;
}

id _Nullable nv_apple_make_ca_filter_color_saturate(CGFloat amount) {
  if (!isfinite((double)amount)) return nil;
  id filter = nv_apple_make_ca_filter(@"colorSaturate");
  if (filter == nil) return nil;
  @try {
    [filter setValue:@(amount) forKey:@"inputAmount"];
  } @catch (NSException *exc) {
    (void)exc;
    return nil;
  }
  return filter;
}

#if TARGET_OS_WATCH
id _Nullable nv_apple_make_backdrop_layer(NSString *_Nullable name) {
  (void)name;
  return nil;
}
#else
CALayer *_Nullable nv_apple_make_backdrop_layer(NSString *_Nullable name) {
  if (!nv_private_apis_allowed()) return nil;
  Class cls = nv_probed_backdrop_layer_class();
  if (cls == nil) return nil;
  CALayer *layer = ((CALayer *(*)(id, SEL))objc_msgSend)(cls, NSSelectorFromString(@"layer"));
  if (layer == nil) return nil;
  if (name != nil) layer.name = name;
  layer.actions = @{
    @"bounds" : [NSNull null],
    @"position" : [NSNull null],
    @"filters" : [NSNull null],
    @"cornerRadius" : [NSNull null],
  };
  return layer;
}
#endif

#endif

#if TARGET_OS_IOS && !TARGET_OS_WATCH

static UIView *_Nullable nv_public_snapshot_portal_fallback(UIView *source) {
  if (source == nil || CGRectIsEmpty(source.bounds)) return nil;
  const CGFloat prevAlpha = source.alpha;
  source.alpha = 1.0;
  UIGraphicsImageRendererFormat *fmt = [UIGraphicsImageRendererFormat preferredFormat];
  fmt.opaque = NO;
  UIGraphicsImageRenderer *renderer =
      [[UIGraphicsImageRenderer alloc] initWithSize:source.bounds.size format:fmt];
  UIImage *img = [renderer imageWithActions:^(UIGraphicsImageRendererContext *ctx) {
    [source.layer renderInContext:ctx.CGContext];
  }];
  source.alpha = prevAlpha;
  UIImageView *iv = [[UIImageView alloc] initWithImage:img];
  iv.frame = source.bounds;
  iv.userInteractionEnabled = NO;
  iv.contentMode = UIViewContentModeCenter;
  return iv;
}

#if NV_ALLOW_PRIVATE_APIS
static Class _Nullable nv_probed_portal_view_class(void) {
  static Class cls = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    Class c = NSClassFromString(@"_UIPortalView");
    if (c == nil || ![c isSubclassOfClass:[UIView class]]) return;
    if (![c instancesRespondToSelector:NSSelectorFromString(@"initWithSourceView:")] ||
        ![c instancesRespondToSelector:NSSelectorFromString(@"setHidesSourceView:")] ||
        ![c instancesRespondToSelector:NSSelectorFromString(@"setMatchesAlpha:")]) {
      return;
    }
    cls = c;
  });
  return cls;
}

bool nv_apple_portal_view_spi_available(void) {
  return nv_private_apis_allowed() && nv_probed_portal_view_class() != nil;
}

bool nv_apple_portal_view_is_live_spi(UIView *_Nullable view) {
  if (view == nil) return false;
  Class cls = nv_probed_portal_view_class();
  return cls != nil && [view isKindOfClass:cls];
}

UIView *_Nullable nv_apple_make_portal_view(UIView *source,
                                            bool hides_source,
                                            bool matches_alpha,
                                            bool allows_backdrop_groups) {
  if (source == nil || CGRectIsEmpty(source.bounds)) return nil;
  if (source.window != nil && nv_apple_portal_view_spi_available()) {
    Class cls = nv_probed_portal_view_class();
    void *allocated = (__bridge_retained void *)[cls alloc];
    void *raw = ((void *(*)(void *, SEL, UIView *))objc_msgSend)(
        allocated, NSSelectorFromString(@"initWithSourceView:"), source);
    id obj = (__bridge_transfer id)raw;
    if ([obj isKindOfClass:[UIView class]]) {
      UIView *portal = (UIView *)obj;
      portal.frame = source.bounds;
      portal.userInteractionEnabled = NO;
      ((void (*)(id, SEL, BOOL))objc_msgSend)(
          portal, NSSelectorFromString(@"setHidesSourceView:"), hides_source ? YES : NO);
      ((void (*)(id, SEL, BOOL))objc_msgSend)(
          portal, NSSelectorFromString(@"setMatchesAlpha:"), matches_alpha ? YES : NO);
      SEL allowsSel = NSSelectorFromString(@"setAllowsBackdropGroups:");
      if ([portal respondsToSelector:allowsSel]) {
        ((void (*)(id, SEL, BOOL))objc_msgSend)(
            portal, allowsSel, allows_backdrop_groups ? YES : NO);
      }
      return portal;
    }
  }
  return nv_public_snapshot_portal_fallback(source);
}
#else
bool nv_apple_portal_view_is_live_spi(UIView *_Nullable view) {
  (void)view;
  return false;
}

UIView *_Nullable nv_apple_make_portal_view(UIView *source,
                                            bool hides_source,
                                            bool matches_alpha,
                                            bool allows_backdrop_groups) {
  (void)hides_source;
  (void)matches_alpha;
  (void)allows_backdrop_groups;
  return nv_public_snapshot_portal_fallback(source);
}
#endif

#elif NV_ALLOW_PRIVATE_APIS

bool nv_apple_portal_view_spi_available(void) { return false; }

#endif
