//! Exhaustive [`ResolvedRole`](nativeview_engine::semantics::ResolvedRole) /
//! [`AriaRole`](nativeview_tables::tables::AriaRole) projection to [`accesskit::Role`].
//!
//! Delegates all explicit and implicit node role resolution directly to
//! [`nativeview_engine::semantics::resolve_node_role`] (`[INV:semantic-query-a11y-parity]`) so AccessKit
//! and semantic UI testing queries share a single source of truth.

use accesskit::Role;
use nativeview_store::{NodeId, NodeStore};
use nativeview_engine::semantics::{self, NativeRole, ResolvedRole};
use nativeview_tables::tables::AriaRole;
use nativeview_text_input::{InputKind, TextInput, TextInputRef};

/// Exhaustive 52-variant mapping from [`AriaRole`] to [`accesskit::Role`].
#[inline]
pub const fn aria_role_to_accesskit(role: AriaRole) -> Role {
    match role {
        AriaRole::Button => Role::Button,
        AriaRole::Link => Role::Link,
        AriaRole::Heading => Role::Heading,
        AriaRole::Text => Role::Label,
        AriaRole::Image => Role::Image,
        AriaRole::TextBox => Role::TextInput,
        AriaRole::SearchBox => Role::SearchInput,
        AriaRole::ScrollArea => Role::ScrollView,
        AriaRole::Checkbox => Role::CheckBox,
        AriaRole::Switch => Role::Switch,
        AriaRole::Radio => Role::RadioButton,
        AriaRole::Slider => Role::Slider,
        AriaRole::Tab => Role::Tab,
        AriaRole::TabList => Role::TabList,
        AriaRole::TabPanel => Role::TabPanel,
        AriaRole::Dialog => Role::Dialog,
        AriaRole::AlertDialog => Role::AlertDialog,
        AriaRole::Alert => Role::Alert,
        AriaRole::Status => Role::Status,
        AriaRole::Tooltip => Role::Tooltip,
        AriaRole::Navigation => Role::Navigation,
        AriaRole::Main => Role::Main,
        AriaRole::Article => Role::Article,
        AriaRole::Complementary => Role::Complementary,
        AriaRole::Banner => Role::Banner,
        AriaRole::ContentInfo => Role::ContentInfo,
        AriaRole::Form => Role::Form,
        AriaRole::Region => Role::Region,
        AriaRole::Group => Role::Group,
        AriaRole::List => Role::List,
        AriaRole::ListItem => Role::ListItem,
        AriaRole::ListBox => Role::ListBox,
        AriaRole::Option => Role::ListBoxOption,
        AriaRole::Menu => Role::Menu,
        AriaRole::MenuItem => Role::MenuItem,
        AriaRole::Separator => Role::Splitter,
        AriaRole::Table => Role::Table,
        AriaRole::Row => Role::Row,
        AriaRole::Cell => Role::Cell,
        AriaRole::ColumnHeader => Role::ColumnHeader,
        AriaRole::RowHeader => Role::RowHeader,
        AriaRole::Code | AriaRole::CodeBlock => Role::Code,
        AriaRole::ProgressBar => Role::ProgressIndicator,
        AriaRole::ComboBox => Role::ComboBox,
        AriaRole::Grid => Role::Grid,
        AriaRole::GridCell => Role::GridCell,
        AriaRole::RadioGroup => Role::RadioGroup,
        AriaRole::Meter => Role::Meter,
        AriaRole::Tree => Role::Tree,
        AriaRole::TreeItem => Role::TreeItem,
        AriaRole::Presentation => Role::GenericContainer,
    }
}

/// Exhaustive projection from canonical [`ResolvedRole`] to [`accesskit::Role`]: the
/// [`NativeRole`] refinement wins, otherwise the ARIA role (or `GenericContainer`).
#[inline]
pub const fn resolved_role_to_accesskit(role: ResolvedRole) -> Role {
    match role.native {
        NativeRole::None => match role.aria {
            Some(aria) => aria_role_to_accesskit(aria),
            None => Role::GenericContainer,
        },
        NativeRole::Window => Role::Window,
        NativeRole::Paragraph => Role::Paragraph,
    }
}

/// Maps a [`TextInput`] table row's `secure`/`multiline`/`input_kind` fields to its native
/// [`accesskit::Role`].
#[inline]
pub fn text_input_role(ti: TextInputRef<'_>) -> Role {
    if ti.secure() || ti.input_kind() == InputKind::Password {
        return Role::PasswordInput;
    }
    if ti.multiline() {
        return Role::MultilineTextInput;
    }
    match ti.input_kind() {
        InputKind::Email => Role::EmailInput,
        InputKind::Tel => Role::PhoneNumberInput,
        InputKind::Url => Role::UrlInput,
        InputKind::Number => Role::NumberInput,
        InputKind::Search => Role::SearchInput,
        InputKind::Date => Role::DateInput,
        InputKind::Time => Role::TimeInput,
        InputKind::Text | InputKind::Password | InputKind::Hidden => Role::TextInput,
    }
}

/// Resolves the final [`accesskit::Role`] for `id` in `store`, combining
/// [`nativeview_engine::semantics::resolve_node_role`] with `nv.text_input` role refinement.
#[inline]
pub fn resolve_node_role(
    store: &NodeStore,
    id: NodeId,
    is_display_none: impl Fn(NodeId) -> bool,
) -> Role {
    let resolved = semantics::resolve_node_role(store, id, is_display_none);
    if id != NodeId::ROOT
        && let Some(ti) = store.try_row::<TextInput>(id)
    {
        if ti.secure() || ti.input_kind() == InputKind::Password {
            return Role::PasswordInput;
        }
        if resolved == ResolvedRole::GENERIC || resolved.aria == Some(AriaRole::TextBox) {
            return text_input_role(ti);
        }
    }
    resolved_role_to_accesskit(resolved)
}
