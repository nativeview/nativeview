// Standalone opt-in `nve.text_input` GTK4 `NativeViewComponent` plugin (`GtkEntry` / `GtkTextView`).
#pragma once

#include "NveGtkHost.hpp"

#include <gtk/gtk.h>

#include <cstdint>
#include <memory>

namespace nve::text_input_gtk {

/// Creates the `nve.text_input` GTK4 `NativeViewComponent` plugin (`GtkEntry` / `GtkTextView`,
/// `ControlledText`, `GtkIMContext` IME composition, submit, placeholder, secure, max-length,
/// read-only, focus/blur, and accessibility).
[[nodiscard]] std::unique_ptr<nve::gtk::GtkNativeViewComponent> make_text_input_component();

/// Returns the active `GtkIMContext` bound to mounted `nve.text_input` node `node_id` (or `nullptr`).
[[nodiscard]] GtkIMContext* im_context_for_node(const nve::gtk::NveGtkHost& host, uint32_t node_id) noexcept;

}  // namespace nve::text_input_gtk
