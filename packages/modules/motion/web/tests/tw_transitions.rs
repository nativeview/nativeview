//! End-to-end Web SSR integration tests for `tw!` transitions and `starting:*` entry poses.

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_motion_web::MotionWebSystem;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{cn, tw, StyleEnv, ThemeValues};

#[test]
fn tw_transition_and_starting_emits_web_ssr_css() {
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        let style = cn((
            tw!("transition-colors duration-200 delay-50 ease-out"),
            tw!("starting:opacity-0 starting:scale-95 starting:translate-y-4"),
        ))
        .resolve(&theme, &env);
        style.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("background-color 200ms ease-out 50ms")
            && ssr.style_css.contains("opacity 200ms ease-out 50ms")
            && ssr.style_css.contains("transform 200ms ease-out 50ms"),
        "tw! transition + starting:* must emit Web CSS transitions: {}",
        ssr.style_css
    );
}
