use super::*;

#[test]
fn extracts_reexported_struct_with_inherent_method_and_function() {
    let json: Value = serde_json::json!({
        "root": 0,
        "index": {
            "0": {
                "name": "sample_crate",
                "docs": "Sample crate summary.\n\nMore details.",
                "inner": { "module": { "items": [1, 2] } }
            },
            "1": {
                "name": "take_photo",
                "docs": "Captures a photo.",
                "span": { "filename": "packages/sample/src/lib.rs", "begin": [12, 1] },
                "inner": {
                    "function": {
                        "header": { "is_const": false, "is_async": false, "is_unsafe": false },
                        "generics": { "params": [] },
                        "sig": {
                            "inputs": [["session_id", { "primitive": "u32" }]],
                            "output": { "primitive": "bool" }
                        }
                    }
                }
            },
            "2": {
                "inner": { "use": { "name": "Client", "id": 3, "is_glob": false } }
            },
            "3": {
                "name": "Client",
                "docs": "Client handle.",
                "span": { "filename": "packages/sample/src/client.rs", "begin": [5, 1] },
                "inner": {
                    "struct": {
                        "generics": { "params": [] },
                        "kind": { "plain": { "fields": [] } },
                        "impls": [4]
                    }
                }
            },
            "4": {
                "inner": {
                    "impl": {
                        "trait": null,
                        "is_synthetic": false,
                        "items": [5]
                    }
                }
            },
            "5": {
                "name": "open",
                "docs": "Opens a session.",
                "inner": {
                    "function": {
                        "header": { "is_const": false, "is_async": false, "is_unsafe": false },
                        "generics": { "params": [] },
                        "sig": {
                            "inputs": [["self", { "borrowed_ref": { "is_mutable": false, "type": { "generic": "Self" } } }]],
                            "output": { "primitive": "u32" }
                        }
                    }
                }
            }
        }
    });

    let extracted = extract_crate(
        &json,
        &HashMap::new(),
        0,
        "sample-crate",
        "sample_crate",
        "0.1.0",
        true,
    )
    .expect("extract");
    assert_eq!(extracted.krate.summary, "Sample crate summary.");
    assert_eq!(extracted.items.len(), 2);
    let client = extracted
        .items
        .iter()
        .find(|i| i.name == "Client")
        .expect("Client");
    assert_eq!(client.members.len(), 1);
    assert_eq!(client.members[0].signature, "pub fn open(&self) -> u32");
    let func = extracted
        .items
        .iter()
        .find(|i| i.name == "take_photo")
        .expect("take_photo");
    assert_eq!(func.signature, "pub fn take_photo(session_id: u32) -> bool");
}

#[test]
fn extracts_structured_member_examples_from_rustdoc_sections() {
    let json: Value = serde_json::json!({
        "root": 0,
        "index": {
            "0": {
                "name": "sample_crate",
                "docs": "Sample crate.",
                "inner": { "module": { "items": [1] } }
            },
            "1": {
                "name": "CaptureConfig",
                "docs": "Camera capture config.",
                "span": { "filename": "packages/sample/src/lib.rs", "begin": [1, 1] },
                "inner": {
                    "struct": {
                        "generics": { "params": [] },
                        "kind": { "plain": { "fields": [2] } },
                        "impls": [3]
                    }
                }
            },
            "2": {
                "name": "resolution",
                "docs": "Target output size.\n\n# Examples\n\n- `\"1920x1080\"` — Full HD\n- `\"3840x2160\"` — 4K UHD",
                "inner": { "struct_field": { "primitive": "str" } }
            },
            "3": {
                "inner": { "impl": { "trait": null, "is_synthetic": false, "items": [4] } }
            },
            "4": {
                "name": "with_preset",
                "docs": "Builds a preset.\n\n# Examples\n\nQuick start:\n```rust,no_run\n# use sample_crate::CaptureConfig;\nlet cfg = CaptureConfig::with_preset();\n```",
                "inner": {
                    "function": {
                        "header": { "is_const": false, "is_async": false, "is_unsafe": false },
                        "generics": { "params": [] },
                        "sig": { "inputs": [], "output": { "generic": "Self" } }
                    }
                }
            }
        }
    });

    let extracted = extract_crate(&json, &HashMap::new(), 0, "sample-crate", "sample_crate", "0.1.0", false)
        .expect("extract");
    let item = &extracted.items[0];
    assert_eq!(item.members.len(), 2);

    let field = item.members.iter().find(|m| m.name == "resolution").expect("field");
    assert_eq!(field.examples.len(), 2);
    assert_eq!(field.examples[0].code, "\"1920x1080\"");
    assert_eq!(field.examples[0].label.as_deref(), Some("Full HD"));
    assert_eq!(field.examples[0].language, None);
    assert_eq!(field.examples[1].code, "\"3840x2160\"");
    assert_eq!(field.examples[1].label.as_deref(), Some("4K UHD"));

    let method = item.members.iter().find(|m| m.name == "with_preset").expect("method");
    assert_eq!(method.examples.len(), 1);
    assert_eq!(method.examples[0].label.as_deref(), Some("Quick start"));
    assert_eq!(method.examples[0].language.as_deref(), Some("rust"));
    assert_eq!(method.examples[0].code, "let cfg = CaptureConfig::with_preset();");
}

#[test]
fn extracts_crate_local_trait_impl_methods_with_inherited_docs_and_prefers_inherent() {
    let fn_self_u32 = || {
        serde_json::json!({
            "function": {
                "header": { "is_const": false, "is_async": false, "is_unsafe": false },
                "generics": { "params": [] },
                "sig": {
                    "inputs": [["self", { "borrowed_ref": { "is_mutable": false, "type": { "generic": "Self" } } }]],
                    "output": { "primitive": "u32" }
                }
            }
        })
    };

    let json: Value = serde_json::json!({
        "root": 0,
        "index": {
            "0": {
                "name": "clip",
                "docs": "Clipboard crate.",
                "inner": { "module": { "items": [1, 2] } }
            },
            "1": {
                "name": "DirectClipClient",
                "visibility": "public",
                "docs": "Direct clipboard client.",
                "span": { "filename": "packages/modules/clipboard/src/spec.rs", "begin": [1, 1] },
                "inner": {
                    "struct": {
                        "generics": { "params": [] },
                        "kind": { "plain": { "fields": [] } },
                        "impls": [10, 11, 12, 13]
                    }
                }
            },
            "2": {
                "name": "ClipBackend",
                "visibility": "public",
                "docs": "Backend trait.",
                "span": { "filename": "packages/modules/clipboard/src/spec.rs", "begin": [2, 1] },
                "inner": {
                    "trait": {
                        "generics": { "params": [] },
                        "items": [20, 21, 22]
                    }
                }
            },
            "10": {
                "inner": {
                    "impl": {
                        "trait": null,
                        "is_synthetic": false,
                        "items": [30]
                    }
                }
            },
            "11": {
                "inner": {
                    "impl": {
                        "trait": { "path": "ClipBackend", "id": 2 },
                        "is_synthetic": false,
                        "items": [31, 32],
                        "provided_trait_methods": ["clear"]
                    }
                }
            },
            "12": {
                "inner": {
                    "impl": {
                        "trait": { "path": "DirectClient", "id": 999 },
                        "is_synthetic": false,
                        "items": [33]
                    }
                }
            },
            "13": {
                "inner": {
                    "impl": {
                        "trait": { "path": "ClipBackend", "id": 2 },
                        "is_synthetic": false,
                        "blanket_impl": { "generic": "T" },
                        "items": [34]
                    }
                }
            },
            "20": {
                "name": "read_text",
                "docs": "Reads UTF-8 text from the clipboard.",
                "inner": fn_self_u32()
            },
            "21": {
                "name": "new",
                "docs": "Trait doc that must not shadow inherent new.",
                "inner": fn_self_u32()
            },
            "22": {
                "name": "clear",
                "docs": "Clears all clipboard contents.",
                "inner": fn_self_u32()
            },
            "30": {
                "name": "new",
                "docs": "Inherent constructor.",
                "inner": fn_self_u32()
            },
            "31": {
                "name": "read_text",
                "docs": null,
                "inner": fn_self_u32()
            },
            "32": {
                "name": "new",
                "docs": null,
                "inner": fn_self_u32()
            },
            "33": {
                "name": "from_external_trait",
                "docs": "Should be ignored.",
                "inner": fn_self_u32()
            },
            "34": {
                "name": "from_blanket",
                "docs": "Should be ignored.",
                "inner": fn_self_u32()
            }
        }
    });

    let extracted = extract_crate(
        &json,
        &HashMap::new(),
        0,
        "nativeview-clipboard",
        "clip",
        "0.1.0",
        true,
    )
    .expect("extract");
    let client = extracted
        .items
        .iter()
        .find(|i| i.name == "DirectClipClient")
        .expect("DirectClipClient");

    let names: Vec<&str> = client.members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, vec!["new", "read_text", "clear"]);
    assert_eq!(client.members[0].docs, "Inherent constructor.");
    assert_eq!(client.members[0].signature, "pub fn new(&self) -> u32");
    assert_eq!(client.members[1].docs, "Reads UTF-8 text from the clipboard.");
    assert_eq!(client.members[1].signature, "fn read_text(&self) -> u32");
    assert_eq!(client.members[2].docs, "Clears all clipboard contents.");
}
