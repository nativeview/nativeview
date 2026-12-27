//! The views: the bar, the frame of a project, the list of documents, and the pane beside it.

use std::cell::Cell;

use nativeview_abi::FlexAlign;
use nativeview_reactive::{spawn, LocalSignal, Signal};
use nativeview_router::{
    use_leave_guard_while, use_router, use_search_param, use_url_state, LeaveAttempt, Link, Outlet, RetentionPolicy,
    RouterProvider,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, ScrollAxes};
use nativeview_ui::{use_theme, Button, ButtonVariant, Input, Skin, ThemeConfig, ThemeProvider};
use nativeview_view::{view, AnyView, AriaProps, Match, Node, ScrollProps, Show, Text, View};

use crate::routes::{AppRoute, ProjectPage, Tab};

/// How long the documents take to load, standing in for a server.
const LOADING_MS: u32 = 250;

thread_local! {
    /// Views built so far, by name, for the tests in the browser.
    static BUILT: Cell<[u32; 4]> = const { Cell::new([0; 4]) };
}

fn built(view: usize) {
    BUILT.with(|b| {
        let mut counts = b.get();
        counts[view] += 1;
        b.set(counts);
    });
}

/// How often the shell, a project frame, a page and a pane were built.
#[must_use]
pub fn built_views() -> [u32; 4] {
    BUILT.with(Cell::get)
}

/// The app, in the router `configure` prepares (with the browser's history on the Web).
pub fn workspace(
    configure: impl FnOnce(RouterProvider<AppRoute>) -> RouterProvider<AppRoute> + 'static,
) -> impl View {
    let router = RouterProvider::new(AppRoute::Home, |route: &AppRoute| match route {
        AppRoute::Home => AnyView::new(home()),
        AppRoute::Project { id, .. } => AnyView::new(project_frame(*id)),
        AppRoute::NotFound { path } => {
            AnyView::new(not_found("app-not-found", path.clone().unwrap_or_default()))
        }
    })
    .retention(RetentionPolicy::Unmount);
    let router = configure(router).child(nativeview_view::LazyChildren::new(shell));
    view! {
        ThemeProvider(config: ThemeConfig::new(Skin::Precision)) {
            { router }
        }
    }
}

fn shell() -> impl View {
    built(0);
    let nav = use_router::<AppRoute>();
    Node::new()
        .style(|| TypedStyle::col().width_pct(100.0).height_pct(100.0).bg(use_theme().surface.canvas))
        .child(
            Node::new()
                .test_id("bar")
                .style(|| {
                    let t = use_theme();
                    TypedStyle::row()
                        .align(FlexAlign::Center)
                        .flex_shrink(0.0)
                        .gap(16.0)
                        .padding(12.0)
                        .bg(t.surface.raised)
                })
                .child(link("nav-home", AppRoute::Home, "Home"))
                .child(link("nav-p1", documents_of(1), "Project 1"))
                .child(link("nav-p2", documents_of(2), "Project 2"))
                .child(
                    Text(move || {
                        let _ = nav.rev_signal().get();
                        nav.current_link()
                    })
                    .test_id("address")
                    .style(|| TypedStyle::new().font_size(12.0).color(use_theme().text.secondary)),
                ),
        )
        .child(Node::new().style(TypedStyle::col().flex_1().min_height_px(0.0)).child(Outlet::new()))
}

fn documents_of(id: u32) -> AppRoute {
    AppRoute::Project { id, page: ProjectPage::Documents { document: None, tab: Tab::Details } }
}

fn link(id: &'static str, to: AppRoute, label: &'static str) -> impl View {
    Link::new(to, Text(label).style(|| TypedStyle::new().font_weight(600).color(use_theme().text.primary)))
        .style(TypedStyle::new().flex_shrink(0.0))
        .test_id(id)
}

fn home() -> impl View {
    Text("Pick a project.")
        .test_id("home")
        .style(|| TypedStyle::new().padding(16.0).color(use_theme().text.primary))
}

fn not_found(id: &'static str, path: String) -> impl View {
    Text(format!("Nothing at “{path}”."))
        .test_id(id)
        .style(|| TypedStyle::new().padding(16.0).color(use_theme().text.primary))
}

/// Everything that stays while pages inside of the project change.
fn project_frame(id: u32) -> impl View {
    built(1);
    let page_link = |test_id: &'static str, page: ProjectPage, label: &'static str| {
        link(test_id, AppRoute::Project { id, page }, label)
    };
    Node::new()
        .test_id("project")
        .style(TypedStyle::col().flex_1().min_height_px(0.0).width_pct(100.0))
        .child(
            Node::new()
                .style(TypedStyle::row().align(FlexAlign::Center).flex_shrink(0.0).gap(12.0).padding(12.0))
                .child(
                    Text(format!("Project {id}"))
                        .test_id("project-title")
                        .style(|| {
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .font_size(18.0)
                                .font_weight(700)
                                .color(use_theme().text.primary)
                        }),
                )
                .child(page_link("page-overview", ProjectPage::Overview, "Overview"))
                .child(page_link(
                    "page-documents",
                    ProjectPage::Documents { document: None, tab: Tab::Details },
                    "Documents",
                ))
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_1().min_width_px(0.0).max_width_px(320.0))
                        .child(
                            Input::new()
                                .test_id("frame-input")
                                .accessibility_label("Search in project")
                                .placeholder("Search in project"),
                        ),
                ),
        )
        .child(
            Node::new().style(TypedStyle::col().flex_1().min_height_px(0.0)).child(
                // #region nested
                Outlet::nested(
                    |route: &mut AppRoute| match route {
                        AppRoute::Project { page, .. } => Some(page),
                        _ => None,
                    },
                    move |page: &ProjectPage| {
                        built(2);
                        match page {
                            ProjectPage::Overview => AnyView::new(
                                Text(format!("All about project {id}."))
                                    .test_id("overview")
                                    .style(|| TypedStyle::new().padding(16.0).color(use_theme().text.primary)),
                            ),
                            ProjectPage::Documents { .. } => AnyView::new(documents_page()),
                            ProjectPage::NotFound { path } => AnyView::new(not_found(
                                "page-not-found",
                                path.clone().unwrap_or_default(),
                            )),
                        }
                    },
                )
                .retention(RetentionPolicy::Unmount),
                // #endregion nested
            ),
        )
}

// #region parts
/// The document open in the right pane.
fn open_document(page: &mut ProjectPage) -> Option<&mut Option<String>> {
    match page {
        ProjectPage::Documents { document, .. } => Some(document),
        _ => None,
    }
}

fn open_tab(page: &mut ProjectPage) -> Option<&mut Tab> {
    match page {
        ProjectPage::Documents { tab, .. } => Some(tab),
        _ => None,
    }
}
// #endregion parts

fn documents_page() -> impl View {
    let loaded = LocalSignal::new(false);
    spawn(async move {
        nativeview_timer::sleep_ms(LOADING_MS).await;
        loaded.set(true);
    });
    Node::new()
        .test_id("documents")
        .style(TypedStyle::row().flex_1().min_height_px(0.0).width_pct(100.0))
        .child(document_list(loaded))
        .child(document_pane())
}

/// Names with characters an address has to escape.
fn document_names() -> impl Iterator<Item = String> {
    ["Plan & budget", "100% ready?", "a/b #1", "Überblick 日本"]
        .into_iter()
        .map(str::to_owned)
        .chain((1..=600).map(|n| format!("Document {n}")))
}

fn document_list(loaded: LocalSignal<bool>) -> impl View {
    let selected = use_url_state(open_document);
    Node::new()
        .test_id("list")
        .with(ScrollProps::new().axes(ScrollAxes::Vertical))
        .style(TypedStyle::col().width_px(280.0).max_width_pct(40.0).flex_shrink(0.0).height_pct(100.0))
        .child(Match::new(loaded, move |loaded: &bool| {
            if !*loaded {
                return vec![AnyView::new(
                    Text("Loading…")
                        .test_id("loading")
                        .style(|| TypedStyle::new().padding(12.0).color(use_theme().text.secondary)),
                )];
            }
            document_names().map(|name| AnyView::new(document_row(name, selected))).collect()
        }))
}

// #region selection
fn document_row(
    name: String,
    selected: nativeview_router::UrlState<ProjectPage, Option<String>>,
) -> impl View {
    let (shown, pressed) = (name.clone(), name.clone());
    Node::new()
        .test_id(format!("row-{name}"))
        .on_press(move |_| {
            selected.set(Some(pressed.clone()));
        })
        .style(move || {
            let t = use_theme();
            let style = TypedStyle::row().flex_shrink(0.0).height_px(32.0).padding_x(12.0).align(FlexAlign::Center);
            if selected.get().as_deref() == Some(shown.as_str()) { style.bg(t.surface.raised) } else { style }
        })
        .child(Text(name).style(|| TypedStyle::new().color(use_theme().text.primary)))
}
// #endregion selection

fn document_pane() -> impl View {
    // #region search
    let selected = use_search_param::<ProjectPage>("doc");
    let title = Text(move || selected.get().unwrap_or_else(|| "Nothing selected".into()));
    // #endregion search
    let tab = use_url_state(open_tab);
    let tab_button = move |id: &'static str, to: Tab, label: &'static str| {
        Button::new()
            .test_id(id)
            .variant(move || if tab.get() == to { ButtonVariant::Primary } else { ButtonVariant::Secondary })
            .on_press(move |_| {
                tab.push(to);
            })
            .children(Text(label))
    };
    Node::new()
        .test_id("pane")
        .style(TypedStyle::col().flex_1().gap(12.0).padding(12.0).min_height_px(0.0).min_width_px(0.0))
        .child(
            title
                .test_id("pane-title")
                .style(|| TypedStyle::new().font_size(16.0).font_weight(700).color(use_theme().text.primary)),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().gap(8.0))
                .child(tab_button("tab-details", Tab::Details, "Details"))
                .child(tab_button("tab-notes", Tab::Notes, "Notes")),
        )
        .child(Match::new(
            // Notes belong to a document: another one has its own.
            move || match tab.get() {
                Tab::Details => None,
                Tab::Notes => Some(selected.get()),
            },
            move |notes_of: &Option<Option<String>>| {
                built(3);
                match notes_of {
                    None => AnyView::new(details()),
                    Some(document) => AnyView::new(notes(document.clone())),
                }
            },
        ))
}

fn details() -> impl View {
    Node::new()
        .test_id("details")
        .with(ScrollProps::new().axes(ScrollAxes::Vertical))
        .style(TypedStyle::col().flex_1().min_height_px(0.0).width_pct(100.0))
        .child(
            (1..=80)
                .map(|line| {
                    AnyView::new(
                        Text(format!("Line {line}"))
                            .style(|| TypedStyle::new().flex_shrink(0.0).padding(6.0).color(use_theme().text.secondary)),
                    )
                })
                .collect::<Vec<_>>(),
        )
}

/// Notes are saved with a button; until then leaving asks.
fn notes(of: Option<String>) -> impl View {
    let dirty = Signal::new(false);
    let question: LocalSignal<Option<LeaveAttempt>> = LocalSignal::new(None);
    // #region leave
    use_leave_guard_while(
        move |page: &ProjectPage| {
            matches!(page, ProjectPage::Documents { tab: Tab::Notes, document } if *document == of)
        },
        move || dirty.get(),
        move |attempt| question.set(Some(attempt)),
    );
    // #endregion leave
    Node::new()
        .test_id("notes")
        .style(TypedStyle::col().align(FlexAlign::FlexStart).gap(8.0))
        .child(Node::new().style(TypedStyle::new().width_pct(100.0)).child(
            Input::new()
                .test_id("notes-input")
                .multiline(true)
                .label("Notes")
                .on_change(move |_text: String| dirty.set(true)),
        ))
        .child(
            Button::new()
                .test_id("notes-save")
                .disabled(move || !dirty.get())
                .on_press(move |_| dirty.set(false))
                .children(Text("Save")),
        )
        .child(Show::new(move || question.with(Option::is_some), move || leave_question(question)))
}

fn leave_question(question: LocalSignal<Option<LeaveAttempt>>) -> impl View {
    Node::new()
        .test_id("leave-question")
        .aria(AriaProps::new().role(AriaRole::AlertDialog).label("Leave without saving?"))
        .style(|| {
            let t = use_theme();
            TypedStyle::row().align(FlexAlign::Center).gap(8.0).padding(12.0).radius(8.0).bg(t.surface.raised)
        })
        .child(Text("Leave without saving?").style(|| TypedStyle::new().color(use_theme().text.primary)))
        .child(
            Button::new()
                .test_id("leave-stay")
                .variant(ButtonVariant::Secondary)
                .on_press(move |_| question.set(None))
                .children(Text("Keep editing")),
        )
        .child(
            Button::new()
                .test_id("leave-discard")
                .on_press(move |_| {
                    if let Some(attempt) = question.get() {
                        question.set(None);
                        attempt.proceed();
                    }
                })
                .children(Text("Discard")),
        )
}
