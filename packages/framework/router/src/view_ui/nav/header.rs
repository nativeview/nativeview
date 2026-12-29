//! Router-scoped screen chrome registry and reactive registration/reader hooks
//! ([`use_screen_chrome`], [`use_screen_chrome_static`], [`use_active_screen_chrome`]).

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{
    create_effect, on_cleanup, try_use_context, Memo, ReadSignal, ScopeId, Signal,
};

use crate::route::Routable;
use crate::stack::ViewId;

use super::chrome::{BackHistoryEntry, ResolvedScreenChrome, ScreenChrome, ToolbarPlacement};
use super::leave::CurrentView;
use super::lifecycle::try_use_is_focused;
use super::ops::try_use_router;
use super::Navigator;

const MAX_CACHED_VIEW_TITLES: usize = 64;
const MAX_BACK_HISTORY_ITEMS: usize = 16;

struct ChromeRegistration {
    id: u64,
    view: Option<CurrentView>,
    focused: Option<ReadSignal<bool>>,
    chrome: ScreenChrome,
}

struct RegistryInner {
    next_id: Cell<u64>,
    registrations: RefCell<Vec<ChromeRegistration>>,
    titles_by_view: RefCell<Vec<(ViewId, String)>>,
}

/// Router-scoped registry collecting reactive [`ScreenChrome`] declarations from mounted screens.
#[derive(Clone)]
pub(crate) struct ScreenChromeRegistry {
    rev: Signal<u64>,
    inner: Rc<RegistryInner>,
}

impl ScreenChromeRegistry {
    pub(crate) fn new_in_scope(scope: ScopeId) -> Self {
        Self {
            rev: Signal::new_in_scope(scope, 0),
            inner: Rc::new(RegistryInner {
                next_id: Cell::new(0),
                registrations: RefCell::new(Vec::new()),
                titles_by_view: RefCell::new(Vec::new()),
            }),
        }
    }

    fn bump(&self) {
        if let Ok(cur) = self.rev.try_peek() {
            let _ = self.rev.try_set(cur.wrapping_add(1));
        }
    }

    fn cache_view_title(&self, view: ViewId, title: &str) {
        let mut cache = self.inner.titles_by_view.borrow_mut();
        cache.retain(|(v, _)| *v != view);
        cache.push((view, title.to_owned()));
        if cache.len() > MAX_CACHED_VIEW_TITLES {
            cache.remove(0);
        }
    }

    fn clear_cached_view_title(&self, view: ViewId) {
        self.inner.titles_by_view.borrow_mut().retain(|(v, _)| *v != view);
    }

    fn cached_title(&self, view: ViewId) -> Option<String> {
        self.inner
            .titles_by_view
            .borrow()
            .iter()
            .rev()
            .find(|(v, _)| *v == view)
            .map(|(_, t)| t.clone())
    }

    fn register(
        &self,
        view: Option<CurrentView>,
        focused: Option<ReadSignal<bool>>,
        chrome: ScreenChrome,
    ) -> u64 {
        let id = self.inner.next_id.get().wrapping_add(1).max(1);
        self.inner.next_id.set(id);
        if let (Some(v), Some(title)) = (view.and_then(CurrentView::peek), chrome.title.as_deref()) {
            self.cache_view_title(v, title);
        }
        self.inner.registrations.borrow_mut().push(ChromeRegistration {
            id,
            view,
            focused,
            chrome,
        });
        self.bump();
        id
    }

    fn update(&self, id: u64, chrome: ScreenChrome) {
        let mut regs = self.inner.registrations.borrow_mut();
        if let Some(reg) = regs.iter_mut().find(|r| r.id == id) {
            if let Some(v) = reg.view.and_then(CurrentView::peek) {
                match chrome.title.as_deref() {
                    Some(title) => self.cache_view_title(v, title),
                    None => self.clear_cached_view_title(v),
                }
            }
            if reg.chrome != chrome {
                reg.chrome = chrome;
                drop(regs);
                self.bump();
            }
        }
    }

    fn unregister(&self, id: u64) {
        let before = self.inner.registrations.borrow().len();
        self.inner.registrations.borrow_mut().retain(|r| r.id != id);
        if self.inner.registrations.borrow().len() < before {
            self.bump();
        }
    }

    /// Resolves the active navigation bar chrome for `nav`. Tracks both navigation revisions and
    /// screen chrome registrations/focus changes.
    pub(crate) fn resolve<R: Routable>(&self, nav: Navigator<R>) -> ResolvedScreenChrome {
        let _ = self.rev.get();
        let _ = nav.rev.get();
        let active_entry = nav.current_entry();
        let active_modal = nav.top_modal_entry();
        let active_views = active_modal
            .as_ref()
            .map_or(&active_entry.views, |m| &m.views);
        let active_route = active_modal
            .as_ref()
            .map_or(&active_entry.route, |m| &m.route);

        let selected = self
            .inner
            .registrations
            .borrow()
            .iter()
            .rev()
            .find(|reg| {
                let is_focused = reg
                    .focused
                    .is_none_or(|sig| sig.try_read().unwrap_or(false));
                let matches_view = reg
                    .view
                    .and_then(CurrentView::peek)
                    .is_none_or(|v| active_views.contains(&v));
                is_focused && matches_view
            })
            .map(|reg| reg.chrome.clone())
            .unwrap_or_default();

        if let (Some(v), Some(t)) = (active_views.last().copied(), selected.title.as_deref()) {
            self.cache_view_title(v, t);
        }

        let title = selected
            .title
            .as_deref()
            .map(str::to_owned)
            .or_else(|| active_route.document_title().map(Cow::into_owned))
            .unwrap_or_default();

        let back_entries = nav.back_stack_entries();
        let mut back_history = Vec::with_capacity(back_entries.len().min(MAX_BACK_HISTORY_ITEMS));
        for (idx, entry) in back_entries
            .iter()
            .rev()
            .take(MAX_BACK_HISTORY_ITEMS)
            .enumerate()
        {
            let entry_title = entry
                .views
                .last()
                .and_then(|v| {
                    self.inner
                        .registrations
                        .borrow()
                        .iter()
                        .rev()
                        .find(|r| r.view.and_then(CurrentView::peek) == Some(*v))
                        .and_then(|r| r.chrome.title.as_deref().map(str::to_owned))
                        .or_else(|| self.cached_title(*v))
                })
                .or_else(|| entry.route.document_title().map(Cow::into_owned))
                .unwrap_or_else(|| entry.route.to_path());
            back_history.push(BackHistoryEntry {
                entry_id: entry.entry_id,
                steps_back: idx + 1,
                title: entry_title,
                path: entry.route.to_path(),
            });
        }

        let can_go_back = nav.can_go_back();
        let back_button_title = if !can_go_back || selected.back_button_hidden {
            None
        } else {
            selected
                .back_button_title
                .as_deref()
                .map(str::to_owned)
                .or_else(|| {
                    back_history
                        .first()
                        .map(|e| e.title.clone())
                        .filter(|t| !t.is_empty())
                })
                .or_else(|| Some("Back".to_owned()))
        };

        let mut leading_items = Vec::new();
        let mut trailing_items = Vec::new();
        let mut principal_items = Vec::new();
        let mut bottom_items = Vec::new();
        for item in selected.toolbar {
            match item.placement {
                ToolbarPlacement::Leading => leading_items.push(item),
                ToolbarPlacement::Trailing => trailing_items.push(item),
                ToolbarPlacement::Principal => principal_items.push(item),
                ToolbarPlacement::BottomBar => bottom_items.push(item),
            }
        }

        ResolvedScreenChrome {
            tab_bar_hide_on_keyboard: selected.tab_bar_hide_on_keyboard,
            tab_bar_minimize_behavior: selected.tab_bar_minimize_behavior,
            title,
            subtitle: selected.subtitle.map(Cow::into_owned),
            large_title: selected.large_title,
            transparent: selected.transparent,
            vibrancy: selected.vibrancy,
            hidden: selected.hidden,
            can_go_back,
            back_button_hidden: selected.back_button_hidden,
            back_button_title,
            back_history,
            leading_items,
            trailing_items,
            principal_items,
            bottom_items,
            searchable: selected.searchable,
        }
    }
}

/// Reactively registers per-screen navigation chrome (title, large-title mode, toolbar items,
/// `.searchable` config) for the enclosing screen. Automatically cleans up on unmount and yields
/// immediately on blur so nested or background screens never leak headers.
pub fn use_screen_chrome(chrome: impl Fn() -> ScreenChrome + 'static) {
    let Some(registry) = try_use_context::<ScreenChromeRegistry>() else {
        return;
    };
    let view = try_use_context::<CurrentView>();
    let focused = try_use_is_focused();
    let reg_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));

    let reg_for_effect = registry.clone();
    let id_for_effect = Rc::clone(&reg_id);
    create_effect(move || {
        let next = chrome();
        if let Some(id) = id_for_effect.get() {
            reg_for_effect.update(id, next);
        } else {
            let id = reg_for_effect.register(view, focused, next);
            id_for_effect.set(Some(id));
        }
    });

    on_cleanup(move || {
        if let Some(id) = reg_id.get() {
            registry.unregister(id);
        }
    });
}

/// Registers static [`ScreenChrome`] for the enclosing screen with automatic cleanup on unmount.
pub fn use_screen_chrome_static(chrome: ScreenChrome) {
    let Some(registry) = try_use_context::<ScreenChromeRegistry>() else {
        return;
    };
    let view = try_use_context::<CurrentView>();
    let focused = try_use_is_focused();
    let id = registry.register(view, focused, chrome);
    on_cleanup(move || {
        registry.unregister(id);
    });
}

/// Returns a reactive [`Memo<ResolvedScreenChrome>`] computing the active screen's navigation bar
/// title, derived back-button label, back-history menu entries, toolbar items, and `.searchable`
/// configuration. Falls back to an empty default chrome if called outside a router scope.
pub fn use_active_screen_chrome<R: Routable>() -> Memo<ResolvedScreenChrome> {
    try_use_active_screen_chrome::<R>()
        .unwrap_or_else(|| Memo::new(ResolvedScreenChrome::default))
}

/// Fallible variant of [`use_active_screen_chrome`].
pub fn try_use_active_screen_chrome<R: Routable>() -> Option<Memo<ResolvedScreenChrome>> {
    let nav = try_use_router::<R>()?;
    let registry = try_use_context::<ScreenChromeRegistry>()?;
    Some(Memo::new(move || registry.resolve(nav)))
}
