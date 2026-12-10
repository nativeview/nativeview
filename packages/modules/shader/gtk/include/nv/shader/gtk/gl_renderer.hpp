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

struct GtkGlProgramDeleter {
  void operator()(GLuint& prog) const noexcept {
    if (prog != 0u) {
      glDeleteProgram(prog);
      prog = 0u;
    }
  }
};

/// Offscreen GTK4 `GdkGLContext` + `libepoxy` custom GLSL ES 3.00 renderer outputting
/// premultiplied `CAIRO_FORMAT_ARGB32` surfaces.
class GtkGlShaderRenderer {
 public:
  explicit GtkGlShaderRenderer(size_t max_programs = shader_cxx::kDefaultShaderProgramCacheMaxEntries) noexcept
      : programs_(max_programs) {}

  ~GtkGlShaderRenderer() noexcept { reset(); }

  GtkGlShaderRenderer(const GtkGlShaderRenderer&) = delete;
  GtkGlShaderRenderer& operator=(const GtkGlShaderRenderer&) = delete;

  [[nodiscard]] cairo_surface_t* render_surface(uint64_t source_hash, std::string_view glsl_es300, uint32_t w,
                                                uint32_t h, float time_s, float scale,
                                                const shader_cxx::ShaderUniformsView* uniforms) noexcept {
    if (source_hash == 0u || glsl_es300.empty() || w == 0u || h == 0u) return nullptr;
    if (!ensure_context()) return nullptr;

    GdkGLContext* prev_ctx = gdk_gl_context_get_current();
    struct ContextRestoreGuard {
      GdkGLContext* prev;
      ~ContextRestoreGuard() noexcept {
        if (prev != nullptr) {
          gdk_gl_context_make_current(prev);
        } else {
          gdk_gl_context_clear_current();
        }
      }
    };

    gdk_gl_context_make_current(gl_ctx_);
    ContextRestoreGuard restore{prev_ctx};

    GLuint* prog_slot = nullptr;
    const auto state = programs_.lookup(source_hash, &prog_slot);
    if (state == shader_cxx::ProgramCacheLookup::Failed) return nullptr;

    GLuint prog = 0u;
    if (state == shader_cxx::ProgramCacheLookup::Hit && prog_slot != nullptr && *prog_slot != 0u) {
      prog = *prog_slot;
    } else {
      const GLuint compiled = compile_program(glsl_es300);
      if (compiled == 0u) {
        programs_.insert_failed(source_hash);
        return nullptr;
      }
      GLuint* inserted = programs_.insert_compiled(source_hash, compiled);
      if (inserted == nullptr || *inserted == 0u) return nullptr;
      prog = *inserted;
    }

    if (!ensure_fbo(w, h)) return nullptr;

    glBindFramebuffer(GL_FRAMEBUFFER, fbo_);
    glViewport(0, 0, static_cast<GLsizei>(w), static_cast<GLsizei>(h));
    glDisable(GL_DEPTH_TEST);
    glDisable(GL_CULL_FACE);
    glDisable(GL_BLEND);
    glClearColor(0.0f, 0.0f, 0.0f, 0.0f);
    glClear(GL_COLOR_BUFFER_BIT);

    glUseProgram(prog);
    bind_uniforms(prog, w, h, time_s, scale, uniforms);
    if (vao_ != 0u) glBindVertexArray(vao_);
    glDrawArrays(GL_TRIANGLES, 0, 3);
    if (vao_ != 0u) glBindVertexArray(0u);
    glUseProgram(0u);

    const size_t readback_bytes = static_cast<size_t>(w) * static_cast<size_t>(h) * 4u;
    try {
      readback_.resize(readback_bytes);
    } catch (...) {
      glBindFramebuffer(GL_FRAMEBUFFER, 0u);
      return nullptr;
    }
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
    shader_cxx::premultiply_flip_rgba_to_argb32_strided(readback_.data(), w, h, dst, static_cast<size_t>(stride));
    cairo_surface_mark_dirty(surface);
    return surface;
  }

  void trim_programs() noexcept {
    if (gl_ctx_ != nullptr) {
      GdkGLContext* prev = gdk_gl_context_get_current();
      gdk_gl_context_make_current(gl_ctx_);
      programs_.clear();
      if (prev != nullptr) {
        gdk_gl_context_make_current(prev);
      } else {
        gdk_gl_context_clear_current();
      }
    } else {
      programs_.clear();
    }
  }

  void reset() noexcept {
    if (gl_ctx_ != nullptr) {
      GdkGLContext* prev = gdk_gl_context_get_current();
      gdk_gl_context_make_current(gl_ctx_);
      programs_.clear();
      release_fbo();
      if (vao_ != 0u) {
        glDeleteVertexArrays(1, &vao_);
        vao_ = 0u;
      }
      if (prev != nullptr && prev != gl_ctx_) {
        gdk_gl_context_make_current(prev);
      } else {
        gdk_gl_context_clear_current();
      }
      g_object_unref(gl_ctx_);
      gl_ctx_ = nullptr;
    } else {
      programs_.clear();
      fbo_ = 0u;
      color_tex_ = 0u;
      vao_ = 0u;
    }
    readback_.clear();
    readback_.shrink_to_fit();
    init_failed_ = false;
  }

  [[nodiscard]] size_t cached_program_count() const noexcept { return programs_.size(); }

 private:
  [[nodiscard]] bool ensure_context() noexcept {
    if (gl_ctx_ != nullptr) return true;
    if (init_failed_) return false;
    GdkDisplay* display = gdk_display_get_default();
    if (display == nullptr) return false;

    GError* err = nullptr;
    GdkGLContext* ctx = gdk_display_create_gl_context(display, &err);
    if (err != nullptr) {
      g_error_free(err);
      err = nullptr;
    }
    if (ctx == nullptr) {
      init_failed_ = true;
      return false;
    }
    gdk_gl_context_set_required_version(ctx, 3, 0);
    if (!gdk_gl_context_realize(ctx, &err)) {
      if (err != nullptr) g_error_free(err);
      g_object_unref(ctx);
      init_failed_ = true;
      return false;
    }

    GdkGLContext* prev = gdk_gl_context_get_current();
    gdk_gl_context_make_current(ctx);
    glGenVertexArrays(1, &vao_);
    if (prev != nullptr) {
      gdk_gl_context_make_current(prev);
    } else {
      gdk_gl_context_clear_current();
    }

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

  [[nodiscard]] GLuint compile_program(std::string_view glsl_es300) noexcept {
    const bool is_es = gdk_gl_context_get_use_es(gl_ctx_) != FALSE;
    const char* vert_src =
        is_es ? shader_cxx::kFullscreenTriangleVertGlslEs300 : shader_cxx::kFullscreenTriangleVertGlsl330Core;
    std::string frag_buf;
    try {
      frag_buf = is_es ? std::string(glsl_es300) : shader_cxx::adapt_glsl_es300_for_desktop_core(glsl_es300);
    } catch (...) {
      return 0u;
    }

    const GLuint vs = compile_stage(GL_VERTEX_SHADER, vert_src, static_cast<GLint>(std::strlen(vert_src)));
    if (vs == 0u) return 0u;
    const GLuint fs = compile_stage(GL_FRAGMENT_SHADER, frag_buf.data(), static_cast<GLint>(frag_buf.size()));
    if (fs == 0u) {
      glDeleteShader(vs);
      return 0u;
    }
    const GLuint prog = glCreateProgram();
    if (prog == 0u) {
      glDeleteShader(vs);
      glDeleteShader(fs);
      return 0u;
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
      return 0u;
    }
    return prog;
  }

  static void bind_uniforms(GLuint prog, uint32_t w, uint32_t h, float time_s, float scale,
                            const shader_cxx::ShaderUniformsView* uniforms) noexcept {
    if (const GLint loc = glGetUniformLocation(prog, "iResolution"); loc >= 0) {
      glUniform2f(loc, static_cast<GLfloat>(w), static_cast<GLfloat>(h));
    }
    if (const GLint loc = glGetUniformLocation(prog, "iTime"); loc >= 0) {
      glUniform1f(loc, static_cast<GLfloat>(shader_cxx::sanitize_f32(time_s)));
    }
    if (const GLint loc = glGetUniformLocation(prog, "iScale"); loc >= 0) {
      glUniform1f(loc, static_cast<GLfloat>(shader_cxx::sanitize_scale(scale)));
    }
    if (uniforms == nullptr) return;

    std::array<char, shader_cxx::kMaxUniformNameBytes + 1u> name_buf{};
    for (const shader_cxx::ShaderUniformRef& u : *uniforms) {
      if (u.name.empty() || u.name.size() > shader_cxx::kMaxUniformNameBytes) continue;
      std::memcpy(name_buf.data(), u.name.data(), u.name.size());
      name_buf[u.name.size()] = '\0';
      const GLint loc = glGetUniformLocation(prog, name_buf.data());
      if (loc < 0) continue;
      switch (u.value.type) {
        case shader_cxx::UniformType::Float:
          glUniform1f(loc, static_cast<GLfloat>(u.value.f[0]));
          break;
        case shader_cxx::UniformType::Vec2:
          glUniform2f(loc, static_cast<GLfloat>(u.value.f[0]), static_cast<GLfloat>(u.value.f[1]));
          break;
        case shader_cxx::UniformType::Vec3:
          glUniform3f(loc, static_cast<GLfloat>(u.value.f[0]), static_cast<GLfloat>(u.value.f[1]),
                      static_cast<GLfloat>(u.value.f[2]));
          break;
        case shader_cxx::UniformType::Vec4:
          glUniform4f(loc, static_cast<GLfloat>(u.value.f[0]), static_cast<GLfloat>(u.value.f[1]),
                      static_cast<GLfloat>(u.value.f[2]), static_cast<GLfloat>(u.value.f[3]));
          break;
        case shader_cxx::UniformType::Color: {
          const auto rgba = u.value.color.to_f32();
          glUniform4f(loc, static_cast<GLfloat>(rgba[0]), static_cast<GLfloat>(rgba[1]),
                      static_cast<GLfloat>(rgba[2]), static_cast<GLfloat>(rgba[3]));
          break;
        }
        case shader_cxx::UniformType::Int:
          glUniform1i(loc, static_cast<GLint>(u.value.i));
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
  shader_cxx::ShaderProgramCache<GLuint, GtkGlProgramDeleter> programs_;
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
  void reset() noexcept {}
  [[nodiscard]] size_t cached_program_count() const noexcept { return 0u; }
};

#endif  // defined(NV_GTK_HAS_EPOXY) && GTK_CHECK_VERSION(4, 6, 0)

}  // namespace nv::shader_gtk
