//! Strict bounds, finiteness, hash, balanced-group, and DAG validator for flat `nv.res.lottie`
//! word slabs.

use crate::format::{compute_lottie_content_hash, compute_offsets, LottieSectionOffsets, MAX_LOTTIE_WORDS};
use crate::policy::{
    LOTTIE_ASSET_MAGIC, LOTTIE_ASSET_VERSION, LOTTIE_COMP_WORDS, LOTTIE_HEADER_WORDS,
    LOTTIE_KEYFRAME_WORDS, LOTTIE_LAYER_NULL, LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_SHAPE,
    LOTTIE_LAYER_SOLID, LOTTIE_LAYER_WORDS, LOTTIE_MAX_GROUP_DEPTH, LOTTIE_MAX_LAYERS,
    LOTTIE_MAX_PARENT_DEPTH, LOTTIE_MAX_PRECOMP_DEPTH, LOTTIE_MAX_SHAPES, LOTTIE_NONE_INDEX,
    LOTTIE_PATH_KF_WORDS, LOTTIE_SHAPE_ELLIPSE, LOTTIE_SHAPE_FILL, LOTTIE_SHAPE_GROUP_END,
    LOTTIE_SHAPE_GROUP_START, LOTTIE_SHAPE_PATH, LOTTIE_SHAPE_POLYSTAR, LOTTIE_SHAPE_RECT,
    LOTTIE_SHAPE_STROKE, LOTTIE_SHAPE_TRIM, LOTTIE_SHAPE_WORDS, LOTTIE_TRACK_WORDS,
};

/// Strictly validates a raw `nv.res.lottie` word slice: magic, version, hash, finite floats,
/// section bounds, track/keyframe/path-keyframe ranges, balanced shape groups, non-cyclic
/// layer parents, and non-cyclic precomp references.
#[must_use]
pub fn validate_lottie_words(words: &[u32]) -> bool {
    if words.len() < LOTTIE_HEADER_WORDS || words.len() > MAX_LOTTIE_WORDS {
        return false;
    }
    if words[0] != LOTTIE_ASSET_MAGIC || words[1] != LOTTIE_ASSET_VERSION {
        return false;
    }
    let stored_hash = u64::from(words[2]) | (u64::from(words[3]) << 32);
    if stored_hash != compute_lottie_content_hash(words) {
        return false;
    }

    let width = f32::from_bits(words[4]);
    let height = f32::from_bits(words[5]);
    let fps = f32::from_bits(words[6]);
    let in_frame = f32::from_bits(words[7]);
    let out_frame = f32::from_bits(words[8]);
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || !fps.is_finite()
        || fps <= 0.0
        || !in_frame.is_finite()
        || !out_frame.is_finite()
        || out_frame < in_frame
    {
        return false;
    }

    let layer_count = words[9] as usize;
    let shape_count = words[10] as usize;
    let track_count = words[11] as usize;
    let keyframe_count = words[12] as usize;
    let path_kf_count = words[13] as usize;
    let float_count = words[14] as usize;
    let comp_count = words[15] as usize;

    if comp_count == 0 || layer_count > LOTTIE_MAX_LAYERS || shape_count > LOTTIE_MAX_SHAPES {
        return false;
    }

    let Some(off) = compute_offsets(
        comp_count,
        layer_count,
        shape_count,
        track_count,
        keyframe_count,
        path_kf_count,
        float_count,
    ) else {
        return false;
    };
    if off.total_words != words.len() {
        return false;
    }

    for &bits in &words[off.floats..off.total_words] {
        if !f32::from_bits(bits).is_finite() {
            return false;
        }
    }

    if !validate_tracks(words, &off, track_count, keyframe_count, float_count)
        || !validate_path_kfs(words, &off, path_kf_count, float_count)
        || !validate_comps_and_parents(words, &off, comp_count, layer_count)
        || !validate_layers(
            words,
            &off,
            comp_count,
            layer_count,
            shape_count,
            track_count,
            path_kf_count,
        )
    {
        return false;
    }

    let mut comp_stack = [0usize; LOTTIE_MAX_PRECOMP_DEPTH + 1];
    check_comp_dag(words, &off, 0, 0, &mut comp_stack)
}

fn validate_tracks(
    words: &[u32],
    off: &LottieSectionOffsets,
    track_count: usize,
    keyframe_count: usize,
    float_count: usize,
) -> bool {
    for ti in 0..track_count {
        let base = off.tracks + ti * LOTTIE_TRACK_WORDS;
        let dims = words[base] as usize;
        let first = words[base + 1] as usize;
        let kf_count = words[base + 2] as usize;
        if dims == 0 || dims > 4 {
            return false;
        }
        if kf_count == 0 {
            if first.checked_add(dims).is_none_or(|end| end > float_count) {
                return false;
            }
        } else {
            if first
                .checked_add(kf_count)
                .is_none_or(|end| end > keyframe_count)
            {
                return false;
            }
            for ki in 0..kf_count {
                let kb = off.keyframes + (first + ki) * LOTTIE_KEYFRAME_WORDS;
                let t = f32::from_bits(words[kb]);
                let val_off = words[kb + 1] as usize;
                let ox = f32::from_bits(words[kb + 2]);
                let oy = f32::from_bits(words[kb + 3]);
                let ix = f32::from_bits(words[kb + 4]);
                let iy = f32::from_bits(words[kb + 5]);
                if !t.is_finite()
                    || !ox.is_finite()
                    || !oy.is_finite()
                    || !ix.is_finite()
                    || !iy.is_finite()
                    || val_off.checked_add(dims).is_none_or(|end| end > float_count)
                {
                    return false;
                }
            }
        }
    }
    true
}

fn validate_path_kfs(
    words: &[u32],
    off: &LottieSectionOffsets,
    path_kf_count: usize,
    float_count: usize,
) -> bool {
    for pki in 0..path_kf_count {
        let pb = off.path_kfs + pki * LOTTIE_PATH_KF_WORDS;
        let t = f32::from_bits(words[pb]);
        let vcount = words[pb + 1] as usize;
        let foff = words[pb + 2] as usize;
        let ox = f32::from_bits(words[pb + 3]);
        let oy = f32::from_bits(words[pb + 4]);
        let ix = f32::from_bits(words[pb + 5]);
        let iy = f32::from_bits(words[pb + 6]);
        let needed = vcount.checked_mul(6);
        if !t.is_finite()
            || !ox.is_finite()
            || !oy.is_finite()
            || !ix.is_finite()
            || !iy.is_finite()
            || needed
                .and_then(|n| foff.checked_add(n))
                .is_none_or(|end| end > float_count)
        {
            return false;
        }
    }
    true
}

fn validate_comps_and_parents(
    words: &[u32],
    off: &LottieSectionOffsets,
    comp_count: usize,
    layer_count: usize,
) -> bool {
    for ci in 0..comp_count {
        let cb = off.comps + ci * LOTTIE_COMP_WORDS;
        let first_l = words[cb] as usize;
        let cnt_l = words[cb + 1] as usize;
        if first_l
            .checked_add(cnt_l)
            .is_none_or(|end| end > layer_count)
        {
            return false;
        }
        for li in first_l..first_l + cnt_l {
            let mut cur = li;
            let mut hops = 0usize;
            loop {
                let parent = words[off.layers + cur * LOTTIE_LAYER_WORDS + 1];
                if parent == LOTTIE_NONE_INDEX {
                    break;
                }
                let p = parent as usize;
                if p < first_l || p >= first_l + cnt_l || p == cur || p == li {
                    return false;
                }
                cur = p;
                hops += 1;
                if hops > LOTTIE_MAX_PARENT_DEPTH {
                    return false;
                }
            }
        }
    }
    true
}

fn validate_layers(
    words: &[u32],
    off: &LottieSectionOffsets,
    comp_count: usize,
    layer_count: usize,
    shape_count: usize,
    track_count: usize,
    path_kf_count: usize,
) -> bool {
    let check_track = |tid: u32, min_dims: u32| -> bool {
        if tid == LOTTIE_NONE_INDEX {
            return true;
        }
        let idx = tid as usize;
        idx < track_count && words[off.tracks + idx * LOTTIE_TRACK_WORDS] >= min_dims
    };

    for li in 0..layer_count {
        let lb = off.layers + li * LOTTIE_LAYER_WORDS;
        let kind = words[lb];
        let ip = f32::from_bits(words[lb + 2]);
        let op = f32::from_bits(words[lb + 3]);
        let st = f32::from_bits(words[lb + 4]);
        let sr = f32::from_bits(words[lb + 14]);
        if !ip.is_finite() || !op.is_finite() || !st.is_finite() || !sr.is_finite() || sr == 0.0 {
            return false;
        }
        if !check_track(words[lb + 5], 2)
            || !check_track(words[lb + 6], 2)
            || !check_track(words[lb + 7], 2)
            || !check_track(words[lb + 8], 1)
            || !check_track(words[lb + 9], 1)
        {
            return false;
        }
        match kind {
            LOTTIE_LAYER_NULL => {}
            LOTTIE_LAYER_SOLID => {
                let sw = f32::from_bits(words[lb + 12]);
                let sh = f32::from_bits(words[lb + 13]);
                if !sw.is_finite() || !sh.is_finite() || sw < 0.0 || sh < 0.0 {
                    return false;
                }
            }
            LOTTIE_LAYER_SHAPE => {
                let first_s = words[lb + 10] as usize;
                let cnt_s = words[lb + 11] as usize;
                if first_s
                    .checked_add(cnt_s)
                    .is_none_or(|end| end > shape_count)
                {
                    return false;
                }
                if !validate_shape_slice(
                    words,
                    off,
                    first_s,
                    first_s + cnt_s,
                    path_kf_count,
                    &check_track,
                ) {
                    return false;
                }
            }
            LOTTIE_LAYER_PRECOMP => {
                let cidx = words[lb + 10] as usize;
                if cidx == 0 || cidx >= comp_count {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

fn validate_shape_slice(
    words: &[u32],
    off: &LottieSectionOffsets,
    start: usize,
    end: usize,
    path_kf_count: usize,
    check_track: &impl Fn(u32, u32) -> bool,
) -> bool {
    let mut depth = 0usize;
    for si in start..end {
        let sb = off.shapes + si * LOTTIE_SHAPE_WORDS;
        match words[sb] {
            LOTTIE_SHAPE_GROUP_START => {
                depth += 1;
                if depth > LOTTIE_MAX_GROUP_DEPTH
                    || !check_track(words[sb + 1], 2)
                    || !check_track(words[sb + 2], 2)
                    || !check_track(words[sb + 3], 2)
                    || !check_track(words[sb + 4], 1)
                    || !check_track(words[sb + 5], 1)
                {
                    return false;
                }
            }
            LOTTIE_SHAPE_GROUP_END => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            LOTTIE_SHAPE_PATH => {
                let fkf = words[sb + 8] as usize;
                let ckf = words[sb + 9] as usize;
                if fkf
                    .checked_add(ckf)
                    .is_none_or(|e| e > path_kf_count)
                {
                    return false;
                }
            }
            LOTTIE_SHAPE_RECT => {
                if !check_track(words[sb + 1], 2)
                    || !check_track(words[sb + 2], 2)
                    || !check_track(words[sb + 3], 1)
                {
                    return false;
                }
            }
            LOTTIE_SHAPE_ELLIPSE => {
                if !check_track(words[sb + 1], 2) || !check_track(words[sb + 2], 2) {
                    return false;
                }
            }
            LOTTIE_SHAPE_POLYSTAR => {
                if !check_track(words[sb + 1], 2)
                    || !check_track(words[sb + 2], 1)
                    || !check_track(words[sb + 3], 1)
                    || !check_track(words[sb + 4], 1)
                    || !check_track(words[sb + 5], 1)
                    || !check_track(words[sb + 6], 1)
                    || !check_track(words[sb + 7], 1)
                {
                    return false;
                }
            }
            LOTTIE_SHAPE_FILL => {
                if !check_track(words[sb + 1], 3) || !check_track(words[sb + 2], 1) {
                    return false;
                }
            }
            LOTTIE_SHAPE_STROKE | LOTTIE_SHAPE_TRIM => {
                let d0 = if words[sb] == LOTTIE_SHAPE_STROKE { 3 } else { 1 };
                if !check_track(words[sb + 1], d0)
                    || !check_track(words[sb + 2], 1)
                    || !check_track(words[sb + 3], 1)
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    depth == 0
}

fn check_comp_dag(
    words: &[u32],
    off: &LottieSectionOffsets,
    comp: usize,
    depth: usize,
    stack: &mut [usize; LOTTIE_MAX_PRECOMP_DEPTH + 1],
) -> bool {
    if depth > LOTTIE_MAX_PRECOMP_DEPTH || stack[..depth].contains(&comp) {
        return false;
    }
    stack[depth] = comp;
    let cb = off.comps + comp * LOTTIE_COMP_WORDS;
    let first = words[cb] as usize;
    let cnt = words[cb + 1] as usize;
    for li in first..first + cnt {
        let lb = off.layers + li * LOTTIE_LAYER_WORDS;
        if words[lb] == LOTTIE_LAYER_PRECOMP {
            let child = words[lb + 10] as usize;
            if !check_comp_dag(words, off, child, depth + 1, stack) {
                return false;
            }
        }
    }
    true
}
