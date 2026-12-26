//! Curated motion and visual effects built on `nativeview-motion` and `nativeview-ui`.

pub mod animated_tabs_pill;
pub mod bento_grid;
pub mod marquee;
pub mod number_ticker;
pub mod shimmer_button;
pub mod spotlight_card;

pub use animated_tabs_pill::{
    pill_indicator_bounds, tabs_pill_spring, AnimatedTabsPill, PillTab,
};
pub use bento_grid::{BentoGrid, BentoTile};
pub use marquee::{Marquee, MarqueeController};
pub use number_ticker::{
    format_ticker_value, NumberTicker, NumberTickerController, NumberTickerSpring,
};
pub use shimmer_button::ShimmerButton;
pub use spotlight_card::SpotlightCard;
