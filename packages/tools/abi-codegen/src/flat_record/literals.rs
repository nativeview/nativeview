//! Records and the words their readers have to report, both written by hand from the documented
//! layouts. The other vectors take verdicts and values from the descriptor; these would also catch a
//! descriptor that is wrong.

use nativeview_codegen::FlatRecordLiteral;

// IEEE 754 single precision.
const ZERO: u32 = 0;
const NEG_ZERO: u32 = 0x8000_0000;
const QUARTER: u32 = 0x3E80_0000;
const HALF: u32 = 0x3F00_0000;
const ONE: u32 = 0x3F80_0000;
const TWO: u32 = 0x4000_0000;
const NEG_ONE: u32 = 0xBF80_0000;
const NINETY: u32 = 0x42B4_0000;
const MAX_BLUR: u32 = 0x4380_0000; // 256
const MAX_REACH: u32 = 0x4580_0000; // 4096
const NEG_REACH: u32 = 0xC580_0000;
const MILLION: u32 = 0x4974_2400;
const NEG_MILLION: u32 = 0xC974_2400;
const NAN: u32 = 0x7FC0_0000;
const INF: u32 = 0x7F80_0000;

const RED: u32 = 0xFF00_00FF;
const CLEAR: u32 = 0x0000_0000;

/// Reported: tag, mode, `angle_deg`, `stop_count`, `cx`, `cy`, `rx`, `ry`, `start_angle_rad`,
/// `cutout_flags`, `cutout_count`, URI length and bytes, then `offset, color` per stop, then
/// `slice_word_len, slice_words...` per cutout.
pub(super) fn mask_image() -> Vec<FlatRecordLiteral> {
    vec![
        (
            "linear, luminance",
            vec![0x0101, NINETY, 2, ZERO, RED, ONE, CLEAR],
            Some(vec![1, 1, NINETY, 2, 0, 0, 0, 0, 0, 0, 0, 0, ZERO, RED, ONE, CLEAR]),
        ),
        (
            "radial, equal offsets",
            vec![2, HALF, QUARTER, ONE, TWO, 3, HALF, RED, HALF, CLEAR, HALF, RED],
            Some(vec![2, 0, 0, 3, HALF, QUARTER, ONE, TWO, 0, 0, 0, 0, HALF, RED, HALF, CLEAR, HALF, RED]),
        ),
        (
            "conic, center outside",
            vec![3, NEG_ONE, TWO, ONE, 2, ZERO, RED, ONE, CLEAR],
            Some(vec![3, 0, 0, 2, NEG_ONE, TWO, 0, 0, ONE, 0, 0, 0, ZERO, RED, ONE, CLEAR]),
        ),
        // "/a.png": 6 bytes and two of padding.
        (
            "image",
            vec![4, 6, 0x702E_612F, 0x0000_676E],
            Some(vec![4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 0x2F, 0x61, 0x2E, 0x70, 0x6E, 0x67]),
        ),
        // Cutout with 2 valid `BoxShape::Capsule` ([3]) shapes, `clip_to_box = 1`:
        // header=5, flags=1, count=2, ends=[6, 7], slice0=[3] (word 5..6), slice1=[3] (word 6..7).
        (
            "cutout, two capsules",
            vec![5, 1, 2, 6, 7, 3, 3],
            Some(vec![5, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 0, 1, 3, 1, 3]),
        ),
        ("tag 0", vec![0, NINETY, 2, ZERO, RED, ONE, CLEAR], None),
        ("mode 2", vec![0x0201, NINETY, 2, ZERO, RED, ONE, CLEAR], None),
        ("one stop", vec![1, NINETY, 1, ZERO, RED], None),
        ("first offset below 0", vec![1, NINETY, 2, NEG_ONE, RED, ONE, CLEAR], None),
        ("last offset above 1", vec![1, NINETY, 2, ZERO, RED, TWO, CLEAR], None),
        ("offsets fall", vec![1, NINETY, 3, HALF, RED, QUARTER, RED, ONE, RED], None),
        ("NaN angle", vec![1, NAN, 2, ZERO, RED, ONE, CLEAR], None),
        ("negative radius", vec![2, HALF, HALF, NEG_ONE, ONE, 2, ZERO, RED, ONE, CLEAR], None),
        ("empty uri", vec![4, 0], None),
        // "a)": ends a CSS url().
        ("uri with a parenthesis", vec![4, 2, 0x0000_2961], None),
        ("cutout flags 2", vec![5, 2, 1, 5, 3], None),
        ("cutout zero count", vec![5, 0, 0], None),
        ("cutout non-monotonic ends", vec![5, 0, 2, 7, 6, 3, 3], None),
    ]
}

/// Reported: `shadow_count`, then `offset_x, offset_y, blur_radius, spread_radius, color, inset` each.
pub(super) fn box_shadows() -> Vec<FlatRecordLiteral> {
    vec![
        ("none", vec![0], Some(vec![0])),
        (
            "outer and inset",
            vec![2, ONE, TWO, HALF, NEG_ONE, RED, 0, ZERO, NEG_ZERO, NEG_ZERO, ZERO, CLEAR, 1],
            Some(vec![2, ONE, TWO, HALF, NEG_ONE, RED, 0, ZERO, NEG_ZERO, NEG_ZERO, ZERO, CLEAR, 1]),
        ),
        (
            "bounded",
            vec![1, MILLION, NEG_MILLION, MILLION, NEG_MILLION, RED, 0],
            Some(vec![1, MAX_REACH, NEG_REACH, MAX_BLUR, NEG_REACH, RED, 0]),
        ),
        ("no count", vec![], None),
        ("count without shadows", vec![1], None),
        ("huge count", vec![u32::MAX, ONE, TWO, HALF, NEG_ONE, RED, 0], None),
        ("negative blur", vec![1, ONE, TWO, NEG_ONE, ZERO, RED, 0], None),
        ("infinite offset", vec![1, INF, TWO, ONE, ZERO, RED, 0], None),
        ("NaN spread in the first of two", vec![2, ONE, ONE, ONE, NAN, RED, 0, ONE, ONE, ONE, ONE, RED, 0], None),
        ("inset 2", vec![1, ONE, TWO, ONE, ZERO, RED, 2], None),
    ]
}

/// One stage: `kind`, 20 parameters, `color`.
fn stage(kind: u32, params: &[(usize, u32)], color: u32) -> Vec<u32> {
    let mut out = vec![0; 22];
    out[0] = kind;
    for (k, v) in params {
        out[1 + k] = *v;
    }
    out[21] = color;
    out
}

/// Reported: `stage_count`, `material_hint`, then `kind, f[0..20], color` per stage.
pub(super) fn filter_list() -> Vec<FlatRecordLiteral> {
    let list = |head: &[u32], stages: &[Vec<u32>]| [head, &stages.concat()].concat();
    let blur = || stage(1, &[(0, TWO)], 0);
    let shadow = || stage(3, &[(0, ONE), (1, TWO), (2, HALF), (3, NEG_ONE)], RED);
    let ends = || stage(2, &[(0, ONE), (10, HALF), (19, QUARTER)], 0);
    vec![
        ("none", vec![0, 0, 4, 0], Some(vec![0, 0])),
        ("material without stages", vec![0, 0, 4, 2], Some(vec![0, 2])),
        // One function (`blur(2)`: its kind and value) in front of the stages.
        (
            "blur after its function",
            list(&[1, 1, 6, 0, 1, TWO], &[blur()]),
            Some(list(&[1, 0], &[blur()])),
        ),
        (
            "three stages",
            list(&[0, 3, 4, 0], &[blur(), shadow(), ends()]),
            Some(list(&[3, 0], &[blur(), shadow(), ends()])),
        ),
        ("nine functions", list(&[9, 1, 4, 0], &[blur()]), None),
        ("nine stages", list(&[0, 9, 4, 0], &core::array::from_fn::<_, 9, _>(|_| blur())), None),
        // The length fits and the material hint would be a valid kind: only the offset is wrong.
        ("offset into the header", list(&[0, 1, 3], &[blur()]), None),
        ("offset into the header, one word off", list(&[0, 1, 3, 0], &[blur()]), None),
        ("offset past the end", vec![0, 0, 5, 0], None),
        ("unknown material", vec![0, 0, 4, 7], None),
        ("stage kind 0", list(&[0, 1, 4, 0], &[stage(0, &[], 0)]), None),
        ("stage kind 6", list(&[0, 1, 4, 0], &[stage(6, &[], 0)]), None),
        ("NaN in an unused parameter", list(&[0, 2, 4, 0], &[stage(1, &[(0, TWO), (7, NAN)], 0), blur()]), None),
        ("infinity in the last parameter", list(&[0, 1, 4, 0], &[stage(2, &[(19, INF)], 0)]), None),
    ]
}
