//! Exhaustive WAI-ARIA [`AriaRole`] and implicit `NodeStore` table to [`accesskit::Role`] mapping.

use accesskit::Role;
use nve_abi::EventMask;
use nve_components::tables::{
    Accessibility, AriaRole, Image, InputKind, Interaction, Link, Scroll, TextContent, TextInput,
};
use nve_store::{NodeId as StoreNodeId, NodeStore};

/// Exhaustive 49-variant mapping from [`AriaRole`] to [`accesskit::Role`].
///
/// Returns `None` for [`AriaRole::None`] so callers fall back to implicit table semantics.
#[inline]
pub const fn aria_role_to_accesskit(role: AriaRole) -> Option<Role> {
    match role {
        AriaRole::None => None,
        AriaRole::Button => Some(Role::Button),
        AriaRole::Link => Some(Role::Link),
        AriaRole::Heading => Some(Role::Heading),
        AriaRole::Text => Some(Role::Label),
        AriaRole::Image => Some(Role::Image),
        AriaRole::TextBox => Some(Role::TextInput),
        AriaRole::SearchBox => Some(Role::SearchInput),
        AriaRole::ScrollArea => Some(Role::ScrollView),
        AriaRole::Checkbox => Some(Role::CheckBox),
        AriaRole::Switch => Some(Role::Switch),
        AriaRole::Radio => Some(Role::RadioButton),
        AriaRole::Slider => Some(Role::Slider),
        AriaRole::Tab => Some(Role::Tab),
        AriaRole::TabList => Some(Role::TabList),
        AriaRole::TabPanel => Some(Role::TabPanel),
        AriaRole::Dialog => Some(Role::Dialog),
        AriaRole::AlertDialog => Some(Role::AlertDialog),
        AriaRole::Alert => Some(Role::Alert),
        AriaRole::Status => Some(Role::Status),
        AriaRole::Tooltip => Some(Role::Tooltip),
        AriaRole::Navigation => Some(Role::Navigation),
        AriaRole::Main => Some(Role::Main),
        AriaRole::Article => Some(Role::Article),
        AriaRole::Complementary => Some(Role::Complementary),
        AriaRole::Banner => Some(Role::Banner),
        AriaRole::ContentInfo => Some(Role::ContentInfo),
        AriaRole::Form => Some(Role::Form),
        AriaRole::Region => Some(Role::Region),
        AriaRole::Group => Some(Role::Group),
        AriaRole::List => Some(Role::List),
        AriaRole::ListItem => Some(Role::ListItem),
        AriaRole::ListBox => Some(Role::ListBox),
        AriaRole::Option => Some(Role::ListBoxOption),
        AriaRole::Menu => Some(Role::Menu),
        AriaRole::MenuItem => Some(Role::MenuItem),
        AriaRole::Separator => Some(Role::Splitter),
        AriaRole::Presentation => Some(Role::GenericContainer),
        AriaRole::Table => Some(Role::Table),
        AriaRole::Row => Some(Role::Row),
        AriaRole::Cell => Some(Role::Cell),
        AriaRole::ColumnHeader => Some(Role::ColumnHeader),
        AriaRole::RowHeader => Some(Role::RowHeader),
        AriaRole::Code => Some(Role::Code),
        AriaRole::CodeBlock => Some(Role::Code),
        AriaRole::ProgressBar => Some(Role::ProgressIndicator),
        AriaRole::ComboBox => Some(Role::ComboBox),
        AriaRole::Grid => Some(Role::Grid),
        AriaRole::GridCell => Some(Role::GridCell),
    }
}

/// Maps a [`TextInput`] table row's `secure`/`multiline`/`input_kind` fields to its native
/// [`accesskit::Role`].
#[inline]
pub fn text_input_role(ti: nve_components::tables::TextInputRef<'_>) -> Role {
    if ti.secure() || ti.input_kind() == InputKind::Password {
        return Role::PasswordInput;
    }
    if ti.multiline() {
        return Role::MultilineTextInput;
    }
    match ti.input_kind() {
        InputKind::Text | InputKind::Hidden => Role::TextInput,
        InputKind::Email => Role::EmailInput,
        InputKind::Password => Role::PasswordInput,
        InputKind::Tel => Role::PhoneNumberInput,
        InputKind::Url => Role::UrlInput,
        InputKind::Number => Role::NumberInput,
        InputKind::Search => Role::SearchInput,
        InputKind::Date => Role::DateInput,
        InputKind::Time => Role::TimeInput,
    }
}

/// Resolves the final [`accesskit::Role`] for `id` in `store`, preferring explicit
/// `Accessibility::role` (while preserving `PasswordInput` masking and `MultilineTextInput`) and
/// falling back to implicit component tables (`TextInput`, `Link`, `Image`, `Scroll`,
/// `TextContent`, pressable `Interaction`, root `Window`, or `GenericContainer`).
pub fn resolve_node_role(store: &NodeStore, id: StoreNodeId) -> Role {
    if let Some(a11y) = store.try_row::<Accessibility>(id)
        && let Some(explicit) = aria_role_to_accesskit(a11y.role())
    {
        if explicit == Role::TextInput
            && let Some(ti) = store.try_row::<TextInput>(id)
        {
            return text_input_role(ti);
        }
        return explicit;
    }
    if id == StoreNodeId::ROOT {
        return Role::Window;
    }
    if let Some(ti) = store.try_row::<TextInput>(id) {
        return text_input_role(ti);
    }
    if store.has::<Link>(id) {
        return Role::Link;
    }
    if store.has::<Image>(id) {
        return Role::Image;
    }
    if store.has::<Scroll>(id) {
        return Role::ScrollView;
    }
    if store.has::<TextContent>(id) && store.children(id).is_empty() {
        return Role::Label;
    }
    if store
        .try_row::<Interaction>(id)
        .is_some_and(|i| (u64::from(i.event_mask()) & EventMask::PRESS) != 0)
    {
        return Role::Button;
    }
    Role::GenericContainer
}
