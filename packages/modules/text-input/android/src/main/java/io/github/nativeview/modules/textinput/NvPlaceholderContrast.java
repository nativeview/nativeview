package io.github.nativeview.modules.textinput;

import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;

/**
 * WCAG 2.1 AA (>= 4.5:1) muted placeholder color solver for Android {@code EditText}s when no
 * explicit {@code TextInput.PLACEHOLDER_COLOR} is authored. Resolves effective background across
 * {@code Visual.BACKGROUND} and {@code Visual.BACKGROUND_FILL} ancestors and steers low-contrast
 * foregrounds toward dark/light neutral to guarantee readability.
 */
final class NvPlaceholderContrast {
    private NvPlaceholderContrast() {}

    static int resolve(
            SceneReader scene, SceneSemantics.Tables tables, FrameHost host, int nodeIndex, int textArgb) {
        final int bgArgb = resolveEffectiveBackgroundArgb(scene, tables, host, nodeIndex, textArgb);
        final int fgA = textArgb >>> 24;
        if (fgA == 0) return textArgb;
        final double fgR = ((textArgb >>> 16) & 0xFF) / 255.0;
        final double fgG = ((textArgb >>> 8) & 0xFF) / 255.0;
        final double fgB = (textArgb & 0xFF) / 255.0;
        final double bgR = ((bgArgb >>> 16) & 0xFF) / 255.0;
        final double bgG = ((bgArgb >>> 8) & 0xFF) / 255.0;
        final double bgB = (bgArgb & 0xFF) / 255.0;
        final double bgLum = relativeLuminance(bgR, bgG, bgB);
        final double fgEffA = fgA / 255.0;

        // If full foreground itself falls below 4.5:1 against effective background, steer toward
        // whichever neutral (#000000 vs #FFFFFF) delivers higher WCAG contrast (guaranteed >= 4.58:1).
        if (contrastOverBg(fgR, fgG, fgB, fgEffA, bgR, bgG, bgB, bgLum) < 4.5) {
            final double target = (bgLum + 0.05) / 0.05 >= 1.05 / (bgLum + 0.05) ? 0.0 : 1.0;
            final double effR = fgR * fgEffA + bgR * (1.0 - fgEffA);
            final double effG = fgG * fgEffA + bgG * (1.0 - fgEffA);
            final double effB = fgB * fgEffA + bgB * (1.0 - fgEffA);
            double lo = 0.0, hi = 1.0;
            for (int iter = 0; iter < 12; iter++) {
                final double mid = 0.5 * (lo + hi);
                final double r = effR + (target - effR) * mid;
                final double g = effG + (target - effG) * mid;
                final double b = effB + (target - effB) * mid;
                if (contrast(relativeLuminance(r, g, b), bgLum) >= 4.5) hi = mid;
                else lo = mid;
            }
            final int outR = clampByte(effR + (target - effR) * hi, target == 0.0);
            final int outG = clampByte(effG + (target - effG) * hi, target == 0.0);
            final int outB = clampByte(effB + (target - effB) * hi, target == 0.0);
            return 0xFF000000 | (outR << 16) | (outG << 8) | outB;
        }

        final double minScale = 0.60;
        if (contrastOverBg(fgR, fgG, fgB, fgEffA * minScale, bgR, bgG, bgB, bgLum) >= 4.5) {
            final int a = Math.min(fgA, (int) Math.ceil(fgA * minScale));
            return (a << 24) | (textArgb & 0x00FFFFFF);
        }
        double lo = minScale, hi = 1.0;
        for (int iter = 0; iter < 10; iter++) {
            final double mid = 0.5 * (lo + hi);
            if (contrastOverBg(fgR, fgG, fgB, fgEffA * mid, bgR, bgG, bgB, bgLum) >= 4.5) hi = mid;
            else lo = mid;
        }
        final int a = Math.min(fgA, (int) Math.ceil(fgA * hi));
        return (a << 24) | (textArgb & 0x00FFFFFF);
    }

    private static int resolveEffectiveBackgroundArgb(
            SceneReader scene, SceneSemantics.Tables tables, FrameHost host, int nodeIndex, int textArgb) {
        final int scheme = scene.facts().colorScheme();
        final int fallback = scheme == NvRuntimeAbi.COLOR_SCHEME_DARK ? 0xFF0B0D12
                : scheme == NvRuntimeAbi.COLOR_SCHEME_LIGHT ? 0xFFFFFFFF
                : (relativeLuminance(((textArgb >>> 16) & 0xFF) / 255.0,
                        ((textArgb >>> 8) & 0xFF) / 255.0, (textArgb & 0xFF) / 255.0) > 0.45
                        ? 0xFF0B0D12 : 0xFFFFFFFF);
        if (tables.visual == null) return fallback;
        double outR = 0.0, outG = 0.0, outB = 0.0, remain = 1.0;
        int cur = nodeIndex;
        final int maxDepth = Math.min(64, Math.max(16, scene.nodeCapacity()));
        for (int depth = 0; depth < maxDepth && cur > 0 && remain > 1e-3; depth++) {
            final int vr = scene.rowOf(tables.visual, cur);
            if (vr >= 0) {
                final int argb = nodeBackgroundArgb(tables, host, vr);
                final int a = argb >>> 24;
                if (a > 0) {
                    final double af = a / 255.0;
                    outR += remain * af * (((argb >>> 16) & 0xFF) / 255.0);
                    outG += remain * af * (((argb >>> 8) & 0xFF) / 255.0);
                    outB += remain * af * ((argb & 0xFF) / 255.0);
                    remain *= (1.0 - af);
                }
            }
            final int next = SceneSemantics.boxParentIndex(scene, cur);
            if (next == cur) break; else cur = next;
        }
        if (remain > 1e-3) {
            outR += remain * (((fallback >>> 16) & 0xFF) / 255.0);
            outG += remain * (((fallback >>> 8) & 0xFF) / 255.0);
            outB += remain * ((fallback & 0xFF) / 255.0);
        }
        final int r = Math.max(0, Math.min(255, (int) Math.round(outR * 255.0))), g = Math.max(0, Math.min(255, (int) Math.round(outG * 255.0))), b = Math.max(0, Math.min(255, (int) Math.round(outB * 255.0)));
        return 0xFF000000 | (r << 16) | (g << 8) | b;
    }

    private static int nodeBackgroundArgb(SceneSemantics.Tables tables, FrameHost host, int vr) {
        if (host != null) {
            final int fillResId = tables.visual.u32(vr, NvTables.Visual.BACKGROUND_FILL);
            if (fillResId != 0) {
                final ByteBuffer bytes = host.resource(fillResId);
                if (bytes != null && BackgroundFill.KIND.equals(host.resourceKind())) {
                    final BackgroundFill fill = BackgroundFill.decode(bytes);
                    if (fill != null && (fill.tag == BackgroundFill.TAG_SOLID || fill.tag == BackgroundFill.TAG_WIDE_SOLID)) {
                        final int argb = fill.toSrgbArgb();
                        if ((argb >>> 24) > 0) return argb;
                    }
                }
            }
        }
        final int raw = tables.visual.color(vr, NvTables.Visual.BACKGROUND);
        return raw != 0 ? Rgba.toArgb(raw) : 0;
    }

    private static int clampByte(double unit, boolean roundDown) {
        final double scaled = unit * 255.0;
        final int v = (int) (roundDown ? Math.floor(scaled) : Math.ceil(scaled));
        return Math.max(0, Math.min(255, v));
    }

    private static double contrastOverBg(
            double fgR, double fgG, double fgB, double alpha,
            double bgR, double bgG, double bgB, double bgLum) {
        final double inv = 1.0 - alpha;
        final double lum = relativeLuminance(fgR * alpha + bgR * inv, fgG * alpha + bgG * inv, fgB * alpha + bgB * inv);
        return contrast(lum, bgLum);
    }

    private static double contrast(double l1, double l2) {
        return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    }

    private static double relativeLuminance(double r, double g, double b) {
        return 0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b);
    }

    private static double linearize(double c) {
        return c <= 0.04045 ? (c / 12.92) : Math.pow((c + 0.055) / 1.055, 2.4);
    }
}
