use std::collections::BTreeMap;

use super::*;
use crate::ast::{
    Block, CalloutKind, CardItem, CodeBlock, CompiledPage, CompiledSite, ComponentNode,
    ComponentProp, DirectiveBlock, Frontmatter, Inline, IslandTrigger, ListItem, LiveBlock,
    MdxTableAlign, PropValue, SourcePos, StepItem, TabItem, TocHeading,
};
use crate::highlight::{HighlightLine, HighlightSpan, HighlightedCode, MdxTokenKind};
use crate::nav::{NavLink, NavNode, NavTree, PrevNext};
use crate::search::SearchIndex;

fn sample_full_page() -> CompiledPage {
    let mut fm = Frontmatter {
        title: Some("Camera".into()),
        description: Some("Live camera capture".into()),
        order: Some(3),
        badge: Some("beta".into()),
        icon: Some("camera".into()),
        toc: true,
        draft: false,
        canonical: Some("https://nativeview.org/docs/modules/camera".into()),
        tags: vec!["media".into(), "hardware".into()],
        meta: BTreeMap::from([("stage".into(), "module-camera".into())]),
        arrays: BTreeMap::from([("platforms".into(), vec!["web".into(), "macos".into()])]),
    };
    fm.meta.insert("type".into(), "reference".into());

    let mut custom_attrs = BTreeMap::new();
    custom_attrs.insert("tone".into(), "subtle".into());

    CompiledPage {
        route: "/modules/camera".into(),
        source_path: "modules/camera/index.mdx".into(),
        frontmatter: fm,
        title: "Camera".into(),
        description: "Live camera capture".into(),
        toc: vec![
            TocHeading {
                level: 2,
                id: "setup".into(),
                text: "Setup".into(),
                line: 10,
            },
            TocHeading {
                level: 3,
                id: "permissions".into(),
                text: "Permissions".into(),
                line: 25,
            },
        ],
        blocks: vec![
            Block::Heading {
                level: 2,
                id: "setup".into(),
                content: vec![Inline::Text("Setup".into())],
                text: "Setup".into(),
                line: 10,
            },
            Block::Paragraph {
                content: vec![
                    Inline::Text("Use ".into()),
                    Inline::Strong(vec![Inline::Code("CameraView".into())]),
                    Inline::Emphasis(vec![Inline::Text(" directly".into())]),
                    Inline::Strikethrough(vec![Inline::Text(" legacy".into())]),
                    Inline::Math("x^2".into()),
                    Inline::Link {
                        text: vec![Inline::Text("Guide".into())],
                        url: "/quickstart".into(),
                        title: Some("Quickstart".into()),
                        pos: SourcePos::new(12, 5),
                    },
                    Inline::Image {
                        alt: "Preview".into(),
                        url: "/assets/cam.png".into(),
                        title: None,
                        pos: SourcePos::new(12, 30),
                    },
                    Inline::Autolink {
                        url: "https://nativeview.org".into(),
                        pos: SourcePos::new(12, 50),
                    },
                    Inline::HardBreak,
                    Inline::InlineComponent(ComponentNode {
                        name: "Badge".into(),
                        props: vec![
                            ComponentProp {
                                name: "label".into(),
                                value: PropValue::String("beta".into()),
                                pos: SourcePos::new(13, 8),
                            },
                            ComponentProp {
                                name: "count".into(),
                                value: PropValue::Int(-42),
                                pos: SourcePos::new(13, 20),
                            },
                            ComponentProp {
                                name: "scale".into(),
                                value: PropValue::Float(1.5),
                                pos: SourcePos::new(13, 30),
                            },
                            ComponentProp {
                                name: "live".into(),
                                value: PropValue::Bool(true),
                                pos: SourcePos::new(13, 40),
                            },
                        ],
                        children: Vec::new(),
                        self_closing: true,
                        pos: SourcePos::new(13, 1),
                    }),
                ],
                line: 12,
            },
            Block::CodeBlock(CodeBlock {
                lang: Some("rust".into()),
                title: Some("src/main.rs".into()),
                highlight_lines: vec![1, 3],
                show_line_numbers: true,
                live: true,
                meta: "live showLineNumbers".into(),
                code: "let cam = 1;\n".into(),
                highlighted: HighlightedCode {
                    lines: vec![HighlightLine {
                        line_no: 1,
                        highlighted: true,
                        span_start: 0,
                        span_end: 4,
                    }],
                    spans: vec![
                        HighlightSpan { kind: MdxTokenKind::Keyword, start: 0, end: 3 },
                        HighlightSpan { kind: MdxTokenKind::Plain, start: 3, end: 10 },
                        HighlightSpan { kind: MdxTokenKind::Number, start: 10, end: 11 },
                        HighlightSpan { kind: MdxTokenKind::Punctuation, start: 11, end: 12 },
                    ],
                },
                line: 15,
            }),
            Block::Math {
                latex: "\\sum_i x_i".into(),
                line: 20,
            },
            Block::List {
                ordered: true,
                start: 2,
                items: vec![
                    ListItem {
                        checked: Some(true),
                        blocks: vec![Block::Paragraph {
                            content: vec![Inline::Text("Done".into())],
                            line: 22,
                        }],
                        line: 22,
                    },
                    ListItem {
                        checked: Some(false),
                        blocks: vec![],
                        line: 23,
                    },
                    ListItem {
                        checked: None,
                        blocks: vec![],
                        line: 24,
                    },
                ],
                line: 22,
            },
            Block::Table {
                alignments: vec![
                    MdxTableAlign::None,
                    MdxTableAlign::Left,
                    MdxTableAlign::Center,
                    MdxTableAlign::Right,
                ],
                headers: vec![vec![Inline::Text("A".into())]],
                rows: vec![vec![vec![Inline::Text("1".into())]]],
                line: 26,
            },
            Block::Blockquote {
                blocks: vec![Block::ThematicBreak { line: 30 }],
                line: 29,
            },
            Block::Directive(DirectiveBlock::Callout {
                kind: CalloutKind::Warning,
                title: Some("Note".into()),
                blocks: vec![],
                line: 32,
            }),
            Block::Directive(DirectiveBlock::Tabs {
                items: vec![TabItem {
                    label: "Rust".into(),
                    blocks: vec![],
                    line: 35,
                }],
                line: 34,
            }),
            Block::Directive(DirectiveBlock::Steps {
                items: vec![StepItem {
                    title: "Install".into(),
                    blocks: vec![],
                    line: 38,
                }],
                line: 37,
            }),
            Block::Directive(DirectiveBlock::Cards {
                items: vec![CardItem {
                    title: "Camera".into(),
                    href: Some("/modules/camera".into()),
                    description: Some("Capture".into()),
                    icon: Some("camera".into()),
                    blocks: vec![],
                    line: 41,
                }],
                cols: Some(2),
                line: 40,
            }),
            Block::Directive(DirectiveBlock::Demo {
                id: "camera-stage".into(),
                hydrate: IslandTrigger::Visible,
                height: Some(280),
                title: Some("Live Camera".into()),
                blocks: vec![],
                line: 45,
            }),
            Block::Directive(DirectiveBlock::Custom {
                name: "banner".into(),
                attrs: custom_attrs,
                blocks: vec![],
                line: 48,
            }),
            Block::Component(ComponentNode {
                name: "LangTabs".into(),
                props: vec![],
                children: vec![Block::ThematicBreak { line: 51 }],
                self_closing: false,
                pos: SourcePos::new(50, 1),
            }),
        ],
        live_blocks: vec![LiveBlock {
            id: "camera-0".into(),
            lang: "rust".into(),
            title: Some("Demo".into()),
            code: "let cam = 1;".into(),
            line: 15,
        }],
        plain_text: "Setup Use CameraView directly".into(),
        code_refs: None,
    }
}

#[test]
fn page_codec_roundtrips_every_ast_variant_and_highlight_spans() {
    let page = sample_full_page();
    let encoded = PageCodec::encode(&page).expect("encode page");
    let decoded = PageCodec::decode(&encoded).expect("decode page");
    assert_eq!(decoded, page);
}

#[test]
fn page_codec_rejects_corruption_truncation_bad_magic_version_and_trailing_bytes() {
    let page = sample_full_page();
    let encoded = PageCodec::encode(&page).expect("encode page");

    assert_eq!(PageCodec::decode(&encoded[..10]), Err(PageCodecError::TooShort));

    let mut bad_magic = encoded.clone();
    bad_magic[0] ^= 0xff;
    assert!(matches!(
        PageCodec::decode(&bad_magic),
        Err(PageCodecError::InvalidMagic(_))
    ));

    let mut bad_ver = encoded.clone();
    bad_ver[16] = 99;
    assert_eq!(
        PageCodec::decode(&bad_ver),
        Err(PageCodecError::UnsupportedVersion(99))
    );

    let mut bad_res = encoded.clone();
    bad_res[18] = 1;
    assert_eq!(
        PageCodec::decode(&bad_res),
        Err(PageCodecError::NonZeroReserved(1))
    );

    let mut bad_ck = encoded.clone();
    bad_ck[25] ^= 0x01;
    assert!(matches!(
        PageCodec::decode(&bad_ck),
        Err(PageCodecError::ChecksumMismatch { .. })
    ));

    // Valid checksum over truncated payload must fail cleanly with UnexpectedEof.
    let truncated_payload = &encoded[..encoded.len() - CHECKSUM_BYTES - 12];
    let mut trunc_buf = truncated_payload.to_vec();
    let ck = xxh64(truncated_payload, 0);
    trunc_buf.extend_from_slice(&ck.to_le_bytes());
    assert_eq!(
        PageCodec::decode(&trunc_buf),
        Err(PageCodecError::UnexpectedEof)
    );

    // Valid checksum over payload with extra trailing byte must fail with TrailingBytes.
    let mut trail_payload = encoded[..encoded.len() - CHECKSUM_BYTES].to_vec();
    trail_payload.push(0xAA);
    let trail_ck = xxh64(&trail_payload, 0);
    trail_payload.extend_from_slice(&trail_ck.to_le_bytes());
    assert_eq!(
        PageCodec::decode(&trail_payload),
        Err(PageCodecError::TrailingBytes(1))
    );
}

#[test]
fn page_codec_rejects_highlight_spans_outside_their_code() {
    let page_with_spans = |code: &str, spans: &[(u32, u32)]| {
        let mut page = sample_full_page();
        page.blocks = vec![Block::CodeBlock(CodeBlock {
            lang: None,
            title: None,
            highlight_lines: Vec::new(),
            show_line_numbers: false,
            live: false,
            meta: String::new(),
            code: code.into(),
            highlighted: HighlightedCode {
                lines: vec![HighlightLine {
                    line_no: 1,
                    highlighted: false,
                    span_start: 0,
                    span_end: spans.len() as u32,
                }],
                spans: spans
                    .iter()
                    .map(|&(start, end)| HighlightSpan { kind: MdxTokenKind::Plain, start, end })
                    .collect(),
            },
            line: 1,
        })];
        page
    };
    // "é" is two bytes: a gap between spans round-trips, a split character does not.
    let ok = page_with_spans("aé b", &[(0, 3), (4, 5)]);
    assert_eq!(PageCodec::decode(&PageCodec::encode(&ok).unwrap()), Ok(ok));
    for spans in [&[(0, 2)][..], &[(0, 6)], &[(5, 5), (5, 9)]] {
        let bytes = PageCodec::encode(&page_with_spans("aé b", spans)).unwrap();
        assert_eq!(PageCodec::decode(&bytes), Err(PageCodecError::InvalidSpan), "{spans:?}");
    }
    for spans in [&[(3, 1)][..], &[(0, 3), (1, 4)]] {
        let page = page_with_spans("aé b", spans);
        assert_eq!(PageCodec::encode(&page), Err(PageCodecError::InvalidSpan), "{spans:?}");
    }
}

#[test]
fn page_codec_enforces_nesting_depth_limit() {
    let mut nested = Block::ThematicBreak { line: 1 };
    for _ in 0..(MAX_AST_DEPTH + 4) {
        nested = Block::Blockquote {
            blocks: vec![nested],
            line: 1,
        };
    }
    let mut page = sample_full_page();
    page.blocks = vec![nested];
    let encoded = PageCodec::encode(&page).expect("encode deep page");
    assert_eq!(
        PageCodec::decode(&encoded),
        Err(PageCodecError::DepthExceeded(MAX_AST_DEPTH))
    );
}

#[test]
fn nav_manifest_codec_roundtrips_and_remote_site_installs_pages() {
    let p1 = sample_full_page();
    let mut p2 = p1.clone();
    p2.route = "/quickstart".into();
    p2.source_path = "quickstart.mdx".into();
    p2.title = "Quickstart".into();

    let manifest = NavManifest {
        nav: NavTree {
            items: vec![
                NavNode::Separator {
                    title: Some("Start".into()),
                },
                NavNode::Page {
                    title: "Quickstart".into(),
                    route: "/quickstart".into(),
                    badge: None,
                    icon: Some("rocket".into()),
                },
                NavNode::Folder {
                    title: "Modules".into(),
                    slug: "modules".into(),
                    index_route: Some("/modules".into()),
                    collapsed: false,
                    badge: Some("beta".into()),
                    icon: None,
                    children: vec![NavNode::Page {
                        title: "Camera".into(),
                        route: "/modules/camera".into(),
                        badge: Some("beta".into()),
                        icon: Some("camera".into()),
                    }],
                },
                NavNode::ExternalLink {
                    title: "GitHub".into(),
                    href: "https://github.com/nativeview/nativeview".into(),
                    badge: None,
                    icon: None,
                },
            ],
        },
        prev_next: BTreeMap::from([(
            "/quickstart".into(),
            PrevNext {
                prev: None,
                next: Some(NavLink {
                    title: "Camera".into(),
                    route: "/modules/camera".into(),
                }),
            },
        )]),
        pages: vec![
            NavPageMeta {
                route: p2.route.clone(),
                source_path: p2.source_path.clone(),
                title: p2.title.clone(),
                description: p2.description.clone(),
                frontmatter: p2.frontmatter.clone(),
                asset_path: format!("pages/{}.11111111.nv-page", page_asset_slug(&p2.route)),
            },
            NavPageMeta {
                route: p1.route.clone(),
                source_path: p1.source_path.clone(),
                title: p1.title.clone(),
                description: p1.description.clone(),
                frontmatter: p1.frontmatter.clone(),
                asset_path: format!("pages/{}.22222222.nv-page", page_asset_slug(&p1.route)),
            },
        ],
    };

    let bytes = NavManifestCodec::encode(&manifest).expect("encode manifest");
    let decoded = NavManifestCodec::decode(&bytes).expect("decode manifest");
    assert_eq!(decoded, manifest);

    let site = CompiledSite::with_remote_pages(decoded, vec![p2.clone()], SearchIndex::default());
    assert!(site.has_page("/quickstart"));
    assert!(site.has_page("/modules/camera"));
    assert!(site.is_page_loaded("/quickstart"));
    assert!(!site.is_page_loaded("/modules/camera"));
    assert_eq!(
        site.remote_page_asset_path("/modules/camera"),
        Some("pages/modules__camera.22222222.nv-page")
    );
    assert_eq!(site.page("/quickstart").expect("preloaded").blocks.len(), p2.blocks.len());
    // Unloaded page returns lightweight metadata stub until installed.
    assert!(site.page("/modules/camera").expect("stub").blocks.is_empty());

    assert!(site.install_remote_page(p1.clone()));
    assert!(!site.install_remote_page(p1.clone()), "second install is idempotent");
    assert!(site.is_page_loaded("/modules/camera"));
    assert_eq!(
        site.page("/modules/camera").expect("installed").blocks.len(),
        p1.blocks.len()
    );
}

#[cfg(feature = "compile")]
#[test]
fn a_page_loader_decodes_each_page_once_when_it_is_opened() {
    use std::sync::atomic::{AtomicU32, Ordering};

    use crate::{CompileOptions, SiteSource, compile_document, compile_site};

    static LOADS: AtomicU32 = AtomicU32::new(0);
    fn load(asset_path: &str) -> Option<CompiledPage> {
        LOADS.fetch_add(1, Ordering::Relaxed);
        (asset_path == "0").then(|| compile_document("/quickstart", "quickstart.mdx", "# Quickstart\n\nHello."))
    }
    let mut source = SiteSource::new();
    source.insert("quickstart.mdx", "# Quickstart\n\nHello.");
    source.insert("broken.mdx", "# Broken");
    let compiled = compile_site(&source, &CompileOptions::default());
    let manifest = NavManifest::from_site(&compiled, |page| if page.route == "/quickstart" { "0" } else { "1" }.to_owned());
    let site = CompiledSite::with_page_loader(manifest, load, SearchIndex::default());
    assert_eq!(LOADS.load(Ordering::Relaxed), 0, "navigation needs no page body");
    assert_eq!(site.remote_page_asset_path("/quickstart"), None, "there is nothing to fetch");
    assert_eq!(site.remote_routes().count(), 0);

    assert!(!site.page("/quickstart").expect("page").blocks.is_empty());
    assert!(site.is_page_loaded("/quickstart"));
    assert_eq!(LOADS.load(Ordering::Relaxed), 1);

    // A page the loader cannot produce keeps its title and has no body.
    assert!(!site.is_page_loaded("/broken"));
    let stub = site.page("/broken").expect("stub");
    assert_eq!(stub.title, "Broken");
    assert!(stub.blocks.is_empty());
}

#[test]
fn page_asset_slug_normalizes_routes() {
    assert_eq!(page_asset_slug("/"), "index");
    assert_eq!(page_asset_slug(""), "index");
    assert_eq!(page_asset_slug("/quickstart/"), "quickstart");
    assert_eq!(page_asset_slug("/modules/camera"), "modules__camera");
}

#[test]
fn enum_tags_keep_their_wire_numbers_and_reject_unknown_ones() {
    fn check<T: Copy + PartialEq + std::fmt::Debug>(kind: &'static str, all: &[T], number: impl Fn(T) -> u8) {
        for (raw, &value) in (0u8..).zip(all) {
            assert_eq!(number(value), raw, "{value:?}");
            assert_eq!(inlines::read_tag(&mut ByteReader::new(&[raw]), kind, all).expect("known tag"), value);
        }
        for raw in [all.len() as u8, u8::MAX] {
            match inlines::read_tag(&mut ByteReader::new(&[raw]), kind, all) {
                Err(PageCodecError::InvalidTag { kind: k, raw: r }) => assert_eq!((k, r), (kind, raw)),
                other => panic!("{kind} {raw}: {other:?}"),
            }
        }
    }
    check("MdxTableAlign", &MdxTableAlign::ALL, |v| v as u8);
    check("CalloutKind", &CalloutKind::ALL, |v| v as u8);
    check("MdxTokenKind", &MdxTokenKind::ALL, |v| v as u8);
    check("IslandTrigger", IslandTrigger::ALL, |v| v as u8);
}
