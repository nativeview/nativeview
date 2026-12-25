#include <nv/lottie/gtk/lottie_widget.hpp>
#include <nv/lottie/gtk/paint_component.hpp>

namespace nv::lottie_gtk {

void GtkLottiePaintComponent::prepare_batch(
    const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
    std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
    std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
    host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners,
                       binder, resources, invalidator, full);
}

bool GtkLottiePaintComponent::paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id,
                                    const NvLayoutRect& content_rect) {
  auto* player = state_.step_for_paint(node_id);
  return player != nullptr && paint_lottie_cairo(ctx.cr, *player, content_rect.x, content_rect.y,
                                                 content_rect.width, content_rect.height);
}

std::unique_ptr<nv::gtk::GtkPaintComponent> make_lottie_paint_component() {
  return std::make_unique<GtkLottiePaintComponent>();
}

}  // namespace nv::lottie_gtk
