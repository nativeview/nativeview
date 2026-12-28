//! Typed [`IconId`] constants for every canonical Lucide `0.511.0` icon in the bundled `.nvpack`,
//! plus ergonomic legacy v0.x / Feather aliases.

use nativeview_icons::IconFlags;

use crate::id::IconId;

macro_rules! define_icons {
    ($( $(#[$meta:meta])* $const_name:ident => $short:literal, $flags:expr );* $(;)?) => {
        $(
            $(#[$meta])*
            pub const $const_name: IconId = IconId::new($short, concat!("lucide:", $short), $flags);
        )*

        /// Complete alphabetically sorted table of every canonical Lucide `0.511.0` [`IconId`] in
        /// the bundled pack.
        pub const ALL: &[IconId] = &[
            $( $const_name ),*
        ];
    };
}

const NONE: IconFlags = IconFlags::NONE;
const RTL: IconFlags = IconFlags::MIRROR_RTL;

define_icons! {
    /// Downward arrow (`lucide:arrow-down`).
    ARROW_DOWN => "arrow-down", NONE;
    /// Descending sort arrow with wide-to-narrow bars (`lucide:arrow-down-wide-narrow`).
    ARROW_DOWN_WIDE_NARROW => "arrow-down-wide-narrow", NONE;
    /// Leftward arrow, mirrored in RTL (`lucide:arrow-left`).
    ARROW_LEFT => "arrow-left", RTL;
    /// Rightward arrow, mirrored in RTL (`lucide:arrow-right`).
    ARROW_RIGHT => "arrow-right", RTL;
    /// Upward arrow (`lucide:arrow-up`).
    ARROW_UP => "arrow-up", NONE;
    /// Ascending sort arrow with narrow-to-wide bars (`lucide:arrow-up-narrow-wide`).
    ARROW_UP_NARROW_WIDE => "arrow-up-narrow-wide", NONE;
    /// Diagonal up-right arrow, mirrored in RTL (`lucide:arrow-up-right`).
    ARROW_UP_RIGHT => "arrow-up-right", RTL;
    /// At-sign mention glyph (`lucide:at-sign`).
    AT_SIGN => "at-sign", NONE;
    /// Notification bell (`lucide:bell`).
    BELL => "bell", NONE;
    /// Muted notification bell (`lucide:bell-off`).
    BELL_OFF => "bell-off", NONE;
    /// Bookmark ribbon (`lucide:bookmark`).
    BOOKMARK => "bookmark", NONE;
    /// Software bug glyph (`lucide:bug`).
    BUG => "bug", NONE;
    /// Calendar sheet (`lucide:calendar`).
    CALENDAR => "calendar", NONE;
    /// Still camera (`lucide:camera`).
    CAMERA => "camera", NONE;
    /// Checkmark (`lucide:check`).
    CHECK => "check", NONE;
    /// Downward chevron (`lucide:chevron-down`).
    CHEVRON_DOWN => "chevron-down", NONE;
    /// Leftward chevron, mirrored in RTL (`lucide:chevron-left`).
    CHEVRON_LEFT => "chevron-left", RTL;
    /// Rightward chevron, mirrored in RTL (`lucide:chevron-right`).
    CHEVRON_RIGHT => "chevron-right", RTL;
    /// Upward chevron (`lucide:chevron-up`).
    CHEVRON_UP => "chevron-up", NONE;
    /// Double leftward chevrons, mirrored in RTL (`lucide:chevrons-left`).
    CHEVRONS_LEFT => "chevrons-left", RTL;
    /// Double rightward chevrons, mirrored in RTL (`lucide:chevrons-right`).
    CHEVRONS_RIGHT => "chevrons-right", RTL;
    /// Empty circle (`lucide:circle`).
    CIRCLE => "circle", NONE;
    /// Exclamation mark inside a circle (`lucide:circle-alert`).
    CIRCLE_ALERT => "circle-alert", NONE;
    /// Checkmark inside a circle (`lucide:circle-check`).
    CIRCLE_CHECK => "circle-check", NONE;
    /// Question mark inside a circle (`lucide:circle-help`).
    CIRCLE_HELP => "circle-help", NONE;
    /// Cross inside a circle (`lucide:circle-x`).
    CIRCLE_X => "circle-x", NONE;
    /// Clipboard with top clasp (`lucide:clipboard`).
    CLIPBOARD => "clipboard", NONE;
    /// Clock face (`lucide:clock`).
    CLOCK => "clock", NONE;
    /// Cloud outline (`lucide:cloud`).
    CLOUD => "cloud", NONE;
    /// Angle-bracket code glyph (`lucide:code`).
    CODE => "code", NONE;
    /// Command key loop (`lucide:command`).
    COMMAND => "command", NONE;
    /// Compass dial (`lucide:compass`).
    COMPASS => "compass", NONE;
    /// Overlapping copy sheets (`lucide:copy`).
    COPY => "copy", NONE;
    /// Return/enter corner down-left arrow, mirrored in RTL (`lucide:corner-down-left`).
    CORNER_DOWN_LEFT => "corner-down-left", RTL;
    /// Stacked cylinder database (`lucide:database`).
    DATABASE => "database", NONE;
    /// Download arrow into tray (`lucide:download`).
    DOWNLOAD => "download", NONE;
    /// Three horizontal ellipsis dots (`lucide:ellipsis`).
    ELLIPSIS => "ellipsis", NONE;
    /// Three vertical ellipsis dots (`lucide:ellipsis-vertical`).
    ELLIPSIS_VERTICAL => "ellipsis-vertical", NONE;
    /// External link arrow exiting box, mirrored in RTL (`lucide:external-link`).
    EXTERNAL_LINK => "external-link", RTL;
    /// Open visibility eye (`lucide:eye`).
    EYE => "eye", NONE;
    /// Slashed visibility-off eye (`lucide:eye-off`).
    EYE_OFF => "eye-off", NONE;
    /// Blank document sheet (`lucide:file`).
    FILE => "file", NONE;
    /// Document sheet with text lines (`lucide:file-text`).
    FILE_TEXT => "file-text", NONE;
    /// Pennant flag (`lucide:flag`).
    FLAG => "flag", NONE;
    /// Flame glyph (`lucide:flame`).
    FLAME => "flame", NONE;
    /// Closed folder (`lucide:folder`).
    FOLDER => "folder", NONE;
    /// Open folder (`lucide:folder-open`).
    FOLDER_OPEN => "folder-open", NONE;
    /// Folder with plus badge (`lucide:folder-plus`).
    FOLDER_PLUS => "folder-plus", NONE;
    /// Funnel filter (`lucide:funnel`).
    FUNNEL => "funnel", NONE;
    /// Git branch graph (`lucide:git-branch`).
    GIT_BRANCH => "git-branch", NONE;
    /// Horizontal git commit node (`lucide:git-commit-horizontal`).
    GIT_COMMIT_HORIZONTAL => "git-commit-horizontal", NONE;
    /// Git merge graph (`lucide:git-merge`).
    GIT_MERGE => "git-merge", NONE;
    /// Git pull request graph (`lucide:git-pull-request`).
    GIT_PULL_REQUEST => "git-pull-request", NONE;
    /// Wireframe globe (`lucide:globe`).
    GLOBE => "globe", NONE;
    /// Number / hash symbol (`lucide:hash`).
    HASH => "hash", NONE;
    /// Heart outline (`lucide:heart`).
    HEART => "heart", NONE;
    /// House / home glyph (`lucide:house`).
    HOUSE => "house", NONE;
    /// Framed landscape image (`lucide:image`).
    IMAGE => "image", NONE;
    /// Inbox tray (`lucide:inbox`).
    INBOX => "inbox", NONE;
    /// Information `i` inside a circle (`lucide:info`).
    INFO => "info", NONE;
    /// Key glyph (`lucide:key`).
    KEY => "key", NONE;
    /// Stacked diamond layers (`lucide:layers`).
    LAYERS => "layers", NONE;
    /// 2x2 layout grid (`lucide:layout-grid`).
    LAYOUT_GRID => "layout-grid", NONE;
    /// Diagonal chain link (`lucide:link`).
    LINK => "link", NONE;
    /// Horizontal chain link (`lucide:link-2`).
    LINK_2 => "link-2", NONE;
    /// Bulleted list (`lucide:list`).
    LIST => "list", NONE;
    /// Radial spinner (`lucide:loader`).
    LOADER => "loader", NONE;
    /// Partial ring spinner (`lucide:loader-circle`).
    LOADER_CIRCLE => "loader-circle", NONE;
    /// Closed padlock (`lucide:lock`).
    LOCK => "lock", NONE;
    /// Open padlock (`lucide:lock-open`).
    LOCK_OPEN => "lock-open", NONE;
    /// Arrow entering doorway, mirrored in RTL (`lucide:log-in`).
    LOG_IN => "log-in", RTL;
    /// Arrow exiting doorway, mirrored in RTL (`lucide:log-out`).
    LOG_OUT => "log-out", RTL;
    /// Mail envelope (`lucide:mail`).
    MAIL => "mail", NONE;
    /// Location map pin (`lucide:map-pin`).
    MAP_PIN => "map-pin", NONE;
    /// Outward diagonal maximize arrows (`lucide:maximize-2`).
    MAXIMIZE_2 => "maximize-2", NONE;
    /// Three-line navigation menu (`lucide:menu`).
    MENU => "menu", NONE;
    /// Chat speech bubble (`lucide:message-square`).
    MESSAGE_SQUARE => "message-square", NONE;
    /// Microphone (`lucide:mic`).
    MIC => "mic", NONE;
    /// Muted microphone (`lucide:mic-off`).
    MIC_OFF => "mic-off", NONE;
    /// Inward diagonal minimize arrows (`lucide:minimize-2`).
    MINIMIZE_2 => "minimize-2", NONE;
    /// Horizontal minus bar (`lucide:minus`).
    MINUS => "minus", NONE;
    /// Crescent moon (`lucide:moon`).
    MOON => "moon", NONE;
    /// Split frame with left panel, mirrored in RTL (`lucide:panel-left`).
    PANEL_LEFT => "panel-left", RTL;
    /// Paperclip attachment (`lucide:paperclip`).
    PAPERCLIP => "paperclip", NONE;
    /// Dual vertical pause bars (`lucide:pause`).
    PAUSE => "pause", NONE;
    /// Angled pencil (`lucide:pencil`).
    PENCIL => "pencil", NONE;
    /// Telephone handset (`lucide:phone`).
    PHONE => "phone", NONE;
    /// Pushpin (`lucide:pin`).
    PIN => "pin", NONE;
    /// Play triangle (`lucide:play`).
    PLAY => "play", NONE;
    /// Plus cross (`lucide:plus`).
    PLUS => "plus", NONE;
    /// Curved redo arrow, mirrored in RTL (`lucide:redo-2`).
    REDO_2 => "redo-2", RTL;
    /// Counter-clockwise refresh arrows (`lucide:refresh-ccw`).
    REFRESH_CCW => "refresh-ccw", NONE;
    /// Clockwise refresh arrows (`lucide:refresh-cw`).
    REFRESH_CW => "refresh-cw", NONE;
    /// Counter-clockwise rotate arrow (`lucide:rotate-ccw`).
    ROTATE_CCW => "rotate-ccw", NONE;
    /// Clockwise rotate arrow (`lucide:rotate-cw`).
    ROTATE_CW => "rotate-cw", NONE;
    /// Floppy disk save glyph (`lucide:save`).
    SAVE => "save", NONE;
    /// Scissors cut glyph (`lucide:scissors`).
    SCISSORS => "scissors", NONE;
    /// Magnifying glass search (`lucide:search`).
    SEARCH => "search", NONE;
    /// Paper airplane send glyph, mirrored in RTL (`lucide:send`).
    SEND => "send", RTL;
    /// Dual rack server (`lucide:server`).
    SERVER => "server", NONE;
    /// Cogwheel settings gear (`lucide:settings`).
    SETTINGS => "settings", NONE;
    /// Arrow exiting upward from share box (`lucide:share`).
    SHARE => "share", NONE;
    /// Connected three-node share graph (`lucide:share-2`).
    SHARE_2 => "share-2", NONE;
    /// Security shield (`lucide:shield`).
    SHIELD => "shield", NONE;
    /// Security shield with checkmark (`lucide:shield-check`).
    SHIELD_CHECK => "shield-check", NONE;
    /// Media skip-back glyph, mirrored in RTL (`lucide:skip-back`).
    SKIP_BACK => "skip-back", RTL;
    /// Media skip-forward glyph, mirrored in RTL (`lucide:skip-forward`).
    SKIP_FORWARD => "skip-forward", RTL;
    /// Horizontal adjustment sliders (`lucide:sliders-horizontal`).
    SLIDERS_HORIZONTAL => "sliders-horizontal", NONE;
    /// Four-point sparkles (`lucide:sparkles`).
    SPARKLES => "sparkles", NONE;
    /// Rounded square (`lucide:square`).
    SQUARE => "square", NONE;
    /// Checkmark inside a rounded square (`lucide:square-check`).
    SQUARE_CHECK => "square-check", NONE;
    /// Pencil inside a rounded square (`lucide:square-pen`).
    SQUARE_PEN => "square-pen", NONE;
    /// Five-point star (`lucide:star`).
    STAR => "star", NONE;
    /// Sun with eight rays (`lucide:sun`).
    SUN => "sun", NONE;
    /// Price / category tag (`lucide:tag`).
    TAG => "tag", NONE;
    /// Command-line terminal prompt (`lucide:terminal`).
    TERMINAL => "terminal", NONE;
    /// Trash bin (`lucide:trash`).
    TRASH => "trash", NONE;
    /// Trash bin with vertical ribs (`lucide:trash-2`).
    TRASH_2 => "trash-2", NONE;
    /// Exclamation mark inside a warning triangle (`lucide:triangle-alert`).
    TRIANGLE_ALERT => "triangle-alert", NONE;
    /// Curved undo arrow, mirrored in RTL (`lucide:undo-2`).
    UNDO_2 => "undo-2", RTL;
    /// Upload arrow from tray (`lucide:upload`).
    UPLOAD => "upload", NONE;
    /// Single user silhouette (`lucide:user`).
    USER => "user", NONE;
    /// User silhouette with plus sign (`lucide:user-plus`).
    USER_PLUS => "user-plus", NONE;
    /// Multiple users group (`lucide:users`).
    USERS => "users", NONE;
    /// Video camera (`lucide:video`).
    VIDEO => "video", NONE;
    /// Speaker with two sound waves (`lucide:volume-2`).
    VOLUME_2 => "volume-2", NONE;
    /// Muted speaker with cross (`lucide:volume-x`).
    VOLUME_X => "volume-x", NONE;
    /// Wireless signal arcs (`lucide:wifi`).
    WIFI => "wifi", NONE;
    /// Slashed wireless signal arcs (`lucide:wifi-off`).
    WIFI_OFF => "wifi-off", NONE;
    /// Wrench tool (`lucide:wrench`).
    WRENCH => "wrench", NONE;
    /// Close cross (`lucide:x`).
    X => "x", NONE;
    /// Lightning bolt (`lucide:zap`).
    ZAP => "zap", NONE;
    /// Magnifying glass with plus (`lucide:zoom-in`).
    ZOOM_IN => "zoom-in", NONE;
    /// Magnifying glass with minus (`lucide:zoom-out`).
    ZOOM_OUT => "zoom-out", NONE;
}

/// Legacy v0.x / Feather alias for [`CIRCLE_ALERT`] (`lucide:circle-alert`).
pub const ALERT_CIRCLE: IconId = CIRCLE_ALERT;
/// Legacy v0.x / Feather alias for [`TRIANGLE_ALERT`] (`lucide:triangle-alert`).
pub const ALERT_TRIANGLE: IconId = TRIANGLE_ALERT;
/// Legacy v0.x / Feather alias for [`CIRCLE_CHECK`] (`lucide:circle-check`).
pub const CHECK_CIRCLE: IconId = CIRCLE_CHECK;
/// Legacy v0.x / Feather alias for [`SQUARE_CHECK`] (`lucide:square-check`).
pub const CHECK_SQUARE: IconId = SQUARE_CHECK;
/// Legacy v0.x / Feather alias for [`SQUARE_PEN`] (`lucide:square-pen`).
pub const EDIT: IconId = SQUARE_PEN;
/// Legacy v0.x / Feather alias for [`FUNNEL`] (`lucide:funnel`).
pub const FILTER: IconId = FUNNEL;
/// Legacy v0.x / Feather alias for [`GIT_COMMIT_HORIZONTAL`] (`lucide:git-commit-horizontal`).
pub const GIT_COMMIT: IconId = GIT_COMMIT_HORIZONTAL;
/// Legacy v0.x / Feather alias for [`LAYOUT_GRID`] (`lucide:layout-grid`).
pub const GRID: IconId = LAYOUT_GRID;
/// Legacy v0.x / Feather alias for [`CIRCLE_HELP`] (`lucide:circle-help`).
pub const HELP_CIRCLE: IconId = CIRCLE_HELP;
/// Legacy v0.x / Feather alias for [`HOUSE`] (`lucide:house`).
pub const HOME: IconId = HOUSE;
/// Legacy v0.x / Feather alias for [`LOADER_CIRCLE`] (`lucide:loader-circle`).
pub const LOADER_2: IconId = LOADER_CIRCLE;
/// Legacy v0.x / Feather alias for [`ELLIPSIS`] (`lucide:ellipsis`).
pub const MORE_HORIZONTAL: IconId = ELLIPSIS;
/// Legacy v0.x / Feather alias for [`ELLIPSIS_VERTICAL`] (`lucide:ellipsis-vertical`).
pub const MORE_VERTICAL: IconId = ELLIPSIS_VERTICAL;
/// Legacy v0.x / Feather alias for [`PANEL_LEFT`] (`lucide:panel-left`).
pub const SIDEBAR: IconId = PANEL_LEFT;
/// Legacy v0.x alias for [`ARROW_UP_NARROW_WIDE`] (`lucide:arrow-up-narrow-wide`).
pub const SORT_ASC: IconId = ARROW_UP_NARROW_WIDE;
/// Legacy v0.x alias for [`ARROW_DOWN_WIDE_NARROW`] (`lucide:arrow-down-wide-narrow`).
pub const SORT_DESC: IconId = ARROW_DOWN_WIDE_NARROW;
/// Legacy v0.x / Feather alias for [`LOCK_OPEN`] (`lucide:lock-open`).
pub const UNLOCK: IconId = LOCK_OPEN;
/// Legacy v0.x / Feather alias for [`CIRCLE_X`] (`lucide:circle-x`).
pub const X_CIRCLE: IconId = CIRCLE_X;

/// Alphabetically sorted table of legacy Lucide v0.x / Feather short-name aliases mapped to their
/// canonical Lucide `0.511.0` [`IconId`]. Used by [`IconId::by_name`] and [`crate::lookup`].
pub const ALIASES: &[(&str, IconId)] = &[
    ("alert-circle", CIRCLE_ALERT),
    ("alert-triangle", TRIANGLE_ALERT),
    ("check-circle", CIRCLE_CHECK),
    ("check-square", SQUARE_CHECK),
    ("edit", SQUARE_PEN),
    ("filter", FUNNEL),
    ("git-commit", GIT_COMMIT_HORIZONTAL),
    ("grid", LAYOUT_GRID),
    ("help-circle", CIRCLE_HELP),
    ("home", HOUSE),
    ("loader-2", LOADER_CIRCLE),
    ("more-horizontal", ELLIPSIS),
    ("more-vertical", ELLIPSIS_VERTICAL),
    ("sidebar", PANEL_LEFT),
    ("sort-asc", ARROW_UP_NARROW_WIDE),
    ("sort-desc", ARROW_DOWN_WIDE_NARROW),
    ("unlock", LOCK_OPEN),
    ("x-circle", CIRCLE_X),
];
