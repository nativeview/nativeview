#import <Foundation/Foundation.h>
#include <TargetConditionals.h>
#include <dlfcn.h>
#if TARGET_OS_IOS
#import <UIKit/UIKit.h>
#elif TARGET_OS_OSX
#import <AppKit/AppKit.h>
#endif
#include <nv/updater/apple/host.hpp>
#include <atomic>
#include <chrono>
#include <memory>
#include <mutex>
#include <string>
#include <unordered_map>
#include <unordered_set>
namespace nv::updater_apple {
namespace {
using Clock = std::chrono::steady_clock; constexpr auto kCacheTtl = std::chrono::seconds(300); struct CacheEntry { std::string ver; Clock::time_point fetched_at; };
std::mutex g_mu; std::string g_id; std::unordered_map<std::string, CacheEntry> g_cache; std::unordered_set<std::string> g_inflight;
std::atomic<uint64_t> g_bridge_gen{0u}; std::atomic<StoreCheckHookFn> g_store_check_hook{nullptr};
bool is_num(std::string_view s) noexcept { if (s.empty()) return false; for (unsigned char c : s) if (c < '0' || c > '9') return false; return true; }
std::string resolve_id() {
  { std::lock_guard<std::mutex> l(g_mu); if (!g_id.empty()) return g_id; }
  if (auto* fn = reinterpret_cast<int32_t (*)(uint8_t*, size_t, size_t*)>(dlsym(RTLD_DEFAULT, "nv_updater_get_app_store_id"))) { char b[64]{}; size_t n = 0u; if (fn(reinterpret_cast<uint8_t*>(b), sizeof(b), &n) == 0 && n > 0u && n <= sizeof(b)) return {b, n}; }
  return {};
}
bool is_newer(NSString* a, NSString* b) {
  auto split = [](NSString* s, NSString* __strong& pre) -> NSString* {
    NSString* t = [[s stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet] componentsSeparatedByString:@"+"].firstObject;
    if ([t hasPrefix:@"v"] || [t hasPrefix:@"V"]) t = [t substringFromIndex:1];
    NSRange r = [t rangeOfString:@"-"]; pre = r.location != NSNotFound ? [t substringFromIndex:r.location + 1] : @""; return r.location != NSNotFound ? [t substringToIndex:r.location] : t;
  };
  NSString *ap = @"", *bp = @"", *ac = split(a, ap), *bc = split(b, bp);
  if (NSComparisonResult c = [ac compare:bc options:NSNumericSearch]; c != NSOrderedSame) return c == NSOrderedDescending;
  return ((ap.length == 0) != (bp.length == 0)) ? (ap.length == 0) : ([ap compare:bp options:NSNumericSearch] == NSOrderedDescending);
}
std::string json_ver(NSData* d) {
  id o = d ? [NSJSONSerialization JSONObjectWithData:d options:0 error:nil] : nil; NSArray* r = [o isKindOfClass:NSDictionary.class] ? o[@"results"] : nil;
  id f = ([r isKindOfClass:NSArray.class] && r.count > 0) ? r.firstObject : nil; NSString* v = [f isKindOfClass:NSDictionary.class] ? f[@"version"] : nil;
  return ([v isKindOfClass:NSString.class] && v.UTF8String) ? std::string(v.UTF8String) : std::string{};
}
void warm_cache_async(const std::string& key, NSURL* u) {
  { std::lock_guard<std::mutex> l(g_mu); if (!g_inflight.insert(key).second) return; }
  [[NSURLSession.sharedSession dataTaskWithURL:u completionHandler:^(NSData* d, NSURLResponse* r, NSError* e) { std::string v = (!e && [r isKindOfClass:NSHTTPURLResponse.class] && ((NSHTTPURLResponse*)r).statusCode == 200) ? json_ver(d) : std::string{}; std::lock_guard<std::mutex> l(g_mu); g_inflight.erase(key); if (!v.empty()) g_cache[key] = CacheEntry{std::move(v), Clock::now()}; }] resume];
}
int32_t lookup_itunes(std::string_view id) noexcept {
  if (!is_num(id)) return -1;
  @autoreleasepool {
    NSString* cur = NSBundle.mainBundle.infoDictionary[@"CFBundleShortVersionString"]; if (![cur isKindOfClass:NSString.class] || cur.length == 0) return -1;
    const std::string key(id); const auto now = Clock::now();
    { std::lock_guard<std::mutex> l(g_mu); if (auto it = g_cache.find(key); it != g_cache.end() && (now - it->second.fetched_at) < kCacheTtl && !it->second.ver.empty()) return is_newer([NSString stringWithUTF8String:it->second.ver.c_str()], cur) ? 1 : 0; }
    NSURL* u = [NSURL URLWithString:[NSString stringWithFormat:@"https://itunes.apple.com/lookup?id=%.*s", (int)id.size(), id.data()]]; if (!u) return -1;
    if (NSThread.isMainThread) { warm_cache_async(key, u); return 0; }
    struct Box { std::mutex m; bool timed_out = false, ok = false; std::string ver; }; auto box = std::make_shared<Box>(); dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    NSURLSessionDataTask* t = [NSURLSession.sharedSession dataTaskWithURL:u completionHandler:^(NSData* d, NSURLResponse* r, NSError* e) { const bool ok = !e && [r isKindOfClass:NSHTTPURLResponse.class] && ((NSHTTPURLResponse*)r).statusCode == 200; std::string v = ok ? json_ver(d) : std::string{}; { std::lock_guard<std::mutex> l(box->m); if (!box->timed_out) { box->ok = ok; box->ver = std::move(v); } } dispatch_semaphore_signal(sem); }];
    [t resume]; const bool timed_out = dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) != 0;
    bool ok = false; std::string v; { std::lock_guard<std::mutex> l(box->m); box->timed_out = true; ok = box->ok; v = box->ver; }
    if (timed_out) { [t cancel]; return -1; } else if (!ok) return -1;
    if (!v.empty()) { std::lock_guard<std::mutex> l(g_mu); g_cache[key] = CacheEntry{v, Clock::now()}; }
    return (!v.empty() && is_newer([NSString stringWithUTF8String:v.c_str()], cur)) ? 1 : 0;
  }
}
int32_t on_check(void*) { if (auto* h = g_store_check_hook.load(std::memory_order_acquire)) return h(); const std::string id = resolve_id(); return id.empty() ? -1 : lookup_itunes(id); }
int32_t on_sheet(void*) { return present_store_sheet(resolve_id()); } void on_invalidate_cache(void*) { invalidate_store_cache(); }
}  // namespace
void register_store_check_hook(StoreCheckHookFn fn) noexcept { g_store_check_hook.store(fn, std::memory_order_release); } void invalidate_store_cache() noexcept { std::lock_guard<std::mutex> l(g_mu); g_cache.clear(); }
uint8_t detect_origin() noexcept { @autoreleasepool {
  NSBundle* b = NSBundle.mainBundle; NSString* p = b.bundlePath ?: @"";
#if TARGET_OS_IOS
  return [b.appStoreReceiptURL.lastPathComponent isEqualToString:@"sandboxReceipt"] ? 2u : ([b pathForResource:@"embedded" ofType:@"mobileprovision"].length > 0u ? 0u : 2u);
#elif TARGET_OS_OSX
  return [p containsString:@"/AppTranslocation/"] ? 7u : ([NSFileManager.defaultManager fileExistsAtPath:[p stringByAppendingPathComponent:@"Contents/_MASReceipt/receipt"]] ? 1u : (([p containsString:@"/Caskroom/"] || [p containsString:@"/Cellar/"]) ? 6u : 0u));
#else
  return 15u;
#endif
}}
int32_t present_store_sheet(std::string_view id) noexcept { if (!is_num(id)) return -1; @autoreleasepool {
#if TARGET_OS_IOS
  NSURL* u = [NSURL URLWithString:[NSString stringWithFormat:@"itms-apps://itunes.apple.com/app/id%.*s", (int)id.size(), id.data()]]; if (!u) return -1; dispatch_async(dispatch_get_main_queue(), ^{ [UIApplication.sharedApplication openURL:u options:@{} completionHandler:nil]; }); return 0;
#elif TARGET_OS_OSX
  NSURL* u = [NSURL URLWithString:[NSString stringWithFormat:@"macappstore://itunes.apple.com/app/id%.*s", (int)id.size(), id.data()]]; if (!u) return -1; dispatch_async(dispatch_get_main_queue(), ^{ [NSWorkspace.sharedWorkspace openURL:u]; }); return 0;
#else
  return -1;
#endif
}}
int32_t register_bridge(std::string_view id) noexcept {
  { std::lock_guard<std::mutex> l(g_mu); g_id.assign(id); g_cache.clear(); }
  auto* fn = reinterpret_cast<uint64_t (*)(const NvUpdatePlatformBridge*)>(dlsym(RTLD_DEFAULT, "nv_updater_register_platform_bridge")); if (!fn) return 0;
  NvUpdatePlatformBridge b{nullptr, &on_check, &on_sheet, nullptr}; const uint64_t gen = fn(&b); if (gen == 0u) return -1; g_bridge_gen.store(gen, std::memory_order_release);
  if (auto* inv = reinterpret_cast<int32_t (*)(void*, NvUpdaterCacheInvalidateFn)>(dlsym(RTLD_DEFAULT, "nv_updater_register_store_cache_invalidator"))) (void)inv(nullptr, &on_invalidate_cache);
  return 0;
}
int32_t unregister_bridge() noexcept {
  if (auto* inv = reinterpret_cast<int32_t (*)(void*, NvUpdaterCacheInvalidateFn)>(dlsym(RTLD_DEFAULT, "nv_updater_register_store_cache_invalidator"))) (void)inv(nullptr, nullptr);
  if (const uint64_t g = g_bridge_gen.exchange(0u, std::memory_order_acq_rel); g != 0u) if (auto* fn = reinterpret_cast<bool (*)(uint64_t)>(dlsym(RTLD_DEFAULT, "nv_updater_unregister_platform_bridge_gen"))) (void)fn(g);
  return 0;
}
}  // namespace nv::updater_apple
extern "C" void nv_updater_apple_autoregister_anchor() noexcept {}
