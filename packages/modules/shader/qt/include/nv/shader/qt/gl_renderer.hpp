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

struct ActiveQtGlUniform {
  host::Key64 name_hash{};
  std::string name{};
  GLint location = -1;
  GLenum gl_type = 0u;
  bool is_builtin = false;
};

struct CompiledQtGlProgram {
  std::unique_ptr<QOpenGLShaderProgram> program{};
  GLint loc_resolution = -1;
  GLint loc_time = -1;
  GLint loc_scale = -1;
  std::vector<ActiveQtGlUniform> active_uniforms{};
};

struct QtGlProgramDeleter {
  void operator()(CompiledQtGlProgram& prog) const noexcept {
    prog.program.reset();
    prog.active_uniforms.clear();
  }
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

    if (!context_->makeCurrent(surface_.get())) {
      if (prev_ctx != nullptr && prev_surf != nullptr) prev_ctx->makeCurrent(prev_surf);
      return {};
    }
    ContextRestoreGuard restore{context_.get(), prev_ctx, prev_surf};

    CompiledQtGlProgram* slot = nullptr;
    const auto state = programs_.lookup(source_hash, &slot);
    if (state == shader_cxx::ProgramCacheLookup::Failed) return {};

    CompiledQtGlProgram* compiled = nullptr;
    if (state == shader_cxx::ProgramCacheLookup::Hit && slot != nullptr && slot->program != nullptr) {
      compiled = slot;
    } else {
      auto built = compile_program(glsl_es300);
      if (!built) {
        programs_.insert_failed(source_hash);
        return {};
      }
      auto* inserted = programs_.insert_compiled(source_hash, std::move(*built));
      if (inserted == nullptr || inserted->program == nullptr) return {};
      compiled = inserted;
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

    if (!compiled->program->bind()) {
      fbo_->release();
      return {};
    }

    bind_uniforms(*compiled, *gl, w, h, time_s, scale, uniforms);
    if (vao_ != nullptr && vao_->isCreated()) vao_->bind();
    gl->glDrawArrays(GL_TRIANGLES, 0, 3);
    if (vao_ != nullptr && vao_->isCreated()) vao_->release();
    compiled->program->release();

    const size_t readback_bytes = static_cast<size_t>(w) * static_cast<size_t>(h) * 4u;
    readback_.resize(readback_bytes);
    gl->glPixelStorei(GL_PACK_ALIGNMENT, 1);
    gl->glReadPixels(0, 0, static_cast<GLsizei>(w), static_cast<GLsizei>(h), GL_RGBA, GL_UNSIGNED_BYTE,
                     readback_.data());
    fbo_->release();

    QImage img(static_cast<int>(w), static_cast<int>(h), QImage::Format_RGBA8888_Premultiplied);
    if (img.isNull() || img.bits() == nullptr || img.bytesPerLine() <= 0) return {};
    shader_cxx::flip_premultiplied_rgba_to_rgba_strided(readback_.data(), w, h, img.bits(),
                                                        static_cast<size_t>(img.bytesPerLine()));
    return img;
  }

  void trim_programs() noexcept {
    if (QGuiApplication::instance() != nullptr && context_ != nullptr && surface_ != nullptr && surface_->isValid()) {
      QOpenGLContext* prev_ctx = QOpenGLContext::currentContext();
      QSurface* prev_surf = prev_ctx != nullptr ? prev_ctx->surface() : nullptr;
      if (context_->makeCurrent(surface_.get())) {
        ContextRestoreGuard restore{context_.get(), prev_ctx, prev_surf};
        programs_.clear();
        return;
      }
      if (prev_ctx != nullptr && prev_surf != nullptr) prev_ctx->makeCurrent(prev_surf);
    }
    programs_.clear();
  }

  void release_offscreen() noexcept {
    if (QGuiApplication::instance() != nullptr && context_ != nullptr && surface_ != nullptr && surface_->isValid()) {
      QOpenGLContext* prev_ctx = QOpenGLContext::currentContext();
      QSurface* prev_surf = prev_ctx != nullptr ? prev_ctx->surface() : nullptr;
      if (context_->makeCurrent(surface_.get())) {
        ContextRestoreGuard restore{context_.get(), prev_ctx, prev_surf};
        fbo_.reset();
      } else {
        if (prev_ctx != nullptr && prev_surf != nullptr) prev_ctx->makeCurrent(prev_surf);
        fbo_.reset();
      }
    } else {
      fbo_.reset();
    }
    readback_.clear();
    readback_.shrink_to_fit();
  }

  void reset() noexcept {
    if (QGuiApplication::instance() != nullptr && context_ != nullptr && surface_ != nullptr && surface_->isValid()) {
      QOpenGLContext* prev_ctx = QOpenGLContext::currentContext();
      QSurface* prev_surf = prev_ctx != nullptr ? prev_ctx->surface() : nullptr;
      if (context_->makeCurrent(surface_.get())) {
        ContextRestoreGuard restore{context_.get(), prev_ctx, prev_surf};
        programs_.clear();
        fbo_.reset();
        if (vao_ != nullptr && vao_->isCreated()) vao_->destroy();
        vao_.reset();
      } else {
        if (prev_ctx != nullptr && prev_surf != nullptr) prev_ctx->makeCurrent(prev_surf);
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
  struct ContextRestoreGuard {
    QOpenGLContext* own = nullptr;
    QOpenGLContext* prev = nullptr;
    QSurface* surf = nullptr;
    ~ContextRestoreGuard() noexcept {
      if (prev != nullptr && prev != own && surf != nullptr) {
        prev->makeCurrent(surf);
      } else if (own != nullptr) {
        own->doneCurrent();
      }
    }
  };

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
    const QSurfaceFormat actual = ctx->format();
    const bool version_ok =
        ctx->isOpenGLES()
            ? (actual.majorVersion() >= 3)
            : (actual.majorVersion() > 3 || (actual.majorVersion() == 3 && actual.minorVersion() >= 3));
    if (!version_ok) {
      init_failed_ = true;
      return false;
    }

    auto surf = std::make_unique<QOffscreenSurface>();
    surf->setFormat(actual);
    surf->create();
    if (!surf->isValid()) {
      init_failed_ = true;
      return false;
    }

    QOpenGLContext* prev_ctx = QOpenGLContext::currentContext();
    QSurface* prev_surf = prev_ctx != nullptr ? prev_ctx->surface() : nullptr;
    if (!ctx->makeCurrent(surf.get())) {
      if (prev_ctx != nullptr && prev_surf != nullptr) prev_ctx->makeCurrent(prev_surf);
      init_failed_ = true;
      return false;
    }
    auto vao = std::make_unique<QOpenGLVertexArrayObject>();
    {
      ContextRestoreGuard restore{ctx.get(), prev_ctx, prev_surf};
      vao->create();
    }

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
#ifdef GL_RGBA8
    fmt.setInternalTextureFormat(GL_RGBA8);
#else
    fmt.setInternalTextureFormat(GL_RGBA);
#endif
    auto created = std::make_unique<QOpenGLFramebufferObject>(static_cast<int>(w), static_cast<int>(h), fmt);
    if (!created->isValid()) return false;
    fbo_ = std::move(created);
    return true;
  }

  [[nodiscard]] std::optional<CompiledQtGlProgram> compile_program(std::string_view glsl_es300) {
    const bool is_es = context_->isOpenGLES();
    const char* vert_src =
        is_es ? shader_cxx::kFullscreenTriangleVertGlslEs300 : shader_cxx::kFullscreenTriangleVertGlsl330Core;
    std::string adapted_frag;
    if (is_es) {
      adapted_frag.assign(glsl_es300);
    } else {
      adapted_frag = shader_cxx::adapt_glsl_es300_for_desktop_core(glsl_es300);
    }

    auto prog = std::make_unique<QOpenGLShaderProgram>();
    if (!prog->addShaderFromSourceCode(QOpenGLShader::Vertex, vert_src)) return std::nullopt;
    if (!prog->addShaderFromSourceCode(QOpenGLShader::Fragment, adapted_frag.c_str())) return std::nullopt;
    if (!prog->link()) return std::nullopt;

    CompiledQtGlProgram out{};
    out.loc_resolution = prog->uniformLocation("iResolution");
    out.loc_time = prog->uniformLocation("iTime");
    out.loc_scale = prog->uniformLocation("iScale");

    if (QOpenGLFunctions* gl = context_->functions(); gl != nullptr) {
      const GLuint pid = prog->programId();
      GLint active_count = 0;
      GLint max_name_len = 0;
      gl->glGetProgramiv(pid, GL_ACTIVE_UNIFORMS, &active_count);
      gl->glGetProgramiv(pid, GL_ACTIVE_UNIFORM_MAX_LENGTH, &max_name_len);
      if (active_count > 0 && max_name_len > 0) {
        std::vector<GLchar> name_buf(static_cast<size_t>(max_name_len) + 1u, '\0');
        out.active_uniforms.reserve(static_cast<size_t>(active_count));
        for (GLint i = 0; i < active_count; ++i) {
          GLsizei len = 0;
          GLint size = 0;
          GLenum type = 0u;
          gl->glGetActiveUniform(pid, static_cast<GLuint>(i), static_cast<GLsizei>(name_buf.size()), &len, &size,
                                 &type, name_buf.data());
          if (len <= 0) continue;
          name_buf[static_cast<size_t>(len)] = '\0';
          const std::string_view uname(name_buf.data(), static_cast<size_t>(len));
          const GLint loc = prog->uniformLocation(name_buf.data());
          if (loc < 0) continue;
          out.active_uniforms.push_back(ActiveQtGlUniform{
              .name_hash = shader_cxx::uniform_name_hash(uname),
              .name = std::string(uname),
              .location = loc,
              .gl_type = type,
              .is_builtin = shader_cxx::is_builtin_shader_uniform(uname),
          });
        }
      }
    }

    out.program = std::move(prog);
    return out;
  }

  static void zero_uniform(QOpenGLShaderProgram& prog, QOpenGLFunctions& gl, const ActiveQtGlUniform& u) noexcept {
    if (u.location < 0) return;
    switch (u.gl_type) {
      case GL_FLOAT:
        gl.glUniform1f(u.location, 0.0f);
        break;
      case GL_FLOAT_VEC2:
        gl.glUniform2f(u.location, 0.0f, 0.0f);
        break;
      case GL_FLOAT_VEC3:
        gl.glUniform3f(u.location, 0.0f, 0.0f, 0.0f);
        break;
      case GL_FLOAT_VEC4:
        gl.glUniform4f(u.location, 0.0f, 0.0f, 0.0f, 0.0f);
        break;
      case GL_INT:
      case GL_BOOL:
        gl.glUniform1i(u.location, 0);
        break;
      case GL_INT_VEC2:
      case GL_BOOL_VEC2:
        gl.glUniform2i(u.location, 0, 0);
        break;
      case GL_INT_VEC3:
      case GL_BOOL_VEC3:
        gl.glUniform3i(u.location, 0, 0, 0);
        break;
      case GL_INT_VEC4:
      case GL_BOOL_VEC4:
        gl.glUniform4i(u.location, 0, 0, 0, 0);
        break;
#ifdef GL_UNSIGNED_INT
      case GL_UNSIGNED_INT:
        prog.setUniformValue(u.location, GLuint{0u});
        break;
#endif
      case GL_FLOAT_MAT2: {
        static constexpr GLfloat kZero[4] = {};
        gl.glUniformMatrix2fv(u.location, 1, GL_FALSE, kZero);
        break;
      }
      case GL_FLOAT_MAT3: {
        static constexpr GLfloat kZero[9] = {};
        gl.glUniformMatrix3fv(u.location, 1, GL_FALSE, kZero);
        break;
      }
      case GL_FLOAT_MAT4: {
        static constexpr GLfloat kZero[16] = {};
        gl.glUniformMatrix4fv(u.location, 1, GL_FALSE, kZero);
        break;
      }
      default:
        break;
    }
  }

  static void bind_uniforms(const CompiledQtGlProgram& compiled, QOpenGLFunctions& gl, uint32_t w, uint32_t h,
                            float time_s, float scale, const shader_cxx::ShaderUniformsView* uniforms) noexcept {
    QOpenGLShaderProgram& prog = *compiled.program;
    if (compiled.loc_resolution >= 0) {
      gl.glUniform2f(compiled.loc_resolution, static_cast<GLfloat>(w), static_cast<GLfloat>(h));
    }
    if (compiled.loc_time >= 0) {
      gl.glUniform1f(compiled.loc_time, static_cast<GLfloat>(shader_cxx::sanitize_f32(time_s)));
    }
    if (compiled.loc_scale >= 0) {
      gl.glUniform1f(compiled.loc_scale, static_cast<GLfloat>(shader_cxx::sanitize_scale(scale)));
    }

    // Zero every non-builtin active uniform first so nodes sharing a program never inherit stale
    // uniform state, then bind matching user uniforms by cached location (ignoring built-ins).
    for (const ActiveQtGlUniform& u : compiled.active_uniforms) {
      if (u.is_builtin) continue;
      zero_uniform(prog, gl, u);
      if (uniforms == nullptr) continue;
      const auto val = uniforms->get_by_hash_and_name(u.name_hash, u.name);
      if (!val) continue;
      switch (val->type) {
        case shader_cxx::UniformType::Float:
          if (u.gl_type == GL_FLOAT) gl.glUniform1f(u.location, static_cast<GLfloat>(val->f[0]));
          break;
        case shader_cxx::UniformType::Vec2:
          if (u.gl_type == GL_FLOAT_VEC2) {
            gl.glUniform2f(u.location, static_cast<GLfloat>(val->f[0]), static_cast<GLfloat>(val->f[1]));
          }
          break;
        case shader_cxx::UniformType::Vec3:
          if (u.gl_type == GL_FLOAT_VEC3) {
            gl.glUniform3f(u.location, static_cast<GLfloat>(val->f[0]), static_cast<GLfloat>(val->f[1]),
                           static_cast<GLfloat>(val->f[2]));
          }
          break;
        case shader_cxx::UniformType::Vec4:
          if (u.gl_type == GL_FLOAT_VEC4) {
            gl.glUniform4f(u.location, static_cast<GLfloat>(val->f[0]), static_cast<GLfloat>(val->f[1]),
                           static_cast<GLfloat>(val->f[2]), static_cast<GLfloat>(val->f[3]));
          }
          break;
        case shader_cxx::UniformType::Color:
          if (u.gl_type == GL_FLOAT_VEC4) {
            const auto rgba = val->color.to_f32();
            gl.glUniform4f(u.location, static_cast<GLfloat>(rgba[0]), static_cast<GLfloat>(rgba[1]),
                           static_cast<GLfloat>(rgba[2]), static_cast<GLfloat>(rgba[3]));
          }
          break;
        case shader_cxx::UniformType::Int:
          if (u.gl_type == GL_INT || u.gl_type == GL_BOOL) {
            gl.glUniform1i(u.location, static_cast<GLint>(val->i));
          }
#ifdef GL_UNSIGNED_INT
          else if (u.gl_type == GL_UNSIGNED_INT) {
            prog.setUniformValue(u.location, static_cast<GLuint>(val->i));
          }
#endif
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
  shader_cxx::ShaderProgramCache<CompiledQtGlProgram, QtGlProgramDeleter> programs_;
};

#endif  // defined(QT_OPENGL_LIB)

}  // namespace nv::shader_qt
