//! A screen, and the state kept for it, only ever appears under its own address.

use super::*;

fn check(app: &mut Running, browser: &Browser, address: &str) {
    assert_eq!(browser.href(), address);
    app.check(browser).unwrap();
}

#[test]
fn back_from_an_entry_a_reload_redirected_shows_the_page_of_the_address() {
    let browser = Browser::new("/doc/1");
    let mut app = Running::open(&browser, &Setup::default());
    app.run(|nav| nav.push(App::Doc { n: 1, sel: Some(2) }).unwrap());
    drop(app);
    let setup = Setup { redirect: |to| matches!(to, App::Doc { sel: Some(_), .. }).then_some(App::Login), ..Setup::default() };
    let mut app = Running::open(&browser, &setup);
    check(&mut app, &browser, "/login");
    app.travel(&browser, -1);
    check(&mut app, &browser, "/doc/1");
}

#[test]
fn a_frame_a_reload_redirected_to_is_not_the_frame_of_the_entry_before() {
    let browser = Browser::new("/projects/7/files/1");
    let mut app = Running::open(&browser, &Setup::default());
    app.run(|nav| nav.push(file(7, 2)).unwrap());
    drop(app);
    let setup = Setup { redirect: |to| (*to == file(7, 2)).then(|| file(8, 2)), ..Setup::default() };
    let mut app = Running::open(&browser, &setup);
    check(&mut app, &browser, "/projects/8/files/2");
    app.travel(&browser, -1);
    check(&mut app, &browser, "/projects/7/files/1");
}

#[test]
fn a_page_shown_instead_of_another_does_not_get_its_state() {
    for retention in [RetentionPolicy::Unmount, RetentionPolicy::KeepStack { max_alive: 3 }] {
        let browser = Browser::new("/");
        let setup = Setup { retention, redirect: |to| matches!(to, App::Doc { .. }).then_some(App::Login), ..Setup::default() };
        setup.locked.store(false, Ordering::Relaxed);
        let mut app = Running::open(&browser, &setup);
        app.run(|nav| nav.push(doc(1)).unwrap());
        app.run(|nav| nav.pop().unwrap());
        // The right to see the document ends while its state is still kept.
        setup.locked.store(true, Ordering::Relaxed);
        app.travel(&browser, 1);
        check(&mut app, &browser, "/login");
    }
}

#[test]
fn a_view_has_the_same_identity_only_with_the_same_path() {
    let mut router = RouterState::new(App::Home);
    let mut path_of: HashMap<ViewId, String> = HashMap::new();
    for route in [doc(1), doc(2), file(1, 1), file(1, 2), file(2, 2), App::Home, doc(1), App::Doc { n: 1, sel: Some(1) }] {
        router.push(route.clone()).unwrap();
        for (view, path) in router.current().views.iter().zip(route.view_paths()) {
            assert_eq!(path_of.entry(*view).or_insert_with(|| path.clone()), &path);
        }
    }
    // Home twice, documents 1 (twice), 2, projects 1 and 2 with three files.
    assert_eq!(path_of.len(), 9);
}
