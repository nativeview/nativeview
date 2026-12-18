// `GtkSessionViewComponent<Traits>`: `nv::host::SessionViewComponent` on GTK4, whose per-node
// container is tracked by a GObject weak pointer (the toolkit may destroy it first). `Traits`
// derives from `GtkSessionViewContainer` and adds `mount` plus the module part (registry, row,
// attach / detach; see `nv/host/session_view.hpp`).
#pragma once

#include <nv/gtk/component.hpp>
#include <nv/host/platform/glib_helpers.hpp>
#include <nv/host/session_view.hpp>

namespace nv::gtk {

struct GtkSessionViewContainer {
  using View = host::GWeakPtr<GtkWidget>;

  /// Tracks a freshly created expanding container.
  static GtkWidget* track(View& view, GtkWidget* widget) noexcept {
    gtk_widget_set_hexpand(widget, TRUE);
    gtk_widget_set_vexpand(widget, TRUE);
    view.reset(widget);
    return widget;
  }
  [[nodiscard]] static GtkWidget* get(const View& view) noexcept { return view.get(); }
  static void release(View& view) noexcept { view.reset(); }
  template <class Row>
  static void apply_row(GtkWidget*, const Row&) noexcept {}
};

template <class Traits>
using GtkSessionViewComponent = host::SessionViewComponent<GtkWidget*, GtkNativeSyncContext, Traits>;

}  // namespace nv::gtk
