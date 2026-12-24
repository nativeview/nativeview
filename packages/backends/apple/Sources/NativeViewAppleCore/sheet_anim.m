#import <nv/apple/sheet_anim_core.h>

#include <nv/host/private_api.h>

#if !NV_ALLOW_PRIVATE_APIS

bool nv_apple_docked_sheet_spi_available(void) {
  return false;
}

#if TARGET_OS_IOS && !TARGET_OS_WATCH
id<UIViewControllerAnimatedTransitioning> _Nullable nv_apple_make_docked_sheet_animator(
    CGRect source_frame,
    bool is_reversed,
    void (^_Nullable animations)(void),
    void (^_Nullable completion)(BOOL finished),
    void (^_Nullable on_ended)(BOOL completed)) {
  (void)source_frame;
  (void)is_reversed;
  (void)animations;
  (void)completion;
  (void)on_ended;
  return nil;
}
#endif

#elif TARGET_OS_IOS && !TARGET_OS_WATCH

#import <objc/message.h>
#import <objc/runtime.h>
#include <stdio.h>

static char kNvDockedSheetAnimEndedKey;

static void nv_docked_sheet_animation_ended(id self, SEL _cmd, BOOL completed) {
  Class superCls = class_getSuperclass(object_getClass(self));
  if (superCls != nil && [superCls instancesRespondToSelector:_cmd]) {
    struct objc_super sup = {self, superCls};
    ((void (*)(struct objc_super *, SEL, BOOL))objc_msgSendSuper)(&sup, _cmd, completed);
  }
  void (^cb)(BOOL) = objc_getAssociatedObject(self, &kNvDockedSheetAnimEndedKey);
  objc_setAssociatedObject(self, &kNvDockedSheetAnimEndedKey, nil, OBJC_ASSOCIATION_COPY_NONATOMIC);
  if (cb != nil) cb(completed);
}

static Class _Nullable nv_docked_sheet_base_class(void) {
  static Class cls = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    Class candidate = NSClassFromString(@"_UISheetAnimationController");
    if (candidate == nil) return;
    if (![candidate instancesRespondToSelector:NSSelectorFromString(@"setSourceFrame:")] ||
        ![candidate instancesRespondToSelector:NSSelectorFromString(@"setIsReversed:")] ||
        ![candidate instancesRespondToSelector:NSSelectorFromString(@"addNoninteractiveAnimations:")] ||
        ![candidate instancesRespondToSelector:NSSelectorFromString(@"addNoninteractiveCompletion:")] ||
        ![candidate instancesRespondToSelector:@selector(animateTransition:)] ||
        ![candidate instancesRespondToSelector:@selector(transitionDuration:)]) {
      return;
    }
    cls = candidate;
  });
  return cls;
}

static Class _Nullable nv_docked_sheet_subclass(void) {
  static Class sub = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    Class base = nv_docked_sheet_base_class();
    if (base == nil) return;
    Class existing = NSClassFromString(@"NvUiKitDockedSheetAnimationController");
    if (existing != nil) {
      sub = existing;
      return;
    }
    Class created = objc_allocateClassPair(base, "NvUiKitDockedSheetAnimationController", 0);
    if (created == nil) return;
    SEL sel = @selector(animationEnded:);
    Method method = class_getInstanceMethod(base, sel);
    char fallbackTypes[16];
    snprintf(fallbackTypes, sizeof(fallbackTypes), "v@:%s", @encode(BOOL));
    const char *types = method != NULL ? method_getTypeEncoding(method) : fallbackTypes;
    class_addMethod(created, sel, (IMP)nv_docked_sheet_animation_ended, types);
    objc_registerClassPair(created);
    sub = created;
  });
  return sub;
}

bool nv_apple_docked_sheet_spi_available(void) {
  return nv_private_apis_allowed() && nv_docked_sheet_subclass() != nil;
}

id<UIViewControllerAnimatedTransitioning> _Nullable nv_apple_make_docked_sheet_animator(
    CGRect source_frame,
    bool is_reversed,
    void (^_Nullable animations)(void),
    void (^_Nullable completion)(BOOL finished),
    void (^_Nullable on_ended)(BOOL completed)) {
  Class cls = nv_docked_sheet_subclass();
  if (cls == nil) return nil;
  id obj = [[cls alloc] init];
  if (obj == nil) return nil;

  SEL setSourceFrame = NSSelectorFromString(@"setSourceFrame:");
  ((void (*)(id, SEL, CGRect))objc_msgSend)(obj, setSourceFrame, source_frame);

  SEL setIsReversed = NSSelectorFromString(@"setIsReversed:");
  ((void (*)(id, SEL, BOOL))objc_msgSend)(obj, setIsReversed, is_reversed ? YES : NO);

  if (animations != nil) {
    SEL addAnim = NSSelectorFromString(@"addNoninteractiveAnimations:");
    ((void (*)(id, SEL, void (^)(void)))objc_msgSend)(obj, addAnim, animations);
  }
  if (completion != nil) {
    SEL addComp = NSSelectorFromString(@"addNoninteractiveCompletion:");
    ((void (*)(id, SEL, void (^)(BOOL)))objc_msgSend)(obj, addComp, completion);
  }
  if (on_ended != nil) {
    objc_setAssociatedObject(obj, &kNvDockedSheetAnimEndedKey, on_ended, OBJC_ASSOCIATION_COPY_NONATOMIC);
  }
  return (id<UIViewControllerAnimatedTransitioning>)obj;
}

#else

bool nv_apple_docked_sheet_spi_available(void) {
  return false;
}

#endif
