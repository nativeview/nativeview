//! Live-stream feed navigation and sticky status banner primitives: [`FeedNavigationState`],
//! [`FeedNavigationHandle`], [`use_feed_navigation`], and [`LiveFeedBanner`].

pub mod state;
pub mod view;

pub use state::{
    use_feed_navigation, FeedNavAction, FeedNavigationHandle, FeedNavigationState,
};
pub use view::LiveFeedBanner;
