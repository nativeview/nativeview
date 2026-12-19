//! Integration suite for `nativeview-gestures`: every case drives raw samples through a real
//! `LaidOutScene` with an installed `RuntimeGestureEngine`, exactly as hosts send them.

nativeview_test_support::install_counting_allocator!();

mod angular;
mod composition;
mod custom;
mod events;
mod fixture;
mod graph;
mod long_press;
mod multitouch;
mod pan;
mod relations;
mod swipe;
mod tap;
mod view;
mod zero_alloc;
