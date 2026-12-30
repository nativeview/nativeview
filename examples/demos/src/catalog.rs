//! Static metadata catalog and query helpers for interactive NativeView demos.

include!(concat!(env!("OUT_DIR"), "/demo_sources.generated.rs"));

#[cfg(feature = "compressed-sources")]
fn demo_sources_blob() -> &'static str {
    use std::io::Read as _;
    use std::sync::OnceLock;

    const DEFLATED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/demo_sources.generated.deflate"));
    static INFLATED: OnceLock<String> = OnceLock::new();
    INFLATED
        .get_or_init(|| {
            let mut buf = Vec::with_capacity(DEMO_SOURCES_RAW_LEN);
            flate2::read::DeflateDecoder::new(DEFLATED)
                .read_to_end(&mut buf)
                .ok()
                .and_then(|_| String::from_utf8(buf).ok())
                .unwrap_or_default()
        })
        .as_str()
}

#[cfg(not(feature = "compressed-sources"))]
fn demo_sources_blob() -> &'static str {
    static RAW: &str = include_str!(concat!(env!("OUT_DIR"), "/demo_sources.generated.txt"));
    RAW
}

/// Top-level functional grouping for filtering demos in the gallery and navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DemoCategory {
    /// Search bars, autocomplete inputs, and selection portals.
    Search,
    /// Draggable sheets, capsules, and overlay transitions.
    SheetsAndOverlays,
    /// Card stacks, decks, and shared-element transitions.
    CardsAndDeck,
    /// Tactile controls, rotary dials, and detent pickers.
    ControlsAndDials,
    /// Fragment shaders, procedural surfaces, and custom canvas demos.
    ShadersAndCanvas,
    /// Verification codes, structured inputs, and animated form fields.
    InputsAndForms,
    /// Spring physics showcases, micro-interactions, and motion catalogs.
    Motion,
    /// Records that people look through, sort, group and change.
    Data,
}

impl DemoCategory {
    /// Every demo category in canonical display order.
    pub const ALL: &'static [DemoCategory] = &[
        Self::Search,
        Self::SheetsAndOverlays,
        Self::CardsAndDeck,
        Self::ControlsAndDials,
        Self::ShadersAndCanvas,
        Self::InputsAndForms,
        Self::Motion,
        Self::Data,
    ];

    /// Stable URL-safe identifier for this category.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::SheetsAndOverlays => "sheets-and-overlays",
            Self::CardsAndDeck => "cards-and-deck",
            Self::ControlsAndDials => "controls-and-dials",
            Self::ShadersAndCanvas => "shaders-and-canvas",
            Self::InputsAndForms => "inputs-and-forms",
            Self::Motion => "motion",
            Self::Data => "data",
        }
    }

    /// Human-readable display label for this category.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Search => "Search",
            Self::SheetsAndOverlays => "Sheets & Overlays",
            Self::CardsAndDeck => "Cards & Deck",
            Self::ControlsAndDials => "Controls & Dials",
            Self::ShadersAndCanvas => "Shaders & Canvas",
            Self::InputsAndForms => "Inputs & Forms",
            Self::Motion => "Motion",
            Self::Data => "Data",
        }
    }

    /// Resolves a category from its URL slug.
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.slug() == slug)
    }
}

/// Preferred stage viewport framing for presenting a demo on desktop and web hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DemoFrame {
    /// Adapts to the surrounding stage container without fixed dimensions.
    Auto,
    /// Portrait handset viewport (`390 × 844` logical points).
    Phone,
    /// Balanced square canvas (`520 × 520` logical points).
    Square,
    /// Wide desktop stage (`920 × 560` logical points).
    Wide,
}

impl DemoFrame {
    /// Every frame preset in canonical display order.
    pub const ALL: &'static [DemoFrame] = &[Self::Auto, Self::Phone, Self::Square, Self::Wide];

    /// Stable URL-safe identifier for this frame preset.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Phone => "phone",
            Self::Square => "square",
            Self::Wide => "wide",
        }
    }

    /// Human-readable display label for this frame preset.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Phone => "Phone",
            Self::Square => "Square",
            Self::Wide => "Wide",
        }
    }

    /// Fixed `(width, height)` in logical points, or `None` for [`Self::Auto`].
    #[must_use]
    pub const fn dimensions(self) -> Option<(f32, f32)> {
        match self {
            Self::Auto => None,
            Self::Phone => Some((390.0, 844.0)),
            Self::Square => Some((520.0, 520.0)),
            Self::Wide => Some((920.0, 560.0)),
        }
    }

    /// Resolves a frame preset from its URL slug.
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|f| f.slug() == slug)
    }
}

/// Cross-reference from a demo to one of the NativeView documentation pages it exercises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemoPrimitiveRef {
    /// Concise display label shown on the demo badge or sidebar.
    pub label: &'static str,
    /// Site-relative route to an existing `/docs/...` page.
    pub docs_route: &'static str,
}

/// Complete declarative descriptor for a single interactive demo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemoSpec {
    /// Stable URL slug (e.g. `"flight-search"`).
    pub slug: &'static str,
    /// Canonical route on `nativeview.org` (e.g. `"/demos/flight-search"`).
    pub route: &'static str,
    /// Concise display title.
    pub title: &'static str,
    /// One-sentence factual summary of the interaction and primitives shown.
    pub tagline: &'static str,
    /// Functional category used for filtering.
    pub category: DemoCategory,
    /// Recommended default viewport frame.
    pub default_frame: DemoFrame,
    /// Six-digit hex accent color (e.g. `"#1838D8"`).
    pub accent_hex: &'static str,
    /// NativeView primitives and capability modules linked to documentation.
    pub primitives: &'static [DemoPrimitiveRef],
    /// Web host system identifiers required when registering lazy browser modules.
    pub web_systems: &'static [&'static str],
}

impl DemoSpec {
    /// Complete Rust source of the demo file for inline inspection and `llms.txt` export.
    ///
    /// Lazily inflated once from the build-time deflated demo source bundle on first access.
    #[must_use]
    pub fn source(&self) -> &'static str {
        let Ok(idx) = DEMO_SOURCES_INDEX.binary_search_by_key(&self.slug, |&(s, _, _)| s) else {
            return "";
        };
        let (_, offset, len) = DEMO_SOURCES_INDEX[idx];
        let start = offset as usize;
        let Some(end) = start.checked_add(len as usize) else {
            return "";
        };
        demo_sources_blob().get(start..end).unwrap_or("")
    }
}

/// Ordered registry of all shipped interactive demos.
pub const DEMOS: &[DemoSpec] = &[
    DemoSpec {
        slug: "flight-search",
        route: "/demos/flight-search",
        title: "Aligned Flight Search",
        tagline: "Inline autocomplete field with a sliding contrast-inverted pill and keyboard selection.",
        category: DemoCategory::Search,
        default_frame: DemoFrame::Square,
        accent_hex: "#1838D8",
        primitives: &[
            DemoPrimitiveRef {
                label: "BoxShape::inset",
                docs_route: "/docs/guides/shapes",
            },
            DemoPrimitiveRef {
                label: "Motion",
                docs_route: "/docs/modules/motion",
            },
            DemoPrimitiveRef {
                label: "Text Input",
                docs_route: "/docs/modules/text-input",
            },
            DemoPrimitiveRef {
                label: "View & Signals",
                docs_route: "/docs/guides/view-signals",
            },
        ],
        web_systems: &["motion", "text-input"],
    },
    DemoSpec {
        slug: "fluid-sheet",
        route: "/demos/fluid-sheet",
        title: "Fluid Sheet & Island",
        tagline: "Draggable detent sheet paired with a morphing top capsule and spring velocity handoff.",
        category: DemoCategory::SheetsAndOverlays,
        default_frame: DemoFrame::Phone,
        accent_hex: "#0F172A",
        primitives: &[
            DemoPrimitiveRef {
                label: "Motion",
                docs_route: "/docs/modules/motion",
            },
            DemoPrimitiveRef {
                label: "Gestures",
                docs_route: "/docs/modules/gestures",
            },
            DemoPrimitiveRef {
                label: "Liquid Glass",
                docs_route: "/docs/modules/glass",
            },
            DemoPrimitiveRef {
                label: "Primitives",
                docs_route: "/docs/guides/primitives",
            },
        ],
        web_systems: &["motion", "gestures", "glass", "haptics"],
    },
    DemoSpec {
        slug: "shared-deck",
        route: "/demos/shared-deck",
        title: "Shared-Element Deck",
        tagline: "Swipeable card stack with shared-element expansion, drag scrubbing, and spring return.",
        category: DemoCategory::CardsAndDeck,
        default_frame: DemoFrame::Phone,
        accent_hex: "#EA580C",
        primitives: &[
            DemoPrimitiveRef {
                label: "Motion",
                docs_route: "/docs/modules/motion",
            },
            DemoPrimitiveRef {
                label: "Gestures",
                docs_route: "/docs/modules/gestures",
            },
            DemoPrimitiveRef {
                label: "Haptics",
                docs_route: "/docs/modules/haptics",
            },
            DemoPrimitiveRef {
                label: "Styling",
                docs_route: "/docs/guides/styling",
            },
        ],
        web_systems: &["motion", "gestures", "haptics"],
    },
    DemoSpec {
        slug: "tactile-dial",
        route: "/demos/tactile-dial",
        title: "Tactile Elastic Dial",
        tagline: "Rotary dial with magnetic detents, elastic overscroll, keyboard stepping, and haptic ticks.",
        category: DemoCategory::ControlsAndDials,
        default_frame: DemoFrame::Square,
        accent_hex: "#059669",
        primitives: &[
            DemoPrimitiveRef {
                label: "Primitives",
                docs_route: "/docs/guides/primitives",
            },
            DemoPrimitiveRef {
                label: "Gestures",
                docs_route: "/docs/modules/gestures",
            },
            DemoPrimitiveRef {
                label: "Haptics",
                docs_route: "/docs/modules/haptics",
            },
            DemoPrimitiveRef {
                label: "Motion",
                docs_route: "/docs/modules/motion",
            },
        ],
        web_systems: &["motion", "gestures", "haptics"],
    },
    DemoSpec {
        slug: "shader-field",
        route: "/demos/shader-field",
        title: "Interactive Shader Field",
        tagline: "Pointer-reactive fragment shader surface with live uniform controls and glass overlay.",
        category: DemoCategory::ShadersAndCanvas,
        default_frame: DemoFrame::Square,
        accent_hex: "#6366F1",
        primitives: &[
            DemoPrimitiveRef {
                label: "Shader",
                docs_route: "/docs/modules/shader",
            },
            DemoPrimitiveRef {
                label: "Liquid Glass",
                docs_route: "/docs/modules/glass",
            },
            DemoPrimitiveRef {
                label: "Gestures",
                docs_route: "/docs/modules/gestures",
            },
            DemoPrimitiveRef {
                label: "UI Components",
                docs_route: "/docs/guides/ui-components",
            },
        ],
        web_systems: &["shader", "glass", "gestures", "haptics", "motion"],
    },
    DemoSpec {
        slug: "rolling-otp",
        route: "/demos/rolling-otp",
        title: "Rolling OTP Input",
        tagline: "Grouped verification code input where digits roll into place with a gliding focus ring and validation states.",
        category: DemoCategory::InputsAndForms,
        default_frame: DemoFrame::Phone,
        accent_hex: "#38BDF8",
        primitives: &[
            DemoPrimitiveRef {
                label: "Primitives",
                docs_route: "/docs/guides/primitives",
            },
            DemoPrimitiveRef {
                label: "UI Components",
                docs_route: "/docs/guides/ui-components",
            },
            DemoPrimitiveRef {
                label: "Motion",
                docs_route: "/docs/modules/motion",
            },
            DemoPrimitiveRef {
                label: "Text Input",
                docs_route: "/docs/modules/text-input",
            },
            DemoPrimitiveRef {
                label: "Haptics",
                docs_route: "/docs/modules/haptics",
            },
        ],
        web_systems: &["motion", "text-input", "haptics"],
    },
    DemoSpec {
        slug: "tactile-controls",
        route: "/demos/tactile-controls",
        title: "Tactile Hardware Controls",
        tagline: "Six 3D procedural hardware controls sharing a spring-tilted studio camera, lighting, and headless primitives.",
        category: DemoCategory::ControlsAndDials,
        default_frame: DemoFrame::Wide,
        accent_hex: "#F1411B",
        primitives: &[
            DemoPrimitiveRef {
                label: "Shader",
                docs_route: "/docs/modules/shader",
            },
            DemoPrimitiveRef {
                label: "Primitives",
                docs_route: "/docs/guides/primitives",
            },
            DemoPrimitiveRef {
                label: "Motion",
                docs_route: "/docs/modules/motion",
            },
            DemoPrimitiveRef {
                label: "Gestures",
                docs_route: "/docs/modules/gestures",
            },
            DemoPrimitiveRef {
                label: "Haptics",
                docs_route: "/docs/modules/haptics",
            },
        ],
        web_systems: &["shader", "motion", "gestures", "haptics"],
    },
    DemoSpec {
        slug: "motion-catalog",
        route: "/demos/motion-catalog",
        title: "Motion Catalog",
        tagline: "Drag a cabin sheet, swipe through an inbox, dismiss a photo, and explore spring-driven charts and controls.",
        category: DemoCategory::Motion,
        default_frame: DemoFrame::Auto,
        accent_hex: "#1D5BFF",
        primitives: &[
            DemoPrimitiveRef {
                label: "Motion",
                docs_route: "/docs/modules/motion",
            },
            DemoPrimitiveRef {
                label: "Primitives",
                docs_route: "/docs/guides/primitives",
            },
            DemoPrimitiveRef {
                label: "UI Components",
                docs_route: "/docs/guides/ui-components",
            },
            DemoPrimitiveRef {
                label: "SVG",
                docs_route: "/docs/modules/svg",
            },
            DemoPrimitiveRef {
                label: "Haptics",
                docs_route: "/docs/modules/haptics",
            },
        ],
        web_systems: &["motion", "gestures", "image", "svg", "haptics"],
    },
    DemoSpec {
        slug: "like-burst",
        route: "/demos/like-burst",
        title: "Double-Tap Like Burst",
        tagline: "Double-tap media canvas where tilted gradient hearts pop above touch points and fly along curved arcs into a pulsing like button.",
        category: DemoCategory::Motion,
        default_frame: DemoFrame::Phone,
        accent_hex: "#F62B66",
        primitives: &[
            DemoPrimitiveRef {
                label: "Motion",
                docs_route: "/docs/modules/motion",
            },
            DemoPrimitiveRef {
                label: "Gestures",
                docs_route: "/docs/modules/gestures",
            },
            DemoPrimitiveRef {
                label: "SVG",
                docs_route: "/docs/modules/svg",
            },
            DemoPrimitiveRef {
                label: "Haptics",
                docs_route: "/docs/modules/haptics",
            },
        ],
        web_systems: &["motion", "gestures", "svg", "haptics"],
    },
    DemoSpec {
        slug: "mobile-craft",
        route: "/demos/mobile-craft",
        title: "Mobile Craft",
        tagline: "Mobile workspace screen combining transparent cutout masks, rounded-dash rings, squircle icon tiles, a curved-ripple shader card, and concentric floating pill navigation.",
        category: DemoCategory::CardsAndDeck,
        default_frame: DemoFrame::Phone,
        accent_hex: "#2F7DF6",
        primitives: &[
            DemoPrimitiveRef {
                label: "Shapes & Cutouts",
                docs_route: "/docs/guides/shapes",
            },
            DemoPrimitiveRef {
                label: "UI Components",
                docs_route: "/docs/guides/ui-components",
            },
            DemoPrimitiveRef {
                label: "Shader",
                docs_route: "/docs/modules/shader",
            },
            DemoPrimitiveRef {
                label: "Liquid Glass",
                docs_route: "/docs/modules/glass",
            },
            DemoPrimitiveRef {
                label: "SVG",
                docs_route: "/docs/modules/svg",
            },
        ],
        web_systems: &["shader", "glass", "svg", "haptics", "motion", "text-input"],
    },
    DemoSpec {
        slug: "crm",
        route: "/demos/crm",
        title: "Small CRM",
        tagline: "Tasks, deals, companies and people as a list, a board, galleries and pages over one set of records.",
        category: DemoCategory::Data,
        default_frame: DemoFrame::Auto,
        accent_hex: "#2F7D5B",
        primitives: &[
            DemoPrimitiveRef {
                label: "CollectionView",
                docs_route: "/docs/guides/ui-components",
            },
            DemoPrimitiveRef {
                label: "Tabs & Pages",
                docs_route: "/docs/guides/routing",
            },
        ],
        web_systems: &["svg", "text-input"],
    },
];

/// Looks up a demo descriptor by its exact URL slug.
#[must_use]
pub fn demo_by_slug(slug: &str) -> Option<&'static DemoSpec> {
    DEMOS.iter().find(|spec| spec.slug == slug)
}

/// Returns every demo belonging to `category` in catalog order.
#[must_use]
pub fn demos_in_category(category: DemoCategory) -> Vec<&'static DemoSpec> {
    DEMOS
        .iter()
        .filter(|spec| spec.category == category)
        .collect()
}

/// Case-insensitive substring search across demo slugs, titles, taglines, categories,
/// and referenced primitive labels.
///
/// An empty or whitespace-only query returns all demos in catalog order.
#[must_use]
pub fn search_demos(query: &str) -> Vec<&'static DemoSpec> {
    let needle = query.trim();
    if needle.is_empty() {
        return DEMOS.iter().collect();
    }
    DEMOS
        .iter()
        .filter(|spec| matches_query(spec, needle))
        .collect()
}

fn matches_query(spec: &DemoSpec, needle: &str) -> bool {
    contains_ignore_ascii_case(spec.slug, needle)
        || contains_ignore_ascii_case(spec.title, needle)
        || contains_ignore_ascii_case(spec.tagline, needle)
        || contains_ignore_ascii_case(spec.category.label(), needle)
        || contains_ignore_ascii_case(spec.category.slug(), needle)
        || spec
            .primitives
            .iter()
            .any(|p| contains_ignore_ascii_case(p.label, needle))
}

pub(crate) fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let (h, n) = (haystack.as_bytes(), needle.as_bytes());
    n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}
