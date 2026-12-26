// GTK4 offscreen OpenGL custom GLSL ES 3.00 renderer (`nv::shader_gtk`).
// Uses `gdk_display_get_default()` -> `gdk_display_create_gl_context()` + `libepoxy` when
// available (`NV_GTK_HAS_EPOXY`), with bounded LRU + negative program caching and clean
// headless fallback to `CUSTOM_FALLBACK` CPU rasterization.
#pragma once

#include <cairo.h>
#include <nv/shader/uniform_packer.hpp>

#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <string>
#include <string_view>
#include <vector>

#if defined(NV_GTK_HAS_EPOXY)
#include <epoxy/gl.h>
#include <gdk/gdk.h>
#include <gtk/gtk.h>
#endif

namespace nv::shader_gtk {

#if defined(NV_GTK_HAS_EPOXY) && GTK_CHECK_VERSION(4, 6, 0)

struct ActiveGtkGlUniform {
  host::Key64 name_hash{};
  std::string name{};
  GLint location = -1;
  GLenum gl_type = 0u;
  bool is_builtin = false;
};

struct CompiledGtkGlProgram {
  GLuint program = 0u;
  GLint loc_resolution = -1;
  GLint loc_time = -1;
  GLint loc_scale = -1;
  std::vector<ActiveGtkGlUniform> active_uniforms{};
};

struct GtkGlProgramDeleter {
  GdkGLContext* const* owner_ctx = nullptr;
  void operator()(CompiledGtkGlProgram& prog) const noexcept {
    if (prog.program != 0u) {
      if (owner_ctx == nullptr || (*owner_ctx != nullptr && gdk_gl_context_get_current() == *owner_ctx)) {
        glDeleteProgram(prog.program);
      }
      prog.program = 0u;
    }
    prog.active_uniforms.clear();
  }
};

/// Offscreen GTK4 `GdkGLContext` + `libepoxy` custom GLSL ES 3.00 renderer outputting
/// premultiplied `CAIRO_FORMAT_ARGB32` surfaces.
class GtkGlShaderRenderer {
 public:
  explicit GtkGlShaderRenderer(size_t max_programs = shader_cxx::kDefaultShaderProgramCacheMaxEntries) noexcept
      : programs_(max_programs, GtkGlProgramDeleter{&gl_ctx_}) {}

  ~GtkGlShaderRenderer() noexcept { reset(); }

  GtkGlShaderRenderer(const GtkGlShaderRenderer&) = delete;
  GtkGlShaderRenderer& operator=(const GtkGlShaderRenderer&) = delete;

  [[nodiscard]] cairo_surface_t* render_surface(uint64_t source_hash, std::string_view glsl_es300, uint32_t w,
                                                uint32_t h, float time_s, float scale,
                                                const shader_cxx::ShaderUniformsView* uniforms) noexcept {
    try {
      if (source_hash == 0u || glsl_es300.empty() || w == 0u || h == 0u) return nullptr;
      if (!ensure_context()) return nullptr;

      GdkGLContext* prev_ctx = gdk_gl_context_get_current();
      gdk_gl_context_make_current(gl_ctx_);
      if (gdk_gl_context_get_current() != gl_ctx_) {
        restore_context(prev_ctx, gl_ctx_);
        return nullptr;
      }
      ContextRestoreGuard restore{prev_ctx, gl_ctx_};

      CompiledGtkGlProgram* prog_slot = nullptr;
      const auto state = programs_.lookup(source_hash, &prog_slot);
      if (state == shader_cxx::ProgramCacheLookup::Failed) return nullptr;

      CompiledGtkGlProgram* compiled = nullptr;
      if (state == shader_cxx::ProgramCacheLookup::Hit && prog_slot != nullptr && prog_slot->program != 0u) {
        compiled = prog_slot;
      } else {
        auto built = compile_program(glsl_es300);
        if (built.program == 0u) {
          programs_.insert_failed(source_hash);
          return nullptr;
        }
        CompiledGtkGlProgram* inserted = programs_.insert_compiled(source_hash, std::move(built));
        if (inserted == nullptr || inserted->program == 0u) return nullptr;
        compiled = inserted;
      }

      if (!ensure_fbo(w, h)) return nullptr;

      glBindFramebuffer(GL_FRAMEBUFFER, fbo_);
      glViewport(0, 0, static_cast<GLsizei>(w), static_cast<GLsizei>(h));
      glDisable(GL_DEPTH_TEST);
      glDisable(GL_CULL_FACE);
      glDisable(GL_BLEND);
      glClearColor(0.0f, 0.0f, 0.0f, 0.0f);
      glClear(GL_COLOR_BUFFER_BIT);

      glUseProgram(compiled->program);
      bind_uniforms(*compiled, w, h, time_s, scale, uniforms);
      if (vao_ != 0u) glBindVertexArray(vao_);
      glDrawArrays(GL_TRIANGLES, 0, 3);
      if (vao_ != 0u) glBindVertexArray(0u);
      glUseProgram(0u);

      const size_t readback_bytes = static_cast<size_t>(w) * static_cast<size_t>(h) * 4u;
      readback_.resize(readback_bytes);
      glPixelStorei(GL_PACK_ALIGNMENT, 1);
      glReadPixels(0, 0, static_cast<GLsizei>(w), static_cast<GLsizei>(h), GL_RGBA, GL_UNSIGNED_BYTE, readback_.data());
      glBindFramebuffer(GL_FRAMEBUFFER, 0u);

      cairo_surface_t* surface =
          cairo_image_surface_create(CAIRO_FORMAT_ARGB32, static_cast<int>(w), static_cast<int>(h));
      if (surface == nullptr || cairo_surface_status(surface) != CAIRO_STATUS_SUCCESS) {
        if (surface != nullptr) cairo_surface_destroy(surface);
        return nullptr;
      }
      cairo_surface_flush(surface);
      unsigned char* dst = cairo_image_surface_get_data(surface);
      const int stride = cairo_image_surface_get_stride(surface);
      if (dst == nullptr || stride <= 0) {
        cairo_surface_destroy(surface);
        return nullptr;
      }
      shader_cxx::flip_premultiplied_rgba_to_argb32_strided(readback_.data(), w, h, dst, static_cast<size_t>(stride));
      cairo_surface_mark_dirty(surface);
      return surface;
    } catch (...) {
      if (gl_ctx_ != nullptr && gdk_gl_context_get_current() == gl_ctx_) {
        glBindFramebuffer(GL_FRAMEBUFFER, 0u);
      }
      return nullptr;
    }
  }

  void trim_programs() noexcept {
    if (gl_ctx_ != nullptr) {
      GdkGLContext* prev = gdk_gl_context_get_current();
      gdk_gl_context_make_current(gl_ctx_);
      if (gdk_gl_context_get_current() == gl_ctx_) {
        programs_.clear();
      }
      restore_context(prev, gl_ctx_);
    } else {
      programs_.clear();
    }
  }

  void release_offscreen() noexcept {
    if (gl_ctx_ != nullptr) {
      GdkGLContext* prev = gdk_gl_context_get_current();
      gdk_gl_context_make_current(gl_ctx_);
      if (gdk_gl_context_get_current() == gl_ctx_) {
        release_fbo();
      }
      restore_context(prev, gl_ctx_);
    } else {
      fbo_ = 0u;
      color_tex_ = 0u;
      fbo_w_ = 0u;
      fbo_h_ = 0u;
    }
    readback_.clear();
    readback_.shrink_to_fit();
  }

  void reset() noexcept {
    if (gl_ctx_ != nullptr) {
      GdkGLContext* prev = gdk_gl_context_get_current();
      gdk_gl_context_make_current(gl_ctx_);
      if (gdk_gl_context_get_current() == gl_ctx_) {
        programs_.clear();
        release_fbo();
        if (vao_ != 0u) {
          glDeleteVertexArrays(1, &vao_);
          vao_ = 0u;
        }
      } else {
        programs_.clear();
        fbo_ = 0u;
        color_tex_ = 0u;
        fbo_w_ = 0u;
        fbo_h_ = 0u;
        vao_ = 0u;
      }
      restore_context(prev, gl_ctx_);
      g_object_unref(gl_ctx_);
      gl_ctx_ = nullptr;
    } else {
      programs_.clear();
      fbo_ = 0u;
      color_tex_ = 0u;
      fbo_w_ = 0u;
      fbo_h_ = 0u;
      vao_ = 0u;
    }
    readback_.clear();
    readback_.shrink_to_fit();
    init_failed_ = false;
  }

  [[nodiscard]] size_t cached_program_count() const noexcept { return programs_.size(); }

 private:
  static void restore_context(GdkGLContext* prev, GdkGLContext* own) noexcept {
    if (prev != nullptr && prev != own) {
      gdk_gl_context_make_current(prev);
    } else {
      gdk_gl_context_clear_current();
    }
  }

  struct ContextRestoreGuard {
    GdkGLContext* prev = nullptr;
    GdkGLContext* own = nullptr;
    ~ContextRestoreGuard() noexcept { restore_context(prev, own); }
  };

  [[nodiscard]] bool ensure_context() noexcept {
    if (gl_ctx_ != nullptr) return true;
    if (init_failed_) return false;
    GdkDisplay* display = gdk_display_get_default();
    if (display == nullptr) return false;

    auto create_and_realize = [&](int req_major, int req_minor) noexcept -> GdkGLContext* {
      GError* err = nullptr;
      GdkGLContext* ctx = gdk_display_create_gl_context(display, &err);
      if (err != nullptr) {
        g_error_free(err);
        err = nullptr;
      }
      if (ctx == nullptr) return nullptr;
      gdk_gl_context_set_required_version(ctx, req_major, req_minor);
      if (!gdk_gl_context_realize(ctx, &err)) {
        if (err != nullptr) g_error_free(err);
        g_object_unref(ctx);
        return nullptr;
      }
      return ctx;
    };

    // Request Desktop GL 3.3 first (needed for `#version 330 core`), falling back to 3.0 (ES 3.0).
    GdkGLContext* ctx = create_and_realize(3, 3);
    if (ctx == nullptr) ctx = create_and_realize(3, 0);
    if (ctx == nullptr) {
      init_failed_ = true;
      return false;
    }

    int gl_major = 0;
    int gl_minor = 0;
    gdk_gl_context_get_version(ctx, &gl_major, &gl_minor);
    const bool is_es = gdk_gl_context_get_use_es(ctx) != FALSE;
    const bool version_ok = is_es ? (gl_major >= 3) : (gl_major > 3 || (gl_major == 3 && gl_minor >= 3));
    if (!version_ok) {
      g_object_unref(ctx);
      init_failed_ = true;
      return false;
    }

    GdkGLContext* prev = gdk_gl_context_get_current();
    gdk_gl_context_make_current(ctx);
    if (gdk_gl_context_get_current() != ctx) {
      restore_context(prev, ctx);
      g_object_unref(ctx);
      init_failed_ = true;
      return false;
    }
    glGenVertexArrays(1, &vao_);
    restore_context(prev, ctx);

    gl_ctx_ = ctx;
    return true;
  }

  void release_fbo() noexcept {
    if (fbo_ != 0u) {
      glDeleteFramebuffers(1, &fbo_);
      fbo_ = 0u;
    }
    if (color_tex_ != 0u) {
      glDeleteTextures(1, &color_tex_);
      color_tex_ = 0u;
    }
    fbo_w_ = 0u;
    fbo_h_ = 0u;
  }

  [[nodiscard]] bool ensure_fbo(uint32_t w, uint32_t h) noexcept {
    if (fbo_ != 0u && color_tex_ != 0u && fbo_w_ == w && fbo_h_ == h) return true;
    release_fbo();

    glGenTextures(1, &color_tex_);
    glBindTexture(GL_TEXTURE_2D, color_tex_);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, static_cast<GLsizei>(w), static_cast<GLsizei>(h), 0, GL_RGBA,
                 GL_UNSIGNED_BYTE, nullptr);
    glBindTexture(GL_TEXTURE_2D, 0u);

    glGenFramebuffers(1, &fbo_);
    glBindFramebuffer(GL_FRAMEBUFFER, fbo_);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, color_tex_, 0);
    const GLenum status = glCheckFramebufferStatus(GL_FRAMEBUFFER);
    glBindFramebuffer(GL_FRAMEBUFFER, 0u);
    if (status != GL_FRAMEBUFFER_COMPLETE) {
      release_fbo();
      return false;
    }
    fbo_w_ = w;
    fbo_h_ = h;
    return true;
  }

  [[nodiscard]] static GLuint compile_stage(GLenum type, const char* src, GLint len) noexcept {
    const GLuint sh = glCreateShader(type);
    if (sh == 0u) return 0u;
    glShaderSource(sh, 1, &src, &len);
    glCompileShader(sh);
    GLint ok = 0;
    glGetShaderiv(sh, GL_COMPILE_STATUS, &ok);
    if (ok == 0) {
      glDeleteShader(sh);
      return 0u;
    }
    return sh;
  }

  [[nodiscard]] CompiledGtkGlProgram compile_program(std::string_view glsl_es300) noexcept {
    const bool is_es = gdk_gl_context_get_use_es(gl_ctx_) != FALSE;
    const char* vert_src =
        is_es ? shader_cxx::kFullscreenTriangleVertGlslEs300 : shader_cxx::kFullscreenTriangleVertGlsl330Core;
    std::string frag_buf;
    try {
      frag_buf = is_es ? std::string(glsl_es300) : shader_cxx::adapt_glsl_es300_for_desktop_core(glsl_es300);
    } catch (...) {
      return {};
    }

    const GLuint vs = compile_stage(GL_VERTEX_SHADER, vert_src, static_cast<GLint>(std::strlen(vert_src)));
    if (vs == 0u) return {};
    const GLuint fs = compile_stage(GL_FRAGMENT_SHADER, frag_buf.data(), static_cast<GLint>(frag_buf.size()));
    if (fs == 0u) {
      glDeleteShader(vs);
      return {};
    }
    const GLuint prog = glCreateProgram();
    if (prog == 0u) {
      glDeleteShader(vs);
      glDeleteShader(fs);
      return {};
    }
    glAttachShader(prog, vs);
    glAttachShader(prog, fs);
    glLinkProgram(prog);
    glDeleteShader(vs);
    glDeleteShader(fs);

    GLint linked = 0;
    glGetProgramiv(prog, GL_LINK_STATUS, &linked);
    if (linked == 0) {
      glDeleteProgram(prog);
      return {};
    }

    CompiledGtkGlProgram out{};
    out.program = prog;
    out.loc_resolution = glGetUniformLocation(prog, "iResolution");
    out.loc_time = glGetUniformLocation(prog, "iTime");
    out.loc_scale = glGetUniformLocation(prog, "iScale");

    try {
      GLint active_count = 0;
      GLint max_name_len = 0;
      glGetProgramiv(prog, GL_ACTIVE_UNIFORMS, &active_count);
      glGetProgramiv(prog, GL_ACTIVE_UNIFORM_MAX_LENGTH, &max_name_len);
      if (active_count > 0 && max_name_len > 0) {
        std::vector<GLchar> name_buf(static_cast<size_t>(max_name_len) + 1u, '\0');
        out.active_uniforms.reserve(static_cast<size_t>(active_count));
        for (GLint i = 0; i < active_count; ++i) {
          GLsizei len = 0;
          GLint size = 0;
          GLenum type = 0u;
          glGetActiveUniform(prog, static_cast<GLuint>(i), static_cast<GLsizei>(name_buf.size()), &len, &size, &type,
                             name_buf.data());
          if (len <= 0) continue;
          name_buf[static_cast<size_t>(len)] = '\0';
          const std::string_view uname(name_buf.data(), static_cast<size_t>(len));
          const GLint loc = glGetUniformLocation(prog, name_buf.data());
          if (loc < 0) continue;
          out.active_uniforms.push_back(ActiveGtkGlUniform{
              .name_hash = shader_cxx::uniform_name_hash(uname),
              .name = std::string(uname),
              .location = loc,
              .gl_type = type,
              .is_builtin = shader_cxx::is_builtin_shader_uniform(uname),
          });
        }
      }
    } catch (...) {
      glDeleteProgram(prog);
      return {};
    }

    return out;
  }

  static void zero_uniform(const ActiveGtkGlUniform& u) noexcept {
    if (u.location < 0) return;
    switch (u.gl_type) {
      case GL_FLOAT:
        glUniform1f(u.location, 0.0f);
        break;
      case GL_FLOAT_VEC2:
        glUniform2f(u.location, 0.0f, 0.0f);
        break;
      case GL_FLOAT_VEC3:
        glUniform3f(u.location, 0.0f, 0.0f, 0.0f);
        break;
      case GL_FLOAT_VEC4:
        glUniform4f(u.location, 0.0f, 0.0f, 0.0f, 0.0f);
        break;
      case GL_INT:
      case GL_BOOL:
        glUniform1i(u.location, 0);
        break;
      case GL_INT_VEC2:
      case GL_BOOL_VEC2:
        glUniform2i(u.location, 0, 0);
        break;
      case GL_INT_VEC3:
      case GL_BOOL_VEC3:
        glUniform3i(u.location, 0, 0, 0);
        break;
      case GL_INT_VEC4:
      case GL_BOOL_VEC4:
        glUniform4i(u.location, 0, 0, 0, 0);
        break;
      case GL_UNSIGNED_INT:
        glUniform1ui(u.location, 0u);
        break;
      case GL_UNSIGNED_INT_VEC2:
        glUniform2ui(u.location, 0u, 0u);
        break;
      case GL_UNSIGNED_INT_VEC3:
        glUniform3ui(u.location, 0u, 0u, 0u);
        break;
      case GL_UNSIGNED_INT_VEC4:
        glUniform4ui(u.location, 0u, 0u, 0u, 0u);
        break;
      case GL_FLOAT_MAT2: {
        static constexpr GLfloat kZero[4] = {};
        glUniformMatrix2fv(u.location, 1, GL_FALSE, kZero);
        break;
      }
      case GL_FLOAT_MAT3: {
        static constexpr GLfloat kZero[9] = {};
        glUniformMatrix3fv(u.location, 1, GL_FALSE, kZero);
        break;
      }
      case GL_FLOAT_MAT4: {
        static constexpr GLfloat kZero[16] = {};
        glUniformMatrix4fv(u.location, 1, GL_FALSE, kZero);
        break;
      }
      default:
        break;
    }
  }

  static void bind_uniforms(const CompiledGtkGlProgram& compiled, uint32_t w, uint32_t h, float time_s, float scale,
                            const shader_cxx::ShaderUniformsView* uniforms) noexcept {
    if (compiled.loc_resolution >= 0) {
      glUniform2f(compiled.loc_resolution, static_cast<GLfloat>(w), static_cast<GLfloat>(h));
    }
    if (compiled.loc_time >= 0) {
      glUniform1f(compiled.loc_time, static_cast<GLfloat>(shader_cxx::sanitize_f32(time_s)));
    }
    if (compiled.loc_scale >= 0) {
      glUniform1f(compiled.loc_scale, static_cast<GLfloat>(shader_cxx::sanitize_scale(scale)));
    }

    for (const ActiveGtkGlUniform& u : compiled.active_uniforms) {
      if (u.is_builtin) continue;
      zero_uniform(u);
      if (uniforms == nullptr) continue;
      const auto val = uniforms->get_by_hash_and_name(u.name_hash, u.name);
      if (!val) continue;
      switch (val->type) {
        case shader_cxx::UniformType::Float:
          if (u.gl_type == GL_FLOAT) glUniform1f(u.location, static_cast<GLfloat>(val->f[0]));
          break;
        case shader_cxx::UniformType::Vec2:
          if (u.gl_type == GL_FLOAT_VEC2) {
            glUniform2f(u.location, static_cast<GLfloat>(val->f[0]), static_cast<GLfloat>(val->f[1]));
          }
          break;
        case shader_cxx::UniformType::Vec3:
          if (u.gl_type == GL_FLOAT_VEC3) {
            glUniform3f(u.location, static_cast<GLfloat>(val->f[0]), static_cast<GLfloat>(val->f[1]),
                        static_cast<GLfloat>(val->f[2]));
          }
          break;
        case shader_cxx::UniformType::Vec4:
          if (u.gl_type == GL_FLOAT_VEC4) {
            glUniform4f(u.location, static_cast<GLfloat>(val->f[0]), static_cast<GLfloat>(val->f[1]),
                        static_cast<GLfloat>(val->f[2]), static_cast<GLfloat>(val->f[3]));
          }
          break;
        case shader_cxx::UniformType::Color:
          if (u.gl_type == GL_FLOAT_VEC4) {
            const auto rgba = val->color.to_f32();
            glUniform4f(u.location, static_cast<GLfloat>(rgba[0]), static_cast<GLfloat>(rgba[1]),
                        static_cast<GLfloat>(rgba[2]), static_cast<GLfloat>(rgba[3]));
          }
          break;
        case shader_cxx::UniformType::Int:
          if (u.gl_type == GL_INT || u.gl_type == GL_BOOL) {
            glUniform1i(u.location, static_cast<GLint>(val->i));
          } else if (u.gl_type == GL_UNSIGNED_INT) {
            glUniform1ui(u.location, static_cast<GLuint>(val->i));
          }
          break;
      }
    }
  }

  GdkGLContext* gl_ctx_ = nullptr;
  GLuint vao_ = 0u;
  GLuint fbo_ = 0u;
  GLuint color_tex_ = 0u;
  uint32_t fbo_w_ = 0u;
  uint32_t fbo_h_ = 0u;
  bool init_failed_ = false;
  std::vector<uint8_t> readback_{};
  shader_cxx::ShaderProgramCache<CompiledGtkGlProgram, GtkGlProgramDeleter> programs_;
};

#else

/// Stub GL renderer when `libepoxy` or GTK 4.6+ is unavailable at build time.
class GtkGlShaderRenderer {
 public:
  [[nodiscard]] cairo_surface_t* render_surface(uint64_t, std::string_view, uint32_t, uint32_t, float, float,
                                                const shader_cxx::ShaderUniformsView*) noexcept {
    return nullptr;
  }
  void trim_programs() noexcept {}
  void release_offscreen() noexcept {}
  void reset() noexcept {}
  [[nodiscard]] size_t cached_program_count() const noexcept { return 0u; }
};

#endif  // defined(NV_GTK_HAS_EPOXY) && GTK_CHECK_VERSION(4, 6, 0)

}  // namespace nv::shader_gtk
