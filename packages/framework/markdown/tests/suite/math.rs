use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_markdown::{MarkdownView, StreamingMarkdownHandle, StreamingMarkdownView};
use nativeview_store::{Length, NodeStore};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    Accessibility, AriaRole, Direction, JustifyContent, Layout, Overflow, TextContent, Visual,
};
use nativeview_tables::TestIdExt;
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::ReactiveSurface;

fn collect_all_text(store: &NodeStore) -> String {
    let mut out = String::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            out.push_str(t.text());
            out.push('\n');
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

#[test]
fn markdown_view_and_streaming_render_block_and_inline_math() {
    let src = "\
Pythagoras: $x^2 + y^2 = z^2$ (not $5 or $10).

$$
\\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}
$$
";
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned())
                .scope_prefix("math".to_owned())
                .test_id(Some("md-math-article".to_owned())),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit math MarkdownView");

    let store = surface.store();
    assert!(store.get_by_test_id("md-math-article").is_ok());
    assert!(store.get_by_test_id("docs-math-block-math-1").is_ok());
    assert!(store.get_by_test_id("docs-inline-math").is_ok());

    let all_text = collect_all_text(store);
    assert!(all_text.contains("(not $5 or $10)."));

    #[cfg(feature = "math")]
    {
        let inline_math_id = store
            .get_by_test_id("docs-inline-math")
            .expect("inline MathView node");
        let inline_aria = store
            .try_row::<Accessibility>(inline_math_id)
            .expect("inline MathView accessibility");
        assert_eq!(inline_aria.role(), Some(AriaRole::Image));
        assert!(!inline_aria.hidden());
        assert_eq!(
            inline_aria.label(),
            "x squared plus y squared equals z squared"
        );

        let block_math_id = store
            .get_by_test_id("docs-math-view-math-1")
            .expect("display MathView node");
        let block_aria = store
            .try_row::<Accessibility>(block_math_id)
            .expect("display MathView accessibility");
        assert_eq!(block_aria.role(), Some(AriaRole::Image));
        assert!(!block_aria.hidden());
        assert!(block_aria
            .label()
            .contains("square root of b squared minus 4 a c"));

        for math_root in [inline_math_id, block_math_id] {
            let hidden_child = store
                .children(math_root)
                .iter()
                .copied()
                .find(|&cid| {
                    store
                        .try_row::<Accessibility>(cid)
                        .is_some_and(|a| a.hidden())
                });
            assert!(hidden_child.is_some());
        }
    }

    #[cfg(not(feature = "math"))]
    {
        let block_id = store
            .get_by_test_id("docs-math-block-math-1")
            .expect("fallback math block");
        let block_aria = store
            .try_row::<Accessibility>(block_id)
            .expect("fallback math block aria");
        assert_eq!(block_aria.role(), Some(AriaRole::Code));
        assert!(block_aria
            .label()
            .contains(r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"));

        let inline_id = store
            .get_by_test_id("docs-inline-math")
            .expect("fallback inline math");
        let inline_aria = store
            .try_row::<Accessibility>(inline_id)
            .expect("fallback inline math aria");
        assert_eq!(inline_aria.role(), Some(AriaRole::Code));
        assert!(all_text.contains("x^2 + y^2 = z^2"));
    }

    let handle = StreamingMarkdownHandle::new();
    let handle_for_view = handle.clone();
    let mut stream_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new()
            .theme(theme)
            .children(StreamingMarkdownView::new(handle_for_view.clone()))
    });
    let mut stream_backend = HeadlessBackend::new();
    let _ = handle.push_chunk("$$\nE = mc^2\n");
    assert_eq!(handle.committed_len(), 0);
    assert_eq!(handle.tail_len(), 1);
    stream_surface
        .commit_to(FrameId(1), &mut stream_backend)
        .expect("stream tail math commit");

    let _ = handle.push_chunk("$$\n\nInline $a^2 + b^2 = c^2$.\n");
    let _ = handle.finish();
    assert_eq!(handle.committed_len(), 2);
    assert_eq!(handle.tail_len(), 0);
    stream_surface
        .commit_to(FrameId(2), &mut stream_backend)
        .expect("stream finished math commit");

    #[cfg(feature = "math")]
    {
        let has_pythagoras_label = stream_surface.store().live_nodes().any(|id| {
            stream_surface
                .store()
                .try_row::<Accessibility>(id)
                .is_some_and(|a| {
                    a.role() == Some(AriaRole::Image)
                        && a.label() == "a squared plus b squared equals c squared"
                })
        });
        assert!(has_pythagoras_label);
    }
    #[cfg(not(feature = "math"))]
    {
        let text = collect_all_text(stream_surface.store());
        assert!(text.contains("E = mc^2"));
        assert!(text.contains("a^2 + b^2 = c^2"));
    }
}

#[test]
fn markdown_math_views_enforce_ltr_under_rtl_and_safe_horizontal_scroll() {
    let src = "\
Inline $a + b = c$.

$$
\\sum_{k=1}^{n} a_k + b_k + c_k + d_k = \\int_0^\\infty f(x) \\, dx
$$
";
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned())
                .scope_prefix("rtlmath".to_owned())
                .direction(Some(LayoutDirection::Rtl))
                .test_id(Some("rtl-math-article".to_owned())),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit RTL math MarkdownView");

    let store = surface.store();
    let root_id = store
        .get_by_test_id("rtl-math-article")
        .expect("rtl math article");
    assert_eq!(
        store.try_row::<Layout>(root_id).expect("root layout").direction(),
        Direction::Rtl
    );

    let block_id = store
        .get_by_test_id("docs-math-block-rtlmath-1")
        .expect("math block container");
    let block_layout = store.try_row::<Layout>(block_id).expect("math block layout");
    assert_eq!(block_layout.direction(), Direction::Ltr);
    assert_ne!(block_layout.justify_content(), JustifyContent::Center);
    let block_visual = store.try_row::<Visual>(block_id).expect("math block visual");
    assert_eq!(block_visual.overflow_x(), Overflow::Auto);

    let inner_wrapper = store.children(block_id)[0];
    let inner_layout = store
        .try_row::<Layout>(inner_wrapper)
        .expect("inner wrapper layout");
    assert_eq!(inner_layout.direction(), Direction::Ltr);
    assert_eq!(inner_layout.margin_left(), Length::AUTO);
    assert_eq!(inner_layout.margin_right(), Length::AUTO);

    let inline_id = store
        .get_by_test_id("docs-inline-math")
        .expect("inline math node");
    assert_eq!(
        store
            .try_row::<Layout>(inline_id)
            .expect("inline math layout")
            .direction(),
        Direction::Ltr
    );

    #[cfg(feature = "math")]
    {
        let math_view_id = store
            .get_by_test_id("docs-math-view-rtlmath-1")
            .expect("display MathView node");
        assert_eq!(
            store
                .try_row::<Layout>(math_view_id)
                .expect("MathView layout")
                .direction(),
            Direction::Ltr
        );
        let inline_wrapper = store.parent(inline_id).expect("inline math wrapper");
        assert_eq!(
            store
                .try_row::<Layout>(inline_wrapper)
                .expect("inline wrapper layout")
                .direction(),
            Direction::Ltr
        );
    }
}
