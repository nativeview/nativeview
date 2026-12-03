//! Exhaustive [`ResolvedRole`] / [`AriaRole`] projection to [`accesskit::Role`].
//!
//! Delegates all explicit and implicit node role resolution directly to
//! [`nve_tables::semantics::resolve_node_role`] (`[INV:semantic-query-a11y-parity]`) so AccessKit
//! and semantic UI testing queries share a single source of truth.

use accesskit::Role;
use nve_store::{NodeId, NodeStore};
use nve_tables::semantics::{self, NativeRole, ResolvedRole};
use nve_tables::tables::{AriaRole, TextInputRef};

/// Exhaustive 50-variant mapping from [`AriaRole`] to [`accesskit::Role`].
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
        NativeRole::PasswordInput => Role::PasswordInput,
        NativeRole::MultilineTextInput => Role::MultilineTextInput,
        NativeRole::EmailInput => Role::EmailInput,
        NativeRole::PhoneNumberInput => Role::PhoneNumberInput,
        NativeRole::UrlInput => Role::UrlInput,
        NativeRole::NumberInput => Role::NumberInput,
        NativeRole::DateInput => Role::DateInput,
        NativeRole::TimeInput => Role::TimeInput,
    }
}

/// Maps a [`TextInput`] table row's `secure`/`multiline`/`input_kind` fields to its native
/// [`accesskit::Role`].
#[inline]
pub fn text_input_role(ti: TextInputRef<'_>) -> Role {
    resolved_role_to_accesskit(semantics::text_input_resolved_role(ti))
}

/// Resolves the final [`accesskit::Role`] for `id` in `store` via the canonical
/// [`nve_tables::semantics::resolve_node_role`] engine.
#[inline]
pub fn resolve_node_role(store: &NodeStore, id: NodeId) -> Role {
    resolved_role_to_accesskit(semantics::resolve_node_role(store, id))
}
