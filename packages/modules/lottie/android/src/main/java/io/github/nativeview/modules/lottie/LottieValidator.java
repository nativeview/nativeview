package io.github.nativeview.modules.lottie;

import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;

/**
 * Package-private strict bounds, finiteness, balanced-group, matte/parent/comp DAG, gradient,
 * dash, marker, and slot validator for flat {@code NVLT} v2 word slabs.
 */
final class LottieValidator {
    private LottieValidator() {}

    static boolean validate(int[] w, LottiePlayback.Header h) {
        for (int i = h.offFloats; i < w.length; i++) {
            if (!Float.isFinite(Float.intBitsToFloat(w[i]))) return false;
        }
        if (!validateTracks(w, h)
                || !validatePathKfs(w, h)
                || !validateMarkers(w, h)
                || !validateSlots(w, h)
                || !validateGradients(w, h)
                || !validateDashes(w, h)
                || !validateCompsParentsAndMattes(w, h)
                || !validateLayers(w, h)) {
            return false;
        }
        final int[] stack = new int[NvLottieFormatPolicy.LOTTIE_MAX_PRECOMP_DEPTH + 1];
        return validateCompDag(w, h, 0, 0, stack);
    }

    private static boolean validSlotKind(int kind) {
        return kind == NvLottieFormatPolicy.LOTTIE_SLOT_SCALAR
                || kind == NvLottieFormatPolicy.LOTTIE_SLOT_VEC2
                || kind == NvLottieFormatPolicy.LOTTIE_SLOT_COLOR
                || kind == NvLottieFormatPolicy.LOTTIE_SLOT_VEC4;
    }

    private static boolean validTrack(int[] w, LottiePlayback.Header h, int tid, int minDims) {
        if (tid == NvLottieFormatPolicy.LOTTIE_NONE_INDEX) return true;
        if (tid < 0 || tid >= h.trackCount) return false;
        return w[h.offTracks + tid * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS] >= minDims;
    }

    private static boolean validateKfRange(int[] w, LottiePlayback.Header h, int first, int kfc, long neededFloats) {
        if (first < 0 || kfc < 0 || (long) first + kfc > h.keyframeCount) return false;
        for (int ki = 0; ki < kfc; ki++) {
            final int kb = h.offKeyframes + (first + ki) * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
            final int vo = w[kb + 1];
            if (!Float.isFinite(Float.intBitsToFloat(w[kb]))
                    || !Float.isFinite(Float.intBitsToFloat(w[kb + 2]))
                    || !Float.isFinite(Float.intBitsToFloat(w[kb + 3]))
                    || !Float.isFinite(Float.intBitsToFloat(w[kb + 4]))
                    || !Float.isFinite(Float.intBitsToFloat(w[kb + 5]))
                    || vo < 0
                    || (long) vo + neededFloats > h.floatCount) {
                return false;
            }
        }
        return true;
    }

    private static boolean validateTracks(int[] w, LottiePlayback.Header h) {
        for (int ti = 0; ti < h.trackCount; ti++) {
            final int tb = h.offTracks + ti * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS;
            final int dims = w[tb];
            final int first = w[tb + 1];
            final int kfc = w[tb + 2];
            final int sIdx = w[tb + 3];
            if (dims <= 0 || dims > 4) return false;
            if (sIdx != NvLottieFormatPolicy.LOTTIE_NONE_INDEX && (sIdx < 0 || sIdx >= h.slotCount)) {
                return false;
            }
            if (kfc == 0) {
                if (first < 0 || (long) first + dims > h.floatCount) return false;
            } else if (!validateKfRange(w, h, first, kfc, dims)) {
                return false;
            }
        }
        return true;
    }

    private static boolean validatePathKfs(int[] w, LottiePlayback.Header h) {
        for (int pki = 0; pki < h.pathKfCount; pki++) {
            final int pb = h.offPathKfs + pki * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS;
            final int vc = w[pb + 1];
            final int fo = w[pb + 2];
            if (!Float.isFinite(Float.intBitsToFloat(w[pb]))
                    || !Float.isFinite(Float.intBitsToFloat(w[pb + 3]))
                    || !Float.isFinite(Float.intBitsToFloat(w[pb + 4]))
                    || !Float.isFinite(Float.intBitsToFloat(w[pb + 5]))
                    || !Float.isFinite(Float.intBitsToFloat(w[pb + 6]))
                    || vc < 0
                    || fo < 0
                    || (long) fo + (long) vc * 6L > h.floatCount) {
                return false;
            }
        }
        return true;
    }

    private static boolean validateMarkers(int[] w, LottiePlayback.Header h) {
        long prev = 0L;
        for (int mi = 0; mi < h.markerCount; mi++) {
            final int mb = h.offMarkers + mi * NvLottieFormatPolicy.LOTTIE_MARKER_WORDS;
            final long k = (w[mb] & 0xFFFFFFFFL) | ((w[mb + 1] & 0xFFFFFFFFL) << 32);
            if (mi > 0 && Long.compareUnsigned(k, prev) <= 0) return false;
            prev = k;
            final float t = Float.intBitsToFloat(w[mb + 2]);
            final float d = Float.intBitsToFloat(w[mb + 3]);
            if (!Float.isFinite(t) || !Float.isFinite(d) || d < 0f) return false;
        }
        return true;
    }

    private static boolean validateSlots(int[] w, LottiePlayback.Header h) {
        long prev = 0L;
        for (int si = 0; si < h.slotCount; si++) {
            final int sb = h.offSlots + si * NvLottieFormatPolicy.LOTTIE_SLOT_WORDS;
            final long k = (w[sb] & 0xFFFFFFFFL) | ((w[sb + 1] & 0xFFFFFFFFL) << 32);
            if (si > 0 && Long.compareUnsigned(k, prev) <= 0) return false;
            prev = k;
            if (!validSlotKind(w[sb + 2])) return false;
            final int dt = w[sb + 3];
            if (dt != NvLottieFormatPolicy.LOTTIE_NONE_INDEX && (dt < 0 || dt >= h.trackCount)) {
                return false;
            }
        }
        return true;
    }

    private static boolean validateGradients(int[] w, LottiePlayback.Header h) {
        for (int gi = 0; gi < h.gradientCount; gi++) {
            final int gb = h.offGradients + gi * NvLottieFormatPolicy.LOTTIE_GRADIENT_WORDS;
            final int sc = w[gb];
            final int fo = w[gb + 1];
            final int kfc = w[gb + 2];
            if (sc <= 0 || sc > NvLottieFormatPolicy.LOTTIE_MAX_GRADIENT_STOPS) return false;
            final long needed = (long) sc * 5L;
            if (kfc == 0) {
                if (fo < 0 || (long) fo + needed > h.floatCount) return false;
            } else if (!validateKfRange(w, h, fo, kfc, needed)) {
                return false;
            }
        }
        return true;
    }

    private static boolean validateDashes(int[] w, LottiePlayback.Header h) {
        for (int di = 0; di < h.dashCount; di++) {
            final int db = h.offDashes + di * NvLottieFormatPolicy.LOTTIE_DASH_WORDS;
            final int dKind = w[db];
            final int tid = w[db + 1];
            if ((dKind != NvLottieFormatPolicy.LOTTIE_DASH_LENGTH
                            && dKind != NvLottieFormatPolicy.LOTTIE_DASH_GAP)
                    || tid < 0
                    || tid >= h.trackCount
                    || w[h.offTracks + tid * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS] < 1) {
                return false;
            }
        }
        return true;
    }

    private static boolean validateCompsParentsAndMattes(int[] w, LottiePlayback.Header h) {
        for (int ci = 0; ci < h.compCount; ci++) {
            final int cb = h.offComps + ci * NvLottieFormatPolicy.LOTTIE_COMP_WORDS;
            final int firstL = w[cb];
            final int cntL = w[cb + 1];
            if (firstL < 0 || cntL < 0 || (long) firstL + cntL > h.layerCount) return false;
            final int endL = firstL + cntL;
            for (int li = firstL; li < endL; li++) {
                int cur = li;
                int hops = 0;
                while (true) {
                    final int p = w[h.offLayers + cur * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS + 1];
                    if (p == NvLottieFormatPolicy.LOTTIE_NONE_INDEX) break;
                    if (p < firstL || p >= endL || p == cur || p == li) return false;
                    cur = p;
                    if (++hops > NvLottieFormatPolicy.LOTTIE_MAX_PARENT_DEPTH) return false;
                }
                int mCur = li;
                int mHops = 0;
                while (true) {
                    final int lb = h.offLayers + mCur * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
                    final int mMode = w[lb + 16];
                    final int mIdx = w[lb + 17];
                    if (mMode == NvLottieFormatPolicy.LOTTIE_MATTE_NONE) {
                        if (mIdx != NvLottieFormatPolicy.LOTTIE_NONE_INDEX) return false;
                        break;
                    }
                    final boolean validM = mMode == NvLottieFormatPolicy.LOTTIE_MATTE_ALPHA
                            || mMode == NvLottieFormatPolicy.LOTTIE_MATTE_ALPHA_INVERTED
                            || mMode == NvLottieFormatPolicy.LOTTIE_MATTE_LUMA
                            || mMode == NvLottieFormatPolicy.LOTTIE_MATTE_LUMA_INVERTED;
                    if (!validM || mIdx == NvLottieFormatPolicy.LOTTIE_NONE_INDEX) return false;
                    if (mIdx < firstL || mIdx >= endL || mIdx == mCur || mIdx == li) return false;
                    mCur = mIdx;
                    if (++mHops > NvLottieFormatPolicy.LOTTIE_MAX_MATTE_DEPTH) return false;
                }
            }
        }
        return true;
    }

    private static boolean validateLayers(int[] w, LottiePlayback.Header h) {
        for (int li = 0; li < h.layerCount; li++) {
            final int lb = h.offLayers + li * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
            final int kind = w[lb];
            final float ip = Float.intBitsToFloat(w[lb + 2]);
            final float op = Float.intBitsToFloat(w[lb + 3]);
            final float st = Float.intBitsToFloat(w[lb + 4]);
            final float sr = Float.intBitsToFloat(w[lb + 14]);
            if (!Float.isFinite(ip) || !Float.isFinite(op) || !Float.isFinite(st)
                    || !Float.isFinite(sr) || sr == 0f) {
                return false;
            }
            if (!validTrack(w, h, w[lb + 5], 2)
                    || !validTrack(w, h, w[lb + 6], 2)
                    || !validTrack(w, h, w[lb + 7], 2)
                    || !validTrack(w, h, w[lb + 8], 1)
                    || !validTrack(w, h, w[lb + 9], 1)) {
                return false;
            }
            if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_NULL) {
                // Transform-only null layer.
            } else if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_SOLID) {
                final float sw = Float.intBitsToFloat(w[lb + 12]);
                final float sh = Float.intBitsToFloat(w[lb + 13]);
                if (!Float.isFinite(sw) || !Float.isFinite(sh) || sw < 0f || sh < 0f) return false;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_SHAPE) {
                final int fS = w[lb + 10];
                final int cS = w[lb + 11];
                if (fS < 0 || cS < 0 || (long) fS + cS > h.shapeCount) return false;
                if (!validateShapeScope(w, h, fS, fS + cS, 0)) return false;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_PRECOMP) {
                final int cIdx = w[lb + 10];
                if (cIdx <= 0 || cIdx >= h.compCount) return false;
            } else {
                return false;
            }
        }
        return true;
    }

    private static boolean validateShapeScope(int[] w, LottiePlayback.Header h, int startSi, int endSi, int depth) {
        if (depth > NvLottieFormatPolicy.LOTTIE_MAX_GROUP_DEPTH) return false;
        int si = startSi;
        while (si < endSi) {
            final int sb = h.offShapes + si * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
            final int kind = w[sb];
            if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_START) {
                if (depth >= NvLottieFormatPolicy.LOTTIE_MAX_GROUP_DEPTH
                        || !validTrack(w, h, w[sb + 1], 2)
                        || !validTrack(w, h, w[sb + 2], 2)
                        || !validTrack(w, h, w[sb + 3], 2)
                        || !validTrack(w, h, w[sb + 4], 1)
                        || !validTrack(w, h, w[sb + 5], 1)) {
                    return false;
                }
                final int childCnt = w[sb + 8];
                if (childCnt < 0 || (long) si + 1L + childCnt >= endSi) return false;
                final int endIdx = si + 1 + childCnt;
                if (w[h.offShapes + endIdx * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS]
                        != NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_END) {
                    return false;
                }
                if (!validateShapeScope(w, h, si + 1, endIdx, depth + 1)) return false;
                si = endIdx + 1;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_END) {
                return false;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_PATH) {
                final int fKf = w[sb + 8];
                final int cKf = w[sb + 9];
                if (fKf < 0 || cKf < 0 || (long) fKf + cKf > h.pathKfCount) return false;
                si++;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_RECT) {
                if (!validTrack(w, h, w[sb + 1], 2)
                        || !validTrack(w, h, w[sb + 2], 2)
                        || !validTrack(w, h, w[sb + 3], 1)) {
                    return false;
                }
                si++;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_ELLIPSE) {
                if (!validTrack(w, h, w[sb + 1], 2) || !validTrack(w, h, w[sb + 2], 2)) return false;
                si++;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_POLYSTAR) {
                if (!validTrack(w, h, w[sb + 1], 2)
                        || !validTrack(w, h, w[sb + 2], 1)
                        || !validTrack(w, h, w[sb + 3], 1)
                        || !validTrack(w, h, w[sb + 4], 1)
                        || !validTrack(w, h, w[sb + 5], 1)
                        || !validTrack(w, h, w[sb + 6], 1)
                        || !validTrack(w, h, w[sb + 7], 1)) {
                    return false;
                }
                si++;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_FILL) {
                if (!validTrack(w, h, w[sb + 1], 3) || !validTrack(w, h, w[sb + 2], 1)) return false;
                si++;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_STROKE) {
                final int fDash = w[sb + 8];
                final int nDash = w[sb + 9];
                if (!validTrack(w, h, w[sb + 1], 3)
                        || !validTrack(w, h, w[sb + 2], 1)
                        || !validTrack(w, h, w[sb + 3], 1)
                        || !validTrack(w, h, w[sb + 4], 1)
                        || nDash < 0
                        || nDash > NvLottieFormatPolicy.LOTTIE_MAX_DASH_ITEMS
                        || (nDash > 0 && (fDash < 0 || (long) fDash + nDash > h.dashCount))) {
                    return false;
                }
                si++;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_TRIM) {
                if (!validTrack(w, h, w[sb + 1], 1)
                        || !validTrack(w, h, w[sb + 2], 1)
                        || !validTrack(w, h, w[sb + 3], 1)) {
                    return false;
                }
                si++;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GRADIENT_FILL) {
                final int gIdx = w[sb + 8];
                final int gType = w[sb + 9];
                final int rule = w[sb + 10];
                if (!validTrack(w, h, w[sb + 1], 2)
                        || !validTrack(w, h, w[sb + 2], 2)
                        || !validTrack(w, h, w[sb + 3], 1)
                        || !validTrack(w, h, w[sb + 4], 1)
                        || !validTrack(w, h, w[sb + 5], 1)
                        || gIdx < 0
                        || gIdx >= h.gradientCount
                        || (gType != NvLottieFormatPolicy.LOTTIE_GRADIENT_LINEAR
                                && gType != NvLottieFormatPolicy.LOTTIE_GRADIENT_RADIAL)
                        || (rule != 1 && rule != 2)) {
                    return false;
                }
                si++;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GRADIENT_STROKE) {
                final int gIdx = w[sb + 8];
                final int fDash = w[sb + 9];
                final int nDash = (w[sb + 11] >>> 8) & 0xFF;
                if (!validTrack(w, h, w[sb + 1], 2)
                        || !validTrack(w, h, w[sb + 2], 2)
                        || !validTrack(w, h, w[sb + 3], 1)
                        || !validTrack(w, h, w[sb + 4], 1)
                        || !validTrack(w, h, w[sb + 5], 1)
                        || !validTrack(w, h, w[sb + 6], 1)
                        || !validTrack(w, h, w[sb + 7], 1)
                        || gIdx < 0
                        || gIdx >= h.gradientCount
                        || nDash > NvLottieFormatPolicy.LOTTIE_MAX_DASH_ITEMS
                        || (nDash > 0 && (fDash < 0 || (long) fDash + nDash > h.dashCount))) {
                    return false;
                }
                si++;
            } else {
                return false;
            }
        }
        return true;
    }

    private static boolean validateCompDag(int[] w, LottiePlayback.Header h, int comp, int depth, int[] stack) {
        if (depth > NvLottieFormatPolicy.LOTTIE_MAX_PRECOMP_DEPTH) return false;
        for (int d = 0; d < depth; d++) {
            if (stack[d] == comp) return false;
        }
        stack[depth] = comp;
        final int cb = h.offComps + comp * NvLottieFormatPolicy.LOTTIE_COMP_WORDS;
        final int firstL = w[cb];
        final int cntL = w[cb + 1];
        for (int i = 0; i < cntL; i++) {
            final int lb = h.offLayers + (firstL + i) * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
            if (w[lb] == NvLottieFormatPolicy.LOTTIE_LAYER_PRECOMP) {
                if (!validateCompDag(w, h, w[lb + 10], depth + 1, stack)) return false;
            }
        }
        return true;
    }
}
