#import <Foundation/Foundation.h>
#include <TargetConditionals.h>
#include <dlfcn.h>
#if TARGET_OS_IOS
#import <StoreKit/StoreKit.h>
#import <UIKit/UIKit.h>
#elif TARGET_OS_OSX
#import <AppKit/AppKit.h>
#endif
#include <nv/updater/apple/host.hpp>
#include <atomic>
#include <mutex>
#include <string>

namespace nv::updater_apple {
namespace {
std::mutex g_mu; std::string g_id; std::atomic<uint64_t> g_bridge_gen{0u}; std::atomic<StoreCheckHookFn> g_store_check_hook{nullptr};
std::string resolve_app_store_id() {
  { std::lock_guard<std::mutex> l(g_mu); if (!g_id.empty()) return g_id; }
  if (auto* fn = reinterpret_cast<int32_t (*)(uint8_t*, size_t, size_t*)>(dlsym(RTLD_DEFAULT, "nv_updater_get_app_store_id"))) {
    char buf[64]{}; size_t len = 0u;
    if (fn(reinterpret_cast<uint8_t*>(buf), sizeof(buf), &len) == 0 && len > 0u && len <= sizeof(buf)) return std::string(buf, len);
  }
  return {};
}
int32_t on_check(void*) {
  if (auto* hook = g_store_check_hook.load(std::memory_order_acquire)) return hook();
  const uint8_t o = detect_origin(); if (o != 1u && o != 2u) return -1;
  if (auto* sym = reinterpret_cast<int32_t (*)()>(dlsym(RTLD_DEFAULT, "nv_updater_apple_swift_check_store_update"))) return sym();
  return -1;
}
int32_t on_sheet(void*) { return present_store_sheet(resolve_app_store_id()); }
}  // namespace

void register_store_check_hook(StoreCheckHookFn fn) noexcept { g_store_check_hook.store(fn, std::memory_order_release); }

uint8_t detect_origin() noexcept {
  @autoreleasepool {
    NSBundle* b = NSBundle.mainBundle; NSString* p = b.bundlePath ?: @"";
#if TARGET_OS_IOS
    if ([b.appStoreReceiptURL.lastPathComponent isEqualToString:@"sandboxReceipt"]) return 2u;
    return [b pathForResource:@"embedded" ofType:@"mobileprovision"].length > 0u ? 0u : 2u;
#elif TARGET_OS_OSX
    if ([p containsString:@"/AppTranslocation/"]) return 7u;
    if ([NSFileManager.defaultManager fileExistsAtPath:[p stringByAppendingPathComponent:@"Contents/_MASReceipt/receipt"]]) return 1u;
    return ([p containsString:@"/Caskroom/"] || [p containsString:@"/Cellar/"]) ? 6u : 0u;
#else
    return 15u;
#endif
  }
}

int32_t present_store_sheet(std::string_view app_store_id) noexcept {
  if (app_store_id.empty()) return -1;
  for (unsigned char c : app_store_id) if (c < '0' || c > '9') return -1;
  @autoreleasepool {
    NSString* id = [[NSString alloc] initWithBytes:app_store_id.data() length:app_store_id.size() encoding:NSUTF8StringEncoding];
#if TARGET_OS_IOS
    NSURL* url = [NSURL URLWithString:[NSString stringWithFormat:@"itms-apps://itunes.apple.com/app/id%@", id]]; if (!url) return -1;
    dispatch_async(dispatch_get_main_queue(), ^{ [UIApplication.sharedApplication openURL:url options:@{} completionHandler:nil]; }); return 0;
#elif TARGET_OS_OSX
    NSURL* url = [NSURL URLWithString:[NSString stringWithFormat:@"macappstore://itunes.apple.com/app/id%@", id]]; if (!url) return -1;
    dispatch_async(dispatch_get_main_queue(), ^{ [NSWorkspace.sharedWorkspace openURL:url]; }); return 0;
#else
    (void)id; return -1;
#endif
  }
}

int32_t register_bridge(std::string_view app_store_id) noexcept {
  { std::lock_guard<std::mutex> l(g_mu); g_id.assign(app_store_id); }
  auto* fn = reinterpret_cast<uint64_t (*)(const NvUpdatePlatformBridge*)>(dlsym(RTLD_DEFAULT, "nv_updater_register_platform_bridge")); if (!fn) return 0;
  NvUpdatePlatformBridge b{nullptr, &on_check, &on_sheet, nullptr};
  const uint64_t gen = fn(&b); if (gen == 0u) return -1;
  g_bridge_gen.store(gen, std::memory_order_release); return 0;
}

int32_t unregister_bridge() noexcept {
  if (const uint64_t gen = g_bridge_gen.exchange(0u, std::memory_order_acq_rel); gen != 0u)
    if (auto* fn = reinterpret_cast<bool (*)(uint64_t)>(dlsym(RTLD_DEFAULT, "nv_updater_unregister_platform_bridge_gen"))) (void)fn(gen);
  return 0;
}
}  // namespace nv::updater_apple
extern "C" void nv_updater_apple_autoregister_anchor() noexcept {}
