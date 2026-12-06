// Standalone opt-in `nv.text_input` GTK4 `NativeViewComponent` plugin (`GtkEntry` / `GtkTextView`).
#pragma once

#include <nv/gtk/host.hpp>

#include <gtk/gtk.h>

#include <cstdint>
#include <memory>

namespace nv::text_input_gtk {

/// Creates the `nv.text_input` GTK4 `NativeViewComponent` plugin (`GtkEntry` / `GtkTextView`,
/// `ControlledText`, `GtkIMContext` IME composition, submit, placeholder, secure, max-length,
/// read-only, focus/blur, and accessibility).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_text_input_component();

/// Returns the active `GtkIMContext` bound to mounted `nv.text_input` node `node_id` (or `nullptr`).
[[nodiscard]] GtkIMContext* im_context_for_node(const nv::gtk::NvGtkHost& host, uint32_t node_id) noexcept;

}  // namespace nv::text_input_gtk
