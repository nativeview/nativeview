// Qt 6 offscreen OpenGL custom GLSL ES 3.00 renderer and SPIR-V inspection/hook seam
// (`nv::shader_qt`). Lazily initializes `QOffscreenSurface` + `QOpenGLContext` only when a
// `QGuiApplication` is active, caches compiled `QOpenGLShaderProgram` instances with negative
// caching, and falls back cleanly in headless environments.
#pragma once

#include <nv/shader/uniform_packer.hpp>

#include <QImage>

#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <functional>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#if defined(QT_OPENGL_LIB)
#include <QGuiApplication>
#include <QOffscreenSurface>
#include <QOpenGLContext>
#include <QOpenGLFramebufferObject>
#include <QOpenGLFunctions>
#include <QOpenGLShaderProgram>
#include <QOpenGLVertexArrayObject>
#include <QSurfaceFormat>
#endif

namespace nv::shader_qt {

/// Optional SPIR-V execution hook allowing Qt 6 RHI / `QShader::fromSerialized` hosts to render
/// custom shaders directly from validated `ShaderSourceView` SPIR-V words.
using SpirvRenderHook =
    std::function<QImage(std::span<const uint32_t> spirv_words, const shader_cxx::SpirvHeaderInfo& header, uint32_t w,
                         uint32_t h, float time_s, float scale, const shader_cxx::ShaderUniformsView* uniforms)>;

#if defined(QT_OPENGL_LIB)

struct QtGlProgramDeleter {
  void operator()(std::unique_ptr<QOpenGLShaderProgram>& prog) const noexcept { prog.reset(); }
};

/// Offscreen Qt 6 OpenGL renderer for custom GLSL ES 3.00 fragment shaders with bounded LRU +
/// negative program cache and automatic ES 3.00 -> Desktop Core 3.30 adaptation.
class QtGlShaderRenderer {
 public:
  explicit QtGlShaderRenderer(size_t max_programs = shader_cxx::kDefaultShaderProgramCacheMaxEntries) noexcept
      : programs_(max_programs) {}

  ~QtGlShaderRenderer() noexcept { reset(); }

  QtGlShaderRenderer(const QtGlShaderRenderer&) = delete;
  QtGlShaderRenderer& operator=(const QtGlShaderRenderer&) = delete;

  [[nodiscard]] QImage render_image(uint64_t source_hash, std::string_view glsl_es300, uint32_t w, uint32_t h,
                                    float time_s, float scale, const shader_cxx::ShaderUniformsView* uniforms) {
    if (source_hash == 0u || glsl_es300.empty() || w == 0u || h == 0u) return {};
    if (!ensure_context()) return {};

    QOpenGLContext* prev_ctx = QOpenGLContext::currentContext();
    QSurface* prev_surf = prev_ctx != nullptr ? prev_ctx->surface() : nullptr;

    struct ContextRestoreGuard {
      QOpenGLContext* own;
      QOpenGLContext* prev;
      QSurface* surf;
      ~ContextRestoreGuard() {
        if (prev != nullptr && surf != nullptr) {
          prev->makeCurrent(surf);
        } else if (own != nullptr) {
          own->doneCurrent();
        }
      }
    };

    if (!context_->makeCurrent(surface_.get())) return {};
    ContextRestoreGuard restore{context_.get(), prev_ctx, prev_surf};

    std::unique_ptr<QOpenGLShaderProgram>* slot = nullptr;
    const auto state = programs_.lookup(source_hash, &slot);
    if (state == shader_cxx::ProgramCacheLookup::Failed) return {};

    QOpenGLShaderProgram* prog = nullptr;
    if (state == shader_cxx::ProgramCacheLookup::Hit && slot != nullptr && *slot != nullptr) {
      prog = slot->get();
    } else {
      auto compiled = compile_program(glsl_es300);
      if (!compiled) {
        programs_.insert_failed(source_hash);
        return {};
      }
      auto* inserted = programs_.insert_compiled(source_hash, std::move(compiled));
      if (inserted == nullptr || *inserted == nullptr) return {};
      prog = inserted->get();
    }

    if (!ensure_fbo(w, h)) return {};
    if (!fbo_->bind()) return {};

    QOpenGLFunctions* gl = context_->functions();
    if (gl == nullptr) {
      fbo_->release();
      return {};
    }

    gl->glViewport(0, 0, static_cast<GLsizei>(w), static_cast<GLsizei>(h));
    gl->glDisable(GL_DEPTH_TEST);
    gl->glDisable(GL_CULL_FACE);
    gl->glDisable(GL_BLEND);
    gl->glClearColor(0.0f, 0.0f, 0.0f, 0.0f);
    gl->glClear(GL_COLOR_BUFFER_BIT);

    if (!prog->bind()) {
      fbo_->release();
      return {};
    }

    bind_uniforms(*prog, w, h, time_s, scale, uniforms);
    if (vao_ != nullptr && vao_->isCreated()) vao_->bind();
    gl->glDrawArrays(GL_TRIANGLES, 0, 3);
    if (vao_ != nullptr && vao_->isCreated()) vao_->release();
    prog->release();

    const size_t readback_bytes = static_cast<size_t>(w) * static_cast<size_t>(h) * 4u;
    readback_.resize(readback_bytes);
    gl->glPixelStorei(GL_PACK_ALIGNMENT, 1);
    gl->glReadPixels(0, 0, static_cast<GLsizei>(w), static_cast<GLsizei>(h), GL_RGBA, GL_UNSIGNED_BYTE,
                     readback_.data());
    fbo_->release();

    QImage img(static_cast<int>(w), static_cast<int>(h), QImage::Format_RGBA8888_Premultiplied);
    if (img.isNull() || img.bits() == nullptr || img.bytesPerLine() <= 0) return {};
    shader_cxx::premultiply_flip_rgba_to_rgba_strided(readback_.data(), w, h, img.bits(),
                                                      static_cast<size_t>(img.bytesPerLine()));
    return img;
  }

  void trim_programs() noexcept {
    if (context_ != nullptr && surface_ != nullptr && surface_->isValid()) {
      QOpenGLContext* prev_ctx = QOpenGLContext::currentContext();
      QSurface* prev_surf = prev_ctx != nullptr ? prev_ctx->surface() : nullptr;
      if (context_->makeCurrent(surface_.get())) {
        programs_.clear();
        if (prev_ctx != nullptr && prev_ctx != context_.get() && prev_surf != nullptr) {
          prev_ctx->makeCurrent(prev_surf);
        } else {
          context_->doneCurrent();
        }
        return;
      }
    }
    programs_.clear();
  }

  void reset() noexcept {
    if (context_ != nullptr && surface_ != nullptr && surface_->isValid()) {
      QOpenGLContext* prev_ctx = QOpenGLContext::currentContext();
      QSurface* prev_surf = prev_ctx != nullptr ? prev_ctx->surface() : nullptr;
      if (context_->makeCurrent(surface_.get())) {
        programs_.clear();
        fbo_.reset();
        if (vao_ != nullptr && vao_->isCreated()) vao_->destroy();
        vao_.reset();
        if (prev_ctx != nullptr && prev_ctx != context_.get() && prev_surf != nullptr) {
          prev_ctx->makeCurrent(prev_surf);
        } else {
          context_->doneCurrent();
        }
      } else {
        programs_.clear();
        fbo_.reset();
        vao_.reset();
      }
    } else {
      programs_.clear();
      fbo_.reset();
      vao_.reset();
    }
    context_.reset();
    surface_.reset();
    readback_.clear();
    readback_.shrink_to_fit();
    init_failed_ = false;
  }

  [[nodiscard]] size_t cached_program_count() const noexcept { return programs_.size(); }

 private:
  [[nodiscard]] bool ensure_context() {
    if (context_ != nullptr && surface_ != nullptr && surface_->isValid()) return true;
    if (init_failed_) return false;
    // Never create a QOffscreenSurface without an active QGuiApplication (e.g. headless unit tests).
    if (QGuiApplication::instance() == nullptr) return false;

    const auto module = QOpenGLContext::openGLModuleType();
    QSurfaceFormat fmt;
    fmt.setRenderableType(module == QOpenGLContext::LibGLES ? QSurfaceFormat::OpenGLES : QSurfaceFormat::OpenGL);
    if (module == QOpenGLContext::LibGLES) {
      fmt.setVersion(3, 0);
    } else {
      fmt.setVersion(3, 3);
      fmt.setProfile(QSurfaceFormat::CoreProfile);
    }
    fmt.setAlphaBufferSize(8);

    auto ctx = std::make_unique<QOpenGLContext>();
    ctx->setFormat(fmt);
    if (!ctx->create()) {
      // Retry with default surface format before giving up.
      ctx = std::make_unique<QOpenGLContext>();
      if (!ctx->create()) {
        init_failed_ = true;
        return false;
      }
    }

    auto surf = std::make_unique<QOffscreenSurface>();
    surf->setFormat(ctx->format());
    surf->create();
    if (!surf->isValid()) {
      init_failed_ = true;
      return false;
    }

    if (!ctx->makeCurrent(surf.get())) {
      init_failed_ = true;
      return false;
    }
    auto vao = std::make_unique<QOpenGLVertexArrayObject>();
    vao->create();
    ctx->doneCurrent();

    surface_ = std::move(surf);
    context_ = std::move(ctx);
    vao_ = std::move(vao);
    return true;
  }

  [[nodiscard]] bool ensure_fbo(uint32_t w, uint32_t h) {
    if (fbo_ != nullptr && fbo_->isValid() && fbo_->width() == static_cast<int>(w) &&
        fbo_->height() == static_cast<int>(h)) {
      return true;
    }
    fbo_.reset();
    QOpenGLFramebufferObjectFormat fmt;
    fmt.setAttachment(QOpenGLFramebufferObject::NoAttachment);
    fmt.setInternalTextureFormat(GL_RGBA8);
    auto created = std::make_unique<QOpenGLFramebufferObject>(static_cast<int>(w), static_cast<int>(h), fmt);
    if (!created->isValid()) return false;
    fbo_ = std::move(created);
    return true;
  }

  [[nodiscard]] std::unique_ptr<QOpenGLShaderProgram> compile_program(std::string_view glsl_es300) {
    const bool is_es = context_->isOpenGLES();
    const char* vert_src =
        is_es ? shader_cxx::kFullscreenTriangleVertGlslEs300 : shader_cxx::kFullscreenTriangleVertGlsl330Core;
    std::string adapted_frag;
    const char* frag_ptr = nullptr;
    if (is_es) {
      adapted_frag.assign(glsl_es300);
      frag_ptr = adapted_frag.c_str();
    } else {
      adapted_frag = shader_cxx::adapt_glsl_es300_for_desktop_core(glsl_es300);
      frag_ptr = adapted_frag.c_str();
    }

    auto prog = std::make_unique<QOpenGLShaderProgram>();
    if (!prog->addShaderFromSourceCode(QOpenGLShader::Vertex, vert_src)) return nullptr;
    if (!prog->addShaderFromSourceCode(QOpenGLShader::Fragment, frag_ptr)) return nullptr;
    if (!prog->link()) return nullptr;
    return prog;
  }

  static void bind_uniforms(QOpenGLShaderProgram& prog, uint32_t w, uint32_t h, float time_s, float scale,
                            const shader_cxx::ShaderUniformsView* uniforms) noexcept {
    if (const int loc = prog.uniformLocation("iResolution"); loc >= 0) {
      prog.setUniformValue(loc, static_cast<GLfloat>(w), static_cast<GLfloat>(h));
    }
    if (const int loc = prog.uniformLocation("iTime"); loc >= 0) {
      prog.setUniformValue(loc, static_cast<GLfloat>(shader_cxx::sanitize_f32(time_s)));
    }
    if (const int loc = prog.uniformLocation("iScale"); loc >= 0) {
      prog.setUniformValue(loc, static_cast<GLfloat>(shader_cxx::sanitize_scale(scale)));
    }
    if (uniforms == nullptr) return;

    std::array<char, shader_cxx::kMaxUniformNameBytes + 1u> name_buf{};
    for (const shader_cxx::ShaderUniformRef& u : *uniforms) {
      if (u.name.empty() || u.name.size() > shader_cxx::kMaxUniformNameBytes) continue;
      std::memcpy(name_buf.data(), u.name.data(), u.name.size());
      name_buf[u.name.size()] = '\0';
      const int loc = prog.uniformLocation(name_buf.data());
      if (loc < 0) continue;
      switch (u.value.type) {
        case shader_cxx::UniformType::Float:
          prog.setUniformValue(loc, static_cast<GLfloat>(u.value.f[0]));
          break;
        case shader_cxx::UniformType::Vec2:
          prog.setUniformValue(loc, static_cast<GLfloat>(u.value.f[0]), static_cast<GLfloat>(u.value.f[1]));
          break;
        case shader_cxx::UniformType::Vec3:
          prog.setUniformValue(loc, static_cast<GLfloat>(u.value.f[0]), static_cast<GLfloat>(u.value.f[1]),
                               static_cast<GLfloat>(u.value.f[2]));
          break;
        case shader_cxx::UniformType::Vec4:
          prog.setUniformValue(loc, static_cast<GLfloat>(u.value.f[0]), static_cast<GLfloat>(u.value.f[1]),
                               static_cast<GLfloat>(u.value.f[2]), static_cast<GLfloat>(u.value.f[3]));
          break;
        case shader_cxx::UniformType::Color: {
          const auto rgba = u.value.color.to_f32();
          prog.setUniformValue(loc, static_cast<GLfloat>(rgba[0]), static_cast<GLfloat>(rgba[1]),
                               static_cast<GLfloat>(rgba[2]), static_cast<GLfloat>(rgba[3]));
          break;
        }
        case shader_cxx::UniformType::Int:
          prog.setUniformValue(loc, static_cast<GLint>(u.value.i));
          break;
      }
    }
  }

  std::unique_ptr<QOffscreenSurface> surface_{};
  std::unique_ptr<QOpenGLContext> context_{};
  std::unique_ptr<QOpenGLVertexArrayObject> vao_{};
  std::unique_ptr<QOpenGLFramebufferObject> fbo_{};
  std::vector<uint8_t> readback_{};
  bool init_failed_ = false;
  shader_cxx::ShaderProgramCache<std::unique_ptr<QOpenGLShaderProgram>, QtGlProgramDeleter> programs_;
};

#endif  // defined(QT_OPENGL_LIB)

}  // namespace nv::shader_qt
