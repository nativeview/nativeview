//! Compiled starter blocks over `nativeview-ui` and `nativeview-primitives`.

pub mod ai_chat_thread;
pub mod auth_card;
pub mod command_dialog;
pub mod dashboard_shell;
pub mod data_table_view;
pub mod file_dropzone;
pub mod pricing_card;
pub mod settings_panel;
pub mod sidebar_shell;

pub use ai_chat_thread::{AiChatThread, ChatMessage};
pub use auth_card::AuthCard;
pub use command_dialog::{CommandDialog, CommandEntry};
pub use dashboard_shell::{DashboardMetric, DashboardShell};
pub use data_table_view::{
    filter_and_sort_rows, DataTableRow, DataTableSortColumn, DataTableView, SortDirection,
};
pub use file_dropzone::FileDropzone;
pub use pricing_card::{
    format_see_all_features, partition_features, resolve_active_cycle, BillingCycle, PricingCard,
    PricingFeature,
};
pub use settings_panel::SettingsPanel;
pub use sidebar_shell::SidebarShell;
