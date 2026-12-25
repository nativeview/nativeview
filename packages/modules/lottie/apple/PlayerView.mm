#import <nv/lottie/apple/player_view.h>

#if !TARGET_OS_WATCH

#include <nv/host/bound_table.hpp>
#include <nv/host/text_style.hpp>

namespace nv::lottie::apple {

namespace {

class LottieTablePlugin final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_LOTTIE_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool uses_host_press_recognizer() const noexcept override { return false; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_LOTTIE_DESC);
  }

  void bind_resources(uint32_t node_id, uint32_t node_index,
                      nv::host::ResourceBinder &binder) const override {
    const nv::host::RowRef row = table_.at(node_index);
    if (!row.present()) { binder.clear(node_id); return; }
    uint32_t ids[2];
    size_t n = 0u;
    const uint32_t a = row.bits(NV_TABLE_LOTTIE_ASSET);
    const uint32_t s = row.bits(NV_TABLE_LOTTIE_SLOTS);
    if (a != 0u) ids[n++] = a;
    if (s != 0u && s != a) ids[n++] = s;
    if (n == 0u) binder.clear(node_id);
    else binder.set(node_id, std::span<const uint32_t>(ids, n));
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &) override {
    return [[NvAppleLottieView alloc] initWithFrame:CGRectZero];
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NvAppleLottieView class]]) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    const uint32_t res_id = row.bits(NV_TABLE_LOTTIE_ASSET);
    const uint32_t slots_id = row.bits(NV_TABLE_LOTTIE_SLOTS);
    NSData *assetData = (res_id != 0u && ctx.resources != nil)
                            ? ctx.resources(res_id, NV_TABLE_LOTTIE_ASSET_RESOURCE_KIND)
                            : nil;
    NSData *slotsData = (slots_id != 0u && ctx.resources != nil)
                            ? ctx.resources(slots_id, NV_TABLE_LOTTIE_SLOTS_RESOURCE_KIND)
                            : nil;

    NvAppleLottieParams p{};
    p.playing = row.boolean(NV_TABLE_LOTTIE_PLAYING);
    p.loop_mode = row.bits(NV_TABLE_LOTTIE_LOOP_MODE);
    p.fit = row.bits(NV_TABLE_LOTTIE_FIT);
    p.flags = row.bits(NV_TABLE_LOTTIE_LOTTIE_FLAGS);
    p.speed = row.f32(NV_TABLE_LOTTIE_SPEED);
    p.progress = row.f32(NV_TABLE_LOTTIE_PROGRESS);
    p.start_frame = row.f32(NV_TABLE_LOTTIE_START_FRAME);
    p.end_frame = row.f32(NV_TABLE_LOTTIE_END_FRAME);
    p.reduced_motion_frame = row.f32(NV_TABLE_LOTTIE_REDUCED_MOTION_FRAME);
    p.play_seq = row.bits(NV_TABLE_LOTTIE_PLAY_SEQ);
    p.base_opacity = ctx.view_data != nullptr ? ctx.view_data->style.opacity : 1.0f;
    p.visible = (ctx.view_data == nullptr || ctx.view_data->style.visible);
    if (const auto tint = row.opt_color(NV_TABLE_LOTTIE_TINT)) {
      p.has_primary_color = true;
      p.primary_color = tint->packed;
    } else if ((p.flags & NV_LOTTIE_FLAG_INHERIT_TEXT_COLOR) != 0u && ctx.scene != nullptr &&
               ctx.tables != nullptr) {
      p.has_primary_color = true;
      p.primary_color =
          nv::host::resolve_inherited_text_color(*ctx.scene, ctx.tables->typography, ctx.node_index);
    }
    p.mirror_x = ((p.flags & NV_LOTTIE_FLAG_MIRROR_DIRECTIONAL) != 0u) && ctx.scene != nullptr &&
                 ctx.scene->is_rtl(ctx.node_index);

    [(NvAppleLottieView *)view applyLottieParams:p assetData:assetData slotsData:slotsData];
  }

 private:
  nv::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_lottie_table_plugin() {
  return std::make_shared<LottieTablePlugin>();
}

}  // namespace nv::lottie::apple

#endif
