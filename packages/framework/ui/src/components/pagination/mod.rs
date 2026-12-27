//! Server-backed pagination ([`PaginationState`], [`Pagination`]) and collapsible facet rail
//! ([`FacetRailState`], [`FacetRail`]) primitives with zero-JS SSR link fallbacks.

pub mod facet_group;
pub mod facet_rail;
pub mod facet_state;
pub mod pagination_state;
pub mod pagination_view;
pub mod state;

pub use facet_rail::FacetRail;
pub use facet_state::{
    use_facet_rail, ActiveFilterChip, FacetGroup, FacetOption, FacetRailHandle, FacetRailState,
};
pub use pagination_state::{use_pagination, PageSlot, PaginationHandle, PaginationState};
pub use pagination_view::Pagination;
