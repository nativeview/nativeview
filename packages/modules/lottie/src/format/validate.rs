//! Strict bounds, finiteness, hash, balanced-group, matte/parent/comp DAG, gradient, dash,
//! marker, and slot validator for flat `NVLT` v2 `nv.res.lottie` word slabs.

use crate::format::{
    compute_lottie_content_hash, compute_offsets, LottieSectionOffsets, MAX_LOTTIE_WORDS,
};
use crate::policy::{
    LOTTIE_ASSET_MAGIC, LOTTIE_ASSET_VERSION, LOTTIE_COMP_WORDS, LOTTIE_DASH_GAP,
    LOTTIE_DASH_LENGTH, LOTTIE_DASH_WORDS, LOTTIE_GRADIENT_LINEAR, LOTTIE_GRADIENT_RADIAL,
    LOTTIE_GRADIENT_WORDS, LOTTIE_HEADER_WORDS, LOTTIE_KEYFRAME_WORDS, LOTTIE_LAYER_NULL,
    LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_SHAPE, LOTTIE_LAYER_SOLID, LOTTIE_LAYER_WORDS,
    LOTTIE_MARKER_WORDS, LOTTIE_MATTE_LUMA_INVERTED, LOTTIE_MATTE_NONE, LOTTIE_MAX_DASHES,
    LOTTIE_MAX_DASH_ITEMS, LOTTIE_MAX_GRADIENTS, LOTTIE_MAX_GRADIENT_STOPS, LOTTIE_MAX_GROUP_DEPTH,
    LOTTIE_MAX_LAYERS, LOTTIE_MAX_MARKERS, LOTTIE_MAX_MATTE_DEPTH, LOTTIE_MAX_PARENT_DEPTH,
    LOTTIE_MAX_PRECOMP_DEPTH, LOTTIE_MAX_SHAPES, LOTTIE_MAX_SLOTS, LOTTIE_NONE_INDEX,
    LOTTIE_PATH_KF_WORDS, LOTTIE_SHAPE_ELLIPSE, LOTTIE_SHAPE_FILL, LOTTIE_SHAPE_GRADIENT_FILL,
    LOTTIE_SHAPE_GRADIENT_STROKE, LOTTIE_SHAPE_GROUP_END, LOTTIE_SHAPE_GROUP_START,
    LOTTIE_SHAPE_PATH, LOTTIE_SHAPE_POLYSTAR, LOTTIE_SHAPE_RECT, LOTTIE_SHAPE_STROKE,
    LOTTIE_SHAPE_TRIM, LOTTIE_SHAPE_WORDS, LOTTIE_SLOT_VEC4, LOTTIE_SLOT_WORDS, LOTTIE_TRACK_WORDS,
};

struct SectionCounts {
    comp: usize,
    layer: usize,
    shape: usize,
    track: usize,
    keyframe: usize,
    path_kf: usize,
    marker: usize,
    slot: usize,
    gradient: usize,
    dash: usize,
    float: usize,
}

/// Strictly validates a raw `NVLT` v2 `nv.res.lottie` word slice: magic, version, hash, finite
/// floats, section bounds, track/keyframe/path-keyframe/marker/slot/gradient/dash ranges,
/// balanced shape groups, non-cyclic layer parents, non-cyclic track mattes, and non-cyclic
/// precomp references.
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

    let counts = SectionCounts {
        layer: words[9] as usize,
        shape: words[10] as usize,
        track: words[11] as usize,
        keyframe: words[12] as usize,
        path_kf: words[13] as usize,
        float: words[14] as usize,
        comp: words[15] as usize,
        marker: words[16] as usize,
        slot: words[17] as usize,
        gradient: words[18] as usize,
        dash: words[19] as usize,
    };

    if counts.comp == 0
        || counts.layer > LOTTIE_MAX_LAYERS
        || counts.shape > LOTTIE_MAX_SHAPES
        || counts.marker > LOTTIE_MAX_MARKERS
        || counts.slot > LOTTIE_MAX_SLOTS
        || counts.gradient > LOTTIE_MAX_GRADIENTS
        || counts.dash > LOTTIE_MAX_DASHES
    {
        return false;
    }

    let Some(off) = compute_offsets(
        counts.comp,
        counts.layer,
        counts.shape,
        counts.track,
        counts.keyframe,
        counts.path_kf,
        counts.marker,
        counts.slot,
        counts.gradient,
        counts.dash,
        counts.float,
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

    if !validate_tracks(words, &off, &counts)
        || !validate_path_kfs(words, &off, &counts)
        || !validate_markers(words, &off, counts.marker)
        || !validate_slots(words, &off, &counts)
        || !validate_gradients(words, &off, &counts)
        || !validate_dashes(words, &off, &counts)
        || !validate_comps_parents_and_mattes(words, &off, counts.comp, counts.layer)
        || !validate_layers(words, &off, &counts)
    {
        return false;
    }

    let mut comp_stack = [0usize; LOTTIE_MAX_PRECOMP_DEPTH + 1];
    check_comp_dag(words, &off, 0, 0, &mut comp_stack)
}

fn validate_tracks(words: &[u32], off: &LottieSectionOffsets, counts: &SectionCounts) -> bool {
    for ti in 0..counts.track {
        let base = off.tracks + ti * LOTTIE_TRACK_WORDS;
        let dims = words[base] as usize;
        let first = words[base + 1] as usize;
        let kf_count = words[base + 2] as usize;
        let slot_idx = words[base + 3];
        if dims == 0 || dims > 4 {
            return false;
        }
        if slot_idx != LOTTIE_NONE_INDEX && (slot_idx as usize) >= counts.slot {
            return false;
        }
        if kf_count == 0 {
            if first.checked_add(dims).is_none_or(|end| end > counts.float) {
                return false;
            }
        } else {
            if first
                .checked_add(kf_count)
                .is_none_or(|end| end > counts.keyframe)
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
                    || val_off
                        .checked_add(dims)
                        .is_none_or(|end| end > counts.float)
                {
                    return false;
                }
            }
        }
    }
    true
}

fn validate_path_kfs(words: &[u32], off: &LottieSectionOffsets, counts: &SectionCounts) -> bool {
    for pki in 0..counts.path_kf {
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
                .is_none_or(|end| end > counts.float)
        {
            return false;
        }
    }
    true
}

fn validate_markers(words: &[u32], off: &LottieSectionOffsets, marker_count: usize) -> bool {
    let mut prev_key: Option<u64> = None;
    for mi in 0..marker_count {
        let mb = off.markers + mi * LOTTIE_MARKER_WORDS;
        let key = u64::from(words[mb]) | (u64::from(words[mb + 1]) << 32);
        if prev_key.is_some_and(|p| key <= p) {
            return false;
        }
        prev_key = Some(key);
        let time = f32::from_bits(words[mb + 2]);
        let dur = f32::from_bits(words[mb + 3]);
        if !time.is_finite() || !dur.is_finite() || dur < 0.0 {
            return false;
        }
    }
    true
}

fn validate_slots(words: &[u32], off: &LottieSectionOffsets, counts: &SectionCounts) -> bool {
    let mut prev_key: Option<u64> = None;
    for si in 0..counts.slot {
        let sb = off.slots + si * LOTTIE_SLOT_WORDS;
        let key = u64::from(words[sb]) | (u64::from(words[sb + 1]) << 32);
        if prev_key.is_some_and(|p| key <= p) {
            return false;
        }
        prev_key = Some(key);
        let kind = words[sb + 2];
        if kind > LOTTIE_SLOT_VEC4 {
            return false;
        }
        let default_track = words[sb + 3];
        if default_track != LOTTIE_NONE_INDEX && (default_track as usize) >= counts.track {
            return false;
        }
    }
    true
}

fn validate_gradients(words: &[u32], off: &LottieSectionOffsets, counts: &SectionCounts) -> bool {
    for gi in 0..counts.gradient {
        let gb = off.gradients + gi * LOTTIE_GRADIENT_WORDS;
        let stop_count = words[gb] as usize;
        let first_off = words[gb + 1] as usize;
        let kf_count = words[gb + 2] as usize;
        if stop_count == 0 || stop_count > LOTTIE_MAX_GRADIENT_STOPS {
            return false;
        }
        let Some(needed_floats) = stop_count.checked_mul(5) else {
            return false;
        };
        if kf_count == 0 {
            if first_off
                .checked_add(needed_floats)
                .is_none_or(|end| end > counts.float)
            {
                return false;
            }
        } else {
            if first_off
                .checked_add(kf_count)
                .is_none_or(|end| end > counts.keyframe)
            {
                return false;
            }
            for ki in 0..kf_count {
                let kb = off.keyframes + (first_off + ki) * LOTTIE_KEYFRAME_WORDS;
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
                    || val_off
                        .checked_add(needed_floats)
                        .is_none_or(|end| end > counts.float)
                {
                    return false;
                }
            }
        }
    }
    true
}

fn validate_dashes(words: &[u32], off: &LottieSectionOffsets, counts: &SectionCounts) -> bool {
    for di in 0..counts.dash {
        let db = off.dashes + di * LOTTIE_DASH_WORDS;
        let kind = words[db];
        let tid = words[db + 1] as usize;
        if (kind != LOTTIE_DASH_LENGTH && kind != LOTTIE_DASH_GAP)
            || tid >= counts.track
            || words[off.tracks + tid * LOTTIE_TRACK_WORDS] < 1
        {
            return false;
        }
    }
    true
}

fn validate_comps_parents_and_mattes(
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
            // Check parent chain acyclicity & same-comp membership.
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

            // Check track matte mode, bounds, and acyclicity.
            let mut mcur = li;
            let mut mhops = 0usize;
            loop {
                let lb = off.layers + mcur * LOTTIE_LAYER_WORDS;
                let mode = words[lb + 16];
                let matte_idx = words[lb + 17];
                if mode == LOTTIE_MATTE_NONE {
                    if matte_idx != LOTTIE_NONE_INDEX {
                        return false;
                    }
                    break;
                }
                if mode > LOTTIE_MATTE_LUMA_INVERTED || matte_idx == LOTTIE_NONE_INDEX {
                    return false;
                }
                let m = matte_idx as usize;
                if m < first_l || m >= first_l + cnt_l || m == mcur || m == li {
                    return false;
                }
                mcur = m;
                mhops += 1;
                if mhops > LOTTIE_MAX_MATTE_DEPTH {
                    return false;
                }
            }
        }
    }
    true
}

fn validate_layers(words: &[u32], off: &LottieSectionOffsets, counts: &SectionCounts) -> bool {
    let check_track = |tid: u32, min_dims: u32| -> bool {
        if tid == LOTTIE_NONE_INDEX {
            return true;
        }
        let idx = tid as usize;
        idx < counts.track && words[off.tracks + idx * LOTTIE_TRACK_WORDS] >= min_dims
    };

    for li in 0..counts.layer {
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
                    .is_none_or(|end| end > counts.shape)
                {
                    return false;
                }
                if !validate_shape_slice(
                    words,
                    off,
                    first_s,
                    first_s + cnt_s,
                    0,
                    counts,
                    &check_track,
                ) {
                    return false;
                }
            }
            LOTTIE_LAYER_PRECOMP => {
                let cidx = words[lb + 10] as usize;
                if cidx == 0 || cidx >= counts.comp {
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
    depth: usize,
    counts: &SectionCounts,
    check_track: &impl Fn(u32, u32) -> bool,
) -> bool {
    if depth > LOTTIE_MAX_GROUP_DEPTH {
        return false;
    }
    let mut si = start;
    while si < end {
        let sb = off.shapes + si * LOTTIE_SHAPE_WORDS;
        match words[sb] {
            LOTTIE_SHAPE_GROUP_START => {
                if depth + 1 > LOTTIE_MAX_GROUP_DEPTH
                    || !check_track(words[sb + 1], 2)
                    || !check_track(words[sb + 2], 2)
                    || !check_track(words[sb + 3], 2)
                    || !check_track(words[sb + 4], 1)
                    || !check_track(words[sb + 5], 1)
                {
                    return false;
                }
                let child_count = words[sb + 8] as usize;
                let Some(group_end) = si.checked_add(1).and_then(|s| s.checked_add(child_count))
                else {
                    return false;
                };
                if group_end >= end {
                    return false;
                }
                if words[off.shapes + group_end * LOTTIE_SHAPE_WORDS] != LOTTIE_SHAPE_GROUP_END {
                    return false;
                }
                if !validate_shape_slice(
                    words,
                    off,
                    si + 1,
                    group_end,
                    depth + 1,
                    counts,
                    check_track,
                ) {
                    return false;
                }
                si = group_end + 1;
                continue;
            }
            LOTTIE_SHAPE_GROUP_END => {
                return false;
            }
            LOTTIE_SHAPE_PATH => {
                let fkf = words[sb + 8] as usize;
                let ckf = words[sb + 9] as usize;
                if fkf.checked_add(ckf).is_none_or(|e| e > counts.path_kf) {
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
            LOTTIE_SHAPE_STROKE => {
                let first_dash = words[sb + 8] as usize;
                let dash_cnt = words[sb + 9] as usize;
                if !check_track(words[sb + 1], 3)
                    || !check_track(words[sb + 2], 1)
                    || !check_track(words[sb + 3], 1)
                    || !check_track(words[sb + 4], 1)
                    || dash_cnt > LOTTIE_MAX_DASH_ITEMS
                    || (dash_cnt > 0
                        && first_dash
                            .checked_add(dash_cnt)
                            .is_none_or(|e| e > counts.dash))
                {
                    return false;
                }
            }
            LOTTIE_SHAPE_TRIM => {
                if !check_track(words[sb + 1], 1)
                    || !check_track(words[sb + 2], 1)
                    || !check_track(words[sb + 3], 1)
                {
                    return false;
                }
            }
            LOTTIE_SHAPE_GRADIENT_FILL => {
                let grad_idx = words[sb + 8] as usize;
                let grad_type = words[sb + 9];
                let rule = words[sb + 10];
                if !check_track(words[sb + 1], 2)
                    || !check_track(words[sb + 2], 2)
                    || !check_track(words[sb + 3], 1)
                    || !check_track(words[sb + 4], 1)
                    || !check_track(words[sb + 5], 1)
                    || grad_idx >= counts.gradient
                    || (grad_type != LOTTIE_GRADIENT_LINEAR && grad_type != LOTTIE_GRADIENT_RADIAL)
                    || (rule != 1 && rule != 2)
                {
                    return false;
                }
            }
            LOTTIE_SHAPE_GRADIENT_STROKE => {
                let grad_idx = words[sb + 8] as usize;
                let first_dash = words[sb + 9] as usize;
                let dash_cnt = ((words[sb + 11] >> 8) & 0xFF) as usize;
                if !check_track(words[sb + 1], 2)
                    || !check_track(words[sb + 2], 2)
                    || !check_track(words[sb + 3], 1)
                    || !check_track(words[sb + 4], 1)
                    || !check_track(words[sb + 5], 1)
                    || !check_track(words[sb + 6], 1)
                    || !check_track(words[sb + 7], 1)
                    || grad_idx >= counts.gradient
                    || dash_cnt > LOTTIE_MAX_DASH_ITEMS
                    || (dash_cnt > 0
                        && first_dash
                            .checked_add(dash_cnt)
                            .is_none_or(|e| e > counts.dash))
                {
                    return false;
                }
            }
            _ => return false,
        }
        si += 1;
    }
    true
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
