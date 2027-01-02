//! Live headless-Chrome `wasm-bindgen-test` DOM and computed CSS verification for
//! `packages/modules/image/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/image/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use std::cell::Cell;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::{
    WebAppSession, WebSurfaceController, hydrate_reactive_app_with, mount_reactive_app_with,
};
use nativeview_engine::Viewport;
use nativeview_image::{Image, ImageFit, ImageFlags, ImageSampling, ImageSrc, encode_rgba_png};
use nativeview_image_web::{ImageWebSystem, image_fit_css};
use nativeview_image_showcase::state::{
    ALL_FITS, ALL_SAMPLINGS, ImagePreset, TintPreset, compare_fit_test_id,
    fit_test_id, format_alt_text, sampling_test_id,
};
use nativeview_image_showcase::web::start_image_showcase;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, Node, View, table_effect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let selector = format!("[data-testid='{test_id}']");
    let el: web_sys::HtmlElement = container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing button test_id")
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn computed_prop(window: &web_sys::Window, el: &web_sys::Element, prop: &str) -> String {
    window
        .get_computed_style(el)
        .expect("getComputedStyle")
        .expect("CssStyleDeclaration")
        .get_property_value(prop)
        .expect("getPropertyValue")
}

#[wasm_bindgen_test]
fn web_image_showcase_mounts_img_data_uris_fits_sampling_and_alt_live() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-image-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_image_showcase(mount_id).expect("start_image_showcase");

    // 1. Primary `<img data-testid='showcase-image'>` mounts with offline PNG data URI, alt, and object-fit: contain.
    let primary_el = container
        .query_selector("img[data-testid='showcase-image']")
        .expect("query primary img")
        .expect("mounted img[data-testid='showcase-image']");
    assert!(primary_el.tag_name().eq_ignore_ascii_case("img"));
    let primary_img: web_sys::HtmlImageElement = primary_el
        .clone()
        .dyn_into()
        .expect("HtmlImageElement");
    assert_eq!(
        primary_el.get_attribute("src").as_deref(),
        Some(ImagePreset::LandscapeBands.asset().data_uri.as_str())
    );
    assert_eq!(
        primary_el.get_attribute("alt").as_deref(),
        Some(
            format_alt_text(
                ImagePreset::LandscapeBands,
                ImageFit::Contain,
                ImageSampling::Auto,
                TintPreset::Original,
            )
            .as_str()
        )
    );
    assert_eq!(computed_prop(&window, &primary_el, "object-fit"), "contain");

    // 2. All 5 side-by-side comparison `<img>` cards mount with their exact computed `object-fit`.
    for fit in ALL_FITS {
        let sel = format!("img[data-testid='{}']", compare_fit_test_id(fit));
        let card = container
            .query_selector(&sel)
            .expect("query compare img")
            .expect("compare img element");
        assert_eq!(
            computed_prop(&window, &card, "object-fit"),
            image_fit_css(fit),
            "compare card for {fit:?}"
        );
        assert_eq!(
            card.get_attribute("src").as_deref(),
            Some(ImagePreset::LandscapeBands.asset().data_uri.as_str())
        );
    }

    // 3. Clicking every ImageFit button updates computed `object-fit` and `alt` live on the primary `<img>`.
    for fit in ALL_FITS {
        click_test_id(&container, fit_test_id(fit));
        handle.flush();
        assert_eq!(
            computed_prop(&window, &primary_el, "object-fit"),
            image_fit_css(fit),
            "primary object-fit after clicking {fit:?}"
        );
        assert_eq!(
            primary_el.get_attribute("alt").as_deref(),
            Some(
                format_alt_text(
                    ImagePreset::LandscapeBands,
                    fit,
                    ImageSampling::Auto,
                    TintPreset::Original,
                )
                .as_str()
            )
        );
    }

    // 4. Switching ImageSampling emits `image-rendering: pixelated` strictly for Nearest.
    for sampling in ALL_SAMPLINGS {
        click_test_id(&container, sampling_test_id(sampling));
        handle.flush();
        let rendering = computed_prop(&window, &primary_el, "image-rendering");
        if sampling == ImageSampling::Nearest {
            assert_eq!(rendering, "pixelated", "Nearest must set image-rendering: pixelated");
        } else {
            assert_ne!(
                rendering, "pixelated",
                "{sampling:?} must not set image-rendering: pixelated"
            );
        }
    }

    // 5. Clicking every offline PNG preset swaps `<img src>` and `alt` cleanly (all valid data:image/png;base64,...).
    for preset in ImagePreset::ALL {
        click_test_id(&container, preset.test_id());
        handle.flush();
        let src = primary_el.get_attribute("src").unwrap_or_default();
        assert_eq!(src, preset.asset().data_uri, "src mismatch for {preset:?}");
        assert!(src.starts_with("data:image/png;base64,"));
        let alt = primary_el.get_attribute("alt").unwrap_or_default();
        assert!(alt.starts_with(preset.alt_subject()), "alt `{alt}` missing preset subject");
    }

    // 6. Rounded corner toggle updates computed border-radius on the primary `<img>`.
    assert_eq!(computed_prop(&window, &primary_el, "border-top-left-radius"), "0px");
    click_test_id(&container, "toggle-rounded");
    handle.flush();
    assert_eq!(computed_prop(&window, &primary_el, "border-top-left-radius"), "18px");

    // Ensure `HtmlImageElement` has a non-empty `src` property matching the attribute.
    assert!(primary_img.src().starts_with("data:image/png;base64,"));

    drop(handle);
    container.remove();
}

// ----- While a picture loads -------------------------------------------------------------------

const PLACEHOLDER: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
/// A URL that names a picture and holds none.
const BROKEN: &str = "data:image/png;base64,AAAA";

type Shown = (ImageSrc, ImageFit);

/// One image that blurs up, takes what it shows next with a click, and counts its errors.
struct Loading {
    window: web_sys::Window,
    host: web_sys::Element,
    next: Rc<Cell<Option<Shown>>>,
    errors: Rc<Cell<u32>>,
    controller: WebSurfaceController,
}

fn picture(source: ImageSrc, next: Rc<Cell<Option<Shown>>>, errors: Rc<Cell<u32>>) -> impl View {
    let shown = LocalSignal::new((source, ImageFit::Fill));
    Node::new()
        .test_id("loading")
        .style(TypedStyle::new().width_px(64.0).height_px(32.0))
        .with(table_effect(move || shown.get(), |tx, node, (src, fit): &Shown| {
            tx.edit::<Image>(node)
                .src(Some(src))
                .fit(*fit)
                .placeholder_uri(PLACEHOLDER)
                .image_flags(ImageFlags(ImageFlags::BLUR_UP));
        }))
        .on_press(move |_| {
            if let Some(next) = next.take() {
                shown.set(next);
            }
        })
        .on_custom("error", move |_| errors.set(errors.get() + 1))
}

fn register(reg: &mut WebTableRegistry) {
    reg.register(ImageWebSystem::new());
}

/// A picture of one color. Each test has its own, because the browser has one it knows at once.
fn png(width: u32, red: u8) -> Vec<u8> {
    let pixels: Vec<u8> = (0..width * 16).flat_map(|_| [red, 90, 90, 255]).collect();
    encode_rgba_png(width, 16, &pixels).expect("png")
}

fn url(width: u32, red: u8) -> String {
    format!("data:image/png;base64,{}", STANDARD.encode(png(width, red)))
}

fn new_host(id: &str) -> (web_sys::Window, web_sys::Element) {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let host = document.create_element("div").expect("create div");
    host.set_id(id);
    document.body().expect("document body").append_child(&host).expect("append host");
    (window, host)
}

async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let window = web_sys::window().expect("browser window");
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

impl Loading {
    fn mount(id: &str, source: ImageSrc) -> Self {
        let (window, host) = new_host(id);
        Self::start(window, host, id, source, |view, id| mount_reactive_app_with(view, id, register))
    }

    /// The same page as the server sends it. Its picture has loaded, or failed, before the app starts.
    async fn hydrate(id: &str, source: ImageSrc) -> Self {
        let (window, host) = new_host(id);
        let surface = SurfaceId::ROOT;
        let server_source = source.clone();
        let mut server = WebAppSession::new_reactive(
            surface,
            ReactiveRuntimeApp::from_view(surface, move || picture(server_source, Rc::default(), Rc::default())),
            register,
            WebBackend::new(),
            Viewport { width: 390.0, height: 844.0, scale_factor: 1.0 },
        );
        let _ = server.render_initial().expect("server frame");
        let page = server.render_ssr();
        host.set_inner_html(&format!("<style>{}</style>{}", page.style_css, page.html));
        let style = host.first_element_child().expect("style of the page");
        window.document().expect("document").body().expect("body").append_child(&style).expect("move style");
        style.set_attribute("data-nv-ssr", "").expect("mark style");
        style.set_attribute("data-nv-hashes", &page.rule_hashes.join(",")).expect("mark style");

        let sent = image_in(&host);
        for _ in 0..200 {
            if sent.complete() {
                break;
            }
            sleep_ms(10).await;
        }
        assert!(sent.complete(), "the browser is done with the picture before the app starts");
        let page = Self::start(window, host, id, source, |view, id| hydrate_reactive_app_with(view, id, register));
        assert!(page.img().is_same_node(Some(&sent)), "the app takes over the image of the page");
        style.remove();
        page
    }

    fn start(
        window: web_sys::Window,
        host: web_sys::Element,
        id: &str,
        source: ImageSrc,
        start: impl FnOnce(Box<dyn FnOnce() -> AnyView>, &str) -> Result<WebSurfaceController, JsValue>,
    ) -> Self {
        let errors = Rc::new(Cell::new(0));
        let next = Rc::new(Cell::new(None));
        let (taken, seen) = (Rc::clone(&next), Rc::clone(&errors));
        let controller =
            start(Box::new(move || AnyView::new(picture(source, taken, seen))), id).expect("start the app");
        Self { window, host, next, errors, controller }
    }

    fn img(&self) -> web_sys::HtmlImageElement {
        image_in(&self.host)
    }

    fn show(&self, source: ImageSrc) {
        self.show_with(source, ImageFit::Fill);
    }

    fn show_with(&self, source: ImageSrc, fit: ImageFit) {
        self.next.set(Some((source, fit)));
        self.img().click();
        let _ = self.controller.pump_events();
    }

    fn prop(&self, prop: &str) -> String {
        computed_prop(&self.window, &self.img(), prop)
    }

    fn src(&self) -> String {
        self.img().get_attribute("src").unwrap_or_default()
    }

    fn is_blurred(&self) -> bool {
        self.prop("filter").contains("blur(12px)")
    }

    /// No blur any more, and no placeholder behind the picture.
    fn is_plain(&self) -> bool {
        self.prop("filter") == "none" && self.prop("background-image") == "none"
    }

    async fn wait(&self, what: &str, reached: impl Fn(&Self) -> bool) {
        for _ in 0..200 {
            let _ = self.controller.pump_events();
            if reached(self) {
                return;
            }
            sleep_ms(10).await;
        }
        panic!(
            "{what}: filter {}, background {}, errors {}, src {:?}",
            self.prop("filter"),
            self.prop("background-image"),
            self.errors.get(),
            self.img().get_attribute("src"),
        );
    }

    async fn wait_until_plain(&self, what: &str) {
        self.wait(what, Self::is_plain).await;
    }
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.controller.unmount();
        self.host.remove();
    }
}

fn image_in(host: &web_sys::Element) -> web_sys::HtmlImageElement {
    host.query_selector("img[data-testid='loading']")
        .expect("query image")
        .expect("the image")
        .dyn_into()
        .expect("HtmlImageElement")
}

#[wasm_bindgen_test]
async fn a_picture_becomes_sharp_when_it_has_loaded_and_leaves_the_style_alone() {
    let page = Loading::mount("nv-image-load", ImageSrc::Url(url(64, 1)));
    let style = page.img().get_attribute("style");
    assert!(page.is_blurred(), "blurred at first: {}", page.prop("filter"));
    assert!(page.prop("background-image").contains(PLACEHOLDER), "over its placeholder");
    page.wait_until_plain("sharp after the load").await;
    assert_eq!(page.img().natural_width(), 64);
    assert_eq!(page.img().get_attribute("style"), style, "nothing is written into the style");
    assert_eq!(page.errors.get(), 0);
}

#[wasm_bindgen_test]
async fn a_new_source_while_the_first_one_loads_starts_over() {
    let page = Loading::mount("nv-image-swap", ImageSrc::Url(url(64, 2)));
    let second = url(32, 2);
    page.show(ImageSrc::Url(second.clone()));
    page.wait("the new source is in place", |p| p.src() == second).await;
    page.wait("sharp with the second picture", |p| p.is_plain() && p.img().natural_width() == 32).await;
    assert_eq!(page.errors.get(), 0);
}

#[wasm_bindgen_test]
async fn an_error_is_told_once_and_the_next_source_blurs_up_again() {
    let page = Loading::mount("nv-image-error", ImageSrc::Url(BROKEN.to_owned()));
    page.wait_until_plain("no blur after an error").await;
    page.wait("the error arrives", |p| p.errors.get() > 0).await;
    sleep_ms(50).await;
    let _ = page.controller.pump_events();
    assert_eq!(page.errors.get(), 1);
    page.show(ImageSrc::Url(url(64, 3)));
    page.wait("the next source starts blurred", Loading::is_blurred).await;
    page.wait("and becomes sharp", |p| p.is_plain() && p.img().natural_width() == 64).await;
    assert_eq!(page.errors.get(), 1, "the next source is fine");
}

#[wasm_bindgen_test]
async fn bytes_and_urls_take_turns_as_the_source() {
    let bytes = ImageSrc::EncodedBytes(png(64, 4).into());
    let page = Loading::mount("nv-image-bytes", bytes.clone());
    page.wait("shown from bytes", |p| p.is_plain() && p.img().natural_width() == 64).await;
    let first = page.src();
    assert!(first.starts_with("blob:"), "{first}");

    let second = url(32, 4);
    page.show(ImageSrc::Url(second.clone()));
    page.wait("the URL is the source", |p| p.src() == second).await;
    page.wait("and is what one sees", |p| p.is_plain() && p.img().natural_width() == 32).await;

    page.show(bytes);
    page.wait("bytes again", |p| p.src().starts_with("blob:")).await;
    assert_ne!(page.src(), first, "the first blob was given back");
    page.wait("and shown", |p| p.is_plain() && p.img().natural_width() == 64).await;
    assert_eq!(page.errors.get(), 0);
}

#[wasm_bindgen_test]
async fn a_picture_that_loaded_before_hydration_is_never_blurred() {
    let page = Loading::hydrate("nv-image-hydrate", ImageSrc::Url(url(64, 5))).await;
    assert!(page.is_plain(), "sharp from the first frame: {}", page.prop("filter"));
    sleep_ms(300).await;
    let _ = page.controller.pump_events();
    assert!(page.is_plain());
    assert_eq!(page.errors.get(), 0);
}

#[wasm_bindgen_test]
async fn a_picture_that_failed_before_hydration_counts_as_failed() {
    let page = Loading::hydrate("nv-image-hydrate-error", ImageSrc::Url(BROKEN.to_owned())).await;
    page.wait_until_plain("no blur that nothing ends").await;
    page.wait("the app hears of the error", |p| p.errors.get() == 1).await;
}

/// `Element.prototype.animate` replaced by something that does not work.
struct NoAnimate {
    prototype: JsValue,
    animate: JsValue,
}

impl NoAnimate {
    fn with(replacement: &JsValue) -> Self {
        let get = |from: &JsValue, key: &str| js_sys::Reflect::get(from, &key.into()).expect("get");
        let prototype = get(&get(&js_sys::global(), "Element"), "prototype");
        let animate = get(&prototype, "animate");
        js_sys::Reflect::set(&prototype, &"animate".into(), replacement).expect("take animate away");
        Self { prototype, animate }
    }
}

impl Drop for NoAnimate {
    fn drop(&mut self) {
        let _ = js_sys::Reflect::set(&self.prototype, &"animate".into(), &self.animate);
    }
}

#[wasm_bindgen_test]
async fn a_picture_shows_without_element_animate() {
    let throws = js_sys::Function::new_no_args("throw new TypeError('no')");
    for (red, replacement) in [(6, JsValue::UNDEFINED), (7, throws.into())] {
        let animate = NoAnimate::with(&replacement);
        let page = Loading::mount("nv-image-no-animate", ImageSrc::Url(url(64, red)));
        page.wait("the picture is there", |p| p.img().natural_width() == 64).await;
        page.show(ImageSrc::Url(url(32, red)));
        page.wait("and the next one", |p| p.img().natural_width() == 32).await;
        drop(animate);
        page.show(ImageSrc::Url(url(16, red)));
        page.wait("one that starts with animations blurs up", Loading::is_blurred).await;
        page.wait("and becomes sharp", |p| p.is_plain() && p.img().natural_width() == 16).await;
    }
}

/// The picture has to be gone from the state "becoming sharp" when nothing can play: a change that has
/// nothing to do with the picture must not start a blur then.
#[wasm_bindgen_test]
async fn a_picture_shown_without_animations_is_not_blurred_later() {
    let animate = NoAnimate::with(&JsValue::UNDEFINED);
    let page = Loading::mount("nv-image-no-animate-later", ImageSrc::Url(url(64, 8)));
    page.wait("the picture is there", |p| p.img().natural_width() == 64).await;
    sleep_ms(50).await;
    drop(animate);
    page.show_with(ImageSrc::Url(url(64, 8)), ImageFit::Cover);
    page.wait("the change arrives", |p| p.prop("object-fit") == "cover").await;
    assert_eq!(page.prop("filter"), "none");
}
