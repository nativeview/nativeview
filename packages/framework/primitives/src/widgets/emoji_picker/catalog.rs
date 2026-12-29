//! Curated Unicode emoji catalog grouped by standard categories with shortcodes, keywords, and
//! UTS #51 Fitzpatrick skin-tone modifier synthesis (handling `\u{FE0F}` variation selectors and
//! ZWJ sequences cleanly with zero allocation for default/non-skin-tone glyphs).

use std::borrow::Cow;

/// Standard emoji picker category tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EmojiCategory {
    /// Recently used MRU strip.
    Recent,
    /// Smileys & emotion faces.
    #[default]
    Smileys,
    /// People, hands & body gestures (skin-tone capable).
    People,
    /// Animals & nature.
    Nature,
    /// Food & drink.
    Food,
    /// Travel & places.
    Travel,
    /// Activities & sports.
    Activities,
    /// Everyday objects & tools.
    Objects,
    /// Symbols, arrows & status badges.
    Symbols,
}

impl EmojiCategory {
    /// All categories including [`Self::Recent`].
    pub const ALL: [Self; 9] = [
        Self::Recent,
        Self::Smileys,
        Self::People,
        Self::Nature,
        Self::Food,
        Self::Travel,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
    ];

    /// Browsable static catalog categories (excluding [`Self::Recent`]).
    pub const BROWSABLE: [Self; 8] = [
        Self::Smileys,
        Self::People,
        Self::Nature,
        Self::Food,
        Self::Travel,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
    ];

    /// Stable machine identifier for ARIA `id` / `data-category` attributes.
    #[inline]
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Recent => "recent",
            Self::Smileys => "smileys",
            Self::People => "people",
            Self::Nature => "nature",
            Self::Food => "food",
            Self::Travel => "travel",
            Self::Activities => "activities",
            Self::Objects => "objects",
            Self::Symbols => "symbols",
        }
    }

    /// Human-readable accessible category name.
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Recent => "Recent",
            Self::Smileys => "Smileys & Emotion",
            Self::People => "People & Body",
            Self::Nature => "Animals & Nature",
            Self::Food => "Food & Drink",
            Self::Travel => "Travel & Places",
            Self::Activities => "Activities",
            Self::Objects => "Objects",
            Self::Symbols => "Symbols",
        }
    }

    /// Representative category icon glyph.
    #[inline]
    #[must_use]
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Recent => "\u{1F552}",
            Self::Smileys => "\u{1F600}",
            Self::People => "\u{1F44B}",
            Self::Nature => "\u{1F33F}",
            Self::Food => "\u{1F355}",
            Self::Travel => "\u{2708}\u{FE0F}",
            Self::Activities => "\u{26BD}",
            Self::Objects => "\u{1F4A1}",
            Self::Symbols => "\u{2728}",
        }
    }
}

/// Fitzpatrick skin-tone modifier selection (`U+1F3FB`..=`U+1F3FF`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SkinTone {
    /// Default neutral yellow presentation (zero modifier).
    #[default]
    Default,
    /// Type 1–2 (`U+1F3FB`).
    Light,
    /// Type 3 (`U+1F3FC`).
    MediumLight,
    /// Type 4 (`U+1F3FD`).
    Medium,
    /// Type 5 (`U+1F3FE`).
    MediumDark,
    /// Type 6 (`U+1F3FF`).
    Dark,
}

impl SkinTone {
    /// All six Fitzpatrick skin-tone options in canonical order.
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Light,
        Self::MediumLight,
        Self::Medium,
        Self::MediumDark,
        Self::Dark,
    ];

    /// Returns the Unicode Fitzpatrick modifier scalar, or `None` for [`Self::Default`].
    #[inline]
    #[must_use]
    pub const fn modifier(self) -> Option<char> {
        match self {
            Self::Default => None,
            Self::Light => Some('\u{1F3FB}'),
            Self::MediumLight => Some('\u{1F3FC}'),
            Self::Medium => Some('\u{1F3FD}'),
            Self::MediumDark => Some('\u{1F3FE}'),
            Self::Dark => Some('\u{1F3FF}'),
        }
    }

    /// Accessible human-readable skin-tone label.
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default skin tone",
            Self::Light => "Light skin tone",
            Self::MediumLight => "Medium-light skin tone",
            Self::Medium => "Medium skin tone",
            Self::MediumDark => "Medium-dark skin tone",
            Self::Dark => "Dark skin tone",
        }
    }

    /// Visual swatch glyph representing this skin tone.
    #[inline]
    #[must_use]
    pub const fn swatch(self) -> &'static str {
        match self {
            Self::Default => "\u{270B}",
            Self::Light => "\u{270B}\u{1F3FB}",
            Self::MediumLight => "\u{270B}\u{1F3FC}",
            Self::Medium => "\u{270B}\u{1F3FD}",
            Self::MediumDark => "\u{270B}\u{1F3FE}",
            Self::Dark => "\u{270B}\u{1F3FF}",
        }
    }
}

/// Static catalog descriptor for a single emoji.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiEntry {
    /// Base Unicode glyph sequence.
    pub glyph: &'static str,
    /// Canonical lowercase ASCII shortcode without colons (e.g. `"thumbs_up"`).
    pub shortcode: &'static str,
    /// Human-readable CLDR display name (e.g. `"Thumbs Up"`).
    pub name: &'static str,
    /// Additional searchable keywords.
    pub keywords: &'static [&'static str],
    /// Owning browsable category.
    pub category: EmojiCategory,
    /// `true` when Fitzpatrick skin-tone modifiers apply to this emoji.
    pub supports_skin_tone: bool,
}

/// Synthesizes the Fitzpatrick skin-tone variant for `entry`.
///
/// Performs **zero heap allocations** (`Cow::Borrowed`) when `tone == SkinTone::Default` or
/// `!entry.supports_skin_tone`. For modified sequences, inserts the modifier immediately after
/// the base emoji scalar and strips any immediately following `\u{FE0F}` variation selector per
/// UTS #51 ED-14a while preserving trailing ZWJ sequences (`\u{200D}...`).
#[must_use]
pub fn apply_skin_tone(entry: &EmojiEntry, tone: SkinTone) -> Cow<'static, str> {
    let Some(modifier) = tone.modifier() else {
        return Cow::Borrowed(entry.glyph);
    };
    if !entry.supports_skin_tone {
        return Cow::Borrowed(entry.glyph);
    }
    let mut chars = entry.glyph.chars();
    let Some(first) = chars.next() else {
        return Cow::Borrowed(entry.glyph);
    };
    let mut out = String::with_capacity(entry.glyph.len() + 4);
    out.push(first);
    out.push(modifier);
    if let Some(second) = chars.next() {
        if second != '\u{FE0F}' {
            out.push(second);
        }
        out.push_str(chars.as_str());
    }
    Cow::Owned(out)
}

const fn e(
    glyph: &'static str,
    shortcode: &'static str,
    name: &'static str,
    keywords: &'static [&'static str],
    category: EmojiCategory,
    supports_skin_tone: bool,
) -> EmojiEntry {
    EmojiEntry {
        glyph,
        shortcode,
        name,
        keywords,
        category,
        supports_skin_tone,
    }
}

/// Curated static Unicode emoji catalog covering all 8 browsable categories with rich shortcodes,
/// keywords, variation-selector sequences, ZWJ professions, and Fitzpatrick skin-tone support.
pub const EMOJI_CATALOG: &[EmojiEntry] = &[
    // Smileys & Emotion
    e("\u{1F600}", "grinning", "Grinning Face", &["smile", "happy", "joy"], EmojiCategory::Smileys, false),
    e("\u{1F603}", "smiley", "Grinning Face with Big Eyes", &["smile", "happy"], EmojiCategory::Smileys, false),
    e("\u{1F604}", "smile", "Grinning Face with Smiling Eyes", &["happy", "laugh"], EmojiCategory::Smileys, false),
    e("\u{1F601}", "grin", "Beaming Face with Smiling Eyes", &["happy", "cheese"], EmojiCategory::Smileys, false),
    e("\u{1F602}", "joy", "Face with Tears of Joy", &["laugh", "lol", "haha"], EmojiCategory::Smileys, false),
    e("\u{1F923}", "rofl", "Rolling on the Floor Laughing", &["laugh", "lmao"], EmojiCategory::Smileys, false),
    e("\u{1F60A}", "blush", "Smiling Face with Smiling Eyes", &["warm", "happy"], EmojiCategory::Smileys, false),
    e("\u{1F607}", "innocent", "Smiling Face with Halo", &["angel", "good"], EmojiCategory::Smileys, false),
    e("\u{1F642}", "slightly_smiling_face", "Slightly Smiling Face", &["smile", "ok"], EmojiCategory::Smileys, false),
    e("\u{1F609}", "wink", "Winking Face", &["flirt", "joke"], EmojiCategory::Smileys, false),
    e("\u{1F60D}", "heart_eyes", "Smiling Face with Heart-Eyes", &["love", "crush"], EmojiCategory::Smileys, false),
    e("\u{1F970}", "smiling_face_with_hearts", "Smiling Face with Hearts", &["love", "adore"], EmojiCategory::Smileys, false),
    e("\u{1F618}", "kissing_heart", "Face Blowing a Kiss", &["love", "kiss"], EmojiCategory::Smileys, false),
    e("\u{1F60E}", "sunglasses", "Smiling Face with Sunglasses", &["cool", "chill"], EmojiCategory::Smileys, false),
    e("\u{1F929}", "star_struck", "Star-Struck", &["wow", "amazing", "eyes"], EmojiCategory::Smileys, false),
    e("\u{1F973}", "partying_face", "Partying Face", &["celebrate", "party"], EmojiCategory::Smileys, false),
    e("\u{1F914}", "thinking", "Thinking Face", &["hmm", "wonder", "idea"], EmojiCategory::Smileys, false),
    e("\u{1F928}", "raised_eyebrow", "Face with Raised Eyebrow", &["skeptical", "doubt"], EmojiCategory::Smileys, false),
    e("\u{1F610}", "neutral_face", "Neutral Face", &["meh", "blank"], EmojiCategory::Smileys, false),
    e("\u{1F644}", "rolling_eyes", "Face with Rolling Eyes", &["eyeroll", "annoyed"], EmojiCategory::Smileys, false),
    e("\u{1F62E}", "open_mouth", "Face with Open Mouth", &["surprised", "wow"], EmojiCategory::Smileys, false),
    e("\u{1F622}", "cry", "Crying Face", &["sad", "tear"], EmojiCategory::Smileys, false),
    e("\u{1F62D}", "sob", "Loudly Crying Face", &["sad", "tears"], EmojiCategory::Smileys, false),
    e("\u{1F621}", "rage", "Enraged Face", &["angry", "mad"], EmojiCategory::Smileys, false),
    e("\u{1F92F}", "exploding_head", "Exploding Head", &["mindblown", "shocked"], EmojiCategory::Smileys, false),
    e("\u{1F634}", "sleeping", "Sleeping Face", &["zzz", "tired", "sleep"], EmojiCategory::Smileys, false),
    e("\u{2764}\u{FE0F}", "heart", "Red Heart", &["love", "like"], EmojiCategory::Smileys, false),
    e("\u{1F525}", "fire", "Fire", &["hot", "lit", "flame"], EmojiCategory::Smileys, false),
    // People & Body (Fitzpatrick skin-tone capable)
    e("\u{1F44B}", "wave", "Waving Hand", &["hello", "hi", "bye"], EmojiCategory::People, true),
    e("\u{1F44D}", "thumbs_up", "Thumbs Up", &["approve", "yes", "ok", "+1"], EmojiCategory::People, true),
    e("\u{1F44E}", "thumbs_down", "Thumbs Down", &["disapprove", "no", "-1"], EmojiCategory::People, true),
    e("\u{1F44F}", "clap", "Clapping Hands", &["applause", "bravo", "praise"], EmojiCategory::People, true),
    e("\u{1F64C}", "raised_hands", "Raising Hands", &["hooray", "celebrate"], EmojiCategory::People, true),
    e("\u{1F64F}", "pray", "Folded Hands", &["thanks", "please", "hope"], EmojiCategory::People, true),
    e("\u{270C}\u{FE0F}", "v", "Victory Hand", &["peace", "two"], EmojiCategory::People, true),
    e("\u{1F44C}", "ok_hand", "OK Hand", &["perfect", "nice"], EmojiCategory::People, true),
    e("\u{1F91E}", "crossed_fingers", "Crossed Fingers", &["luck", "hope"], EmojiCategory::People, true),
    e("\u{1F4AA}", "muscle", "Flexed Biceps", &["strong", "power"], EmojiCategory::People, true),
    e("\u{270B}", "raised_hand", "Raised Hand", &["stop", "highfive"], EmojiCategory::People, true),
    e("\u{1F448}", "point_left", "Backhand Index Pointing Left", &["left", "arrow"], EmojiCategory::People, true),
    e("\u{1F449}", "point_right", "Backhand Index Pointing Right", &["right", "arrow"], EmojiCategory::People, true),
    e("\u{1F469}\u{200D}\u{1F4BB}", "woman_technologist", "Woman Technologist", &["developer", "coder", "engineer"], EmojiCategory::People, true),
    e("\u{1F468}\u{200D}\u{1F4BB}", "man_technologist", "Man Technologist", &["developer", "coder", "engineer"], EmojiCategory::People, true),
    e("\u{1F9D1}\u{200D}\u{1F3A8}", "artist", "Artist", &["design", "paint", "creative"], EmojiCategory::People, true),
    // Animals & Nature
    e("\u{1F436}", "dog", "Dog Face", &["puppy", "pet", "animal"], EmojiCategory::Nature, false),
    e("\u{1F431}", "cat", "Cat Face", &["kitty", "pet", "animal"], EmojiCategory::Nature, false),
    e("\u{1F98A}", "fox", "Fox", &["animal", "nature"], EmojiCategory::Nature, false),
    e("\u{1F981}", "lion", "Lion", &["animal", "wild"], EmojiCategory::Nature, false),
    e("\u{1F427}", "penguin", "Penguin", &["linux", "bird", "cold"], EmojiCategory::Nature, false),
    e("\u{1F98B}", "butterfly", "Butterfly", &["insect", "spring"], EmojiCategory::Nature, false),
    e("\u{1F33F}", "herb", "Herb", &["plant", "leaf", "green"], EmojiCategory::Nature, false),
    e("\u{1F338}", "cherry_blossom", "Cherry Blossom", &["flower", "sakura", "spring"], EmojiCategory::Nature, false),
    e("\u{1F33B}", "sunflower", "Sunflower", &["flower", "summer"], EmojiCategory::Nature, false),
    e("\u{1F332}", "evergreen_tree", "Evergreen Tree", &["forest", "nature", "pine"], EmojiCategory::Nature, false),
    e("\u{2600}\u{FE0F}", "sunny", "Sun", &["weather", "bright", "day"], EmojiCategory::Nature, false),
    e("\u{1F319}", "crescent_moon", "Crescent Moon", &["night", "dark", "sleep"], EmojiCategory::Nature, false),
    e("\u{26A1}", "zap", "High Voltage", &["lightning", "fast", "energy"], EmojiCategory::Nature, false),
    e("\u{1F308}", "rainbow", "Rainbow", &["color", "weather"], EmojiCategory::Nature, false),
    // Food & Drink
    e("\u{2615}", "coffee", "Hot Beverage", &["espresso", "cafe", "morning"], EmojiCategory::Food, false),
    e("\u{1F375}", "tea", "Teacup Without Handle", &["matcha", "drink"], EmojiCategory::Food, false),
    e("\u{1F355}", "pizza", "Pizza", &["food", "cheese", "slice"], EmojiCategory::Food, false),
    e("\u{1F354}", "hamburger", "Hamburger", &["burger", "food"], EmojiCategory::Food, false),
    e("\u{1F32E}", "taco", "Taco", &["food", "mexican"], EmojiCategory::Food, false),
    e("\u{1F363}", "sushi", "Sushi", &["japanese", "food"], EmojiCategory::Food, false),
    e("\u{1F35C}", "ramen", "Steaming Bowl", &["noodles", "soup"], EmojiCategory::Food, false),
    e("\u{1F951}", "avocado", "Avocado", &["fruit", "green"], EmojiCategory::Food, false),
    e("\u{1F34E}", "apple", "Red Apple", &["fruit", "healthy"], EmojiCategory::Food, false),
    e("\u{1F370}", "cake", "Shortcake", &["dessert", "birthday", "sweet"], EmojiCategory::Food, false),
    e("\u{1F369}", "doughnut", "Doughnut", &["donut", "sweet"], EmojiCategory::Food, false),
    e("\u{1F37E}", "champagne", "Bottle with Popping Cork", &["celebrate", "toast", "launch"], EmojiCategory::Food, false),
    // Travel & Places
    e("\u{1F680}", "rocket", "Rocket", &["launch", "ship", "space", "fast"], EmojiCategory::Travel, false),
    e("\u{2708}\u{FE0F}", "airplane", "Airplane", &["flight", "travel", "trip"], EmojiCategory::Travel, false),
    e("\u{1F697}", "car", "Automobile", &["drive", "vehicle"], EmojiCategory::Travel, false),
    e("\u{1F686}", "train", "Train", &["transit", "commute"], EmojiCategory::Travel, false),
    e("\u{1F6B2}", "bike", "Bicycle", &["cycle", "ride"], EmojiCategory::Travel, false),
    e("\u{1F3E0}", "house", "House", &["home", "building"], EmojiCategory::Travel, false),
    e("\u{1F3D4}\u{FE0F}", "mountain_snow", "Snow-Capped Mountain", &["peak", "hike"], EmojiCategory::Travel, false),
    e("\u{1F3D6}\u{FE0F}", "beach", "Beach with Umbrella", &["vacation", "ocean"], EmojiCategory::Travel, false),
    e("\u{1F30D}", "earth_africa", "Globe Showing Europe-Africa", &["world", "global", "i18n"], EmojiCategory::Travel, false),
    e("\u{1F9ED}", "compass", "Compass", &["navigate", "direction"], EmojiCategory::Travel, false),
    // Activities
    e("\u{1F389}", "tada", "Party Popper", &["celebrate", "congrats", "ship"], EmojiCategory::Activities, false),
    e("\u{1F38A}", "confetti_ball", "Confetti Ball", &["party", "celebrate"], EmojiCategory::Activities, false),
    e("\u{1F3C6}", "trophy", "Trophy", &["award", "winner", "prize"], EmojiCategory::Activities, false),
    e("\u{1F3AF}", "dart", "Bullseye", &["target", "goal", "focus"], EmojiCategory::Activities, false),
    e("\u{26BD}", "soccer", "Soccer Ball", &["football", "sport"], EmojiCategory::Activities, false),
    e("\u{1F3C0}", "basketball", "Basketball", &["sport", "ball"], EmojiCategory::Activities, false),
    e("\u{1F3AE}", "video_game", "Video Game", &["controller", "play", "gaming"], EmojiCategory::Activities, false),
    e("\u{1F3B5}", "musical_note", "Musical Note", &["music", "audio", "song"], EmojiCategory::Activities, false),
    e("\u{1F3A8}", "art", "Artist Palette", &["design", "color", "paint"], EmojiCategory::Activities, false),
    e("\u{1F9E9}", "jigsaw", "Puzzle Piece", &["plugin", "module", "extension"], EmojiCategory::Activities, false),
    // Objects
    e("\u{1F4A1}", "bulb", "Light Bulb", &["idea", "tip", "insight"], EmojiCategory::Objects, false),
    e("\u{1F4BB}", "laptop", "Laptop", &["computer", "code", "work"], EmojiCategory::Objects, false),
    e("\u{1F4F1}", "iphone", "Mobile Phone", &["phone", "device", "mobile"], EmojiCategory::Objects, false),
    e("\u{2328}\u{FE0F}", "keyboard", "Keyboard", &["type", "shortcut", "input"], EmojiCategory::Objects, false),
    e("\u{1F4CE}", "paperclip", "Paperclip", &["attach", "file"], EmojiCategory::Objects, false),
    e("\u{1F4CC}", "pushpin", "Pushpin", &["pin", "bookmark"], EmojiCategory::Objects, false),
    e("\u{1F4DD}", "memo", "Memo", &["note", "write", "docs"], EmojiCategory::Objects, false),
    e("\u{1F4C1}", "file_folder", "File Folder", &["directory", "files"], EmojiCategory::Objects, false),
    e("\u{1F4C5}", "date", "Calendar", &["schedule", "event"], EmojiCategory::Objects, false),
    e("\u{1F512}", "lock", "Locked", &["security", "private", "auth"], EmojiCategory::Objects, false),
    e("\u{1F511}", "key", "Key", &["password", "token", "secret"], EmojiCategory::Objects, false),
    e("\u{1F50D}", "mag", "Magnifying Glass Tilted Left", &["search", "find", "zoom"], EmojiCategory::Objects, false),
    e("\u{1F527}", "wrench", "Wrench", &["fix", "tool", "config"], EmojiCategory::Objects, false),
    e("\u{1F4E6}", "package", "Package", &["box", "crate", "release"], EmojiCategory::Objects, false),
    // Symbols
    e("\u{2728}", "sparkles", "Sparkles", &["magic", "new", "polish", "ai"], EmojiCategory::Symbols, false),
    e("\u{2705}", "white_check_mark", "Check Mark Button", &["done", "pass", "ok", "yes"], EmojiCategory::Symbols, false),
    e("\u{274C}", "x", "Cross Mark", &["error", "fail", "no", "delete"], EmojiCategory::Symbols, false),
    e("\u{26A0}\u{FE0F}", "warning", "Warning", &["caution", "alert"], EmojiCategory::Symbols, false),
    e("\u{2139}\u{FE0F}", "information_source", "Information", &["info", "help"], EmojiCategory::Symbols, false),
    e("\u{2753}", "question", "Red Question Mark", &["help", "ask"], EmojiCategory::Symbols, false),
    e("\u{1F4AF}", "100", "Hundred Points", &["perfect", "score"], EmojiCategory::Symbols, false),
    e("\u{2B50}", "star", "Star", &["favorite", "rating"], EmojiCategory::Symbols, false),
    e("\u{1F504}", "arrows_counterclockwise", "Counterclockwise Arrows Button", &["refresh", "sync", "reload"], EmojiCategory::Symbols, false),
    e("\u{27A1}\u{FE0F}", "arrow_right", "Right Arrow", &["next", "forward"], EmojiCategory::Symbols, false),
    e("\u{2B05}\u{FE0F}", "arrow_left", "Left Arrow", &["back", "previous"], EmojiCategory::Symbols, false),
    e("\u{2795}", "heavy_plus_sign", "Plus", &["add", "new"], EmojiCategory::Symbols, false),
];

/// Looks up a catalog index by exact shortcode (with or without surrounding `:`).
#[must_use]
pub fn find_emoji_index_by_shortcode(shortcode: &str) -> Option<usize> {
    let trimmed = shortcode.trim().trim_matches(':');
    EMOJI_CATALOG
        .iter()
        .position(|entry| entry.shortcode.eq_ignore_ascii_case(trimmed))
}

/// Looks up a catalog entry by shortcode (with or without surrounding `:`).
#[must_use]
pub fn find_emoji_by_shortcode(shortcode: &str) -> Option<&'static EmojiEntry> {
    find_emoji_index_by_shortcode(shortcode).and_then(|i| EMOJI_CATALOG.get(i))
}

/// Looks up a catalog entry by exact base glyph sequence.
#[must_use]
pub fn find_emoji_by_glyph(glyph: &str) -> Option<&'static EmojiEntry> {
    EMOJI_CATALOG.iter().find(|entry| entry.glyph == glyph)
}
