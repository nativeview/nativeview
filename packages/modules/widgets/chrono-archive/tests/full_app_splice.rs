//! End-to-end tests compiling a full `native-view-engine` `view!` app through Taffy layout
//! into a `0xD1561A71` `.chrono-timeline` archive, verifying:
//! - Full `view!` + `TypedStyle` layout and multi-slot Light/Dark splicing
//! - `nv.motion` infinite `@keyframes` -> `DisplayList.Effect` tag 11 (`CodableEffectAnimation`)
//! - `ChronoEffect` GPU effects -> Filter tag 18 (`VariableBlur`), Filter tag 21 (`AlphaThreshold`),
//!   and Effect tag 22 (`Rotation3D` `CATransform3D` `m34` perspective)
//! - `WidgetAction` -> `Properties(0x08)` + `ArchivableButtonAppIntentModifier` with `LNAction`
//!   sentinel substitution (`__NV_ACTION_ID__`, `__NV_PAYLOAD__`)

#![cfg(feature = "layout")]

use nativeview_motion::{
    write_animations, AnimationDirection, AnimationSpec, EasingCurve, KeyframeStep,
};
use nativeview_store::{ChangeSet, NodeStore, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Layout, TextContent, Typography, Visual};
use nativeview_view::prelude::*;
use nativeview_widgets::tables::{WidgetAction, WidgetActionPayload};
use nativeview_widgets_chrono_archive::{
    decode_bplist, decode_stable_identity_map, encode_archivable_button_intent_chunk,
    encode_archived_state, encode_bplist, encode_stable_identity_map, ArchiveJsonMetadata,
    ArchiveTemplate, ChronoAppHost, ChronoCompileOptions, ChronoEffect, ChronoError, ColorHdr,
    DlContent, DlItem, FileArchiveReader, FileArchiveWriter, PlistValue, ProtoField, ProtoReader,
    Rect, StableIdentityEntry, IOS27_ARCHIVE_MAJOR_VERSION, LN_ACTION_ID_SENTINEL,
    LN_ACTION_PAYLOAD_SENTINEL, PROP_ARCHIVES_INTERACTIVE_CONTROLS,
};

fn build_synthetic_dummy_archive(with_ln_action_template: bool) -> Result<Vec<u8>, ChronoError> {
    let mut w = FileArchiveWriter::new();
    if with_ln_action_template {
        let ln_inner = PlistValue::Dict(vec![
            ("$archiver".into(), PlistValue::String("NSKeyedArchiver".into())),
            (
                "$objects".into(),
                PlistValue::Array(vec![
                    PlistValue::String("$null".into()),
                    PlistValue::String(LN_ACTION_ID_SENTINEL.into()),
                    PlistValue::String(LN_ACTION_PAYLOAD_SENTINEL.into()),
                    PlistValue::String(format!(
                        "wrapped:{LN_ACTION_ID_SENTINEL}:{LN_ACTION_PAYLOAD_SENTINEL}"
                    )),
                ]),
            ),
        ]);
        let ln_bytes = encode_bplist(&ln_inner)?;
        let button_mod = encode_archivable_button_intent_chunk(&ln_bytes, 99, 120.0, 40.0)?;
        let _ = w.push_raw(button_mod);
    }

    let s0 = w.push_raw(encode_archived_state(
        349.666_66,
        164.333_33,
        &[DlItem::content(
            1,
            Rect::size_only(349.666_66, 164.333_33),
            DlContent::Color(ColorHdr::CLEAR),
        )],
    ));
    let s1 = w.push_raw(encode_archived_state(
        349.666_66,
        164.333_33,
        &[DlItem::content(
            2,
            Rect::size_only(349.666_66, 164.333_33),
            DlContent::Color(ColorHdr::CLEAR),
        )],
    ));
    let stable_idx = w.push_raw(encode_stable_identity_map(&[
        StableIdentityEntry::deterministic(1, 1, 1),
        StableIdentityEntry::deterministic(2, 2, 2),
    ]));
    let manifest = PlistValue::Dict(vec![
        ("archiveVersion".into(), PlistValue::UInt(1)),
        (
            "environment".into(),
            PlistValue::Dict(vec![
                (
                    "colorScheme".into(),
                    PlistValue::Array(vec![
                        PlistValue::String("light".into()),
                        PlistValue::String("dark".into()),
                    ]),
                ),
                ("widgetFamily".into(), PlistValue::Array(vec![PlistValue::UInt(2)])),
            ]),
        ),
        (
            "entryMetadata".into(),
            PlistValue::Array(vec![PlistValue::Dict(vec![("date".into(), PlistValue::Date(0.0))])]),
        ),
        (
            "viewMetadata".into(),
            PlistValue::Array(vec![
                PlistValue::Dict(vec![("supportsForeground".into(), PlistValue::Bool(false))]),
                PlistValue::Dict(vec![("supportsForeground".into(), PlistValue::Bool(false))]),
            ]),
        ),
    ]);
    let data_idx = w.push_raw(encode_bplist(&manifest)?);
    let json = ArchiveJsonMetadata {
        archive_id: "11111111-2222-4333-8444-555555555555".into(),
        data_attachment: data_idx,
        stable_ids_attachment: stable_idx,
        state_attachments: vec![s0, s1],
        ..ArchiveJsonMetadata::default()
    };
    let _ = w.push_raw(json.to_json_bytes());
    Ok(w.finish())
}

#[derive(Default)]
struct DisplayListAudit {
    has_infinite_offset_anim_tag11: bool,
    has_variable_blur_filter_tag18: bool,
    has_alpha_threshold_filter_tag21: bool,
    has_rotation_3d_effect_tag22: bool,
    has_sdf_liquid_glass_effect_tag24: bool,
    has_compositing_group_effect_tag2: bool,
    has_interactive_props_tag10: bool,
    button_intent_chunks: Vec<u32>,
}

fn inspect_filter_bytes(bytes: &[u8], audit: &mut DisplayListAudit) -> Result<(), ChronoError> {
    for f in ProtoReader::new(bytes).collect_all()? {
        match f.field() {
            18 => audit.has_variable_blur_filter_tag18 = true,
            21 => audit.has_alpha_threshold_filter_tag21 = true,
            _ => {}
        }
    }
    Ok(())
}

fn inspect_animation_bytes(bytes: &[u8], audit: &mut DisplayListAudit) -> Result<(), ChronoError> {
    // CodableEffectAnimation: f1 = OffsetAnimation -> f3 = CodableAnimation -> f5 = RepeatAnimation
    for f in ProtoReader::new(bytes).collect_all()? {
        if let ProtoField::Bytes { field: 1, data: offset_data } = f {
            for of in ProtoReader::new(offset_data).collect_all()? {
                if let ProtoField::Bytes { field: 3, data: anim_data } = of {
                    for af in ProtoReader::new(anim_data).collect_all()? {
                        if let ProtoField::Bytes { field: 5, data: repeat_data } = af {
                            let repeat_fields = ProtoReader::new(repeat_data).collect_all()?;
                            let has_repeat_count = repeat_fields.iter().any(|rf| rf.field() == 1);
                            let autoreverses = repeat_fields
                                .iter()
                                .any(|rf| matches!(rf, ProtoField::Varint { field: 2, value: 1 }));
                            if !has_repeat_count && autoreverses {
                                audit.has_infinite_offset_anim_tag11 = true;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn inspect_display_list(bytes: &[u8], audit: &mut DisplayListAudit) -> Result<(), ChronoError> {
    for item_field in ProtoReader::new(bytes).collect_all()? {
        let ProtoField::Bytes { field: 1, data: item_bytes } = item_field else {
            continue;
        };
        for f in ProtoReader::new(item_bytes).collect_all()? {
            match f {
                // Content item: f1 = Content -> f1 = Content.Value
                ProtoField::Bytes { field: 1, data: content_wrap } => {
                    for cw in ProtoReader::new(content_wrap).collect_all()? {
                        if let ProtoField::Bytes { field: 1, data: val_bytes } = cw {
                            for vf in ProtoReader::new(val_bytes).collect_all()? {
                                // Content tag 11 = Backdrop { f3: repeated Filter }
                                if let ProtoField::Bytes { field: 11, data: backdrop_bytes } = vf {
                                    for bf in ProtoReader::new(backdrop_bytes).collect_all()? {
                                        if let ProtoField::Bytes { field: 3, data: filter_bytes } = bf {
                                            inspect_filter_bytes(filter_bytes, audit)?;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Effect item: f2 = EffectItem { f1: Effect, f2: DisplayList }
                ProtoField::Bytes { field: 2, data: effect_item } => {
                    for ef in ProtoReader::new(effect_item).collect_all()? {
                        match ef {
                            ProtoField::Bytes { field: 1, data: effect_bytes } => {
                                for inner in ProtoReader::new(effect_bytes).collect_all()? {
                                    match inner {
                                        ProtoField::Bytes { field: 2, .. } => {
                                            audit.has_compositing_group_effect_tag2 = true;
                                        }
                                        ProtoField::Bytes { field: 9, data: filter_bytes } => {
                                            inspect_filter_bytes(filter_bytes, audit)?;
                                        }
                                        ProtoField::Varint { field: 10, value }
                                            if (value as u8 & PROP_ARCHIVES_INTERACTIVE_CONTROLS) != 0 =>
                                        {
                                            audit.has_interactive_props_tag10 = true;
                                        }
                                        ProtoField::Bytes { field: 11, data: anim_bytes } => {
                                            inspect_animation_bytes(anim_bytes, audit)?;
                                        }
                                        ProtoField::Bytes { field: 12, data: vf_bytes } => {
                                            let mut type_name = None;
                                            let mut chunk_idx = None;
                                            for vff in ProtoReader::new(vf_bytes).collect_all()? {
                                                match vff {
                                                    ProtoField::Bytes { field: 1, data } => {
                                                        type_name = core::str::from_utf8(data).ok();
                                                    }
                                                    ProtoField::Bytes { field: 2, data } => {
                                                        for av in ProtoReader::new(data).collect_all()? {
                                                            if let ProtoField::Varint { field: 1, value } = av {
                                                                chunk_idx = Some(value as u32);
                                                            }
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                            }
                                            if type_name
                                                == Some("SwiftUI.ArchivableButtonAppIntentModifier")
                                                && let Some(ci) = chunk_idx
                                            {
                                                audit.button_intent_chunks.push(ci);
                                            }
                                        }
                                        ProtoField::Bytes { field: 22, .. } => {
                                            audit.has_rotation_3d_effect_tag22 = true;
                                        }
                                        ProtoField::Bytes { field: 24, .. } => {
                                            audit.has_sdf_liquid_glass_effect_tag24 = true;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            ProtoField::Bytes { field: 2, data: child_dl } => {
                                inspect_display_list(child_dl, audit)?;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

#[test]
fn full_nve_view_app_splices_into_valid_chrono_archive() -> Result<(), ChronoError> {
    let dummy = build_synthetic_dummy_archive(true)?;

    // Verify direct ArchiveTemplate LNAction sentinel substitution before splicing.
    let pre_tpl = ArchiveTemplate::from_archive_bytes(&dummy)?;
    assert!(pre_tpl.ln_action_template.is_some());
    let instantiated = pre_tpl
        .instantiate_ln_action("direct.action", "arg=123")?
        .ok_or(ChronoError::InvalidBplist("expected LNAction instantiation"))?;
    let instantiated_plist = decode_bplist(&instantiated)?;
    let objs = instantiated_plist
        .get("$objects")
        .ok_or(ChronoError::InvalidBplist("missing $objects"))?;
    let PlistValue::Array(arr) = objs else {
        return Err(ChronoError::InvalidBplist("$objects not array"));
    };
    assert_eq!(arr[1].as_str(), Some("direct.action"));
    assert_eq!(arr[2].as_str(), Some("arg=123"));
    assert_eq!(arr[3].as_str(), Some("wrapped:direct.action:arg=123"));

    let mut host = ChronoAppHost::from_view(349.666_66, 164.333_33, 3.0, || {
        view! {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .gap(8.0)
                    .padding(10.0)
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .background(Rgba::new(15, 23, 42, 255).into())
                    .border_radius(22.0),
                with: table_fn(|tx, node| {
                    let mut glass = ChronoEffect::live_glass(14.0, 0.5);
                    glass.effect_flags |=
                        nativeview_widgets_chrono_archive::CHRONO_EFFECT_VARIABLE_BLUR;
                    glass.apply_to(tx, node);
                })
            ) {
                // 3D perspective card + infinite @keyframes floating motion (Effect tags 11 & 22)
                Node(
                    style: TypedStyle::new()
                        .flex_col()
                        .width_px(150.0)
                        .height_px(140.0)
                        .background(Rgba::new(30, 41, 59, 255).into())
                        .border_radius(14.0),
                    with: table_fn(|tx, node| {
                        ChronoEffect::perspective_3d(-1.0 / 500.0, 0.0, 18.0).apply_to(tx, node);
                        let float_spec = AnimationSpec::new(
                            "holo_float",
                            2_400,
                            [
                                KeyframeStep::at(0.0).translate_y(-6.0),
                                KeyframeStep::at(1.0).translate_y(6.0),
                            ],
                        )
                        .easing(EasingCurve::EaseInOut)
                        .infinite()
                        .direction(AnimationDirection::Alternate);
                        write_animations(tx, node, &[float_spec]);
                    })
                ) {
                    Text("NV Holo Studio")
                }

                // Metaball group (CompositingGroup + Blur + Filter tag 21 AlphaThreshold)
                // + interactive WidgetAction hotspot (Properties 0x08 + LNAction substitution)
                Node(
                    style: TypedStyle::new()
                        .flex_col()
                        .width_px(150.0)
                        .height_px(140.0)
                        .background(Rgba::new(56, 189, 248, 220).into())
                        .border_radius(14.0),
                    with: table_fn(|tx, node| {
                        ChronoEffect::metaball_group(10.0, 0.45).apply_to(tx, node);
                        tx.set(node, WidgetAction::ACTION_ID, 77u64);
                        tx.set_str(node, WidgetAction::ROUTE, "studio.toggle_mode");
                        tx.set_resource(
                            node,
                            WidgetAction::PAYLOAD,
                            Some(&WidgetActionPayload::new(b"mode=holo".to_vec())),
                        );
                    })
                ) {
                    Text("Toggle Mode")
                }

                // Pure Apple CASDFLayer Liquid Glass lens (Effect tag 24 SDFShape)
                Node(
                    style: TypedStyle::new()
                        .width_px(96.0)
                        .height_px(96.0)
                        .border_radius(22.0),
                    with: table_fn(|tx, node| {
                        ChronoEffect::live_glass(6.0, 0.5).apply_to(tx, node);
                    })
                ) {
                    Text("Live Glass")
                }
            }
        }
    });

    let spliced = host.splice_into_archive(
        &dummy,
        ChronoCompileOptions {
            stable_id_seed: 42,
            widget_url: Some("nvchrono://studio".into()),
        },
    )?;

    let reader = FileArchiveReader::open(&spliced)?;
    assert!(reader.len() >= 5);
    let tpl = ArchiveTemplate::from_archive_bytes(&spliced)?;
    assert_eq!(tpl.json.major_version, IOS27_ARCHIVE_MAJOR_VERSION);
    assert_eq!(tpl.json.state_attachments.len(), 2);
    assert_eq!(tpl.slots.len(), 2);
    assert!(!tpl.slots[0].is_dark);
    assert!(tpl.slots[1].is_dark);

    // Every state chunk decodes as valid Protobuf with size + DisplayList and contains all
    // compiled motion, GPU effect, and interactive AppIntent tags.
    for &state_idx in &tpl.json.state_attachments {
        let state_bytes = reader
            .chunk(state_idx as usize)
            .ok_or(ChronoError::Truncated("missing compiled state"))?;
        let fields = ProtoReader::new(state_bytes).collect_all()?;
        assert_eq!(fields.len(), 2);

        let mut audit = DisplayListAudit::default();
        if let ProtoField::Bytes { field: 2, data: dl_bytes } = fields[1] {
            inspect_display_list(dl_bytes, &mut audit)?;
        } else {
            return Err(ChronoError::InvalidScene("state field 2 is not DisplayList bytes"));
        }

        assert!(
            audit.has_infinite_offset_anim_tag11,
            "expected nv.motion infinite @keyframes to emit Effect tag 11 with RepeatAnimation(repeatCount=nil, autoreverses=true)"
        );
        assert!(
            audit.has_variable_blur_filter_tag18,
            "expected ChronoEffect::live_glass to emit Filter tag 18 (VariableBlurStyle)"
        );
        assert!(
            audit.has_compositing_group_effect_tag2,
            "expected ChronoEffect::metaball_group to emit Effect tag 2 (CompositingGroup)"
        );
        assert!(
            audit.has_alpha_threshold_filter_tag21,
            "expected ChronoEffect::metaball_group to emit Filter tag 21 (AlphaThreshold)"
        );
        assert!(
            audit.has_rotation_3d_effect_tag22,
            "expected ChronoEffect::perspective_3d to emit Effect tag 22 (Rotation3D)"
        );
        assert!(
            audit.has_sdf_liquid_glass_effect_tag24,
            "expected ChronoEffect::live_glass to emit Effect tag 24 (SDFShape Apple Liquid Glass)"
        );
        assert!(
            audit.has_interactive_props_tag10,
            "expected WidgetAction to emit Effect tag 10 with PROP_ARCHIVES_INTERACTIVE_CONTROLS"
        );
        assert!(
            !audit.button_intent_chunks.is_empty(),
            "expected SwiftUI.ArchivableButtonAppIntentModifier ViewFactory chunk"
        );

        // Verify the spliced button modifier chunk contains substituted LNAction values
        // and zero remaining sentinels.
        for &chunk_idx in &audit.button_intent_chunks {
            let mod_bytes = reader
                .chunk(chunk_idx as usize)
                .ok_or(ChronoError::Truncated("missing ArchivableButtonAppIntentModifier chunk"))?;
            let mod_plist = decode_bplist(mod_bytes)?;
            let PlistValue::Array(mod_arr) = mod_plist else {
                return Err(ChronoError::InvalidBplist("modifier chunk not array"));
            };
            let Some(PlistValue::Data(ln_bytes)) = mod_arr
                .first()
                .and_then(|v| v.get("modifier"))
                .and_then(|m| m.get("action"))
                .and_then(|a| a.get("lnAction"))
            else {
                return Err(ChronoError::InvalidBplist("missing modifier.action.lnAction"));
            };
            let ln_plist = decode_bplist(ln_bytes)?;
            let PlistValue::Array(ln_objs) = ln_plist
                .get("$objects")
                .ok_or(ChronoError::InvalidBplist("missing $objects in spliced LNAction"))?
            else {
                return Err(ChronoError::InvalidBplist("spliced $objects not array"));
            };
            assert_eq!(ln_objs[1].as_str(), Some("studio.toggle_mode"));
            assert_eq!(ln_objs[2].as_str(), Some("mode=holo"));
            assert_eq!(ln_objs[3].as_str(), Some("wrapped:studio.toggle_mode:mode=holo"));
        }
    }

    // Stable identity map is non-empty and round-trips cleanly.
    let stable_bytes = reader
        .chunk(tpl.json.stable_ids_attachment as usize)
        .ok_or(ChronoError::Truncated("missing stable IDs"))?;
    let stable = decode_stable_identity_map(stable_bytes)?;
    assert!(!stable.is_empty());

    // Patched manifest preserves viewMetadata URL.
    let manifest_bytes = reader
        .chunk(tpl.json.data_attachment as usize)
        .ok_or(ChronoError::Truncated("missing manifest"))?;
    let manifest = decode_bplist(manifest_bytes)?;
    let vm = manifest
        .get("viewMetadata")
        .ok_or(ChronoError::InvalidBplist("missing viewMetadata"))?;
    if let PlistValue::Array(arr) = vm {
        assert_eq!(arr.len(), 2);
        let url = arr[0]
            .get("url")
            .and_then(|u| u.get("relative"))
            .and_then(PlistValue::as_str);
        assert_eq!(url, Some("nvchrono://studio"));
    } else {
        return Err(ChronoError::InvalidBplist("viewMetadata not array"));
    }

    // Verify ChronoEffect table attaches cleanly in a bare NodeStore too.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set(n, Layout::DISPLAY, Display::Flex);
    tx.set(n, Visual::BACKGROUND, Rgba::rgb(20, 20, 40));
    tx.set(n, Typography::FONT_SIZE, 16.0);
    tx.set_str(n, TextContent::TEXT, "Test");
    ChronoEffect::perspective_3d(-1.0 / 500.0, 0.0, 18.0).apply_to(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());
    assert!(store.live_nodes().count() >= 1);

    Ok(())
}
