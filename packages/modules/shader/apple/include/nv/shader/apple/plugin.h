#pragma once

#import <nv/apple/table_plugin.h>

#include <memory>

#ifdef __cplusplus
namespace nv::shader::apple {

/// Creates the opt-in Apple `PaintComponent` realizing `nv.shader` nodes through
/// `NvApplePaintHostView`, backed by the shared `nv::shader_cxx` evaluator and bounded LRU
/// `CGImageRef` surface cache.
std::shared_ptr<nv::apple::PaintComponent> make_shader_paint_component();

}  // namespace nv::shader::apple
#endif
