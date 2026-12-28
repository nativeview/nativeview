#include "metal.hpp"

#include <TargetConditionals.h>
#include <nv/shader/source.hpp>
#include <nv/shader/uniform_packer.hpp>

#if !TARGET_OS_WATCH
#import <Metal/Metal.h>
#endif

#include <algorithm>
#include <array>
#include <bit>
#include <cctype>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

namespace nv::shader::apple {

CGImageRef make_cgimage_from_rgba(NSData *pixels, uint32_t w, uint32_t h, size_t row_bytes) noexcept {
  if (pixels == nil) return nullptr;
  CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)pixels);
  if (provider == nullptr) return nullptr;
  CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  if (cs == nullptr) cs = CGColorSpaceCreateDeviceRGB();
  if (cs == nullptr) { CGDataProviderRelease(provider); return nullptr; }
  const CGBitmapInfo info = static_cast<CGBitmapInfo>(kCGImageAlphaPremultipliedLast) | kCGBitmapByteOrder32Big;
  CGImageRef img = CGImageCreate(w, h, 8u, 32u, row_bytes, cs, info, provider, nullptr, true, kCGRenderingIntentDefault);
  CGColorSpaceRelease(cs);
  CGDataProviderRelease(provider);
  return img;
}

#if !TARGET_OS_WATCH
namespace {

constexpr const char *kFullscreenVertMsl =
    "struct _NvVertOut { metal::float4 position [[position]]; };\n"
    "vertex _NvVertOut _nv_fullscreen_vert(uint32_t vid [[vertex_id]]) {\n"
    "  const metal::float2 p[3] = {{-1.0f,-1.0f},{3.0f,-1.0f},{-1.0f,3.0f}};\n"
    "  return _NvVertOut{metal::float4(p[vid], 0.0f, 1.0f)};\n"
    "}\n";

bool has_ident(std::string_view s, std::string_view tok) noexcept {
  for (size_t p = 0u; (p = s.find(tok, p)) != std::string_view::npos; p += tok.size()) {
    if ((p == 0u || !nv::shader_cxx::source_detail::is_ident_byte(static_cast<uint8_t>(s[p - 1u]))) &&
        (p + tok.size() == s.size() || !nv::shader_cxx::source_detail::is_ident_byte(static_cast<uint8_t>(s[p + tok.size()])))) {
      return true;
    }
  }
  return false;
}

std::string strip_comments(std::string_view s) {
  std::string out;
  out.reserve(s.size());
  for (size_t i = 0u; i < s.size();) {
    if (s[i] == '/' && i + 1u < s.size() && s[i + 1u] == '/') { while (i < s.size() && s[i] != '\n') ++i; }
    else if (s[i] == '/' && i + 1u < s.size() && s[i + 1u] == '*') {
      i += 2u;
      while (i + 1u < s.size() && !(s[i] == '*' && s[i + 1u] == '/')) ++i;
      i = std::min(s.size(), i + 2u);
      out.push_back(' ');
    } else out.push_back(s[i++]);
  }
  return out;
}

std::string_view trim_ws(std::string_view s) noexcept {
  while (!s.empty() && std::isspace(static_cast<unsigned char>(s.front()))) s.remove_prefix(1u);
  while (!s.empty() && std::isspace(static_cast<unsigned char>(s.back()))) s.remove_suffix(1u);
  return s;
}

bool find_stitchable_attr(std::string_view s, size_t start, size_t &open, size_t &close, std::string *kept = nullptr) {
  for (size_t p = start; (p = s.find("[[", p)) != std::string_view::npos;) {
    const size_t e = s.find("]]", p + 2u);
    if (e == std::string_view::npos) return false;
    if (kept != nullptr) kept->clear();
    bool found = false;
    const std::string_view inner = s.substr(p + 2u, e - p - 2u);
    for (size_t i = 0u; i <= inner.size();) {
      const size_t c = inner.find(',', i);
      const std::string_view item = trim_ws(inner.substr(i, c == std::string_view::npos ? std::string_view::npos : c - i));
      if (item == "stitchable") found = true;
      else if (kept != nullptr && !item.empty()) { if (!kept->empty()) *kept += ", "; kept->append(item); }
      if (c == std::string_view::npos) break;
      i = c + 1u;
    }
    if (found) { open = p; close = e; return true; }
    p = e + 2u;
  }
  return false;
}

struct PreparedMsl { std::string src, vert, frag; };

PreparedMsl prepare_msl(std::string_view raw) {
  const std::string sc = strip_comments(raw);
  const std::string pfx = raw.find("metal_stdlib") == std::string_view::npos ? "#include <metal_stdlib>\n" : "";
  const auto passthrough = [&]() -> PreparedMsl { return {pfx + std::string(raw), "", ""}; };
  if (has_ident(sc, "fragment")) {
    return has_ident(sc, "vertex") ? passthrough() : PreparedMsl{pfx + std::string(raw) + "\n" + kFullscreenVertMsl, "_nv_fullscreen_vert", ""};
  }
  size_t a0 = 0u, a1 = 0u, rp = std::string::npos;
  if (!find_stitchable_attr(sc, 0u, a0, a1)) return passthrough();
  const size_t lp = sc.find('(', a1 + 2u);
  if (lp != std::string::npos) {
    for (size_t i = lp, d = 0u; i < sc.size(); ++i) {
      if (sc[i] == '(') ++d; else if (sc[i] == ')' && --d == 0u) { rp = i; break; }
    }
  }
  if (rp == std::string::npos) return passthrough();
  size_t fe = lp;
  while (fe > a1 + 2u && std::isspace(static_cast<unsigned char>(sc[fe - 1u]))) --fe;
  size_t fb = fe;
  while (fb > a1 + 2u && nv::shader_cxx::source_detail::is_ident_byte(static_cast<uint8_t>(sc[fb - 1u]))) --fb;
  const std::string fn = sc.substr(fb, fe - fb);
  if (fn.empty()) return passthrough();
  std::vector<std::pair<std::string, std::string>> params;
  const std::string_view pl = std::string_view(sc).substr(lp + 1u, rp - lp - 1u);
  size_t param_count = 0u;
  for (size_t p = 0u; p < pl.size();) {
    size_t cm = p, pd = 0u, bd = 0u;
    for (; cm < pl.size(); ++cm) {
      if (pl[cm] == '(') ++pd; else if (pl[cm] == ')' && pd > 0u) --pd;
      else if (pl[cm] == '[') ++bd; else if (pl[cm] == ']' && bd > 0u) --bd;
      else if (pl[cm] == ',' && pd == 0u && bd == 0u) break;
    }
    const std::string_view it = trim_ws(pl.substr(p, cm - p));
    p = cm < pl.size() ? cm + 1u : pl.size();
    if (it.empty() || param_count++ == 0u) continue;
    std::vector<std::string> toks;
    for (size_t k = 0u; k < it.size();) {
      if (it[k] == '[' && k + 1u < it.size() && it[k + 1u] == '[') { const size_t ae = it.find("]]", k + 2u); k = ae == std::string_view::npos ? it.size() : ae + 2u; continue; }
      if (std::isspace(static_cast<unsigned char>(it[k])) || it[k] == '&' || it[k] == '*') { ++k; continue; }
      const size_t s0 = k;
      while (k < it.size() && !std::isspace(static_cast<unsigned char>(it[k])) && it[k] != '&' && it[k] != '*' && it[k] != '[') ++k;
      toks.emplace_back(it.substr(s0, k - s0));
    }
    if (toks.size() < 2u) return passthrough();
    std::string nm = std::move(toks.back()); toks.pop_back();
    std::string ty;
    for (const auto &t : toks) {
      if (t == "const" || t == "thread" || t == "constant" || t == "device" || t == "threadgroup" || t == "volatile") continue;
      if (!ty.empty()) ty.push_back(' ');
      ty.append(t);
    }
    if (ty.empty()) return passthrough();
    params.emplace_back(std::move(ty), std::move(nm));
  }
  if (param_count == 0u) return passthrough();
  std::string cleaned = sc, kept;
  for (size_t cur = 0u; find_stitchable_attr(cleaned, cur, a0, a1, &kept);) {
    const std::string rep = kept.empty() ? std::string() : ("[[" + kept + "]]");
    cleaned.replace(a0, a1 - a0 + 2u, rep);
    cur = a0 + rep.size();
  }
  std::string w = "\n";
  if (!params.empty()) { w += "struct _NvSU {\n"; for (const auto &[ty, nm] : params) w += "  " + ty + " " + nm + ";\n"; w += "};\n"; }
  w += kFullscreenVertMsl;
  w += params.empty()
           ? "fragment metal::half4 _nv_s_frag(_NvVertOut in [[stage_in]]) { return metal::half4(" + fn + "(in.position.xy)); }\n"
           : "fragment metal::half4 _nv_s_frag(_NvVertOut in [[stage_in]], constant _NvSU& _u [[buffer(0)]]) { return metal::half4(" + fn + "(in.position.xy";
  if (!params.empty()) { for (const auto &[_, nm] : params) w += ", _u." + nm; w += ")); }\n"; }
  return {pfx + cleaned + w, "_nv_fullscreen_vert", "_nv_s_frag"};
}

enum class SlotKind : uint8_t { Resolution, Time, Scale, Float, Half, Int };
struct MetalSlot { nv::host::Key64 key; std::string name; uint32_t off, sz; uint8_t comps; SlotKind kind; };
struct MetalBinding { NSUInteger index; size_t size; std::vector<MetalSlot> slots; };
struct CompiledProgram { id<MTLRenderPipelineState> pso = nil; std::vector<MetalBinding> bindings; };
struct ProgramDeleter { void operator()(CompiledProgram &p) const noexcept { p.pso = nil; p.bindings.clear(); } };

bool is_naga_pad(MTLStructMember *m) noexcept {
  NSString *ns = m.name;
  if (ns == nil || ns.length <= 4u || ![ns hasPrefix:@"_pad"]) return false;
  for (NSUInteger i = 4u; i < ns.length; ++i) if ([ns characterAtIndex:i] < '0' || [ns characterAtIndex:i] > '9') return false;
  return m.dataType == MTLDataTypeArray && m.arrayType != nil &&
         (m.arrayType.elementType == MTLDataTypeChar || m.arrayType.elementType == MTLDataTypeUChar);
}

bool append_slot(NSString *ns, MTLDataType dt, NSUInteger off, size_t max_b, std::vector<MetalSlot> &out) {
  if (ns == nil) return false;
  const std::string_view nm(ns.UTF8String);
  MetalSlot s{nv::shader_cxx::uniform_name_hash(nm), std::string(nm), static_cast<uint32_t>(off), 0u, 1u, SlotKind::Float};
  auto scalar_kind = [&](SlotKind d) { return nm == "iTime" ? SlotKind::Time : (nm == "iScale" ? SlotKind::Scale : d); };
  switch (dt) {
    case MTLDataTypeFloat: s.sz = 4u; s.kind = scalar_kind(SlotKind::Float); break;
    case MTLDataTypeFloat2: s.sz = 8u; s.comps = 2u; s.kind = nm == "iResolution" ? SlotKind::Resolution : SlotKind::Float; break;
    case MTLDataTypeFloat3: s.sz = 12u; s.comps = 3u; break;
    case MTLDataTypeFloat4: s.sz = 16u; s.comps = 4u; break;
    case MTLDataTypeHalf: s.sz = 2u; s.kind = scalar_kind(SlotKind::Half); break;
    case MTLDataTypeHalf2: s.sz = 4u; s.comps = 2u; s.kind = nm == "iResolution" ? SlotKind::Resolution : SlotKind::Half; break;
    case MTLDataTypeHalf3: s.sz = 6u; s.comps = 3u; s.kind = SlotKind::Half; break;
    case MTLDataTypeHalf4: s.sz = 8u; s.comps = 4u; s.kind = SlotKind::Half; break;
    case MTLDataTypeInt: case MTLDataTypeUInt: s.sz = 4u; s.kind = SlotKind::Int; break;
    case MTLDataTypeShort: case MTLDataTypeUShort: s.sz = 2u; s.kind = SlotKind::Int; break;
    case MTLDataTypeChar: case MTLDataTypeUChar: s.sz = 1u; s.kind = SlotKind::Int; break;
    default: return false;
  }
  if (s.off > max_b || (max_b - s.off) < s.sz) return false;
  out.push_back(std::move(s));
  return true;
}

void pack_binding(const MetalBinding &b, float w, float h, float time_s, float scale,
                  const nv::shader_cxx::ShaderUniformsView *u, uint8_t *buf) noexcept {
  std::memset(buf, 0, b.size);
  const auto put = [&](size_t off, bool half, float v) noexcept {
    const float sv = nv::shader_cxx::sanitize_f32(v);
    if (half) { const __fp16 hv = static_cast<__fp16>(std::clamp(sv, -65504.0f, 65504.0f)); std::memcpy(buf + off, &hv, 2u); }
    else nv_store_u32_le(buf + off, std::bit_cast<uint32_t>(sv));
  };
  for (const MetalSlot &s : b.slots) {
    const bool half = (s.kind == SlotKind::Half) || (s.sz == static_cast<uint32_t>(s.comps) * 2u);
    const size_t st = half ? 2u : 4u;
    if (s.kind == SlotKind::Resolution) { put(s.off, half, w); put(s.off + st, half, h); }
    else if (s.kind == SlotKind::Time) put(s.off, half, time_s);
    else if (s.kind == SlotKind::Scale) put(s.off, half, nv::shader_cxx::sanitize_scale(scale));
    else if (u != nullptr) {
      const auto val = u->get_by_hash_and_name(s.key, s.name);
      if (!val) continue;
      if (s.kind == SlotKind::Int) {
        if (const auto iv = val->as_int()) {
          const uint32_t r = static_cast<uint32_t>(*iv);
          if (s.sz == 1u) buf[s.off] = static_cast<uint8_t>(r);
          else if (s.sz == 2u) { buf[s.off] = static_cast<uint8_t>(r); buf[s.off + 1u] = static_cast<uint8_t>(r >> 8u); }
          else nv_store_u32_le(buf + s.off, r);
        }
      } else {
        std::array<float, 4> fv{};
        bool ok = false;
        if (s.comps == 1u) { if (const auto v = val->as_float()) { fv[0] = *v; ok = true; } }
        else if (s.comps == 2u) { if (const auto v = val->as_vec2()) { fv[0] = (*v)[0]; fv[1] = (*v)[1]; ok = true; } }
        else if (s.comps == 3u) { if (const auto v = val->as_vec3()) { fv[0] = (*v)[0]; fv[1] = (*v)[1]; fv[2] = (*v)[2]; ok = true; } }
        else if (s.comps == 4u) { if (const auto v = val->as_rgba_f32()) { fv = *v; ok = true; } }
        if (ok) for (uint8_t c = 0u; c < s.comps; ++c) put(s.off + static_cast<size_t>(c) * st, half, fv[c]);
      }
    }
  }
}

}  // namespace

struct AppleMetalRenderer::Impl {
  std::mutex mu;
  id<MTLDevice> dev = nil;
  id<MTLCommandQueue> queue = nil;
  id<MTLTexture> tex = nil;
  uint32_t tw = 0u, th = 0u;
  bool failed_init = false;
  std::vector<uint8_t> scratch;
  nv::shader_cxx::ShaderProgramCache<CompiledProgram, ProgramDeleter> cache;

  bool ensure_dev() noexcept {
    if (dev != nil && queue != nil) return true;
    if (failed_init) return false;
    dev = MTLCreateSystemDefaultDevice();
    queue = dev != nil ? [dev newCommandQueue] : nil;
    if (dev == nil || queue == nil) { dev = nil; queue = nil; failed_init = true; return false; }
    return true;
  }

  id<MTLTexture> ensure_tex(uint32_t w, uint32_t h) noexcept {
    if (tex != nil && tw == w && th == h) return tex;
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:w height:h mipmapped:NO];
    d.usage = MTLTextureUsageRenderTarget;
#if TARGET_OS_OSX
    d.storageMode = dev.hasUnifiedMemory ? MTLStorageModeShared : MTLStorageModePrivate;
#else
    d.storageMode = MTLStorageModeShared;
#endif
    tex = [dev newTextureWithDescriptor:d];
    tw = tex != nil ? w : 0u;
    th = tex != nil ? h : 0u;
    return tex;
  }

  bool compile(std::string_view msl, CompiledProgram &out) {
    const PreparedMsl prep = prepare_msl(msl);
    NSString *src = [[NSString alloc] initWithBytes:prep.src.data() length:prep.src.size() encoding:NSUTF8StringEncoding];
    if (src == nil) return false;
    NSError *err = nil;
    id<MTLLibrary> lib = [dev newLibraryWithSource:src options:[MTLCompileOptions new] error:&err];
    if (lib == nil) return false;
    auto find_fn = [&](const std::string &pref, MTLFunctionType ty) -> id<MTLFunction> {
      if (!pref.empty()) if (id<MTLFunction> f = [lib newFunctionWithName:[NSString stringWithUTF8String:pref.c_str()]]) return f;
      for (NSString *n in lib.functionNames) if (id<MTLFunction> f = [lib newFunctionWithName:n]; f != nil && f.functionType == ty) return f;
      return nil;
    };
    id<MTLFunction> vf = find_fn(prep.vert, MTLFunctionTypeVertex);
    id<MTLFunction> ff = find_fn(prep.frag, MTLFunctionTypeFragment);
    if (vf == nil || ff == nil) return false;
    MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = vf; d.fragmentFunction = ff; d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
    MTLRenderPipelineReflection *refl = nil;
    id<MTLRenderPipelineState> pso = [dev newRenderPipelineStateWithDescriptor:d options:MTLPipelineOptionBindingInfo reflection:&refl error:&err];
    if (pso == nil) return false;
    std::vector<MetalBinding> bindings;
    for (id<MTLBinding> b in refl.fragmentBindings) {
      if (!b.used) continue;
      if (b.type != MTLBindingTypeBuffer) return false;
      id<MTLBufferBinding> buf = static_cast<id<MTLBufferBinding>>(b);
      const size_t sz = static_cast<size_t>(buf.bufferDataSize);
      if (sz == 0u || sz > nv::shader_cxx::kMaxReflectedUniformBufferBytes) return false;
      MetalBinding mb{buf.index, sz, {}};
      if (buf.bufferStructType != nil) {
        for (MTLStructMember *m in buf.bufferStructType.members) {
          if (!is_naga_pad(m) && !append_slot(m.name, m.dataType, m.offset, sz, mb.slots)) return false;
        }
      } else if (!append_slot(buf.name, buf.bufferDataType, 0u, sz, mb.slots)) return false;
      bindings.push_back(std::move(mb));
    }
    out.pso = pso; out.bindings = std::move(bindings);
    return true;
  }
};

AppleMetalRenderer::AppleMetalRenderer() : impl_(std::make_unique<Impl>()) {}
AppleMetalRenderer::~AppleMetalRenderer() noexcept = default;

std::pair<MetalStatus, CGImageRef> AppleMetalRenderer::render_custom(
    uint64_t source_hash, std::string_view msl, uint32_t w, uint32_t h, float time_s, float scale,
    const nv::shader_cxx::ShaderUniformsView *uniforms) noexcept {
  if (source_hash == 0u || msl.empty() || w == 0u || h == 0u) return {MetalStatus::Failed, nullptr};
  @autoreleasepool {
    try {
      std::lock_guard<std::mutex> lock(impl_->mu);
      if (!impl_->ensure_dev()) return {MetalStatus::Unavailable, nullptr};
      CompiledProgram *prog = nullptr;
      const auto hit = impl_->cache.lookup(source_hash, &prog);
      if (hit == nv::shader_cxx::ProgramCacheLookup::Failed) return {MetalStatus::Failed, nullptr};
      if (hit == nv::shader_cxx::ProgramCacheLookup::Miss) {
        CompiledProgram built{};
        if (!impl_->compile(msl, built)) { impl_->cache.insert_failed(source_hash); return {MetalStatus::Failed, nullptr}; }
        prog = impl_->cache.insert_compiled(source_hash, std::move(built));
        if (prog == nullptr || prog->pso == nil) return {MetalStatus::Failed, nullptr};
      }
      id<MTLTexture> tex = impl_->ensure_tex(w, h);
      id<MTLCommandBuffer> cmd = tex != nil ? [impl_->queue commandBuffer] : nil;
      if (cmd == nil) return {MetalStatus::Failed, nullptr};
      size_t max_binding_sz = 0u;
      for (const MetalBinding &b : prog->bindings) max_binding_sz = std::max(max_binding_sz, b.size);
      if (impl_->scratch.size() < max_binding_sz) impl_->scratch.resize(max_binding_sz);
      MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
      pass.colorAttachments[0].texture = tex;
      pass.colorAttachments[0].loadAction = MTLLoadActionClear;
      pass.colorAttachments[0].clearColor = MTLClearColorMake(0.0, 0.0, 0.0, 0.0);
      pass.colorAttachments[0].storeAction = MTLStoreActionStore;
      id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:pass];
      if (enc == nil) return {MetalStatus::Failed, nullptr};
      [enc setRenderPipelineState:prog->pso];
      [enc setCullMode:MTLCullModeNone];
      [enc setViewport:MTLViewport{0.0, 0.0, static_cast<double>(w), static_cast<double>(h), 0.0, 1.0}];
      for (const MetalBinding &b : prog->bindings) {
        pack_binding(b, static_cast<float>(w), static_cast<float>(h), time_s, scale, uniforms, impl_->scratch.data());
        [enc setFragmentBytes:impl_->scratch.data() length:b.size atIndex:b.index];
      }
      [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
      [enc endEncoding];
      const size_t row_bytes = static_cast<size_t>(w) * 4u, total = row_bytes * static_cast<size_t>(h);
      if (total == 0u || row_bytes / 4u != w || total / row_bytes != h) return {MetalStatus::Failed, nullptr};
      id<MTLBuffer> staging = nil;
#if TARGET_OS_OSX
      if (!impl_->dev.hasUnifiedMemory) {
        staging = [impl_->dev newBufferWithLength:total options:MTLResourceStorageModeShared];
        id<MTLBlitCommandEncoder> blit = staging != nil ? [cmd blitCommandEncoder] : nil;
        if (blit == nil) return {MetalStatus::Failed, nullptr};
        [blit copyFromTexture:tex sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0) sourceSize:MTLSizeMake(w, h, 1) toBuffer:staging destinationOffset:0 destinationBytesPerRow:row_bytes destinationBytesPerImage:total];
        [blit endEncoding];
      }
#endif
      [cmd commit];
      [cmd waitUntilCompleted];
      if (cmd.status != MTLCommandBufferStatusCompleted) return {MetalStatus::Failed, nullptr};
      NSMutableData *pixels = [NSMutableData dataWithLength:total];
      if (pixels == nil) return {MetalStatus::Failed, nullptr};
      if (staging != nil) std::memcpy(pixels.mutableBytes, staging.contents, total);
      else [tex getBytes:pixels.mutableBytes bytesPerRow:row_bytes fromRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0];
      nv::shader_cxx::clamp_premultiplied_rgba_in_place(static_cast<uint8_t *>(pixels.mutableBytes), row_bytes, w, h);
      CGImageRef img = make_cgimage_from_rgba(pixels, w, h, row_bytes);
      return {img != nullptr ? MetalStatus::Rendered : MetalStatus::Failed, img};
    } catch (...) { return {MetalStatus::Failed, nullptr}; }
  }
}

void AppleMetalRenderer::trim_memory(NvMemoryPressureLevel level) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->tex = nil; impl_->tw = impl_->th = 0u;
  impl_->scratch.clear(); impl_->scratch.shrink_to_fit();
  if (level != NV_MEMORY_PRESSURE_MODERATE) impl_->cache.clear();
}

void AppleMetalRenderer::clear() noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->tex = nil; impl_->tw = impl_->th = 0u;
  impl_->cache.clear(); impl_->scratch.clear(); impl_->scratch.shrink_to_fit();
}
#else
struct AppleMetalRenderer::Impl {};
AppleMetalRenderer::AppleMetalRenderer() : impl_(std::make_unique<Impl>()) {}
AppleMetalRenderer::~AppleMetalRenderer() noexcept = default;
std::pair<MetalStatus, CGImageRef> AppleMetalRenderer::render_custom(
    uint64_t, std::string_view, uint32_t, uint32_t, float, float, const nv::shader_cxx::ShaderUniformsView *) noexcept {
  return {MetalStatus::Unavailable, nullptr};
}
void AppleMetalRenderer::trim_memory(NvMemoryPressureLevel) noexcept {}
void AppleMetalRenderer::clear() noexcept {}
#endif

}  // namespace nv::shader::apple
