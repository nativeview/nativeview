//! Native OS cross-app drag-out sources (`NSDraggingSession`, `UIDragInteraction`, Win32
//! `DoDragDrop`, Android `startDragAndDrop`, GTK4 `GtkDragSource`, Qt 6 `QDrag`, and Web HTML5
//! `DataTransfer` + `setDragImage`) with custom drag previews for files, images, URLs, and text.

pub mod contract;
pub mod convert;
mod memory;
pub mod spec;

pub use contract::{
    normalize_drag_out_request, normalize_file_path, validate_drag_item, validate_drag_out_request,
    validate_drag_preview, validate_drag_uri, validate_file_path, validate_filename,
    validate_mime_type, DragOutRules, ALLOW_ALL, ALLOW_COPY, ALLOW_LINK, ALLOW_MOVE,
    MAX_DRAG_OUT_FILENAME_BYTES, MAX_DRAG_OUT_ITEMS, MAX_DRAG_OUT_ITEM_BYTES,
    MAX_DRAG_OUT_PATH_BYTES, MAX_DRAG_OUT_TEXT_BYTES, MAX_DRAG_OUT_URI_BYTES, MAX_DRAG_PREVIEW_BYTES,
    MAX_DRAG_PREVIEW_DIM, MAX_DRAG_PREVIEW_LABEL_BYTES, MAX_MIME_TYPE_BYTES,
};
pub use convert::infer_mime_from_path;
pub use memory::{MemoryDragOut, SessionObservation};
pub use spec::*;
