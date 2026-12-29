//! Tier-2 portable zero-linker dev component constructor registration for `nativeview-ui`
//! (`origins` feature only).
//!
//! Invoked automatically once on [`crate::UiProvider`] or [`crate::ThemeProvider`] mount, and
//! publicly callable as [`register_dev_components`]. Respects every optional Cargo feature flag so
//! `[INV:ui-minimal-deps]` and `[INV:wasm-guest-zero-web-sys]` remain intact.

use core::sync::atomic::{AtomicBool, Ordering};

static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Registers all concrete `nativeview-primitives` and `nativeview-ui` components enabled by the
/// active Cargo features into `nativeview_view::origins::template`.
///
/// Idempotent and thread-safe; subsequent calls are a single relaxed atomic load.
pub fn register_dev_components() {
    if REGISTERED.load(Ordering::Relaxed) || REGISTERED.swap(true, Ordering::AcqRel) {
        return;
    }

    nativeview_primitives::register_dev_components();

    // Unconditional `nativeview-ui` components
    crate::TimePicker::__nv_register_dev_component();
    crate::DiffView::__nv_register_dev_component();
    crate::PrintPreview::__nv_register_dev_component();
    crate::DocumentReader::__nv_register_dev_component();
    crate::FilterBar::__nv_register_dev_component();
    crate::Badge::__nv_register_dev_component();
    crate::Draggable::__nv_register_dev_component();
    crate::DropZone::__nv_register_dev_component();
    crate::Form::__nv_register_dev_component();
    crate::RangeSlider::__nv_register_dev_component();
    crate::RotaryDial::__nv_register_dev_component();
    crate::Slider::__nv_register_dev_component();
    crate::Stepper::__nv_register_dev_component();
    crate::SuggestionBar::__nv_register_dev_component();
    crate::Card::__nv_register_dev_component();
    crate::CardHeader::__nv_register_dev_component();
    crate::CardTitle::__nv_register_dev_component();
    crate::CardDescription::__nv_register_dev_component();
    crate::CardContent::__nv_register_dev_component();
    crate::CardFooter::__nv_register_dev_component();
    crate::Collapsible::__nv_register_dev_component();
    crate::FoldableProvider::__nv_register_dev_component();
    crate::TwoPaneFoldable::__nv_register_dev_component();
    crate::KeyboardAccessoryView::__nv_register_dev_component();
    crate::KeyboardAvoidingView::__nv_register_dev_component();
    crate::KeyboardStickyView::__nv_register_dev_component();
    crate::KeyboardToolbar::__nv_register_dev_component();
    crate::KeyboardToolbarPrev::__nv_register_dev_component();
    crate::KeyboardToolbarNext::__nv_register_dev_component();
    crate::KeyboardToolbarContent::__nv_register_dev_component();
    crate::KeyboardToolbarDone::__nv_register_dev_component();
    crate::Stack::__nv_register_dev_component();
    crate::Row::__nv_register_dev_component();
    crate::ScaledRow::__nv_register_dev_component();
    crate::Col::__nv_register_dev_component();
    crate::ZStack::__nv_register_dev_component();
    crate::Spacer::__nv_register_dev_component();
    crate::Navbar::__nv_register_dev_component();
    crate::AppShell::__nv_register_dev_component();
    crate::Separator::__nv_register_dev_component();
    crate::SplitPane::__nv_register_dev_component();
    crate::TitlebarInsetsProvider::__nv_register_dev_component();
    crate::WindowTitlebar::__nv_register_dev_component();
    crate::Toolbar::__nv_register_dev_component();
    crate::ToolbarGroup::__nv_register_dev_component();
    crate::LiveFeedBanner::__nv_register_dev_component();
    crate::FacetRail::__nv_register_dev_component();
    crate::Pagination::__nv_register_dev_component();
    crate::AttributedText::__nv_register_dev_component();
    crate::TextSpan::__nv_register_dev_component();
    crate::DiffSpan::__nv_register_dev_component();
    crate::Avatar::__nv_register_dev_component();
    crate::AvatarGroup::__nv_register_dev_component();
    crate::SegmentedControl::__nv_register_dev_component();
    crate::StageBoard::__nv_register_dev_component();
    crate::StatusStrip::__nv_register_dev_component();
    crate::Sparkline::__nv_register_dev_component();
    crate::TableHeaderCell::__nv_register_dev_component();
    crate::TableCell::__nv_register_dev_component();
    crate::Table::__nv_register_dev_component();
    crate::TableHead::__nv_register_dev_component();
    crate::TableBody::__nv_register_dev_component();
    crate::TableFoot::__nv_register_dev_component();
    crate::TableRow::__nv_register_dev_component();
    crate::VersionTimeline::__nv_register_dev_component();
    crate::TimeTravelInspector::__nv_register_dev_component();
    crate::Marquee::__nv_register_dev_component();
    crate::Wizard::__nv_register_dev_component();
    crate::ComponentWorkbench::__nv_register_dev_component();
    crate::UiProvider::__nv_register_dev_component();
    crate::RecipeThemeProvider::__nv_register_dev_component();
    crate::ThemeProvider::__nv_register_dev_component();

    #[cfg(feature = "ai")]
    {
        crate::AiProviderScope::__nv_register_dev_component();
        crate::ReplySuggestions::__nv_register_dev_component();
    }

    #[cfg(feature = "animated-icons")]
    crate::AnimatedIcon::__nv_register_dev_component();

    #[cfg(feature = "button")]
    {
        crate::ErrorBoundary::__nv_register_dev_component();
        crate::Button::__nv_register_dev_component();
        crate::IconButton::__nv_register_dev_component();
        crate::NativeButton::__nv_register_dev_component();
        crate::Pressable::__nv_register_dev_component();
        crate::AttachmentList::__nv_register_dev_component();
        crate::AttachmentPicker::__nv_register_dev_component();
        crate::RadioGroup::__nv_register_dev_component();
        crate::TabsRoot::__nv_register_dev_component();
        crate::TabList::__nv_register_dev_component();
        crate::TabTrigger::__nv_register_dev_component();
        crate::TabPanel::__nv_register_dev_component();
        crate::FormSubmitButton::__nv_register_dev_component();
    }

    #[cfg(all(feature = "button", feature = "toggle"))]
    crate::ThemeStudio::__nv_register_dev_component();

    #[cfg(feature = "charts")]
    crate::ChartView::__nv_register_dev_component();

    #[cfg(feature = "checkbox")]
    {
        crate::Checkbox::__nv_register_dev_component();
        crate::NativeCheckbox::__nv_register_dev_component();
    }

    #[cfg(feature = "color-picker")]
    crate::NativeColorPicker::__nv_register_dev_component();

    #[cfg(feature = "date-picker")]
    crate::NativeDatePicker::__nv_register_dev_component();

    #[cfg(feature = "date-text")]
    crate::DateText::__nv_register_dev_component();

    #[cfg(feature = "dial")]
    crate::Dial::__nv_register_dev_component();

    #[cfg(feature = "gauge")]
    crate::Gauge::__nv_register_dev_component();

    #[cfg(feature = "icons")]
    crate::Icon::__nv_register_dev_component();

    #[cfg(feature = "image")]
    {
        crate::Image::__nv_register_dev_component();
        crate::MediaHeader::__nv_register_dev_component();
    }

    #[cfg(feature = "linking")]
    crate::Link::__nv_register_dev_component();

    #[cfg(feature = "motion")]
    {
        crate::Disclosure::__nv_register_dev_component();
        crate::Accordion::__nv_register_dev_component();
    }

    #[cfg(feature = "overlays")]
    {
        crate::DatePicker::__nv_register_dev_component();
        crate::DateRangePicker::__nv_register_dev_component();
        crate::IslandToastViewport::__nv_register_dev_component();
        crate::ToastProvider::__nv_register_dev_component();
        crate::ToastViewport::__nv_register_dev_component();
        crate::TooltipGroup::__nv_register_dev_component();
        crate::Tooltip::__nv_register_dev_component();
        crate::BottomSheet::__nv_register_dev_component();
        crate::ContextMenu::__nv_register_dev_component();
        crate::Dialog::__nv_register_dev_component();
        crate::DropdownMenu::__nv_register_dev_component();
        crate::HoverCardGroup::__nv_register_dev_component();
        crate::HoverCard::__nv_register_dev_component();
        crate::Popover::__nv_register_dev_component();
        crate::SheetDock::__nv_register_dev_component();
        crate::Sheet::__nv_register_dev_component();
        crate::Select::__nv_register_dev_component();
    }

    #[cfg(all(feature = "overlays", feature = "text-input"))]
    crate::Combobox::__nv_register_dev_component();

    #[cfg(all(feature = "overlays", feature = "virtual-list", feature = "text-input"))]
    crate::CommandPalette::__nv_register_dev_component();

    #[cfg(feature = "progress")]
    crate::Progress::__nv_register_dev_component();

    #[cfg(feature = "segmented-control")]
    crate::NativeSegmentedControl::__nv_register_dev_component();

    #[cfg(feature = "select")]
    crate::NativeSelect::__nv_register_dev_component();

    #[cfg(feature = "shortcuts")]
    {
        crate::ShortcutHint::__nv_register_dev_component();
        crate::ShortcutProvider::__nv_register_dev_component();
        crate::ShortcutScope::__nv_register_dev_component();
    }

    #[cfg(feature = "slider")]
    crate::NativeSlider::__nv_register_dev_component();

    #[cfg(feature = "stepper")]
    crate::NativeStepper::__nv_register_dev_component();

    #[cfg(feature = "text-input")]
    {
        crate::AutoResizeTextarea::__nv_register_dev_component();
        crate::EmojiPicker::__nv_register_dev_component();
        crate::FormField::__nv_register_dev_component();
        crate::InlineEdit::__nv_register_dev_component();
        crate::Input::__nv_register_dev_component();
        crate::InputMask::__nv_register_dev_component();
        crate::PinInput::__nv_register_dev_component();
        crate::NativeTextInput::__nv_register_dev_component();
        crate::FormHiddenField::__nv_register_dev_component();
    }

    #[cfg(feature = "time-picker")]
    crate::NativeTimePicker::__nv_register_dev_component();

    #[cfg(feature = "toggle")]
    {
        crate::Switch::__nv_register_dev_component();
        crate::NativeSwitch::__nv_register_dev_component();
    }

    #[cfg(feature = "virtual-list")]
    {
        crate::CodeEditor::__nv_register_dev_component();
    }
}
