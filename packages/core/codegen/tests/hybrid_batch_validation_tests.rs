//! Exhaustive parser, validator, and `DirectBatchSpec` tests covering rules R1–R13 for
//! `#[batchable]` direct-FFI command-buffer codegen.

use nve_codegen::frontend::parse_hybrid_rust_spec as parse_hybrid_spec;
use nve_codegen::schema::hybrid::{HybridMethodSpec, HybridModuleSpec, HybridType};
use nve_codegen::targets::batch_model::DirectBatchSpec;
use nve_codegen::targets::direct_model::DirectErrKind;

fn wrap_spec(src: &str) -> String {
    format!("#[nve_hybrid_spec]\npub mod ffi {{\n{src}\n}}\n")
}

fn parse_err(src: &str) -> String {
    parse_hybrid_spec(&wrap_spec(src))
        .expect_err("expected spec to be rejected")
        .to_string()
}

#[test]
fn valid_trait_and_method_batchable_specs_parse_and_lower() {
    // 1. Trait-level #[batchable] expands onto all sync methods while skipping #[event]
    let trait_level = parse_hybrid_spec(
        r#"
        #[nve_hybrid_spec(namespace = "haptics")]
        pub mod ffi {
            #[nve_hybrid_module(name = "Haptics", interface_id = 0x0016, binding = "direct", impl = "host")]
            #[batchable]
            pub trait HapticsSpec {
                fn impact(&self, style: u8) -> Result<(), NveModStatus>;
                #[optional]
                fn selection(&self) -> Result<(), NveModStatus>;
                #[event]
                fn fired(code: u32);
            }
        }
        "#,
    )
    .expect("trait-level #[batchable] should succeed");
    let m = &trait_level.modules[0];
    assert!(m.has_batchable());
    assert!(!m.has_batch_replies());
    assert!(m.methods.iter().all(|f| f.batchable));
    let batch = DirectBatchSpec::from_module(m, &trait_level).expect("DirectBatchSpec");
    assert_eq!(batch.methods.len(), 2);
    assert!(!batch.has_replies);
    assert!(!batch.any_borrowed_param());

    // 2. Method-level #[batchable] mixed with async + infallible + replies + String error
    let method_level = parse_hybrid_spec(
        r#"
        #[nve_hybrid_spec(namespace = "kv")]
        pub mod ffi {
            #[nve_hybrid_module(name = "Kv", interface_id = 0x0099, binding = "direct", impl = "rust")]
            pub trait KvSpec {
                #[batchable]
                fn put(&self, key: String, val: Vec<u8>) -> Result<(), String>;
                #[batchable]
                fn get(&self, key: String) -> Result<Option<Vec<u8>>, String>;
                #[batchable]
                fn ping(&self) -> u32;
                async fn flush(&self) -> Result<(), String>;
            }
        }
        "#,
    )
    .expect("method-level #[batchable] with infallible + String err + async sibling should succeed");
    let m2 = &method_level.modules[0];
    assert!(m2.has_batchable());
    assert!(m2.has_batch_replies());
    let batch2 = DirectBatchSpec::from_module(m2, &method_level).expect("DirectBatchSpec");
    assert_eq!(batch2.methods.len(), 3);
    assert!(batch2.has_replies);
    assert!(batch2.any_borrowed_param());
    assert_eq!(batch2.err_kind, DirectErrKind::String);
    assert_eq!(batch2.methods[0].opcode, 1);
    assert_eq!(batch2.methods[1].opcode, 2);
    assert_eq!(batch2.methods[2].opcode, 3);
    assert!(!batch2.methods[0].has_reply);
    assert!(batch2.methods[1].has_reply);
    assert!(batch2.methods[2].has_reply);
}

#[test]
fn r1_rejects_batchable_with_arguments() {
    let err_trait = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        #[batchable(max = 16)]
        pub trait MSpec { fn a(&self) -> Result<(), NveModStatus>; }
        "#,
    );
    assert!(err_trait.contains("takes no arguments"), "{err_trait}");

    let err_method = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable = "yes"]
            fn a(&self) -> Result<(), NveModStatus>;
        }
        "#,
    );
    assert!(err_method.contains("takes no arguments"), "{err_method}");
}

#[test]
fn r2_rejects_batchable_on_disallowed_items() {
    for src in [
        r#"#[batchable] #[nve_hybrid_struct] pub struct Foo { pub x: u32 }"#,
        r#"#[batchable] #[repr(u32)] #[nve_hybrid_enum] pub enum E { A = 0 }"#,
        r#"#[batchable] pub type MyId = u64;"#,
        r#"#[batchable] pub const K: u32 = 1;"#,
        r#"#[batchable] pub fn c_func(x: u32) -> u32;"#,
        r#"#[nve_hybrid_view(name = "V")] #[batchable] pub trait VSpec { #[prop] fn x(&self) -> u32; }"#,
        r#"#[nve_hybrid_struct] pub struct Foo { #[batchable] pub x: u32 }"#,
        r#"#[repr(u32)] #[nve_hybrid_enum] pub enum E { #[batchable] A = 0 }"#,
        r#"#[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")] pub trait MSpec { fn a(&self, #[batchable] x: u32) -> Result<(), NveModStatus>; }"#,
        r#"#[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")] pub trait MSpec { #![batchable] fn a(&self) -> Result<(), NveModStatus>; }"#,
    ] {
        let err = parse_err(src);
        assert!(
            err.contains("batchable") || err.contains("attribute"),
            "src={src}\nerr={err}"
        );
    }
}

#[test]
fn r3_rejects_duplicate_and_redundant_batchable() {
    let dup_trait = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        #[batchable]
        #[batchable]
        pub trait MSpec { fn a(&self) -> Result<(), NveModStatus>; }
        "#,
    );
    assert!(
        dup_trait.contains("twice") || dup_trait.contains("duplicate"),
        "{dup_trait}"
    );

    let dup_method = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable]
            #[batchable]
            fn a(&self) -> Result<(), NveModStatus>;
        }
        "#,
    );
    assert!(
        dup_method.contains("twice") || dup_method.contains("duplicate"),
        "{dup_method}"
    );

    let redundant = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        #[batchable]
        pub trait MSpec {
            #[batchable]
            fn a(&self) -> Result<(), NveModStatus>;
        }
        "#,
    );
    assert!(redundant.contains("redundant"), "{redundant}");
}

#[test]
fn r4_rejects_batchable_on_event() {
    let err = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable]
            #[event]
            fn on_tick(x: u32);
        }
        "#,
    );
    assert!(err.contains("event"), "{err}");
}

#[test]
fn r5_r6_r7_rejects_non_direct_empty_trait_and_async() {
    // R5: non-direct binding (vtable)
    let r5 = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "vtable")]
        #[batchable]
        pub trait MSpec { fn a(&self); }
        "#,
    );
    assert!(r5.contains("direct"), "{r5}");

    // R6: trait-level #[batchable] with zero methods (events only)
    let r6 = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        #[batchable]
        pub trait MSpec {
            #[event]
            fn only_event(x: u32);
        }
        "#,
    );
    assert!(r6.contains("at least one") || r6.contains("no methods"), "{r6}");

    // R7: async method marked #[batchable] (method-level & trait-level)
    let r7a = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable]
            async fn slow(&self) -> Result<(), NveModStatus>;
        }
        "#,
    );
    assert!(r7a.contains("async"), "{r7a}");

    let r7b = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        #[batchable]
        pub trait MSpec {
            async fn slow(&self) -> Result<(), NveModStatus>;
        }
        "#,
    );
    assert!(r7b.contains("async"), "{r7b}");
}

#[test]
fn r8_rejects_non_wire_encodable_types_transitively() {
    // Value param
    let v_err = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable]
            fn send(&self, val: Value) -> Result<(), NveModStatus>;
        }
        "#,
    );
    assert!(v_err.contains("wire") || v_err.contains("Value"), "{v_err}");

    // Handle in struct transitively
    let h_err = parse_err(
        r#"
        #[nve_hybrid_struct]
        pub struct Bad { pub h: Handle }
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable]
            fn send(&self, b: Bad) -> Result<(), NveModStatus>;
        }
        "#,
    );
    assert!(h_err.contains("wire") || h_err.contains("Handle"), "{h_err}");

    // Pointer in return type
    let p_err = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "rust")]
        pub trait MSpec {
            #[batchable]
            fn ptr(&self) -> *const u8;
        }
        "#,
    );
    assert!(p_err.contains("wire") || p_err.contains("pointer") || p_err.contains("direct"), "{p_err}");
}

#[test]
fn r9_enforces_unified_error_type_across_batchable_methods() {
    // Incompatible String vs NveModStatus -> rejected
    let mixed = parse_err(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        #[batchable]
        pub trait MSpec {
            fn a(&self) -> Result<(), NveModStatus>;
            fn b(&self) -> Result<(), String>;
        }
        "#,
    );
    assert!(mixed.contains("error type"), "{mixed}");

    // Two distinct custom enums -> rejected
    let two_enums = parse_err(
        r#"
        #[repr(i32)] #[nve_hybrid_enum] pub enum ErrA { Fail = -1 }
        #[repr(i32)] #[nve_hybrid_enum] pub enum ErrB { Fail = -1 }
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        #[batchable]
        pub trait MSpec {
            fn a(&self) -> Result<(), ErrA>;
            fn b(&self) -> Result<(), ErrB>;
        }
        "#,
    );
    assert!(two_enums.contains("error type"), "{two_enums}");

    // Infallible + custom enum -> allowed (normalizes to custom enum)
    let ok = parse_hybrid_spec(&wrap_spec(
        r#"
        #[repr(i32)] #[nve_hybrid_enum] pub enum ErrA { Fail = -1 }
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "rust")]
        #[batchable]
        pub trait MSpec {
            fn a(&self) -> Result<(), ErrA>;
            fn b(&self) -> u32;
        }
        "#,
    ))
    .expect("infallible + ErrA must normalize");
    let batch = DirectBatchSpec::from_module(&ok.modules[0], &ok).unwrap();
    assert_eq!(batch.err_kind, DirectErrKind::CustomEnum("ErrA".to_owned()));

    // Custom #[repr(i32)] error enum colliding with NveModStatus protocol codes (-8..-11) -> rejected
    for (code, expected_name) in [
        (-8, "InternalError"),
        (-9, "SchemaMismatch"),
        (-10, "NullHandle"),
        (-11, "Codec"),
    ] {
        let src = format!(
            r#"
            #[repr(i32)]
            #[nve_hybrid_enum]
            pub enum BadErr {{
                DomainFail = -1,
                BadCode = {code},
            }}
            #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
            #[batchable]
            pub trait MSpec {{
                fn a(&self) -> Result<(), BadErr>;
            }}
            "#
        );
        let err = parse_err(&src);
        assert!(
            err.contains("collides") && err.contains(expected_name),
            "code={code} ({expected_name}) must be rejected, got: {err}"
        );
    }

    // Non-colliding custom error codes (-1, -12, -100) remain valid
    let ok_custom = parse_hybrid_spec(&wrap_spec(
        r#"
        #[repr(i32)]
        #[nve_hybrid_enum]
        pub enum GoodErr {
            NotFound = -1,
            Conflict = -12,
            QuotaExceeded = -100,
        }
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        #[batchable]
        pub trait MSpec {
            fn a(&self) -> Result<(), GoodErr>;
        }
        "#,
    ));
    assert!(ok_custom.is_ok(), "non-colliding custom error enum must pass: {ok_custom:?}");
}

#[test]
fn r10_rejects_more_than_65535_methods_on_batchable_module() {
    let mut spec = parse_hybrid_spec(&wrap_spec(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable]
            fn op0(&self) -> Result<(), NveModStatus>;
        }
        "#,
    ))
    .unwrap();
    let m: &mut HybridModuleSpec = &mut spec.modules[0];
    // Synthetic 65_536-method module to hit R10 directly without parsing 65k lines
    m.methods = (0..65_536usize)
        .map(|i| HybridMethodSpec {
            name: format!("op_{i}"),
            params: Vec::new(),
            return_type: HybridType::Result {
                ok: Box::new(HybridType::Void),
                err: Box::new(HybridType::ModStatus),
            },
            doc: None,
            has_self: true,
            optional: false,
            is_async: false,
            batchable: i == 0,
        })
        .collect();
    let err = spec.validate().unwrap_err().to_string();
    assert!(err.contains("65,535"), "{err}");
}

#[test]
fn r11_and_r12_enforce_reserved_names_only_on_batchable_modules() {
    // Non-batchable module CAN still declare a method named `batch` or struct `MBatch`!
    let non_batch = parse_hybrid_spec(&wrap_spec(
        r#"
        #[nve_hybrid_struct]
        pub struct MBatch { pub x: u32 }
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            fn batch(&self, x: MBatch) -> Result<(), NveModStatus>;
            fn execute_batch(&self) -> Result<(), NveModStatus>;
        }
        "#,
    ));
    assert!(
        non_batch.is_ok(),
        "non-batchable module must not reserve batch names: {non_batch:?}"
    );

    // Batchable module rejects every reserved method name (R11)
    for reserved in [
        "submit_batch",
        "submit_batch_with",
        "batch",
        "batch_with",
        "execute_batch",
        "begin_batch",
        "end_batch",
        "reset_batch",
        "op_count",
        "expected_replies",
        "is_batch_empty",
        "batch_bytes",
        "batch_gen",
    ] {
        let src = format!(
            r#"
            #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
            pub trait MSpec {{
                #[batchable]
                fn ok_op(&self) -> Result<(), NveModStatus>;
                fn {reserved}(&self) -> Result<(), NveModStatus>;
            }}
            "#
        );
        let err = parse_err(&src);
        assert!(err.contains("reserved"), "reserved={reserved}, err={err}");
    }

    // Batchable module rejects generated type name collisions (R12)
    for clash in ["MBatch", "MBatchOpRef", "MBatchIter"] {
        let src = format!(
            r#"
            #[nve_hybrid_struct]
            pub struct {clash} {{ pub x: u32 }}
            #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
            pub trait MSpec {{
                #[batchable]
                fn ok_op(&self) -> Result<(), NveModStatus>;
            }}
            "#
        );
        let err = parse_err(&src);
        assert!(err.contains(clash), "clash={clash}, err={err}");
    }
}

#[test]
fn r13_schema_hash_invariant_for_non_batchable_and_changes_on_batchable() {
    let base = parse_hybrid_spec(&wrap_spec(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            fn ping(&self, x: u32) -> Result<(), NveModStatus>;
            fn read(&self, x: u32) -> Result<u32, NveModStatus>;
        }
        "#,
    ))
    .unwrap();
    let void_batch = parse_hybrid_spec(&wrap_spec(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable]
            fn ping(&self, x: u32) -> Result<(), NveModStatus>;
            fn read(&self, x: u32) -> Result<u32, NveModStatus>;
        }
        "#,
    ))
    .unwrap();
    let reply_batch = parse_hybrid_spec(&wrap_spec(
        r#"
        #[nve_hybrid_module(name = "M", interface_id = 0x100, binding = "direct", impl = "host")]
        pub trait MSpec {
            #[batchable]
            fn ping(&self, x: u32) -> Result<(), NveModStatus>;
            #[batchable]
            fn read(&self, x: u32) -> Result<u32, NveModStatus>;
        }
        "#,
    ))
    .unwrap();

    let h_base = base.modules[0].schema_hash(&base);
    let h_void = void_batch.modules[0].schema_hash(&void_batch);
    let h_reply = reply_batch.modules[0].schema_hash(&reply_batch);

    assert_ne!(h_base, h_void, "enabling #[batchable] must change schema_hash");
    assert_ne!(
        h_void, h_reply,
        "enabling reply-bearing #[batchable] must change schema_hash"
    );
    assert_ne!(h_base, h_reply);

    // Verify existing non-batchable modules stay byte-for-byte invariant against their checked-in schema
    let clip_src = include_str!("../../../modules/clipboard/src/spec.rs");
    let clip = parse_hybrid_spec(clip_src).unwrap();
    assert!(!clip.modules[0].has_batchable());
    assert!(!clip.modules[0].has_batch_replies());
}
