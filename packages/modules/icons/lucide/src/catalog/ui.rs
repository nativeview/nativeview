//! Core UI, navigation, arrow, chevron, and editing Lucide 0.511.0 24x24 stroke paths (ISC / MIT).

use super::IconSpec;

pub(super) const SPECS: &[IconSpec] = &[
    IconSpec {
        name: "arrow-down",
        paths: &["M12 5v14", "m19 12-7 7-7-7"],
    },
    IconSpec {
        name: "arrow-down-wide-narrow",
        paths: &[
            "m3 16 4 4 4-4",
            "M7 20V4",
            "M11 4h10",
            "M11 8h7",
            "M11 12h4",
        ],
    },
    IconSpec {
        name: "arrow-left",
        paths: &["m12 19-7-7 7-7", "M19 12H5"],
    },
    IconSpec {
        name: "arrow-right",
        paths: &["M5 12h14", "m12 5 7 7-7 7"],
    },
    IconSpec {
        name: "arrow-up",
        paths: &["m5 12 7-7 7 7", "M12 19V5"],
    },
    IconSpec {
        name: "arrow-up-narrow-wide",
        paths: &[
            "m3 8 4-4 4 4",
            "M7 4v16",
            "M11 12h4",
            "M11 16h7",
            "M11 20h10",
        ],
    },
    IconSpec {
        name: "arrow-up-right",
        paths: &["M7 7h10v10", "M7 17 17 7"],
    },
    IconSpec {
        name: "bookmark",
        paths: &["m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z"],
    },
    IconSpec {
        name: "calendar",
        paths: &[
            "M8 2v4",
            "M16 2v4",
            "M5 4h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z",
            "M3 10h18",
        ],
    },
    IconSpec {
        name: "check",
        paths: &["M20 6 9 17l-5-5"],
    },
    IconSpec {
        name: "chevron-down",
        paths: &["m6 9 6 6 6-6"],
    },
    IconSpec {
        name: "chevron-left",
        paths: &["m15 18-6-6 6-6"],
    },
    IconSpec {
        name: "chevron-right",
        paths: &["m9 18 6-6-6-6"],
    },
    IconSpec {
        name: "chevron-up",
        paths: &["m18 15-6-6-6 6"],
    },
    IconSpec {
        name: "chevrons-left",
        paths: &["m11 17-5-5 5-5", "m18 17-5-5 5-5"],
    },
    IconSpec {
        name: "chevrons-right",
        paths: &["m6 17 5-5-5-5", "m13 17 5-5-5-5"],
    },
    IconSpec {
        name: "circle",
        paths: &["M2 12a10 10 0 1 0 20 0a10 10 0 1 0 -20 0"],
    },
    IconSpec {
        name: "clipboard",
        paths: &[
            "M9 2h6a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z",
            "M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2",
        ],
    },
    IconSpec {
        name: "clock",
        paths: &[
            "M2 12a10 10 0 1 0 20 0a10 10 0 1 0 -20 0",
            "M12 6v6l4 2",
        ],
    },
    IconSpec {
        name: "compass",
        paths: &[
            "m16.24 7.76-1.804 5.411a2 2 0 0 1-1.265 1.265L7.76 16.24l1.804-5.411a2 2 0 0 1 1.265-1.265z",
            "M2 12a10 10 0 1 0 20 0a10 10 0 1 0 -20 0",
        ],
    },
    IconSpec {
        name: "copy",
        paths: &[
            "M10 8h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H10a2 2 0 0 1-2-2V10a2 2 0 0 1 2-2z",
            "M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2",
        ],
    },
    IconSpec {
        name: "corner-down-left",
        paths: &["m9 10-5 5 5 5", "M20 4v7a4 4 0 0 1-4 4H4"],
    },
    IconSpec {
        name: "ellipsis",
        paths: &[
            "M11 12a1 1 0 1 0 2 0a1 1 0 1 0 -2 0",
            "M18 12a1 1 0 1 0 2 0a1 1 0 1 0 -2 0",
            "M4 12a1 1 0 1 0 2 0a1 1 0 1 0 -2 0",
        ],
    },
    IconSpec {
        name: "ellipsis-vertical",
        paths: &[
            "M11 12a1 1 0 1 0 2 0a1 1 0 1 0 -2 0",
            "M11 5a1 1 0 1 0 2 0a1 1 0 1 0 -2 0",
            "M11 19a1 1 0 1 0 2 0a1 1 0 1 0 -2 0",
        ],
    },
    IconSpec {
        name: "external-link",
        paths: &[
            "M15 3h6v6",
            "M10 14 21 3",
            "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6",
        ],
    },
    IconSpec {
        name: "funnel",
        paths: &[
            "M10 20a1 1 0 0 0 .553.895l2 1A1 1 0 0 0 14 21v-7a2 2 0 0 1 .517-1.341L21.74 4.67A1 1 0 0 0 21 3H3a1 1 0 0 0-.742 1.67l7.225 7.989A2 2 0 0 1 10 14z",
        ],
    },
    IconSpec {
        name: "heart",
        paths: &[
            "M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z",
        ],
    },
    IconSpec {
        name: "house",
        paths: &[
            "M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8",
            "M3 10a2 2 0 0 1 .709-1.528l7-5.999a2 2 0 0 1 2.582 0l7 5.999A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
        ],
    },
    IconSpec {
        name: "layout-grid",
        paths: &[
            "M4 3h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z",
            "M15 3h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z",
            "M15 14h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-5a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1z",
            "M4 14h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1z",
        ],
    },
    IconSpec {
        name: "list",
        paths: &[
            "M8 6h13",
            "M8 12h13",
            "M8 18h13",
            "M3 6h.01",
            "M3 12h.01",
            "M3 18h.01",
        ],
    },
    IconSpec {
        name: "log-in",
        paths: &[
            "M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4",
            "m10 17 5-5-5-5",
            "M15 12H3",
        ],
    },
    IconSpec {
        name: "log-out",
        paths: &[
            "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4",
            "m16 17 5-5-5-5",
            "M21 12H9",
        ],
    },
    IconSpec {
        name: "map-pin",
        paths: &[
            "M20 10c0 4.993-5.539 10.193-7.399 11.799a1 1 0 0 1-1.202 0C9.539 20.193 4 14.993 4 10a8 8 0 0 1 16 0",
            "M9 10a3 3 0 1 0 6 0a3 3 0 1 0 -6 0",
        ],
    },
    IconSpec {
        name: "maximize-2",
        paths: &[
            "M15 3h6v6",
            "M9 21H3v-6",
            "M21 3l-7 7",
            "M3 21l7-7",
        ],
    },
    IconSpec {
        name: "menu",
        paths: &["M4 12h16", "M4 6h16", "M4 18h16"],
    },
    IconSpec {
        name: "minimize-2",
        paths: &[
            "M4 14h6v6",
            "M20 10h-6V4",
            "M14 10l7-7",
            "M3 21l7-7",
        ],
    },
    IconSpec {
        name: "minus",
        paths: &["M5 12h14"],
    },
    IconSpec {
        name: "panel-left",
        paths: &[
            "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z",
            "M9 3v18",
        ],
    },
    IconSpec {
        name: "pencil",
        paths: &[
            "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z",
            "m15 5 4 4",
        ],
    },
    IconSpec {
        name: "pin",
        paths: &[
            "M12 17v5",
            "M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4a1 1 0 0 1 1 1z",
        ],
    },
    IconSpec {
        name: "plus",
        paths: &["M5 12h14", "M12 5v14"],
    },
    IconSpec {
        name: "redo-2",
        paths: &[
            "m15 14 5-5-5-5",
            "M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13",
        ],
    },
    IconSpec {
        name: "refresh-ccw",
        paths: &[
            "M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8",
            "M3 3v5h5",
            "M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16",
            "M16 16h5v5",
        ],
    },
    IconSpec {
        name: "refresh-cw",
        paths: &[
            "M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8",
            "M21 3v5h-5",
            "M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16",
            "M8 16H3v5",
        ],
    },
    IconSpec {
        name: "rotate-ccw",
        paths: &[
            "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8",
            "M3 3v5h5",
        ],
    },
    IconSpec {
        name: "rotate-cw",
        paths: &[
            "M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8",
            "M21 3v5h-5",
        ],
    },
    IconSpec {
        name: "scissors",
        paths: &[
            "M3 6a3 3 0 1 0 6 0a3 3 0 1 0 -6 0",
            "M8.12 8.12 12 12",
            "M20 4 8.12 15.88",
            "M3 18a3 3 0 1 0 6 0a3 3 0 1 0 -6 0",
            "M14.8 14.8 20 20",
        ],
    },
    IconSpec {
        name: "search",
        paths: &[
            "m21 21-4.34-4.34",
            "M3 11a8 8 0 1 0 16 0a8 8 0 1 0 -16 0",
        ],
    },
    IconSpec {
        name: "settings",
        paths: &[
            "M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z",
            "M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0",
        ],
    },
    IconSpec {
        name: "sliders-horizontal",
        paths: &[
            "M21 4h-7",
            "M10 4H3",
            "M21 12h-9",
            "M8 12H3",
            "M21 20h-5",
            "M12 20H3",
            "M14 2v4",
            "M8 10v4",
            "M16 18v4",
        ],
    },
    IconSpec {
        name: "square",
        paths: &[
            "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z",
        ],
    },
    IconSpec {
        name: "square-check",
        paths: &[
            "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z",
            "m9 12 2 2 4-4",
        ],
    },
    IconSpec {
        name: "square-pen",
        paths: &[
            "M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7",
            "M18.375 2.625a1 1 0 0 1 3 3l-9.013 9.014a2 2 0 0 1-.853.505l-2.873.84a.5.5 0 0 1-.62-.62l.84-2.873a2 2 0 0 1 .506-.852z",
        ],
    },
    IconSpec {
        name: "star",
        paths: &[
            "M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z",
        ],
    },
    IconSpec {
        name: "tag",
        paths: &[
            "M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42z",
            "M7 7.5a.5.5 0 1 0 1 0a.5.5 0 1 0 -1 0",
        ],
    },
    IconSpec {
        name: "trash",
        paths: &[
            "M3 6h18",
            "M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6",
            "M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2",
        ],
    },
    IconSpec {
        name: "trash-2",
        paths: &[
            "M3 6h18",
            "M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6",
            "M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2",
            "M10 11v6",
            "M14 11v6",
        ],
    },
    IconSpec {
        name: "undo-2",
        paths: &[
            "M9 14 4 9l5-5",
            "M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11",
        ],
    },
    IconSpec {
        name: "wrench",
        paths: &[
            "M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z",
        ],
    },
    IconSpec {
        name: "x",
        paths: &["M18 6 6 18", "m6 6 12 12"],
    },
    IconSpec {
        name: "zoom-in",
        paths: &[
            "M3 11a8 8 0 1 0 16 0a8 8 0 1 0 -16 0",
            "m21 21-4.35-4.35",
            "M11 8v6",
            "M8 11h6",
        ],
    },
    IconSpec {
        name: "zoom-out",
        paths: &[
            "M3 11a8 8 0 1 0 16 0a8 8 0 1 0 -16 0",
            "m21 21-4.35-4.35",
            "M8 11h6",
        ],
    },
];
