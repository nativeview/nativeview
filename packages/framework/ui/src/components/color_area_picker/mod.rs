//! Embeddable 2D HSV Saturation-Brightness color surface ([`ColorAreaPicker`]), continuous
//! [`ColorHsva`] model, reactive [`ColorAreaHandle`], and keyboard/ARIA helpers.

pub mod inputs;
pub mod interaction;
pub mod model;
pub mod sliders;
pub mod state;
pub mod view;

pub use model::{
    ColorAreaControl, ColorAreaFormat, ColorAreaKeyOutcome, ColorHsva, apply_color_area_key,
    color_rgba_to_hsva, format_alpha_valuetext, format_hex_string, format_hue_valuetext,
    format_surface_valuetext, hsva_from_alpha_norm, hsva_from_hue_norm, hsva_from_surface_norm,
    hsva_to_color_rgba, hue_name, hue_rainbow_colors, parse_color_input,
};
pub use state::{ColorAreaHandle, use_color_area};
pub use view::{ColorAreaPicker, DEFAULT_COLOR_AREA_WIDTH_PX};
