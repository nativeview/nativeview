//! Server-backed pagination ([`PaginationState`], [`Pagination`]) and collapsible facet rail
//! ([`FacetRailState`], [`FacetRail`]) primitives with zero-JS SSR link fallbacks.

pub mod facet;
pub mod pager_state;
pub mod state;
pub mod view;

pub use facet::{group as facet_group, rail as facet_rail, state as facet_state};
pub use pager_state as pagination_state;
pub use view as pagination_view;

pub use facet_rail::FacetRail;
pub use facet_state::{
    ActiveFilterChip, FacetGroup, FacetOption, FacetRailHandle, FacetRailState, use_facet_rail,
};
pub use pagination_state::{PageSlot, PaginationHandle, PaginationState, use_pagination};
pub use pagination_view::Pagination;
