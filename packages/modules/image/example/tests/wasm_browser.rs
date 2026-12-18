//! Live headless-Chrome `wasm-bindgen-test` DOM and computed CSS verification for
//! `packages/modules/image/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/image/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_image::{ImageFit, ImageSampling};
use nativeview_image_web::image_fit_css;
use nativeview_image_showcase::state::{
    ALL_FITS, ALL_SAMPLINGS, ImagePreset, TintPreset, compare_fit_test_id,
    fit_test_id, format_alt_text, sampling_test_id,
};
use nativeview_image_showcase::web::start_image_showcase;
use wasm_bindgen::JsCast;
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
