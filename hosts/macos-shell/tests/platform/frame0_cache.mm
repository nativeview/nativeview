// The cached first frame of the Apple shells: a frame is shown again only to the same build in the
// same environment (`Frame0Cache`), and the fast-launch snapshot follows the same key.
#import <nv/apple/frame0_cache.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/host/platform/macos_fast_launch.h>
#include <nv/host/testing/scratch_dir.hpp>
#include <nv/host/xxh64.h>

#include <vector>

namespace {

NSString *label_text(RCTNvMacComponentView *view, uint32_t node) {
  return ((NvAppleStaticTextView *)[view nativeViewForNodeId:node]).stringValue;
}

void test_frame0_cache_and_snapshot() {
  nv::host::testing::ScratchDir f0Dir("nv-macos-frame0-test");
  NSString *f0Path = [NSString stringWithUTF8String:f0Dir.file("nested/frame0.nv02").c_str()];
  using nv::apple::Frame0Cache;
  using nv::apple::Frame0Look;
  NSString *app = [NSString stringWithUTF8String:f0Dir.file("app.dylib").c_str()];
  CHECK([[NSFileManager defaultManager] copyItemAtPath:@NV_TEST_DIRECT_FFI_DYLIB toPath:app error:nil]);
  NSDictionary *props = @{@"title" : @"CachedTitle"};
  const Frame0Look look{.size = CGSizeMake(400, 300), .scale = 2.0};
  Frame0Cache cache(f0Path, app, props);
  const auto key = cache.key(look);
  CHECK(key.has_value() && cache.enabled() && !Frame0Cache().enabled() && !Frame0Cache().key(look));
  const uint64_t buildA = key ? key->app_build_id : 0u, envLight = key ? key->env_hash : 0u;
  const uint64_t buildB = buildA + 1u;

  {
    RCTNvMacComponentView *src = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    CHECK([src attachNvInterface:&DemoApp::get_interface surfaceId:1u] && [src.nvHost applyPropsDictionary:props]);
    const auto saved = cache.save(src.nvHost, look);  // creates `nested/`
    CHECK(saved && saved->app_build_id == buildA && saved->env_hash == envLight);
    [src teardownNvSession];
  }
  {
    RCTNvMacComponentView *cold = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    CHECK(Frame0Cache(f0Path, app, props).boot(cold.nvHost, look));
    CHECK(cold.hasReplayedFrame0 && cold.nvNodeCount == 5u);
    CHECK([label_text(cold, DemoApp::kTitle) isEqualToString:@"CachedTitle"]);
    CHECK([cold attachNvInterface:&DemoApp::get_interface surfaceId:1u]);
    CHECK([cold.nvHost applyPropsDictionary:@{@"title" : @"LiveTitle"}]);
    CHECK([label_text(cold, DemoApp::kTitle) isEqualToString:@"LiveTitle"]);
    [cold simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointMake(4, 4)];
    CHECK([label_text(cold, DemoApp::kLabel) isEqualToString:@"Clicks: 1"]);
    [cold teardownNvSession];
  }
  {
    // Any other launch than the one that saved the frame is a miss, which removes the file.
    NSData *saved = [NSData dataWithContentsOfFile:f0Path];
    const auto shows = [&](Frame0Cache c, const Frame0Look &l) {
      [saved writeToFile:f0Path atomically:YES];
      RCTNvMacComponentView *v = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
      const bool hit = c.boot(v.nvHost, l);
      CHECK(v.hasReplayedFrame0 == (hit ? YES : NO));
      [v teardownNvSession];
      return hit;
    };
    const auto with = [&](void (^edit)(Frame0Look &)) { Frame0Look l = look; edit(l); return l; };
    CHECK(shows(cache, look));
    CHECK(!shows(cache, with(^(Frame0Look &l) { l.dark = true; })));
    CHECK(!shows(cache, with(^(Frame0Look &l) { l.scale = 1.0; })));
    CHECK(!shows(cache, with(^(Frame0Look &l) { l.text_scale = 1.5; })));
    CHECK(!shows(cache, with(^(Frame0Look &l) { l.right_to_left = true; })));
    CHECK(!shows(cache, with(^(Frame0Look &l) { l.size = CGSizeMake(300, 400); })));
    CHECK(!shows(Frame0Cache(f0Path, app, @{@"title" : @"OtherTitle"}), look));
    CHECK(!shows(Frame0Cache(f0Path, app, nil), look));
    CHECK(!shows(Frame0Cache(f0Path, @NV_TEST_DIRECT_FFI_DYLIB, props), look));
    CHECK(!shows(Frame0Cache(f0Path, @"/nonexistent/app.dylib", props), look));
    // The binary is replaced while the app runs: this process neither shows nor saves a frame.
    [[NSData dataWithBytes:"new" length:3u] writeToFile:app atomically:YES];
    CHECK(!cache.key(look));
    CHECK(!Frame0Cache(@"", app, props).key(look) && !Frame0Cache(nil, app, props).key(look));
    // A resized window, or one on another display, is not the one the next launch opens.
    Frame0Cache window(f0Path, app, props);
    (void)window.boot(nil, look);
    CHECK(window.opened_as(look) && !Frame0Cache().opened_as(look));
    CHECK(!window.opened_as(with(^(Frame0Look &l) { l.size.width += 40; })));
    CHECK(!window.opened_as(with(^(Frame0Look &l) { l.scale = 1.0; })));
    CHECK(!window.opened_as(with(^(Frame0Look &l) { l.text_scale = 1.5; })));
    CHECK(!shows(Frame0Cache(f0Path, app, props), look));

    RCTNvMacComponentView *mismatch = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    CHECK([mismatch attachNvInterface:&DemoApp::get_interface surfaceId:1u]);
    CHECK([label_text(mismatch, DemoApp::kLabel) isEqualToString:@"Clicks: 0"]);
    [mismatch teardownNvSession];
  }

  // Shared macOS Fast-Launch C11 ABI: opt-out switches, coordinate alignment, and snapshot save/reload.
  {
    NvMacosFastLaunchConfig disCfg{};
    disCfg.content_width = 640;
    disCfg.content_height = 420;
    disCfg.disable_fast_launch = 1u;
    NvMacosFastLaunchHandle hDis = nv_macos_fast_launch_begin(&disCfg);
    CHECK(hDis != nullptr && !nv_macos_fast_launch_is_enabled(hDis));
    CHECK(nv_macos_fast_launch_planned_rect(hDis).valid == 0u);
    nv_macos_fast_launch_destroy(hDis);

    ::setenv("NV_ALLOW_PRIVATE_APIS", "0", 1);
    const double scale = nv_macos_fast_launch_primary_scale();
    const uint32_t pxW = static_cast<uint32_t>(std::lround(400.0 * scale));
    const uint32_t pxH = static_cast<uint32_t>(std::lround(300.0 * scale));
    std::vector<uint8_t> pixels(static_cast<size_t>(pxW) * pxH * 4u, 0xCCu);
    CHECK(nv_macos_fast_launch_save_snapshot(
        f0Path.UTF8String, pixels.data(), pxW, pxH, pxW * 4u,
        NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL, 400, 300, static_cast<float>(scale),
        32.0f, buildA, envLight, false, nullptr));

    NvMacosFastLaunchConfig warmCfg{};
    warmCfg.content_width = 400;
    warmCfg.content_height = 300;
    warmCfg.theme = NV_MACOS_FAST_LAUNCH_THEME_LIGHT;
    warmCfg.frame0_path = reinterpret_cast<const uint8_t*>(f0Path.UTF8String);
    warmCfg.app_build_id = buildA;
    warmCfg.env_hash = envLight;
    NvMacosFastLaunchHandle hWarm = nv_macos_fast_launch_begin(&warmCfg);
    CHECK(hWarm != nullptr && nv_macos_fast_launch_is_enabled(hWarm));
    const NvMacosFastLaunchRect pr = nv_macos_fast_launch_planned_rect(hWarm);
    CHECK(pr.valid == 1u && pr.skylight_active == 0u && pr.snapshot_hit == 1u);
    CHECK(pr.frame_h == pr.content_h + pr.titlebar_h && pr.content_y == pr.frame_y);
    nv_macos_fast_launch_destroy(hWarm);

    warmCfg.app_build_id = buildB;
    NvMacosFastLaunchHandle hMiss = nv_macos_fast_launch_begin(&warmCfg);
    CHECK(hMiss != nullptr && nv_macos_fast_launch_planned_rect(hMiss).snapshot_hit == 0u);
    nv_macos_fast_launch_destroy(hMiss);

    // Snapshot overflow/cap/corrupt/non-regular rejection + post-handoff animation restore.
    CHECK(!nv_macos_fast_launch_save_snapshot(f0Path.UTF8String, pixels.data(), 0x40000001u, 1u, 4u,
        NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL, 400, 300, static_cast<float>(scale), 32.0f, buildA, envLight, false, nullptr));
    CHECK(!nv_macos_fast_launch_save_snapshot(f0Path.UTF8String, pixels.data(), 16385u, 1u, 16385u * 4u,
        NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL, 400, 300, static_cast<float>(scale), 32.0f, buildA, envLight, false, nullptr));
    NSData *validSnap = [NSData dataWithContentsOfFile:[f0Path stringByAppendingString:@".snap"]];
    CHECK(validSnap != nil && validSnap.length > 64u);
    auto checkReject = [&](NSData *payload, const char *suffix) {
      const std::string p = f0Dir.file(suffix);
      [payload writeToFile:[NSString stringWithUTF8String:(p + ".snap").c_str()] atomically:YES];
      NvMacosFastLaunchConfig c = warmCfg;
      c.app_build_id = buildA; c.frame0_path = reinterpret_cast<const uint8_t*>(p.c_str());
      NvMacosFastLaunchHandle h = nv_macos_fast_launch_begin(&c);
      CHECK(h != nullptr && nv_macos_fast_launch_planned_rect(h).snapshot_hit == 0u);
      nv_macos_fast_launch_destroy(h);
    };
    checkReject([NSData dataWithBytes:"NVSP" length:4u], "trunc.nv02");
    if (validSnap.length >= 64u) {
      auto forge = [&](uint32_t w, uint32_t h, uint32_t bpr, bool badHash) {
        NSMutableData *d = [NSMutableData dataWithLength:64u + static_cast<size_t>(bpr) * h];
        auto *hdr = static_cast<uint8_t *>(d.mutableBytes);
        std::memcpy(hdr, validSnap.bytes, 64u);
        std::memcpy(hdr + 32, &w, 4); std::memcpy(hdr + 36, &h, 4); std::memcpy(hdr + 40, &bpr, 4);
        uint64_t hash = nv_xxh64(hdr, 56u, UINT64_C(0x4E56534E41503031)) ^ (badHash ? 1u : 0u);
        std::memcpy(hdr + 56, &hash, 8);
        return d;
      };
      checkReject(forge(0x40000001u, 1u, 4u, false), "overflow.nv02");
      checkReject(forge(16385u, 1u, 16385u * 4u, false), "toowide.nv02");
      checkReject(forge(pxW, pxH, pxW * 4u, true), "badhash.nv02");
    }
    const std::string dirBase = f0Dir.file("dirsnap.nv02");
    [[NSFileManager defaultManager] createDirectoryAtPath:[NSString stringWithUTF8String:(dirBase + ".snap").c_str()]
                              withIntermediateDirectories:YES attributes:nil error:nil];
    warmCfg.app_build_id = buildA; warmCfg.frame0_path = reinterpret_cast<const uint8_t*>(dirBase.c_str());
    NvMacosFastLaunchHandle hDir = nv_macos_fast_launch_begin(&warmCfg);
    CHECK(hDir != nullptr && nv_macos_fast_launch_planned_rect(hDir).snapshot_hit == 0u);
    auto makeWin = [] {
      return [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 200, 120)
          styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:YES];
    };
    NSWindow *w1 = makeWin(), *w2 = makeWin();
    nv_macos_fast_launch_prepare_window(hDir, (__bridge void *)w1);
    CHECK(w1.animationBehavior == NSWindowAnimationBehaviorNone);
    nv_macos_fast_launch_handoff(hDir, nullptr, false);
    nv_macos_fast_launch_prepare_window(hDir, (__bridge void *)w2);
    CHECK(w2.animationBehavior == NSWindowAnimationBehaviorDefault);
    nv_macos_fast_launch_destroy(hDir);
    ::unsetenv("NV_ALLOW_PRIVATE_APIS");
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_frame0_cache_and_snapshot();
  }
  std::printf("macos_frame0_cache_test: %d failure(s)\n", g_failures);
  return g_failures == 0 ? 0 : 1;
}
