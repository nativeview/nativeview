//! Payloads of every core flat record from its Rust encoder and [`literals`], for the shared reader
//! vectors.

mod literals;

use nativeview_codegen::FlatRecordSamples;
use nativeview_store::{FlatResource, Rgba};
use nativeview_tables::filter::{ColorMatrix, FILTER_LIST_RECORD, Filter, FilterList, FilterListRes};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::shape::{BoxShape, DimCoord};
use nativeview_tables::tables::{
    BOX_SHADOWS_RECORD, BoxShadow, BoxShadows, MASK_IMAGE_RECORD, MaskImage, MaskImageRes, MaskMode,
};

fn words<R: FlatResource>(resource: &R) -> Vec<u32> {
    let mut out = Vec::new();
    assert!(resource.write_words(&mut out), "sample payloads are valid");
    out
}

/// One entry per `nativeview_tables::CORE_FLAT_RECORDS` record.
pub(crate) fn flat_record_samples() -> Vec<FlatRecordSamples> {
    let stops = || {
        vec![
            GradientStop { offset: 0.0, color: Rgba(0xFF00_0000).into() },
            GradientStop { offset: 0.25, color: Rgba(0x80FF_8040).into() },
            GradientStop { offset: 1.0, color: Rgba(0).into() },
        ]
    };
    let mask = |m: MaskImage| words(&MaskImageRes(m));
    let filter = |f: &[Filter]| words(&FilterListRes(FilterList::from_slice(f)));
    let shadows = |s: Vec<BoxShadow>| words(&BoxShadows::new(s));
    let shadow = Filter::DropShadow { x: 1.0, y: -2.0, blur: 6.0, spread: 3.0, color: Rgba(0x8011_2233) };
    vec![
        FlatRecordSamples {
            desc: &MASK_IMAGE_RECORD,
            literals: literals::mask_image(),
            payloads: vec![
                ("linear", mask(MaskImage::linear(45.0, stops()))),
                ("radial", mask(MaskImage::radial(0.5, 0.25, 1.2, 0.8, stops()).with_mode(MaskMode::Luminance))),
                ("conic outside the box", mask(MaskImage::conic(-0.25, 1.5, 1.25, stops()))),
                ("image", mask(MaskImage::image("data:image/svg+xml;base64,PHN2Zz4=").with_mode(MaskMode::Luminance))),
                (
                    "cutout",
                    mask(MaskImage::cutout_clipped([
                        BoxShape::Capsule,
                        BoxShape::Circle {
                            cx: DimCoord::pct(0.5),
                            cy: DimCoord::pct(0.5),
                            radius: DimCoord::px(12.0),
                        },
                    ])),
                ),
            ],
        },
        FlatRecordSamples {
            desc: &BOX_SHADOWS_RECORD,
            literals: literals::box_shadows(),
            payloads: vec![
                ("none", shadows(vec![])),
                (
                    "outer and inset",
                    shadows(vec![
                        BoxShadow::new(2.0, 6.0, 12.0, Rgba(0x8000_0000)).spread(1.0),
                        BoxShadow::new(0.0, 1.0, 4.0, Rgba(0x4011_2233)).spread(-1.0).inset(),
                    ]),
                ),
                ("beyond every bound", shadows(vec![BoxShadow::new(1e9, -1e9, 1e6, Rgba(7)).spread(-1e30)])),
            ],
        },
        FlatRecordSamples {
            desc: &FILTER_LIST_RECORD,
            literals: literals::filter_list(),
            payloads: vec![
                ("none", filter(&[])),
                (
                    "every stage kind",
                    filter(&[
                        Filter::Blur(4.0),
                        Filter::Grayscale(1.0),
                        shadow,
                        Filter::Dilate { x: 2.0, y: 1.0 },
                        Filter::Erode { x: 1.0, y: 2.0 },
                        Filter::DirectionalBlur { angle: 90.0, blur: 3.0 },
                    ]),
                ),
                ("eight stages", filter(&[Filter::Blur(1.0), shadow, Filter::Blur(2.0), shadow, Filter::Blur(3.0), shadow, Filter::Blur(4.0), shadow])),
                ("matrix", filter(&[Filter::Matrix(ColorMatrix(core::array::from_fn(|i| i as f32 / 8.0 - 1.0)))])),
                ("material", words(&FilterListRes(FilterList::from_slice(&[Filter::Blur(8.0)]).with_material_hint(3)))),
            ],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_codegen::flat_record_vectors;
    use nativeview_tables::tables::CORE_FLAT_RECORDS;

    #[test]
    fn every_core_record_has_samples() {
        let sampled: Vec<_> = flat_record_samples().iter().map(|s| s.desc.kind_name).collect();
        let core: Vec<_> = CORE_FLAT_RECORDS.iter().map(|d| d.kind_name).collect();
        assert_eq!(sampled, core);
    }

    /// The resource validators of the store agree with the descriptors the hosts are generated from.
    #[test]
    fn resources_and_vectors_agree() {
        for samples in flat_record_samples() {
            let kind = samples.desc.kind_name;
            let vectors = flat_record_vectors(&samples).expect("vectors");
            assert!(vectors.iter().any(|v| v.values.is_none()) && vectors.iter().any(|v| v.values.is_some()));
            for v in vectors.iter().filter(|v| v.bytes.len() % 4 == 0) {
                let words: Vec<u32> = v.bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
                let stored = match kind {
                    "nv.res.mask_image" => MaskImageRes::validate(&words),
                    "nv.res.box_shadows" => BoxShadows::validate(&words),
                    _ => FilterListRes::validate(&words),
                };
                // Rust also parses the typed functions in front of the filter stages, which the
                // hosts skip, and validates embedded `nv.res.box_shape` words inside `Cutout`
                // mask slices (which hosts hand off to their `BoxShape` decoder).
                let rust_tighter = (kind == "nv.res.filter_list"
                    && !v.name.starts_with("payload")
                    && (words.get(..3).is_some_and(|h| h[0] != 0 || h[2] != 4)
                        || v.name.contains(" f ")))
                    || (kind == "nv.res.mask_image"
                        && !v.name.starts_with("payload")
                        && !v.name.starts_with("literal")
                        && words.first().is_some_and(|h| (h & 0xFF) == nativeview_abi::NV_MASK_IMAGE_TAG_CUTOUT));
                if rust_tighter {
                    assert!(!stored || v.values.is_some(), "{kind}: {}", v.name);
                } else {
                    assert_eq!(stored, v.values.is_some(), "{kind}: {}", v.name);
                }
            }
        }
    }
}
