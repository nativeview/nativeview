// Paint and packing cases, sharing the wire fixtures in core.cpp.
void test_row_and_surface_cache() {
  // Default `RowRef` reads generated `NV_TABLE_SHADER_DEFAULTS`.
  const nv::host::RowRef def_ref(nullptr, 0u, &NV_TABLE_SHADER_DESC);
  const ShaderRow def_row = ShaderRow::from_row_ref(def_ref);
  CHECK(def_row.preset == ShaderPreset::MeshGradient);
  CHECK(def_row.source_id == 0u);
  CHECK(def_row.uniforms_id == 0u);
  CHECK(def_row.time_s == 0.0f);
  CHECK(def_row.flags.clip_to_bounds());
  CHECK(!def_row.flags.animate());
  CHECK(!def_row.flags.paused());
  CHECK(!def_row.flags.is_running());

  // Quantization & raster bounds edge cases.
  CHECK(quantize_time_s(0.0f) == 0);
  CHECK(quantize_time_s(-0.0f) == 0);
  CHECK(quantize_time_s(std::numeric_limits<float>::quiet_NaN()) == 0);
  CHECK(quantize_time_s(1.25f) == 75);
  CHECK(dequantize_time_s(75) == 1.25f);
  using U32Pair = std::pair<uint32_t, uint32_t>;
  CHECK(resolve_raster_dimensions(0.0f, 100.0f) == U32Pair(0u, 0u));
  CHECK(resolve_raster_dimensions(std::numeric_limits<float>::infinity(), 100.0f) == U32Pair(0u, 0u));
  const auto capped = resolve_raster_dimensions(10000.0f, 5000.0f, 2.0f);
  CHECK(capped.first == kMaxShaderRasterDim && capped.second == kMaxShaderRasterDim / 2u);

  // Bounded LRU cache eviction & `trim_memory(NvMemoryPressureLevel)`.
  size_t destroyed = 0u;
  auto deleter = [&](int& handle) noexcept {
    if (handle != 0) {
      ++destroyed;
      handle = 0;
    }
  };
  ShaderSurfaceCache<int, decltype(deleter)> cache(4u, 8192u, deleter);
  const ShaderSurfaceKey k1{1u, 11u, 0, 16u, 16u};
  const ShaderSurfaceKey k2{2u, 22u, 1, 16u, 16u};
  const ShaderSurfaceKey k3{3u, 33u, 2, 16u, 16u};
  const ShaderSurfaceKey k4{4u, 44u, 3, 16u, 16u};

  CHECK(cache.insert(k1, 101, 2048u) != nullptr);
  CHECK(cache.insert(k2, 102, 2048u) != nullptr);
  CHECK(cache.insert(k3, 103, 2048u) != nullptr);
  CHECK(cache.insert(k4, 104, 2048u) != nullptr);
  CHECK(cache.size() == 4u && cache.total_bytes() == 8192u);

  // Touch k1 so k2 becomes LRU, then insert k5 (cost 2048) -> evicts k2.
  CHECK(cache.find(k1) != nullptr && *cache.find(k1) == 101);
  const ShaderSurfaceKey k5{5u, 55u, 4, 16u, 16u};
  CHECK(cache.insert(k5, 105, 2048u) != nullptr);
  CHECK(cache.find(k2) == nullptr);
  CHECK(cache.find(k1) != nullptr);
  CHECK(destroyed == 1u);

  // Moderate pressure trims to 50% (<= 2 entries / <= 4096 bytes).
  cache.trim_memory(NV_MEMORY_PRESSURE_MODERATE);
  CHECK(cache.size() <= 2u && cache.total_bytes() <= 4096u);

  // Background / Critical clears completely.
  cache.trim_memory(NV_MEMORY_PRESSURE_BACKGROUND);
  CHECK(cache.empty() && cache.total_bytes() == 0u);
  CHECK(destroyed == 5u);
}

void test_paint_state_lifecycle_and_clock() {
  nv::shader_test::ShaderSceneFixture fx;
  const auto uniforms_v1 = make_single_float_uniform("uSpeed", std::bit_cast<uint32_t>(1.0f));
  const auto uniforms_v2 = make_single_float_uniform("uSpeed", std::bit_cast<uint32_t>(3.5f));
  const auto source_v1 = make_source_bytes(kLangBitSksl, {"half4 main(float2 p) { return half4(1.0); }", "", "", "", ""});
  fx.set_resource(10u, kUniformsKind, uniforms_v1);
  fx.set_resource(20u, kSourceKind, source_v1);

  const uint32_t nid = fx.add_shader_node({
      .preset = ShaderPreset::MeshGradient,
      .source_id = 20u,
      .uniforms_id = 10u,
      .time_s = 1.0f,
      .flags = kShaderFlagClipToBounds | kShaderFlagAnimate,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });

  ShaderPaintState state;
  nv::host::ResourceUsers res_users;
  std::vector<uint32_t> invalidated;
  const nv::host::PaintInvalidator invalidator{
      [](void* ctx, uint32_t node_id) noexcept { static_cast<std::vector<uint32_t>*>(ctx)->push_back(node_id); },
      &invalidated,
  };

  auto sync = [&](std::span<const uint32_t> dirty, std::span<const uint32_t> detached,
                  std::span<const uint32_t> res_dirty, bool full, uint64_t now_ms) {
    invalidated.clear();
    const auto reader = fx.open_scene();
    nv::host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_SHADER_DESC.key});
    CHECK(tbl.has_value());
    if (!tbl) return;
    nv::host::ResourceBinder binder(res_users, static_cast<uint16_t>(tbl->slot()));
    state.prepare_batch_at(reader, tables, *tbl, dirty, detached, res_dirty, binder, fx.resource_lookup(), invalidator,
                           full, now_ms);
  };

  // Initial sync at t=1000ms: animated node runs, binds resources, invalidates once.
  const std::array<uint32_t, 1> one_nid = {nid};
  state.set_reduced_motion(true, 0u);
  sync(one_nid, {}, {}, true, 0u);
  CHECK(!state.has_live_nodes());
  const auto* held = state.find(nid);
  CHECK(held != nullptr && held->resolved_time_s(1000u) == 1.0f);
  state.set_reduced_motion(false, 1000u);
  CHECK(state.has_live_nodes());
  CHECK(state.size() == 1u);
  CHECK(state.has_live_nodes());
  CHECK(invalidated.size() == 1u && invalidated[0] == nid);
  const auto* e = state.find(nid);
  CHECK(e != nullptr);
  if (e == nullptr) return;
  CHECK(e->corner_curve == NV_CORNER_CURVE_CONTINUOUS);
  CHECK(e->border_radius == 12.0f);
  CHECK(e->uniforms_view.has_value() && e->uniforms_view->float_by_hash_or(kUSpeed, 0.0f) == 1.0f);
  CHECK(e->source_view.has_value() && e->source_view->sksl().has_value());
  CHECK(e->source_hash == e->source_view->content_hash() && e->source_hash != 0u);
  CHECK(std::fabs(e->resolved_time_s(1500u) - 1.5f) < 1e-5f);

  // Resource-dirty invalidation without any shader table edit re-reads uniforms & preserves running clock.
  fx.set_resource(10u, kUniformsKind, uniforms_v2);
  sync({}, {}, one_nid, false, 1500u);
  CHECK(invalidated.size() == 1u && invalidated[0] == nid);
  CHECK(e->uniforms_view.has_value() && e->uniforms_view->float_by_hash_or(kUSpeed, 0.0f) == 3.5f);
  CHECK(std::fabs(e->resolved_time_s(2000u) - 2.0f) < 1e-5f);

  // Pause at t=2250ms: accumulates 1.25s, stops running, freezes time at 2.25s.
  fx.set_shader_node(nid, {
      .preset = ShaderPreset::MeshGradient,
      .source_id = 20u,
      .uniforms_id = 10u,
      .time_s = 1.0f,
      .flags = kShaderFlagClipToBounds | kShaderFlagAnimate | kShaderFlagPaused,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });
  sync(one_nid, {}, {}, false, 2250u);
  CHECK(!state.has_live_nodes());
  CHECK(std::fabs(e->resolved_time_s(9999u) - 2.25f) < 1e-5f);

  // Resume at t=5000ms: continues smoothly from 2.25s (+0.5s at 5500ms -> 2.75s).
  fx.set_shader_node(nid, {
      .preset = ShaderPreset::MeshGradient,
      .source_id = 20u,
      .uniforms_id = 10u,
      .time_s = 1.0f,
      .flags = kShaderFlagClipToBounds | kShaderFlagAnimate,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });
  sync(one_nid, {}, {}, false, 5000u);
  CHECK(state.has_live_nodes());
  CHECK(std::fabs(e->resolved_time_s(5500u) - 2.75f) < 1e-5f);

  // Base time_s change resets accumulated clock cleanly.
  fx.set_shader_node(nid, {
      .preset = ShaderPreset::MeshGradient,
      .source_id = 20u,
      .uniforms_id = 10u,
      .time_s = 4.0f,
      .flags = kShaderFlagClipToBounds | kShaderFlagAnimate,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });
  sync(one_nid, {}, {}, false, 6000u);
  CHECK(std::fabs(e->resolved_time_s(6250u) - 4.25f) < 1e-5f);

  // Live node invalidation callback fires for running nodes.
  invalidated.clear();
  state.invalidate_live_nodes(invalidator);
  CHECK(invalidated.size() == 1u && invalidated[0] == nid);

  // No table delta is needed, and resource delivery does not lift the hold.
  state.set_reduced_motion(true, 6250u);
  state.set_reduced_motion(true, 6300u);
  sync({}, {}, one_nid, false, 6400u);
  CHECK(!state.has_live_nodes());
  CHECK(e->row.flags.is_running());
  CHECK(e->resolved_time_s(6500u) == 4.25f);
  CHECK(e->uniforms_view && e->uniforms_view->float_by_hash_or(kUSpeed, 0.0f) == 3.5f);
  state.set_reduced_motion(false, 6500u);
  CHECK(state.has_live_nodes());
  CHECK(e->resolved_time_s(6750u) == 4.5f);

  // Detach removes node and clears live set.
  fx.detach_shader_node(nid);
  sync({}, one_nid, {}, false, 7000u);
  CHECK(state.size() == 0u);
  CHECK(!state.has_live_nodes());
  CHECK(state.find(nid) == nullptr);
}

void test_source_hash_uniform_packer_and_program_cache() {
  // 1. ShaderSurfaceKey distinguishes identical presets/uniforms with different source_hash or scale.
  const ShaderSurfaceKey ka{static_cast<uint8_t>(ShaderPreset::Custom), 7u, 0, 32u, 32u, 0x1111u, quantize_scale(1.0f)};
  const ShaderSurfaceKey kb{static_cast<uint8_t>(ShaderPreset::Custom), 7u, 0, 32u, 32u, 0x2222u, quantize_scale(1.0f)};
  const ShaderSurfaceKey kc{static_cast<uint8_t>(ShaderPreset::Custom), 7u, 0, 32u, 32u, 0x1111u, quantize_scale(2.0f)};
  CHECK(ka != kb);
  CHECK(ShaderSurfaceKeyHash{}(ka) != ShaderSurfaceKeyHash{}(kb));
  CHECK(ka != kc);
  CHECK(ShaderSurfaceKeyHash{}(ka) != ShaderSurfaceKeyHash{}(kc));
  CHECK(quantize_scale(1.0f) == 1000u && quantize_scale(2.5f) == 2500u &&
        quantize_scale(-1.0f) == 1000u && quantize_scale(std::numeric_limits<float>::quiet_NaN()) == 1000u);

  // 2. Reflection-driven std140 packing matches Rust `ShaderReflection::pack_std140`.
  const auto ubytes = words_to_bytes(kRustUniformWords);
  const auto uview = ShaderUniformsView::decode(ubytes);
  CHECK(uview.has_value());
  if (!uview) return;

  const std::vector<ReflectedUniformSlot> slots = {
      {kBuiltinResolution, "iResolution", 0u, 8u, ReflectedUniformKind::Resolution},
      {kBuiltinTime, "iTime", 8u, 4u, ReflectedUniformKind::Time},
      {kBuiltinScale, "iScale", 12u, 4u, ReflectedUniformKind::Scale},
      {uniform_name_hash("uColorA"), "uColorA", 16u, 16u, ReflectedUniformKind::Vec4},
      {uniform_name_hash("uSpeed"), "uSpeed", 32u, 4u, ReflectedUniformKind::Float},
      {uniform_name_hash("uMode"), "uMode", 36u, 4u, ReflectedUniformKind::Int},
      {uniform_name_hash("uCenter"), "uCenter", 40u, 8u, ReflectedUniformKind::Vec2},
      {uniform_name_hash("uDir"), "uDir", 48u, 12u, ReflectedUniformKind::Vec3},
  };
  std::array<uint8_t, 64> buf{};
  buf.fill(0xAAu);
  const CustomUniformInputs inputs{
      .width = 128.0f,
      .height = 64.0f,
      .time_s = std::numeric_limits<float>::quiet_NaN(),  // sanitized -> 0.0f
      .scale = -2.0f,                                     // invalid -> 1.0f
      .uniforms = &*uview,
  };
  CHECK(pack_reflected_uniforms_std140(slots, 64u, inputs, std::span<uint8_t>(buf.data(), 32u)) == 0u);
  CHECK(pack_reflected_uniforms_std140(slots, 64u, inputs, buf) == 64u);

  const auto read_f32 = [&](size_t off) noexcept { return std::bit_cast<float>(nv_load_u32_le(buf.data() + off)); };
  CHECK(read_f32(0u) == 128.0f);
  CHECK(read_f32(4u) == 64.0f);
  CHECK(read_f32(8u) == 0.0f);
  CHECK(read_f32(12u) == 1.0f);
  CHECK(std::fabs(read_f32(16u) - 1.0f) < 1e-5f);           // uColorA.r = 255/255
  CHECK(std::fabs(read_f32(20u) - (64.0f / 255.0f)) < 1e-5f);  // uColorA.g
  CHECK(std::fabs(read_f32(24u) - (32.0f / 255.0f)) < 1e-5f);  // uColorA.b
  CHECK(std::fabs(read_f32(28u) - 1.0f) < 1e-5f);           // uColorA.a
  CHECK(read_f32(32u) == 1.75f);                            // uSpeed
  CHECK(static_cast<int32_t>(nv_load_u32_le(buf.data() + 36u)) == -7);  // uMode
  CHECK(read_f32(40u) == 0.3f && read_f32(44u) == 0.7f);    // uCenter
  CHECK(read_f32(48u) == 0.25f && read_f32(52u) == 0.5f && read_f32(56u) == 0.75f);  // uDir
  CHECK(nv_load_u32_le(buf.data() + 60u) == 0u);            // zero-padded tail

  // Canonical std140 packer produces 16-byte-aligned output with built-ins at offset 0.
  std::vector<uint8_t> canonical;
  const size_t packed = pack_custom_uniforms_std140(inputs, canonical);
  CHECK(packed >= 16u && (packed % 16u) == 0u && canonical.size() == packed);
  CHECK(std::bit_cast<float>(nv_load_u32_le(canonical.data() + 0u)) == 128.0f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(canonical.data() + 12u)) == 1.0f);

  // 3. ShaderProgramCache hit / miss / negative cache / LRU eviction.
  int destroyed = 0;
  auto deleter = [&](int& handle) noexcept {
    if (handle != 0) {
      ++destroyed;
      handle = 0;
    }
  };
  {
    ShaderProgramCache<int, decltype(deleter)> pcache(2u, deleter);
    int* out = nullptr;
    CHECK(pcache.lookup(100u, &out) == ProgramCacheLookup::Miss && out == nullptr);
    CHECK(pcache.insert_compiled(100u, 10) != nullptr);
    pcache.insert_failed(200u);
    CHECK(pcache.size() == 2u);
    CHECK(pcache.lookup(200u, &out) == ProgramCacheLookup::Failed && out == nullptr);
    CHECK(pcache.lookup(100u, &out) == ProgramCacheLookup::Hit && out != nullptr && *out == 10);
    // Inserting 300u evicts LRU (200u, failed -> no destructor call).
    CHECK(pcache.insert_compiled(300u, 30) != nullptr);
    CHECK(destroyed == 0);
    CHECK(pcache.lookup(200u, &out) == ProgramCacheLookup::Miss);
    // Inserting 400u evicts 100u (compiled -> destructor called once).
    CHECK(pcache.insert_compiled(400u, 40) != nullptr);
    CHECK(destroyed == 1);
  }
  CHECK(destroyed == 3);  // 300u and 400u destroyed on scope exit.

  // 4. GLSL ES 3.00 -> Desktop Core 3.30 header adapter edge cases:
  //    - standard #version 300 es + standalone precision line
  //    - multiple precision directives on the same line + tab-separated precision\thighp
  //    - missing #version 300 es prepends #version 330 core\n
  //    - identifiers starting with "precision_" are preserved verbatim
  const std::string adapted = adapt_glsl_es300_for_desktop_core("#version 300 es\nprecision highp float;\nvoid main(){}");
  CHECK(adapted.starts_with("#version 330 core\n"));
  CHECK(adapted.find("precision highp float") == std::string::npos);
  CHECK(adapted.find("void main(){}") != std::string::npos);

  const std::string multi_prec = adapt_glsl_es300_for_desktop_core(
      "#version 300 es\n  precision\thighp float; precision mediump int; out vec4 fragColor;\n"
      "void main(){ float precision_val = 1.0; fragColor = vec4(precision_val); }");
  CHECK(multi_prec.starts_with("#version 330 core\n"));
  CHECK(multi_prec.find("highp") == std::string::npos);
  CHECK(multi_prec.find("mediump") == std::string::npos);
  CHECK(multi_prec.find("out vec4 fragColor;") != std::string::npos);
  CHECK(multi_prec.find("precision_val") != std::string::npos);

  const std::string no_ver = adapt_glsl_es300_for_desktop_core("precision\thighp float;\nvoid main(){}");
  CHECK(no_ver.starts_with("#version 330 core\n"));
  CHECK(no_ver.find("highp") == std::string::npos);
  CHECK(no_ver.find("void main(){}") != std::string::npos);

  // Built-in shader uniform guard helper.
  CHECK(is_builtin_shader_uniform("iResolution"));
  CHECK(is_builtin_shader_uniform("iTime"));
  CHECK(is_builtin_shader_uniform("iScale"));
  CHECK(!is_builtin_shader_uniform("uTint"));
  static_assert(noexcept(std::declval<ShaderProgramCache<int, decltype(deleter)>&>().insert_compiled(1u, 2)));
  static_assert(noexcept(std::declval<ShaderProgramCache<int, decltype(deleter)>&>().insert_failed(1u)));

  // 5. SPIR-V header inspection against Rust 6-target fixture.
  const auto src_bytes = words_to_bytes(kRustSourceWords);
  const auto src_view = ShaderSourceView::decode(src_bytes);
  CHECK(src_view.has_value());
  if (src_view) {
    const auto hdr = inspect_spirv_header(*src_view);
    CHECK(hdr.has_value() && hdr->version_major == 1u && hdr->version_minor == 3u && hdr->bound == 7u &&
          hdr->word_count == 7u);
  }

  // 6. Premultiplied readback conversions preserve premultiplied shader output without
  //    double-premultiplying, while defensively clamping malformed channels (`rgb <= a`).
  //    2x2 GL bottom-up image:
  //      y_gl=0 (bottom): valid premul (128, 64, 32, 128), malformed out-of-range (200, 100, 50, 128)
  //      y_gl=1 (top):    opaque blue  (10, 20, 240, 255), malformed transparent  (99, 88, 77, 0)
  const std::array<uint8_t, 16> gl_pixels = {
      128u, 64u, 32u, 128u,  200u, 100u, 50u, 128u,
      10u,  20u, 240u, 255u, 99u,  88u,  77u, 0u,
  };
  std::array<uint8_t, 24> qt_rgba{};    // stride 12 > 2*4
  std::array<uint8_t, 24> cairo_bgra{}; // stride 12 > 2*4
  flip_premultiplied_rgba_to_rgba_strided(gl_pixels.data(), 2u, 2u, qt_rgba.data(), 12u);
  flip_premultiplied_rgba_to_argb32_strided(gl_pixels.data(), 2u, 2u, cairo_bgra.data(), 12u);
  // Top row (y=0): opaque blue + clamped transparent (0,0,0,0).
  CHECK(qt_rgba[0] == 10u && qt_rgba[1] == 20u && qt_rgba[2] == 240u && qt_rgba[3] == 255u);
  CHECK(qt_rgba[4] == 0u && qt_rgba[5] == 0u && qt_rgba[6] == 0u && qt_rgba[7] == 0u);
  CHECK(cairo_bgra[0] == 240u && cairo_bgra[1] == 20u && cairo_bgra[2] == 10u && cairo_bgra[3] == 255u);
  CHECK(cairo_bgra[4] == 0u && cairo_bgra[5] == 0u && cairo_bgra[6] == 0u && cairo_bgra[7] == 0u);
  // Bottom row (y=1): semi-transparent premul (128, 64, 32, 128) survives intact (NOT 64, 32, 16!),
  // and malformed (200, 100, 50, 128) clamps R to 128 while preserving G=100, B=50.
  CHECK(qt_rgba[12] == 128u && qt_rgba[13] == 64u && qt_rgba[14] == 32u && qt_rgba[15] == 128u);
  CHECK(qt_rgba[16] == 128u && qt_rgba[17] == 100u && qt_rgba[18] == 50u && qt_rgba[19] == 128u);
  CHECK(cairo_bgra[12] == 32u && cairo_bgra[13] == 64u && cairo_bgra[14] == 128u && cairo_bgra[15] == 128u);
  CHECK(cairo_bgra[16] == 50u && cairo_bgra[17] == 100u && cairo_bgra[18] == 128u && cairo_bgra[19] == 128u);

  // Direct3D11 top-down strided BGRA copy preserves premultiplied pixels and clamps `b, g, r <= a`.
  const std::array<uint8_t, 24> d3d_src = {
      32u,  64u,  128u, 128u, 50u, 100u, 200u, 128u, 0xFFu, 0xFFu, 0xFFu, 0xFFu,
      240u, 20u,  10u,  255u, 77u, 88u,  99u,  0u,   0xFFu, 0xFFu, 0xFFu, 0xFFu,
  };
  std::array<uint8_t, 16> d2d_dst{};
  copy_premultiplied_bgra_strided(d3d_src.data(), 12u, 2u, 2u, d2d_dst.data(), 8u);
  CHECK(d2d_dst[0] == 32u && d2d_dst[1] == 64u && d2d_dst[2] == 128u && d2d_dst[3] == 128u);
  CHECK(d2d_dst[4] == 50u && d2d_dst[5] == 100u && d2d_dst[6] == 128u && d2d_dst[7] == 128u);
  CHECK(d2d_dst[8] == 240u && d2d_dst[9] == 20u && d2d_dst[10] == 10u && d2d_dst[11] == 255u);
  CHECK(d2d_dst[12] == 0u && d2d_dst[13] == 0u && d2d_dst[14] == 0u && d2d_dst[15] == 0u);

  // In-place premultiplied RGBA clamp (used on Metal readback) preserves valid premul & clamps overflow.
  std::array<uint8_t, 8> metal_rgba = {128u, 64u, 32u, 128u, 250u, 90u, 130u, 128u};
  clamp_premultiplied_rgba_in_place(metal_rgba.data(), 8u, 2u, 1u);
  CHECK(metal_rgba[0] == 128u && metal_rgba[1] == 64u && metal_rgba[2] == 32u && metal_rgba[3] == 128u);
  CHECK(metal_rgba[4] == 128u && metal_rgba[5] == 90u && metal_rgba[6] == 128u && metal_rgba[7] == 128u);
}

void test_param_overrides_overlay_and_paint_state() {
  const auto i32_as_f32 = [](int32_t v) noexcept {
    float f = 0.0f;
    std::memcpy(&f, &v, sizeof(f));
    return f;
  };
  const auto ubytes = words_to_bytes(kRustUniformWords);
  const auto uview = ShaderUniformsView::decode(ubytes);
  CHECK(uview.has_value());
  if (!uview) return;

  // 1. All 6 NvParamOverride kinds + bit-exact I32 extremes + ColorRgba clamping + binary search.
  using F2 = std::array<float, 2>;
  using F3 = std::array<float, 3>;
  using F4 = std::array<float, 4>;
  const nv::host::Key64 kSpeed = uniform_name_hash("uSpeed");
  const nv::host::Key64 kCenter = uniform_name_hash("uCenter");
  const nv::host::Key64 kDir = uniform_name_hash("uDir");
  const nv::host::Key64 kExtra = uniform_name_hash("uExtra");
  const nv::host::Key64 kColorA = uniform_name_hash("uColorA");
  const nv::host::Key64 kMode = uniform_name_hash("uMode");
  const nv::host::Key64 kMissing = uniform_name_hash("uNoSuchParam");
  std::vector<NvParamOverride> ovs = {
      NvParamOverride{2u, NV_PARAM_OVERRIDE_F32, kSpeed.value, {9.25f, 0.0f, 0.0f, 0.0f}},
      NvParamOverride{2u, NV_PARAM_OVERRIDE_VEC2, kCenter.value, {0.1f, 0.9f, 0.0f, 0.0f}},
      NvParamOverride{2u, NV_PARAM_OVERRIDE_VEC3, kDir.value, {1.0f, 2.0f, 3.0f, 0.0f}},
      NvParamOverride{2u, NV_PARAM_OVERRIDE_VEC4, kExtra.value, {-2.0f, 0.5f, 3.0f, 4.0f}},
      NvParamOverride{2u, NV_PARAM_OVERRIDE_COLOR_RGBA, kColorA.value, {-0.5f, 0.5f, 1.5f, 1.0f}},
      NvParamOverride{2u, NV_PARAM_OVERRIDE_I32, kMode.value, {i32_as_f32(std::numeric_limits<int32_t>::min()), 0.0f, 0.0f, 0.0f}},
  };
  std::sort(ovs.begin(), ovs.end(), [](const NvParamOverride& a, const NvParamOverride& b) { return a.key < b.key; });

  const ShaderUniformOverlay overlay(&*uview, ovs);
  CHECK(overlay.get_by_hash_and_name(kSpeed, "uSpeed")->as_float() == std::optional<float>(9.25f));
  CHECK(overlay.get_by_hash_and_name(kCenter, "uCenter")->as_vec2() == std::optional<F2>(F2{0.1f, 0.9f}));
  CHECK(overlay.get_by_hash_and_name(kDir, "uDir")->as_vec3() == std::optional<F3>(F3{1.0f, 2.0f, 3.0f}));
  CHECK(overlay.get_by_hash_and_name(kExtra, "uExtra")->as_vec4() == std::optional<F4>(F4{-2.0f, 0.5f, 3.0f, 4.0f}));
  CHECK(overlay.get_by_hash_and_name(kColorA, "uColorA")->as_rgba_f32() == std::optional<F4>(F4{0.0f, 0.5f, 1.0f, 1.0f}));
  CHECK(overlay.get_by_hash_and_name(kMode, "uMode")->as_int() == std::optional<int32_t>(std::numeric_limits<int32_t>::min()));
  CHECK(!overlay.get_by_hash_and_name(kMissing, "uNoSuchParam").has_value());
  CHECK(overlay.get_by_hash_and_name(uniform_name_hash("uScale"), "uScale")->as_float() == std::optional<float>(32.0f));

  // Verify INT32_MAX, -1, and -42 bit-exact decode.
  for (const int32_t iv : {0, -1, -42, std::numeric_limits<int32_t>::max(), std::numeric_limits<int32_t>::min()}) {
    const NvParamOverride o{2u, NV_PARAM_OVERRIDE_I32, kMode.value, {i32_as_f32(iv), 0.0f, 0.0f, 0.0f}};
    CHECK(param_override_to_uniform(o)->as_int() == std::optional<int32_t>(iv));
  }

  // 2. Kind-mismatch fallback to `base` in `get_matching`, `pack_reflected_uniforms_std140`, `pack_custom_uniforms_std140`, and CPU preset evaluator.
  const std::array<NvParamOverride, 1> mismatch_ov = {
      NvParamOverride{2u, NV_PARAM_OVERRIDE_I32, kSpeed.value, {i32_as_f32(99), 0.0f, 0.0f, 0.0f}},
  };
  const ShaderUniformOverlay mismatch_overlay(&*uview, mismatch_ov);
  CHECK(mismatch_overlay.float_by_hash_or(kSpeed, 0.0f) == 1.75f);  // falls back to base uSpeed!
  const std::vector<ReflectedUniformSlot> slots = {
      {kSpeed, "uSpeed", 0u, 4u, ReflectedUniformKind::Float},
      {kColorA, "uColorA", 16u, 16u, ReflectedUniformKind::Vec4},
      {kMode, "uMode", 32u, 4u, ReflectedUniformKind::Int},
  };
  std::array<uint8_t, 48> packed{};
  CHECK(pack_reflected_uniforms_std140(slots, packed.size(), CustomUniformInputs{16.0f, 16.0f, 0.0f, 1.0f, mismatch_overlay}, packed) == 48u);
  CHECK(std::bit_cast<float>(nv_load_u32_le(packed.data() + 0u)) == 1.75f);
  CHECK(pack_reflected_uniforms_std140(slots, packed.size(), CustomUniformInputs{16.0f, 16.0f, 0.0f, 1.0f, overlay}, packed) == 48u);
  CHECK(std::bit_cast<float>(nv_load_u32_le(packed.data() + 0u)) == 9.25f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(packed.data() + 16u)) == 0.0f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(packed.data() + 20u)) == 0.5f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(packed.data() + 24u)) == 1.0f);
  CHECK(static_cast<int32_t>(nv_load_u32_le(packed.data() + 32u)) == std::numeric_limits<int32_t>::min());

  std::vector<uint8_t> canonical_ov;
  CHECK(pack_custom_uniforms_std140(CustomUniformInputs{16.0f, 16.0f, 0.0f, 1.0f, overlay}, canonical_ov) >= 16u);
  std::vector<uint8_t> canonical_base;
  CHECK(pack_custom_uniforms_std140(CustomUniformInputs{16.0f, 16.0f, 0.0f, 1.0f, &*uview}, canonical_base) == canonical_ov.size());
  CHECK(canonical_ov != canonical_base);

  // CPU preset evaluator respects overrides and falls back cleanly on mismatch.
  const auto px_base = eval_preset_rgba(ShaderPreset::MeshGradient, 0.0f, 0.0f, 0.0f, &*uview);
  const auto px_ov = eval_preset_rgba(ShaderPreset::MeshGradient, 0.0f, 0.0f, 0.0f, overlay);
  CHECK(px_base != px_ov);
  CHECK(eval_preset_rgba(ShaderPreset::MeshGradient, 0.0f, 0.0f, 0.0f, mismatch_overlay) == px_base);

  // 3. `hash_param_overrides` & `combine_uniforms_hash`.
  CHECK(hash_param_overrides({}) == 0u);
  const uint64_t h1 = hash_param_overrides(ovs);
  CHECK(h1 != 0u);
  CHECK(combine_uniforms_hash(uview->content_hash(), 0u) == uview->content_hash());
  CHECK(combine_uniforms_hash(uview->content_hash(), h1) != uview->content_hash());
  auto ovs_mut = ovs;
  ovs_mut[0].values[0] = 4.5f;
  CHECK(hash_param_overrides(ovs_mut) != h1);

  // 4. `ShaderPaintState::prepare_batch_at` with param_overrides appear -> unchanged -> mutate -> clear
  //    while `nv.shader` table row and `ShaderUniforms` resource bytes stay completely unchanged!
  nv::shader_test::ShaderSceneFixture fx;
  fx.set_resource(10u, kUniformsKind, ubytes);
  const uint32_t nid = fx.add_shader_node({.preset = ShaderPreset::MeshGradient, .uniforms_id = 10u});
  ShaderPaintState state;
  nv::host::ResourceUsers res_users;
  std::vector<uint32_t> invalidated;
  const nv::host::PaintInvalidator invalidator{
      [](void* ctx, uint32_t id) noexcept { static_cast<std::vector<uint32_t>*>(ctx)->push_back(id); },
      &invalidated,
  };
  const std::array<uint32_t, 1> one_nid = {nid};
  auto sync = [&](bool full) {
    invalidated.clear();
    const auto reader = fx.open_scene();
    nv::host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_SHADER_DESC.key});
    CHECK(tbl.has_value());
    if (!tbl) return;
    nv::host::ResourceBinder binder(res_users, static_cast<uint16_t>(tbl->slot()));
    state.prepare_batch_at(reader, tables, *tbl, one_nid, {}, {}, binder, fx.resource_lookup(), invalidator, full, 0u);
  };

  sync(true);
  const auto* e = state.find(nid);
  CHECK(e != nullptr && invalidated.size() == 1u);
  if (e == nullptr) return;
  const uint64_t base_hash = e->uniforms_hash;
  CHECK(base_hash != 0u && e->effective_uniforms_hash == base_hash && e->param_overrides.empty());

  // Appear: table row & uniforms unchanged, param_overrides set -> invalidates & flips effective_uniforms_hash.
  fx.set_param_overrides({NvParamOverride{nid, NV_PARAM_OVERRIDE_F32, kSpeed.value, {5.5f, 0.0f, 0.0f, 0.0f}}});
  sync(false);
  CHECK(invalidated.size() == 1u && invalidated[0] == nid);
  CHECK(e->effective_uniforms_hash != base_hash);
  CHECK(e->effective_uniforms().float_by_hash_or(kSpeed, 0.0f) == 5.5f);

  // Unchanged: identical override -> ZERO invalidations!
  sync(false);
  CHECK(invalidated.empty());

  // Mutate: value changes -> invalidates & updates effective_uniforms_hash.
  const uint64_t hash_appear = e->effective_uniforms_hash;
  fx.set_param_overrides({NvParamOverride{nid, NV_PARAM_OVERRIDE_F32, kSpeed.value, {8.0f, 0.0f, 0.0f, 0.0f}}});
  sync(false);
  CHECK(invalidated.size() == 1u && e->effective_uniforms_hash != hash_appear && e->effective_uniforms_hash != base_hash);
  CHECK(e->effective_uniforms().float_by_hash_or(kSpeed, 0.0f) == 8.0f);

  // Clear: empty overrides -> invalidates once and restores authored hash & uniform!
  fx.set_param_overrides({});
  sync(false);
  CHECK(invalidated.size() == 1u && e->param_overrides.empty());
  CHECK(e->effective_uniforms_hash == base_hash);
  CHECK(e->effective_uniforms().float_by_hash_or(kSpeed, 0.0f) == 1.75f);
}

