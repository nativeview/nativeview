#pragma once

#import "nv/particles/apple/core.h"

#if !TARGET_OS_WATCH
#import <nv/apple/table_plugin.h>
#include <nv/particles/nv_particles_policy.generated.h>
#include <nv/particles/nv_particles_tables.generated.h>
#endif

#include <memory>

namespace nv::particles::apple {

#if !TARGET_OS_WATCH
/// Returns a `NativeViewComponent` binding `nv.particles` (`NV_TABLE_PARTICLES_DESC`) to
/// `NvAppleParticlesView` (`CAEmitterLayer` + `CAEmitterCell` on macOS AppKit & iOS UIKit).
std::shared_ptr<nv::apple::NativeViewComponent> make_particles_table_plugin();
#endif

}  // namespace nv::particles::apple

#if !TARGET_OS_WATCH
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::particles::apple::make_particles_table_plugin, NV_TABLE_PARTICLES_KEY, nullptr)
#endif
