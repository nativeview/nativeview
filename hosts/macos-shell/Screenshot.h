#pragma once

#import <Foundation/Foundation.h>
#import <nv/apple/window_manager.h>

#include <nv/host/hot_reload_session.hpp>
#include <nv/host/launch_options.hpp>
#include <nv/host/runtime_session.hpp>

#include <atomic>
#include <memory>
#include <optional>

namespace nv::macos_shell {

/// Applies `NV_PAIR_TRANSPORT` fallback and converts `opts.props` into a UTF-8 `NSDictionary`.
/// Returns `nil` and prints an error to `stderr` if validation fails.
NSMutableDictionary<NSString *, id> *prepare_launch_props_and_transport(
    nv::host::LaunchOptions &opts);

/// Applies launch `NSApplication` appearance from `--theme` or `NV_COLOR_SCHEME` fallback.
void apply_launch_appearance(const nv::host::LaunchOptions &opts);

/// Runs headless `--screenshot <path> --scale <f32>` capture on macOS without showing a window
/// or stealing focus; prints `Rendered <px_w>x<px_h> to <path>\n` and returns `0` on success.
int run_headless_screenshot(const nv::host::LaunchOptions &opts,
                            NSDictionary<NSString *, id> *launchProps);

/// Creates a macOS `HotReloadClient` marshaling wakes onto the main queue across all managed
/// windows and optional headless controller session.
std::unique_ptr<nv::host::HotReloadClient> make_hot_reload_client(
    NSString *wsUrl,
    NvMacWindowManager *windowManager,
    uint32_t primarySurfaceId,
    nv::host::AppModule *sharedModule,
    std::optional<nv::host::RuntimeSession> *headlessSession,
    NSDictionary<NSString *, id> *launchProps,
    std::shared_ptr<std::atomic<bool>> alive,
    std::unique_ptr<nv::host::HotReloadClient> *ownerSlot);

}  // namespace nv::macos_shell
