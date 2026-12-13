#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/shader/nv_shader_tables.generated.h>

#include <memory>

#ifdef __cplusplus
namespace nv::shader::apple {

/// Creates the opt-in Apple `PaintComponent` realizing `nv.shader` nodes through
/// `NvApplePaintHostView`, backed by the shared `nv::shader_cxx` evaluator and bounded LRU
/// `CGImageRef` surface cache.
std::shared_ptr<nv::apple::PaintComponent> make_shader_paint_component();

}  // namespace nv::shader::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::shader::apple::make_shader_paint_component, NV_TABLE_SHADER_KEY, nullptr)
#endif
