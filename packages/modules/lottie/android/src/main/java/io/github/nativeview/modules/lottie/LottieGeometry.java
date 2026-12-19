package io.github.nativeview.modules.lottie;

import java.util.Arrays;

import io.github.nativeview.modules.lottie.generated.NvLottieTables;

/** Zero-boxing 2D affine math, path command buffers, geometry builders, and de Casteljau trim paths. */
public final class LottieGeometry {
    public static final byte CMD_MOVE = 0;
    public static final byte CMD_LINE = 1;
    public static final byte CMD_CUBIC = 2;
    public static final byte CMD_CLOSE = 3;
    private static final float KAPPA = 0.5522848f;

    /** Growable primitive buffer storing path commands without per-element heap allocation. */
    public static final class PathBuf {
        public byte[] kinds = new byte[256];
        public float[] coords = new float[256 * 6];
        public int count = 0;

        public void clear() { count = 0; }

        public void truncate(int newCount) { count = newCount; }

        private void ensure(int need) {
            if (need <= kinds.length) return;
            int cap = kinds.length;
            while (cap < need) cap *= 2;
            kinds = Arrays.copyOf(kinds, cap);
            coords = Arrays.copyOf(coords, cap * 6);
        }

        public void moveTo(float x, float y) {
            ensure(count + 1);
            final int i = count++;
            kinds[i] = CMD_MOVE;
            final int o = i * 6;
            coords[o] = x;
            coords[o + 1] = y;
        }

        public void lineTo(float x, float y) {
            ensure(count + 1);
            final int i = count++;
            kinds[i] = CMD_LINE;
            final int o = i * 6;
            coords[o] = x;
            coords[o + 1] = y;
        }

        public void cubicTo(float x1, float y1, float x2, float y2, float x3, float y3) {
            ensure(count + 1);
            final int i = count++;
            kinds[i] = CMD_CUBIC;
            final int o = i * 6;
            coords[o] = x1; coords[o + 1] = y1;
            coords[o + 2] = x2; coords[o + 3] = y2;
            coords[o + 4] = x3; coords[o + 5] = y3;
        }

        public void close() {
            ensure(count + 1);
            kinds[count++] = CMD_CLOSE;
        }

        public void appendSlice(PathBuf src, int start, int end) {
            final int n = end - start;
            if (n <= 0) return;
            ensure(count + n);
            System.arraycopy(src.kinds, start, kinds, count, n);
            System.arraycopy(src.coords, start * 6, coords, count * 6, n * 6);
            count += n;
        }
    }

    public static void computeFit(float cw, float ch, float dw, float dh, int fit, float[] out6) {
        if (!Float.isFinite(cw) || !Float.isFinite(ch) || !Float.isFinite(dw) || !Float.isFinite(dh)
                || cw <= 0f || ch <= 0f || dw <= 0f || dh <= 0f) {
            out6[0] = 1f; out6[1] = 0f; out6[2] = 0f; out6[3] = 1f; out6[4] = 0f; out6[5] = 0f;
            return;
        }
        final float rx = dw / cw;
        final float ry = dh / ch;
        if (fit == NvLottieTables.Values.LottieFit.FILL) {
            out6[0] = rx; out6[1] = 0f; out6[2] = 0f; out6[3] = ry; out6[4] = 0f; out6[5] = 0f;
            return;
        }
        final float s = (fit == NvLottieTables.Values.LottieFit.COVER) ? Math.max(rx, ry) : Math.min(rx, ry);
        out6[0] = s; out6[1] = 0f; out6[2] = 0f; out6[3] = s;
        out6[4] = (dw - cw * s) * 0.5f;
        out6[5] = (dh - ch * s) * 0.5f;
    }

    public static void buildLottieMatrix(
            float ax, float ay, float px, float py, float sxPct, float syPct, float rotDeg, float[] out6) {
        final float sx = sxPct * 0.01f;
        final float sy = syPct * 0.01f;
        final double rad = Math.toRadians(rotDeg);
        final float s = (float) Math.sin(rad);
        final float c = (float) Math.cos(rad);
        final float ma = c * sx;
        final float mb = s * sx;
        final float mc = -s * sy;
        final float md = c * sy;
        out6[0] = ma; out6[1] = mb; out6[2] = mc; out6[3] = md;
        out6[4] = px - (ma * ax + mc * ay);
        out6[5] = py - (mb * ax + md * ay);
    }

    public static void mulMatrix(float[] a, float[] b, float[] out6) {
        final float r0 = a[0] * b[0] + a[2] * b[1];
        final float r1 = a[1] * b[0] + a[3] * b[1];
        final float r2 = a[0] * b[2] + a[2] * b[3];
        final float r3 = a[1] * b[2] + a[3] * b[3];
        final float r4 = a[0] * b[4] + a[2] * b[5] + a[4];
        final float r5 = a[1] * b[4] + a[3] * b[5] + a[5];
        out6[0] = r0; out6[1] = r1; out6[2] = r2; out6[3] = r3; out6[4] = r4; out6[5] = r5;
    }

    public static float approxScale(float[] m) {
        final float sx = (float) Math.hypot(m[0], m[1]);
        final float sy = (float) Math.hypot(m[2], m[3]);
        return 0.5f * (sx + sy);
    }

    public static float solveEasing(float u, float ox, float oy, float ix, float iy) {
        if (u <= 0f) return 0f;
        if (u >= 1f) return 1f;
        if (Math.abs(ox - oy) < 1e-5f && Math.abs(ix - iy) < 1e-5f) return u;
        final float x1 = LottiePlayback.clamp(ox, 0f, 1f);
        final float x2 = LottiePlayback.clamp(ix, 0f, 1f);
        final float ax = 3f * x1 - 3f * x2 + 1f;
        final float bx = 3f * x2 - 6f * x1;
        final float cx = 3f * x1;
        float t = u, lo = 0f, hi = 1f;
        for (int it = 0; it < 8; it++) {
            final float x = ((ax * t + bx) * t + cx) * t - u;
            if (Math.abs(x) < 1e-5f) break;
            if (x < 0f) lo = t; else hi = t;
            final float dx = (3f * ax * t + 2f * bx) * t + cx;
            if (Math.abs(dx) > 1e-5f) {
                final float next = t - x / dx;
                if (next > lo && next < hi) { t = next; continue; }
            }
            t = 0.5f * (lo + hi);
        }
        final float ay = 3f * oy - 3f * iy + 1f;
        final float by = 3f * iy - 6f * oy;
        final float cy = 3f * oy;
        return ((ay * t + by) * t + cy) * t;
    }

    private static void moveT(PathBuf out, float[] xf, float x, float y) {
        out.moveTo(xf[0] * x + xf[2] * y + xf[4], xf[1] * x + xf[3] * y + xf[5]);
    }

    private static void lineT(PathBuf out, float[] xf, float x, float y) {
        out.lineTo(xf[0] * x + xf[2] * y + xf[4], xf[1] * x + xf[3] * y + xf[5]);
    }

    private static void cubicT(PathBuf out, float[] xf, float x1, float y1, float x2, float y2, float x3, float y3) {
        out.cubicTo(
                xf[0] * x1 + xf[2] * y1 + xf[4], xf[1] * x1 + xf[3] * y1 + xf[5],
                xf[0] * x2 + xf[2] * y2 + xf[4], xf[1] * x2 + xf[3] * y2 + xf[5],
                xf[0] * x3 + xf[2] * y3 + xf[4], xf[1] * x3 + xf[3] * y3 + xf[5]);
    }

    public static void emitRect(float cx, float cy, float w, float h, float radius, boolean ccw, float[] xf, PathBuf out) {
        final float hw = Math.abs(w) * 0.5f;
        final float hh = Math.abs(h) * 0.5f;
        if (hw <= 1e-5f || hh <= 1e-5f) return;
        final float r = Math.min(Math.max(radius, 0f), Math.min(hw, hh));
        final float l = cx - hw, ri = cx + hw, t = cy - hh, b = cy + hh;
        if (r <= 1e-4f) {
            if (ccw) { moveT(out, xf, ri, t); lineT(out, xf, l, t); lineT(out, xf, l, b); lineT(out, xf, ri, b); }
            else { moveT(out, xf, ri, t); lineT(out, xf, ri, b); lineT(out, xf, l, b); lineT(out, xf, l, t); }
            out.close();
            return;
        }
        final float k = r * (1f - KAPPA);
        if (ccw) {
            moveT(out, xf, ri - r, t); lineT(out, xf, l + r, t);
            cubicT(out, xf, l + k, t, l, t + k, l, t + r); lineT(out, xf, l, b - r);
            cubicT(out, xf, l, b - k, l + k, b, l + r, b); lineT(out, xf, ri - r, b);
            cubicT(out, xf, ri - k, b, ri, b - k, ri, b - r); lineT(out, xf, ri, t + r);
            cubicT(out, xf, ri, t + k, ri - k, t, ri - r, t);
        } else {
            moveT(out, xf, ri, t + r); lineT(out, xf, ri, b - r);
            cubicT(out, xf, ri, b - k, ri - k, b, ri - r, b); lineT(out, xf, l + r, b);
            cubicT(out, xf, l + k, b, l, b - k, l, b - r); lineT(out, xf, l, t + r);
            cubicT(out, xf, l, t + k, l + k, t, l + r, t); lineT(out, xf, ri - r, t);
            cubicT(out, xf, ri - k, t, ri, t + k, ri, t + r);
        }
        out.close();
    }

    public static void emitEllipse(float cx, float cy, float w, float h, boolean ccw, float[] xf, PathBuf out) {
        final float rx = Math.abs(w) * 0.5f, ry = Math.abs(h) * 0.5f;
        if (rx <= 1e-5f || ry <= 1e-5f) return;
        final float kx = rx * KAPPA, ky = ry * KAPPA;
        moveT(out, xf, cx, cy - ry);
        if (ccw) {
            cubicT(out, xf, cx - kx, cy - ry, cx - rx, cy - ky, cx - rx, cy);
            cubicT(out, xf, cx - rx, cy + ky, cx - kx, cy + ry, cx, cy + ry);
            cubicT(out, xf, cx + kx, cy + ry, cx + rx, cy + ky, cx + rx, cy);
            cubicT(out, xf, cx + rx, cy - ky, cx + kx, cy - ry, cx, cy - ry);
        } else {
            cubicT(out, xf, cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy);
            cubicT(out, xf, cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry);
            cubicT(out, xf, cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy);
            cubicT(out, xf, cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry);
        }
        out.close();
    }

    public static void emitPolystar(
            boolean isStar, float cx, float cy, float points, float rotDeg,
            float ir, float orad, float isPct, float osPct, float[] xf, PathBuf out) {
        final int n = Math.max(3, Math.min(128, (int) Math.floor(points)));
        final int total = isStar ? n * 2 : n;
        final double step = (Math.PI * 2.0) / total;
        final double base = Math.toRadians(rotDeg - 90.0);
        final float inner = Math.max(ir, 0f), outer = Math.max(orad, 0f);
        if (outer <= 1e-5f && inner <= 1e-5f) return;
        final boolean hasR = Math.abs(isPct) > 1e-3f || Math.abs(osPct) > 1e-3f;

        double a0 = base;
        float r0 = outer;
        float px = cx + (float) Math.cos(a0) * r0;
        float py = cy + (float) Math.sin(a0) * r0;
        double pa = a0;
        float prd = (osPct * 0.01f) * r0 * 0.47829f;
        moveT(out, xf, px, py);

        for (int i = 1; i <= total; i++) {
            final int idx = i % total;
            final double na = base + idx * step;
            final boolean isOut = !isStar || ((idx & 1) == 0);
            final float rad = isOut ? outer : inner;
            final float nrd = ((isOut ? osPct : isPct) * 0.01f) * rad * 0.47829f;
            final float nx = cx + (float) Math.cos(na) * rad;
            final float ny = cy + (float) Math.sin(na) * rad;
            if (hasR && (Math.abs(prd) > 1e-4f || Math.abs(nrd) > 1e-4f)) {
                cubicT(out, xf,
                        px - (float) Math.sin(pa) * prd, py + (float) Math.cos(pa) * prd,
                        nx + (float) Math.sin(na) * nrd, ny - (float) Math.cos(na) * nrd,
                        nx, ny);
            } else {
                lineT(out, xf, nx, ny);
            }
            px = nx; py = ny; pa = na; prd = nrd;
        }
        out.close();
    }

    /** Reusable trim scratch (zero allocations once warmed up). */
    public static final class TrimScratch {
        private float[] segs = new float[256 * 9]; // p0..p3 (8) + len (1)
        private int[] segSub = new int[256];
        private int segCount = 0;
        private int[] subStart = new int[32];
        private int[] subEnd = new int[32];
        private float[] subLen = new float[32];
        private int subCount = 0;
        private final float[] tmpL = new float[8];
        private final float[] tmpR = new float[8];
        private final float[] tmpM = new float[8];
        private final float[] tmpD = new float[8];

        private void pushSeg(float p0x, float p0y, float p1x, float p1y, float p2x, float p2y, float p3x, float p3y, float len, int sub) {
            if (segCount >= segSub.length) {
                final int cap = segSub.length * 2;
                segs = Arrays.copyOf(segs, cap * 9);
                segSub = Arrays.copyOf(segSub, cap);
            }
            final int o = segCount * 9;
            segs[o] = p0x; segs[o + 1] = p0y; segs[o + 2] = p1x; segs[o + 3] = p1y;
            segs[o + 4] = p2x; segs[o + 5] = p2y; segs[o + 6] = p3x; segs[o + 7] = p3y;
            segs[o + 8] = len;
            segSub[segCount++] = sub;
        }

        private void pushSub(int s, int e, float len) {
            if (subCount >= subStart.length) {
                final int cap = subStart.length * 2;
                subStart = Arrays.copyOf(subStart, cap);
                subEnd = Arrays.copyOf(subEnd, cap);
                subLen = Arrays.copyOf(subLen, cap);
            }
            subStart[subCount] = s;
            subEnd[subCount] = e;
            subLen[subCount++] = len;
        }

        private static float cubicLen(float p0x, float p0y, float p1x, float p1y, float p2x, float p2y, float p3x, float p3y) {
            float px = p0x, py = p0y, sum = 0f;
            for (int i = 1; i <= 8; i++) {
                final float t = i * 0.125f, mt = 1f - t, mt2 = mt * mt, t2 = t * t;
                final float a = mt2 * mt, b = 3f * mt2 * t, c = 3f * mt * t2, d = t2 * t;
                final float cx = a * p0x + b * p1x + c * p2x + d * p3x;
                final float cy = a * p0y + b * p1y + c * p2y + d * p3y;
                sum += (float) Math.hypot(cx - px, cy - py);
                px = cx; py = cy;
            }
            return sum;
        }

        private static void splitCubic(float p0x, float p0y, float p1x, float p1y, float p2x, float p2y, float p3x, float p3y, float t, float[] l, float[] r) {
            final float q0x = p0x + (p1x - p0x) * t, q0y = p0y + (p1y - p0y) * t;
            final float q1x = p1x + (p2x - p1x) * t, q1y = p1y + (p2y - p1y) * t;
            final float q2x = p2x + (p3x - p2x) * t, q2y = p2y + (p3y - p2y) * t;
            final float r0x = q0x + (q1x - q0x) * t, r0y = q0y + (q1y - q0y) * t;
            final float r1x = q1x + (q2x - q1x) * t, r1y = q1y + (q2y - q1y) * t;
            final float sx = r0x + (r1x - r0x) * t, sy = r0y + (r1y - r0y) * t;
            l[0] = p0x; l[1] = p0y; l[2] = q0x; l[3] = q0y; l[4] = r0x; l[5] = r0y; l[6] = sx; l[7] = sy;
            r[0] = sx; r[1] = sy; r[2] = r1x; r[3] = r1y; r[4] = q2x; r[5] = q2y; r[6] = p3x; r[7] = p3y;
        }

        private void emitRange(int s0, int s1, float rStart, float rEnd, PathBuf out) {
            if (rEnd - rStart <= 1e-5f) return;
            float acc = 0f;
            boolean open = false;
            int lastSub = -1;
            for (int i = s0; i < s1; i++) {
                final int o = i * 9;
                final float len = segs[o + 8];
                final float ss = acc, se = acc + len;
                acc = se;
                if (len <= 1e-6f || se <= rStart || ss >= rEnd) {
                    if (ss >= rEnd) break;
                    open = false;
                    continue;
                }
                final float t0 = LottiePlayback.clamp((rStart - ss) / len, 0f, 1f);
                final float t1 = LottiePlayback.clamp((rEnd - ss) / len, 0f, 1f);
                splitCubic(segs[o], segs[o + 1], segs[o + 2], segs[o + 3], segs[o + 4], segs[o + 5], segs[o + 6], segs[o + 7], t0, tmpL, tmpR);
                final float lt1 = Math.abs(1f - t0) > 1e-6f ? LottiePlayback.clamp((t1 - t0) / (1f - t0), 0f, 1f) : 1f;
                splitCubic(tmpR[0], tmpR[1], tmpR[2], tmpR[3], tmpR[4], tmpR[5], tmpR[6], tmpR[7], lt1, tmpM, tmpD);
                if (!open || lastSub != segSub[i]) {
                    out.moveTo(tmpM[0], tmpM[1]);
                    open = true;
                    lastSub = segSub[i];
                }
                out.cubicTo(tmpM[2], tmpM[3], tmpM[4], tmpM[5], tmpM[6], tmpM[7]);
            }
        }

        public void apply(PathBuf in, int inStart, int inEnd, float startPct, float endPct, float offsetDeg, boolean individual, PathBuf out) {
            out.clear();
            final float sRaw = LottiePlayback.clamp(startPct, 0f, 100f) * 0.01f;
            final float eRaw = LottiePlayback.clamp(endPct, 0f, 100f) * 0.01f;
            final float lo = Math.min(sRaw, eRaw), hi = Math.max(sRaw, eRaw);
            if (hi - lo <= 1e-5f) return;
            if (hi - lo >= 1f - 1e-5f) { out.appendSlice(in, inStart, inEnd); return; }

            final float off = LottiePlayback.posMod(offsetDeg / 360f, 1f);
            final float a = LottiePlayback.posMod(lo + off, 1f);
            final float b = LottiePlayback.posMod(hi + off, 1f);

            segCount = 0; subCount = 0;
            float cx = 0f, cy = 0f, sx = 0f, sy = 0f, curSubLen = 0f;
            boolean hasPen = false;
            int curSubIdx = 0, curSubStart = 0;

            for (int i = inStart; i < inEnd; i++) {
                final byte k = in.kinds[i];
                final int o = i * 6;
                if (k == CMD_MOVE) {
                    if (segCount > curSubStart) { pushSub(curSubStart, segCount, curSubLen); curSubStart = segCount; curSubLen = 0f; curSubIdx++; }
                    cx = sx = in.coords[o]; cy = sy = in.coords[o + 1]; hasPen = true;
                } else if (k == CMD_LINE) {
                    final float nx = in.coords[o], ny = in.coords[o + 1];
                    if (!hasPen) { cx = sx = nx; cy = sy = ny; hasPen = true; continue; }
                    final float dx = nx - cx, dy = ny - cy, len = (float) Math.hypot(dx, dy);
                    if (len > 1e-6f) { pushSeg(cx, cy, cx + dx / 3f, cy + dy / 3f, cx + dx * (2f / 3f), cy + dy * (2f / 3f), nx, ny, len, curSubIdx); curSubLen += len; }
                    cx = nx; cy = ny;
                } else if (k == CMD_CUBIC) {
                    final float x1 = in.coords[o], y1 = in.coords[o + 1], x2 = in.coords[o + 2], y2 = in.coords[o + 3], x3 = in.coords[o + 4], y3 = in.coords[o + 5];
                    if (!hasPen) { cx = sx = x3; cy = sy = y3; hasPen = true; continue; }
                    final float len = cubicLen(cx, cy, x1, y1, x2, y2, x3, y3);
                    if (len > 1e-6f) { pushSeg(cx, cy, x1, y1, x2, y2, x3, y3, len, curSubIdx); curSubLen += len; }
                    cx = x3; cy = y3;
                } else if (k == CMD_CLOSE) {
                    if (hasPen) {
                        final float dx = sx - cx, dy = sy - cy, len = (float) Math.hypot(dx, dy);
                        if (len > 1e-6f) { pushSeg(cx, cy, cx + dx / 3f, cy + dy / 3f, cx + dx * (2f / 3f), cy + dy * (2f / 3f), sx, sy, len, curSubIdx); curSubLen += len; }
                        cx = sx; cy = sy;
                    }
                    if (segCount > curSubStart) { pushSub(curSubStart, segCount, curSubLen); curSubStart = segCount; curSubLen = 0f; curSubIdx++; }
                    hasPen = false;
                }
            }
            if (segCount > curSubStart) pushSub(curSubStart, segCount, curSubLen);
            if (segCount == 0) return;

            if (!individual) {
                for (int i = 0; i < subCount; i++) {
                    final float tl = subLen[i];
                    if (tl <= 1e-6f) continue;
                    if (a < b) emitRange(subStart[i], subEnd[i], a * tl, b * tl, out);
                    else { emitRange(subStart[i], subEnd[i], a * tl, tl, out); emitRange(subStart[i], subEnd[i], 0f, b * tl, out); }
                }
            } else {
                float tl = 0f;
                for (int i = 0; i < subCount; i++) tl += subLen[i];
                if (tl <= 1e-6f) return;
                if (a < b) emitRange(0, segCount, a * tl, b * tl, out);
                else { emitRange(0, segCount, a * tl, tl, out); emitRange(0, segCount, 0f, b * tl, out); }
            }
        }
    }
}
