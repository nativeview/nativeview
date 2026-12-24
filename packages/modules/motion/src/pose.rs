//! Per-channel poses: [`MotionPose`] (enter/exit endpoints) and the flat [`StartingPose`]
//! resource (`nv.res.starting_pose`) behind automatic `@starting-style` mount entry.

use nativeview_abi::{ColorRgba, Key64};
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_tables::tables::{BackfaceVisibility, TransformStyle};
use nativeview_tables::transform::Transform2D;

use crate::engine::{Channel, ChannelMask, ChannelValues};

/// Optional per-channel pose used by [`crate::DeclarativeMotionHandle::trigger_enter`] and
/// [`crate::DeclarativeMotionHandle::trigger_exit`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MotionPose {
    /// Optional background color override for the enter/exit endpoint.
    pub background: Option<ColorRgba>,
    /// Optional border color override for the enter/exit endpoint.
    pub border_color: Option<ColorRgba>,
    /// Optional corner radius override for the enter/exit endpoint.
    pub border_radius: Option<f32>,
    /// Optional opacity override (`0.0..=1.0`) for the enter/exit endpoint.
    pub opacity: Option<f32>,
    /// Optional text color override for the enter/exit endpoint.
    pub text_color: Option<ColorRgba>,
    /// Optional 2D transform override for the enter/exit endpoint.
    pub transform: Option<Transform2D>,
}

impl MotionPose {
    /// Creates an empty [`MotionPose`] with no channel overrides.
    #[inline]
    pub const fn new() -> Self {
        Self {
            background: None,
            border_color: None,
            border_radius: None,
            opacity: None,
            text_color: None,
            transform: None,
        }
    }

    /// Sets the pose opacity channel.
    #[inline]
    pub const fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity);
        self
    }

    /// Sets the pose background color channel.
    #[inline]
    pub const fn background(mut self, color: ColorRgba) -> Self {
        self.background = Some(color);
        self
    }

    /// Sets the pose border color channel.
    #[inline]
    pub const fn border_color(mut self, color: ColorRgba) -> Self {
        self.border_color = Some(color);
        self
    }

    /// Sets the pose corner radius channel.
    #[inline]
    pub const fn border_radius(mut self, radius: f32) -> Self {
        self.border_radius = Some(radius);
        self
    }

    /// Sets the pose foreground text color channel.
    #[inline]
    pub const fn text_color(mut self, color: ColorRgba) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Sets the pose 2D transform channel.
    #[inline]
    pub const fn transform(mut self, transform: Transform2D) -> Self {
        self.transform = Some(transform);
        self
    }

    /// The channels this pose sets.
    #[inline]
    pub fn channels(self) -> ChannelMask {
        self.split(ChannelValues::default()).0
    }

    /// The channels this pose sets, and `base` with those channels replaced by the pose values.
    pub fn split(self, mut base: ChannelValues) -> (ChannelMask, ChannelValues) {
        let mut mask = ChannelMask::NONE;
        macro_rules! take {
            ($($field:ident => $ch:ident),*) => {$(
                if let Some(v) = self.$field {
                    base.$field = v;
                    mask = mask.with(Channel::$ch);
                }
            )*};
        }
        take!(
            background => Background,
            border_color => BorderColor,
            border_radius => BorderRadius,
            opacity => Opacity,
            text_color => TextColor,
            transform => Transform
        );
        (mask, base)
    }
}

/// Words of an encoded [`StartingPose`]:
/// `[mask, background, border_color, border_radius, opacity, text_color, tx, ty, sx, sy, rot, ox, oy, rx, ry, tz, persp, pox, poy, tf_flags, skew_x, skew_y]`.
pub(crate) const POSE_WORDS: usize = 22;

/// A node's mount entry pose (`nv.res.starting_pose`, CSS `@starting-style`): when a node is
/// created with this pose on [`crate::Motion`], its first frame shows the pose and every set
/// channel transitions to the authored value under the node's [`crate::Transitions`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StartingPose(
    /// Channels the node enters from.
    pub MotionPose,
);

/// Zero-copy view over validated [`StartingPose`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartingPoseView<'a>(&'a [u32]);

impl StartingPoseView<'_> {
    /// Decodes the pose.
    #[inline]
    pub fn pose(self) -> MotionPose {
        decode_pose(self.0)
    }
}

pub(crate) fn decode_pose(w: &[u32]) -> MotionPose {
    let has = |ch: Channel| w[0] & u32::from(ChannelMask::of(ch).0) != 0;
    let f = |i: usize| f32::from_bits(w[i]);
    MotionPose {
        background: has(Channel::Background).then(|| ColorRgba::from_u32(w[1])),
        border_color: has(Channel::BorderColor).then(|| ColorRgba::from_u32(w[2])),
        border_radius: has(Channel::BorderRadius).then(|| f(3)),
        opacity: has(Channel::Opacity).then(|| f(4)),
        text_color: has(Channel::TextColor).then(|| ColorRgba::from_u32(w[5])),
        transform: has(Channel::Transform).then(|| Transform2D {
            translate_x: f(6),
            translate_y: f(7),
            scale_x: f(8),
            scale_y: f(9),
            rotate_deg: f(10),
            origin_x: f(11),
            origin_y: f(12),
            rotate_x: f(13),
            rotate_y: f(14),
            translate_z: f(15),
            perspective: f(16),
            perspective_origin_x: f(17),
            perspective_origin_y: f(18),
            skew_x: f(20),
            skew_y: f(21),
            transform_style: if (w[19] & 1) != 0 {
                TransformStyle::Preserve3d
            } else {
                TransformStyle::Flat
            },
            backface_visibility: if (w[19] & 2) != 0 {
                BackfaceVisibility::Hidden
            } else {
                BackfaceVisibility::Visible
            },
        }),
    }
}

/// Encodes `pose` as 22 words (an empty pose has `mask == 0`).
pub(crate) fn encode_pose(pose: &MotionPose) -> [u32; POSE_WORDS] {
    let (mask, v) = pose.split(ChannelValues::default());
    let tf = v.transform;
    let tf_flags = u32::from(tf.transform_style == TransformStyle::Preserve3d)
        | (u32::from(tf.backface_visibility == BackfaceVisibility::Hidden) << 1);
    [
        u32::from(mask.0),
        v.background.to_u32(),
        v.border_color.to_u32(),
        v.border_radius.to_bits(),
        v.opacity.to_bits(),
        v.text_color.to_u32(),
        tf.translate_x.to_bits(),
        tf.translate_y.to_bits(),
        tf.scale_x.to_bits(),
        tf.scale_y.to_bits(),
        tf.rotate_deg.to_bits(),
        tf.origin_x.to_bits(),
        tf.origin_y.to_bits(),
        tf.rotate_x.to_bits(),
        tf.rotate_y.to_bits(),
        tf.translate_z.to_bits(),
        tf.perspective.to_bits(),
        tf.perspective_origin_x.to_bits(),
        tf.perspective_origin_y.to_bits(),
        tf_flags,
        tf.skew_x.to_bits(),
        tf.skew_y.to_bits(),
    ]
}

/// Whether `words` encode a pose (possibly empty) with finite channel values.
pub(crate) fn validate_pose_words(words: &[u32]) -> bool {
    if words.len() != POSE_WORDS || words[0] >= (1 << Channel::ALL.len()) || (words[19] & !3) != 0 {
        return false;
    }
    let finite = |i: usize| f32::from_bits(words[i]).is_finite();
    (3..=4).chain(6..19).chain(20..22).all(finite)
}

impl StartingPose {
    /// Decodes a pose from native-endian resource payload `bytes` (C-ABI commit views), or `None`
    /// when they are not valid [`StartingPose`] words.
    pub fn decode_bytes(bytes: &[u8]) -> Option<MotionPose> {
        let (chunks, rest) = bytes.as_chunks::<4>();
        if !rest.is_empty() || chunks.len() != POSE_WORDS {
            return None;
        }
        let w: [u32; POSE_WORDS] = core::array::from_fn(|i| u32::from_ne_bytes(chunks[i]));
        Self::validate(&w).then(|| decode_pose(&w))
    }
}

impl FlatResource for StartingPose {
    const KIND: Key64 = Key64::of("nv.res.starting_pose");
    type View<'a> = StartingPoseView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        out.extend_from_slice(&encode_pose(&self.0));
        if !Self::validate(&out[start..]) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        words.first().is_some_and(|&mask| mask != 0) && validate_pose_words(words)
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> StartingPoseView<'_> {
        StartingPoseView(words.as_slice())
    }
}
