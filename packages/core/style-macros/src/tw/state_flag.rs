//! Interaction / semantic / group pseudo-state flags collected from `tw!` variant stacks.

use proc_macro2::TokenStream;
use quote::quote;

/// InteractionState flag name mapped 1:1 to `nativeview_tables::interaction::InteractionState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum StateFlag {
    Hover,
    Focus,
    FocusVisible,
    FocusWithin,
    Active,
    Disabled,
    DragOver,
    Open,
    Checked,
    Indeterminate,
    Selected,
    Invalid,
    ReadOnly,
    GroupHover,
    GroupFocus,
    GroupFocusVisible,
    GroupFocusWithin,
    GroupActive,
    GroupOpen,
    GroupDisabled,
}

impl StateFlag {
    pub(crate) fn tokens(self) -> TokenStream {
        let s = quote! { ::nativeview_style::__macro_support::InteractionState };
        match self {
            Self::Hover => quote! { #s::HOVER },
            Self::Focus => quote! { #s::FOCUS },
            Self::FocusVisible => quote! { #s::FOCUS_VISIBLE },
            Self::FocusWithin => quote! { #s::FOCUS_WITHIN },
            Self::Active => quote! { #s::ACTIVE },
            Self::Disabled => quote! { #s::DISABLED },
            Self::DragOver => quote! { #s::DRAG_OVER },
            Self::Open => quote! { #s::OPEN },
            Self::Checked => quote! { #s::CHECKED },
            Self::Indeterminate => quote! { #s::INDETERMINATE },
            Self::Selected => quote! { #s::SELECTED },
            Self::Invalid => quote! { #s::INVALID },
            Self::ReadOnly => quote! { #s::READ_ONLY },
            Self::GroupHover => quote! { #s::GROUP_HOVER },
            Self::GroupFocus => quote! { #s::GROUP_FOCUS },
            Self::GroupFocusVisible => quote! { #s::GROUP_FOCUS_VISIBLE },
            Self::GroupFocusWithin => quote! { #s::GROUP_FOCUS_WITHIN },
            Self::GroupActive => quote! { #s::GROUP_ACTIVE },
            Self::GroupOpen => quote! { #s::GROUP_OPEN },
            Self::GroupDisabled => quote! { #s::GROUP_DISABLED },
        }
    }
}
