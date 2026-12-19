use super::*;

#[test]
fn parses_realistic_multi_item_rust_spec_accurately() {
    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).expect("spec should parse cleanly");

    assert_eq!(spec.enums.len(), 2);
    assert_eq!(spec.enums[0].name, "HashAlgorithm");
    assert_eq!(spec.enums[0].variants.len(), 3);
    assert_eq!(spec.enums[1].name, "VideoQuality");
    assert_eq!(spec.enums[1].variants[1].value, 1);
    assert_eq!(spec.enums[1].variants[2].value, 10);
    assert_eq!(spec.enums[1].variants[3].value, 11);

    assert_eq!(spec.structs.len(), 4);
    assert!(spec.find_struct("FramePoint").unwrap().is_pod(&spec));
    assert!(spec.find_struct("DigestHeader").unwrap().is_pod(&spec));
    assert!(!spec.find_struct("SignedPayload").unwrap().is_pod(&spec));
    assert!(!spec.find_struct("Cursor").unwrap().is_pod(&spec));

    assert_eq!(spec.modules.len(), 1);
    let crypto = &spec.modules[0];
    assert_eq!(crypto.name, "Crypto");
    assert_eq!(crypto.trait_name, "CryptoSpec");
    assert_eq!(crypto.methods.len(), 11);
    assert!(crypto.interface_id().raw() >= NV_HYBRID_INTERFACE_ID_BASE);

    assert_eq!(spec.views.len(), 1);
    let video = &spec.views[0];
    assert_eq!(video.name, "VideoSurface");
    assert_eq!(video.trait_name, "VideoSurfaceSpec");
    assert_eq!(video.props.len(), 9);
    assert_eq!(video.events.len(), 2);
    assert_eq!(video.methods.len(), 3);
    assert!(video.interface_id().raw() >= NV_HYBRID_INTERFACE_ID_BASE);
    assert_ne!(crypto.interface_id(), video.interface_id());
    assert_ne!(crypto.schema_hash(&spec), video.schema_hash(&spec));
}

#[test]
fn generates_all_5_foreign_targets_deterministically_with_zero_json() {
    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).expect("parse spec");
    let first = generate_hybrid_all(&spec, HybridTarget::ALL).expect("generate all 5 targets");
    let second = generate_hybrid_all(&spec, HybridTarget::ALL).expect("generate second pass");

    assert_eq!(first.len(), 5);
    assert_eq!(first, second, "codegen output must be 100% deterministic");

    for output in &first {
        assert!(!output.files.is_empty());
        for file in &output.files {
            assert!(!file.content.is_empty());
            let fname = Path::new(&file.relative_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap();
            assert!(
                fname.contains(".generated."),
                "{} must obey the `<name>.generated.<ext>` naming convention",
                file.relative_path
            );
            // Guarantee no runtime JSON serialization across all 5 foreign targets
            assert!(
                !file.content.contains("serde_json"),
                "{} must not use serde_json",
                file.relative_path
            );
            assert!(
                !file.content.contains("org.json"),
                "{} must not use org.json",
                file.relative_path
            );
            assert!(
                !file.content.contains("JSON.parse") && !file.content.contains("JSON.stringify"),
                "{} must not use JSON.parse/stringify",
                file.relative_path
            );
            assert!(
                !file.content.contains("jsonEncode") && !file.content.contains("jsonDecode"),
                "{} must not use Dart JSON codec",
                file.relative_path
            );
            assert!(
                !file.content.contains("@objc") && !file.content.contains("NSObject"),
                "{} must not use Obj-C bridging",
                file.relative_path
            );
        }
    }
}

/// `#[prop] fn metadata(&self) -> NvValue` (`HybridType::Value`) keeps its true `NvValue` tags in
/// Rust proc-macro `decode_props` expansion (never double-wrapped as `Bytes`).
#[test]
fn value_direct_props_keep_true_tags_in_rust_expansion() {
    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).expect("parse spec");
    let rust_body = nativeview_hybrid_spec::generate_hybrid_rust_body(&spec).expect("expand rust");
    let rust_decode = rust_body
        .split_once("pub fn decode_props(")
        .and_then(|(_, rest)| rest.split_once("Ok(props)"))
        .map(|(body, _)| body)
        .expect("Rust decode_props body");
    assert!(
        rust_decode
            .lines()
            .map(str::trim)
            .any(|l| l == r#""metadata" => props.metadata = nativeview_abi::hybrid::HybridCodec::decode_value_ref(value)?,"#),
        "Rust expansion must decode `metadata` directly via HybridCodec::decode_value_ref"
    );
    let outputs = generate_hybrid_all(&spec, HybridTarget::ALL).expect("generate all 5 targets");
    assert_eq!(outputs.len(), 5);
    for output in &outputs {
        let src: String = output.files.iter().map(|f| f.content.as_str()).collect();
        assert!(
            src.contains("VideoSurfaceProps"),
            "{:?}: expected VideoSurfaceProps data type",
            output.target
        );
    }
}

#[test]
fn schema_hash_changes_on_any_abi_mutation() {
    let base = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).unwrap();
    let base_crypto_hash = base.modules[0].schema_hash(&base);
    let base_video_hash = base.views[0].schema_hash(&base);

    // Mutate a method param type in Crypto -> Crypto hash changes, VideoSurface hash unchanged
    let mut mutated_param = base.clone();
    mutated_param.modules[0].methods[1].params[0].ty = HybridType::I32;
    assert_ne!(
        mutated_param.modules[0].schema_hash(&mutated_param),
        base_crypto_hash
    );
    assert_eq!(
        mutated_param.views[0].schema_hash(&mutated_param),
        base_video_hash
    );

    // Mutate a transitively referenced POD struct field -> both hashes change because both reference FramePoint
    let mut mutated_struct = base.clone();
    mutated_struct.structs[0].fields[0].ty = HybridType::F64;
    assert_ne!(
        mutated_struct.modules[0].schema_hash(&mutated_struct),
        base_crypto_hash
    );
    assert_ne!(
        mutated_struct.views[0].schema_hash(&mutated_struct),
        base_video_hash
    );
}

#[test]
fn programmatic_rust_dsl_spec_matches_parsed_spec() {
    let dsl = HybridFileSpec {
        namespace: Some("MiniMath".to_string()),
        enums: vec![HybridEnumSpec {
            name: "Rounding".to_string(),
            variants: vec![
                HybridEnumVariant {
                    name: "Floor".to_string(),
                    value: 0,
                    doc: None,
                },
                HybridEnumVariant {
                    name: "Ceil".to_string(),
                    value: 1,
                    doc: None,
                },
            ],
            doc: None,
            ..Default::default()
        }],
        structs: vec![HybridStructSpec {
            name: "Vec2".to_string(),
            fields: vec![
                HybridFieldSpec {
                    name: "x".to_string(),
                    ty: HybridType::F64,
                    doc: None,
                    offset: None,
                    offset_64: None,
                },
                HybridFieldSpec {
                    name: "y".to_string(),
                    ty: HybridType::F64,
                    doc: None,
                    offset: None,
                    offset_64: None,
                },
            ],
            doc: None,
            ..Default::default()
        }],
        modules: vec![HybridModuleSpec {
            name: "Math".to_string(),
            trait_name: "MathSpec".to_string(),
            methods: vec![HybridMethodSpec {
                name: "scale".to_string(),
                params: vec![
                    HybridParamSpec {
                        name: "v".to_string(),
                        ty: HybridType::Struct("Vec2".to_string()),
                        doc: None,
                    },
                    HybridParamSpec {
                        name: "mode".to_string(),
                        ty: HybridType::Enum("Rounding".to_string()),
                        doc: None,
                    },
                ],
                return_type: HybridType::Struct("Vec2".to_string()),
                doc: None,
                has_self: true,
                optional: false,
                is_async: false,
                batchable: false,
            }],
            doc: None,
            ..Default::default()
        }],
        views: vec![HybridViewSpec {
            name: "PlotView".to_string(),
            trait_name: "PlotViewSpec".to_string(),
            props: vec![HybridPropSpec {
                name: "zoom".to_string(),
                ty: HybridType::F64,
                default_value: Some(HybridDefaultValue::Float(1.0)),
                doc: None,
            }],
            events: vec![HybridEventSpec {
                name: "on_hover".to_string(),
                params: vec![HybridParamSpec {
                    name: "pt".to_string(),
                    ty: HybridType::Struct("Vec2".to_string()),
                    doc: None,
                }],
                doc: None,
                retained: false,
            }],
            methods: vec![],
            doc: None,
            ..Default::default()
        }],
        ..Default::default()
    };

    dsl.validate().expect("programmatic spec should validate");
    let outputs = generate_hybrid_all(&dsl, HybridTarget::ALL).expect("generate all targets");
    assert_eq!(outputs.len(), 5);
    assert_eq!(
        outputs[0].files[0].relative_path,
        "MiniMathHybridAbi.generated.h"
    );
    assert_eq!(
        outputs[0].files[1].relative_path,
        "MiniMathHybridSpec.generated.hpp"
    );
}

#[test]
fn rejects_negative_and_malformed_specs() {
    let wrap = |body: &str| format!("#[nativeview_hybrid_spec]\npub mod ffi {{\n{body}\n}}\n");

    // 1. Empty spec (both bare file and empty `#[nativeview_hybrid_spec]` module)
    assert!(matches!(
        parse_hybrid_rust_spec("   // nothing here "),
        Err(CodegenError::Parse { .. })
    ));
    assert!(matches!(
        parse_hybrid_rust_spec(&wrap("   // nothing here ")),
        Err(CodegenError::Validation(_))
    ));

    // 2. Unterminated string literal
    assert!(matches!(
        parse_hybrid_rust_spec(&wrap(
            r#"
            #[nv_hybrid_module(name = "Broken)]
            pub trait BrokenSpec {}
            "#
        )),
        Err(CodegenError::Parse { .. })
    ));

    // 3. Unterminated block comment
    assert!(matches!(
        parse_hybrid_rust_spec("/* unclosed comment"),
        Err(CodegenError::Parse { .. })
    ));

    // 4. Duplicate struct / enum names
    assert!(matches!(
        parse_hybrid_rust_spec(&wrap(
            r#"
            #[nv_hybrid_enum]
            pub enum Dup { A = 0 }
            #[nv_hybrid_struct]
            pub struct Dup { pub x: i32 }
            "#
        )),
        Err(CodegenError::Validation(_))
    ));

    // 5. Unknown type reference
    assert!(matches!(
        parse_hybrid_rust_spec(&wrap(
            r#"
            #[nv_hybrid_module(name = "BadRef")]
            pub trait BadRefSpec {
                fn go(&self, x: DoesNotExist) -> i32;
            }
            "#
        )),
        Err(CodegenError::Validation(_))
    ));

    // 6. Recursive infinite-size value struct (direct cycle A -> B -> A)
    let cyc = parse_hybrid_rust_spec(&wrap(
        r#"
        #[nv_hybrid_struct]
        pub struct NodeA { pub b: NodeB }
        #[nv_hybrid_struct]
        pub struct NodeB { pub a: NodeA }
        "#,
    ));
    assert!(
        matches!(cyc, Err(CodegenError::Validation(ref m)) if m.contains("cycle")),
        "expected cycle validation error, got {cyc:?}"
    );

    // 7. Recursive infinite-size value struct through Option<Self>
    let opt_cyc = parse_hybrid_rust_spec(&wrap(
        r#"
        #[nv_hybrid_struct]
        pub struct SelfOpt { pub next: Option<SelfOpt> }
        "#,
    ));
    assert!(
        matches!(opt_cyc, Err(CodegenError::Validation(ref m)) if m.contains("cycle")),
        "expected Option<Self> cycle validation error, got {opt_cyc:?}"
    );

    // 8. Heap-indirected Vec<Self> breaks value-size cycle and IS allowed
    let tree_ok = parse_hybrid_rust_spec(&wrap(
        r#"
        #[nv_hybrid_struct]
        pub struct TreeNode {
            pub label: String,
            pub children: Vec<TreeNode>,
        }
        "#,
    ));
    assert!(
        tree_ok.is_ok(),
        "Vec<Self> should be valid, got {tree_ok:?}"
    );

    // 9. Invalid prop default type mismatch
    assert!(matches!(
        parse_hybrid_rust_spec(&wrap(
            r#"
            #[nv_hybrid_view(name = "BadView")]
            pub trait BadViewSpec {
                #[prop(default = "wrong")]
                fn count(&self) -> i32;
            }
            "#
        )),
        Err(CodegenError::Validation(_))
    ));

    // 10. Invalid identifier via programmatic IR
    let mut bad_ident = HybridFileSpec::default();
    bad_ident.enums.push(HybridEnumSpec {
        name: "123Bad".to_string(),
        variants: vec![HybridEnumVariant {
            name: "Ok".to_string(),
            value: 0,
            doc: None,
        }],
        doc: None,
        ..Default::default()
    });
    assert!(matches!(
        bad_ident.validate().map_err(CodegenError::from),
        Err(CodegenError::Validation(_))
    ));

    // 11. Reserved C++ hybrid runtime symbols must be rejected at top level
    for reserved in [
        "BinReader",
        "BinWriter",
        "DynamicValue",
        "NvValueTree",
        "OwnedBytes",
    ] {
        let src = wrap(&format!("#[nv_hybrid_struct]\npub struct {reserved} {{ pub x: u32 }}"));
        assert!(
            matches!(parse_hybrid_rust_spec(&src), Err(CodegenError::Validation(ref m)) if m.contains("reserved")),
            "expected reserved error for struct {reserved}"
        );
    }
    for reserved in ["checked_bytes", "to_slice", "require_done"] {
        let src = wrap(&format!("#[nv_hybrid_c_fn]\npub extern \"C\" fn {reserved}() -> u32;"));
        assert!(
            matches!(parse_hybrid_rust_spec(&src), Err(CodegenError::Validation(ref m)) if m.contains("reserved")),
            "expected reserved error for c_fn {reserved}"
        );
    }
}

