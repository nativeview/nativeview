package io.github.nativeview.modules.widgets;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Build;
import android.text.SpannableString;
import android.text.Spanned;
import android.text.style.StrikethroughSpan;
import android.text.style.StyleSpan;
import android.text.style.UnderlineSpan;
import android.util.LruCache;
import android.util.TypedValue;
import android.widget.RemoteViews;
import io.github.nativeview.host.Length;
import io.github.nativeview.modules.image.ImageSource;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.widgets.generated.NvWidgetsTables;
import io.github.nativeview.host.generated.NvTables;
import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;

/**
 * Package-private primitive lowering helpers for {@link WidgetRemoteViewsLowerer}:
 * {@code TextView} spans, bounded {@code ImageView} decoding with {@link LruCache} deduplication,
 * {@code PendingIntent} builders, and static {@code @RemoteView} template selection.
 */
final class WidgetPrimitiveLowering {
    static final int MAX_IMAGE_DIM_PX = 256;
    static final String REDACTED_PLACEHOLDER = "\u2022\u2022\u2022\u2022";
    private static final int IMAGE_CACHE_MAX_KIB = 2 * 1024;

    private static final LruCache<String, Bitmap> FILE_IMAGE_CACHE =
            new LruCache<String, Bitmap>(IMAGE_CACHE_MAX_KIB) {
                @Override
                protected int sizeOf(String key, Bitmap value) {
                    return Math.max(1, value.getByteCount() / 1024);
                }
            };

    private WidgetPrimitiveLowering() {}

    static void clearImageCache() {
        FILE_IMAGE_CACHE.evictAll();
    }

    static PendingIntent buildActionPendingIntent(
            Context context,
            SceneReader reader,
            TableReader actionTable,
            WidgetTypes.WidgetResourceLookup resources,
            int appWidgetId,
            int family,
            int nodeIndex,
            boolean isCompoundButton,
            Boolean toggleTargetValue) {
        final int aRow = reader.rowOf(actionTable, nodeIndex);
        if (aRow < 0) return null;
        final long actionId = actionTable.u64(aRow, NvWidgetsTables.WidgetAction.ACTION_ID);
        final long schemaHash = actionTable.u64(aRow, NvWidgetsTables.WidgetAction.ACTION_SCHEMA_HASH);
        final int actionFlags = actionTable.u32(aRow, NvWidgetsTables.WidgetAction.ACTION_FLAGS);
        final int codec = actionTable.u32(aRow, NvWidgetsTables.WidgetAction.CODEC);
        final String route = reader.text(actionTable, aRow, NvWidgetsTables.WidgetAction.ROUTE);
        final int payloadResId = actionTable.u32(aRow, NvWidgetsTables.WidgetAction.PAYLOAD);
        byte[] payloadBytes = new byte[0];
        if (payloadResId != 0) {
            final byte[] raw = resources.fetch(payloadResId);
            final byte[] decoded = WidgetWireCodec.decodeCanonicalActionPayload(raw);
            if (decoded != null) {
                payloadBytes = decoded;
            }
        }
        final Intent intent = new Intent(context, NvWidgetActionReceiver.class);
        intent.setAction(NvWidgetActionReceiver.ACTION_WIDGET_DISPATCH);
        intent.setData(Uri.parse(WidgetWireCodec.actionDataUri(appWidgetId, family, actionId, nodeIndex)));
        intent.putExtra(NvWidgetActionReceiver.EXTRA_WIDGET_ID, appWidgetId);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_ACTION_ID, actionId);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_SCHEMA_HASH, schemaHash);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_ACTION_FLAGS, actionFlags);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_ACTION_CODEC, codec);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_ROUTE, route);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_PAYLOAD, payloadBytes);
        if (toggleTargetValue != null) {
            intent.putExtra(NvWidgetActionReceiver.EXTRA_TARGET_VALUE, toggleTargetValue.booleanValue());
        }
        final int reqCode = WidgetWireCodec.requestCodeFor(appWidgetId, family, nodeIndex, actionId);
        final int flags = PendingIntent.FLAG_UPDATE_CURRENT
                | ((isCompoundButton && Build.VERSION.SDK_INT >= 31)
                        ? PendingIntent.FLAG_MUTABLE
                        : PendingIntent.FLAG_IMMUTABLE);
        return PendingIntent.getBroadcast(context, reqCode, intent, flags);
    }

    static PendingIntent buildLinkPendingIntent(
            Context context, int appWidgetId, int family, int nodeIndex, String href) {
        if (href == null || href.isEmpty()) return null;
        final Intent viewIntent = new Intent(Intent.ACTION_VIEW, Uri.parse(href));
        viewIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        final int reqCode = WidgetWireCodec.requestCodeFor(appWidgetId, family, nodeIndex, href.hashCode());
        return PendingIntent.getActivity(
                context, reqCode, viewIntent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    /** Inherited typography state propagated from ancestor containers (e.g. {@code Button} label slot) to descendant {@code Text} nodes. */
    static final class InheritedTypo {
        static final InheritedTypo NONE = new InheritedTypo(
                WidgetAdaptiveColors.ResolvedColor.NONE, 0f, 0, 0, 0, 0);

        final WidgetAdaptiveColors.ResolvedColor color;
        final float fontSize;
        final int fontWeight;
        final int fontStyle;
        final int textDecoration;
        final int textAlign;

        InheritedTypo(
                WidgetAdaptiveColors.ResolvedColor color,
                float fontSize,
                int fontWeight,
                int fontStyle,
                int textDecoration,
                int textAlign) {
            this.color = color;
            this.fontSize = fontSize;
            this.fontWeight = fontWeight;
            this.fontStyle = fontStyle;
            this.textDecoration = textDecoration;
            this.textAlign = textAlign;
        }

        InheritedTypo merge(
                Context context,
                SceneReader reader,
                TableReader typoTable,
                TableReader adaptiveTable,
                int node) {
            final WidgetAdaptiveColors.ResolvedColor ownFg =
                    WidgetAdaptiveColors.resolveForeground(context, reader, typoTable, adaptiveTable, node);
            final WidgetAdaptiveColors.ResolvedColor nextColor = ownFg.hasColor() ? ownFg : color;
            float nextSize = fontSize;
            int nextWeight = fontWeight;
            int nextStyle = fontStyle;
            int nextDeco = textDecoration;
            int nextAlign = textAlign;
            final int tRow = typoTable != null ? reader.rowOf(typoTable, node) : -1;
            if (tRow >= 0) {
                final float fs = typoTable.f32(tRow, NvTables.Typography.FONT_SIZE);
                if (Float.isFinite(fs) && fs > 0f) nextSize = fs;
                final int fw = typoTable.u32(tRow, NvTables.Typography.FONT_WEIGHT);
                if (fw > 0) nextWeight = fw;
                final int st = typoTable.u32(tRow, NvTables.Typography.FONT_STYLE);
                if (st != 0) nextStyle = st;
                final int dec = typoTable.u32(tRow, NvTables.Typography.TEXT_DECORATION);
                if (dec != 0) nextDeco = dec;
                final int al = typoTable.u32(tRow, NvTables.Typography.TEXT_ALIGN);
                if (al != 0) nextAlign = al;
            }
            if (nextColor == color
                    && nextSize == fontSize
                    && nextWeight == fontWeight
                    && nextStyle == fontStyle
                    && nextDeco == textDecoration
                    && nextAlign == textAlign) {
                return this;
            }
            return new InheritedTypo(nextColor, nextSize, nextWeight, nextStyle, nextDeco, nextAlign);
        }
    }

    static CharSequence applyTextSpans(String text, InheritedTypo typo) {
        if (typo == null || text.isEmpty()) return text;
        final boolean bold = typo.fontWeight >= 600;
        final boolean italic = typo.fontStyle == NvTables.Values.FontStyle.ITALIC
                || typo.fontStyle == NvTables.Values.FontStyle.OBLIQUE;
        final boolean underline = (typo.textDecoration & NvTables.Values.TextDecoration.UNDERLINE) != 0;
        final boolean strike = (typo.textDecoration & NvTables.Values.TextDecoration.LINE_THROUGH) != 0;
        if (!bold && !italic && !underline && !strike) {
            return text;
        }
        final SpannableString span = new SpannableString(text);
        if (bold && italic) {
            span.setSpan(new StyleSpan(Typeface.BOLD_ITALIC), 0, text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        } else if (bold) {
            span.setSpan(new StyleSpan(Typeface.BOLD), 0, text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        } else if (italic) {
            span.setSpan(new StyleSpan(Typeface.ITALIC), 0, text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        if (underline) {
            span.setSpan(new UnderlineSpan(), 0, text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        if (strike) {
            span.setSpan(new StrikethroughSpan(), 0, text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        return span;
    }

    static int chooseTextLayout(int align) {
        if (align == NvTables.Values.TextAlign.CENTER) return R.layout.nv_w_text_center;
        if (align == NvTables.Values.TextAlign.END || align == NvTables.Values.TextAlign.RIGHT) {
            return R.layout.nv_w_text_end;
        }
        return R.layout.nv_w_text_start;
    }

    static void applyTypographyMetrics(RemoteViews rv, TableReader typoTable, int tRow, float effectiveFontSize) {
        if (Float.isFinite(effectiveFontSize) && effectiveFontSize > 0f) {
            rv.setTextViewTextSize(R.id.nv_w_text, TypedValue.COMPLEX_UNIT_SP, effectiveFontSize);
        }
        if (typoTable == null || tRow < 0) return;
        final int whiteSpace = typoTable.u32(tRow, NvTables.Typography.WHITE_SPACE);
        final int maxLines = typoTable.isPresent(tRow, NvTables.Typography.MAX_LINES)
                ? typoTable.u32(tRow, NvTables.Typography.MAX_LINES)
                : (whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP ? 1 : 0);
        if (maxLines > 0) {
            rv.setInt(R.id.nv_w_text, "setMaxLines", maxLines);
        }
    }

    static void bindImageResource(RemoteViews rv, int srcResId, WidgetTypes.WidgetResourceLookup resources) {
        if (srcResId == 0 || resources == null) return;
        final byte[] raw = resources.fetch(srcResId);
        if (raw == null || raw.length < 8) return;
        try {
            final ImageSource src = ImageSource.decode(ByteBuffer.wrap(raw));
            // Inline raw raster bytes are forbidden in widgets.
            if (src.encoded != null || src.url == null || src.url.isEmpty()) return;
            final String url = src.url.trim();
            if (url.startsWith("content://") || url.startsWith("android.resource://")) {
                rv.setImageViewUri(R.id.nv_w_image, Uri.parse(url));
            } else if (url.startsWith("file://")) {
                final String path = Uri.parse(url).getPath();
                if (path != null) {
                    final Bitmap bmp = decodeBoundedBitmap(new File(path));
                    if (bmp != null) {
                        rv.setImageViewBitmap(R.id.nv_w_image, bmp);
                    }
                }
            }
        } catch (RuntimeException ignored) {
            // Malformed image resource degrades cleanly to empty ImageView.
        }
    }

    static Bitmap decodeBoundedBitmap(File file) {
        if (!file.isFile()) return null;
        String canonicalPath;
        try {
            canonicalPath = file.getCanonicalPath();
        } catch (IOException e) {
            canonicalPath = file.getAbsolutePath();
        }
        final String cacheKey =
                canonicalPath + '|' + file.lastModified() + '|' + file.length() + '|' + MAX_IMAGE_DIM_PX;
        final Bitmap cached = FILE_IMAGE_CACHE.get(cacheKey);
        if (cached != null && !cached.isRecycled()) {
            return cached;
        }
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(canonicalPath, bounds);
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;
        int sample = 1;
        while ((bounds.outWidth / sample) > MAX_IMAGE_DIM_PX || (bounds.outHeight / sample) > MAX_IMAGE_DIM_PX) {
            sample <<= 1;
        }
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        final Bitmap decoded = BitmapFactory.decodeFile(canonicalPath, opts);
        if (decoded != null) {
            FILE_IMAGE_CACHE.put(cacheKey, decoded);
        }
        return decoded;
    }

    static int chooseBadgeCornerLayout(TableReader layoutTable, int lRow) {
        if (layoutTable == null || lRow < 0) return R.layout.nv_w_badge_top_end;
        final boolean hasBottom = Length.unit(layoutTable.u32(lRow, NvTables.Layout.INSET_BOTTOM)) != Length.AUTO;
        final boolean hasLeft = Length.unit(layoutTable.u32(lRow, NvTables.Layout.INSET_LEFT)) != Length.AUTO;
        final boolean hasRight = Length.unit(layoutTable.u32(lRow, NvTables.Layout.INSET_RIGHT)) != Length.AUTO;
        if (hasBottom) {
            return (hasLeft && !hasRight) ? R.layout.nv_w_badge_bottom_start : R.layout.nv_w_badge_bottom_end;
        }
        return (hasLeft && !hasRight) ? R.layout.nv_w_badge_top_start : R.layout.nv_w_badge_top_end;
    }

    static int quantizedGapLayout(boolean isRow, float gapDp) {
        if (gapDp <= 6f) return isRow ? R.layout.nv_w_gap_h_4 : R.layout.nv_w_gap_v_4;
        if (gapDp <= 10f) return isRow ? R.layout.nv_w_gap_h_8 : R.layout.nv_w_gap_v_8;
        if (gapDp <= 14f) return isRow ? R.layout.nv_w_gap_h_12 : R.layout.nv_w_gap_v_12;
        return isRow ? R.layout.nv_w_gap_h_16 : R.layout.nv_w_gap_v_16;
    }

    static int chooseLinearLayout(
            boolean isRow,
            int justify,
            int alignItems,
            boolean weighted,
            boolean parentIsRow,
            TableReader layoutTable,
            int lRow) {
        final boolean wrap = !weighted
                && (isWrapWidth(layoutTable, lRow) || (parentIsRow && !isExplicitMatchWidth(layoutTable, lRow)));
        if (isRow) {
            // In a horizontal LinearLayout, horizontal gravity is controlled by justify-content
            // (not align-items, which is vertical). SpaceBetween uses weighted spacers + start gravity.
            final int hBucket = (justify == NvTables.Values.JustifyContent.CENTER)
                    ? 1
                    : (justify == NvTables.Values.JustifyContent.FLEX_END ? 2 : 0);
            if (weighted && parentIsRow) {
                return hBucket == 1 ? R.layout.nv_w_row_weight_center
                        : (hBucket == 2 ? R.layout.nv_w_row_weight_end : R.layout.nv_w_row_weight_start);
            }
            if (wrap) {
                return hBucket == 1 ? R.layout.nv_w_row_wrap_center
                        : (hBucket == 2 ? R.layout.nv_w_row_wrap_end : R.layout.nv_w_row_wrap_start);
            }
            return hBucket == 1 ? R.layout.nv_w_row_center
                    : (hBucket == 2 ? R.layout.nv_w_row_end : R.layout.nv_w_row_start);
        }
        final int bucket = (alignItems == NvTables.Values.AlignItems.CENTER)
                ? 1
                : (alignItems == NvTables.Values.AlignItems.FLEX_END ? 2 : 0);
        if (weighted && !parentIsRow) {
            return bucket == 1 ? R.layout.nv_w_col_weight_center
                    : (bucket == 2 ? R.layout.nv_w_col_weight_end : R.layout.nv_w_col_weight_start);
        }
        if (wrap) {
            return bucket == 1 ? R.layout.nv_w_col_wrap_center
                    : (bucket == 2 ? R.layout.nv_w_col_wrap_end : R.layout.nv_w_col_wrap_start);
        }
        return bucket == 1 ? R.layout.nv_w_col_center
                : (bucket == 2 ? R.layout.nv_w_col_end : R.layout.nv_w_col_start);
    }

    static final class ContainerLayoutChoice {
        final int layoutRes;
        final int outerId;
        final int extraDepth;

        ContainerLayoutChoice(int layoutRes, int outerId, int extraDepth) {
            this.layoutRes = layoutRes;
            this.outerId = outerId;
            this.extraDepth = extraDepth;
        }
    }

    static ContainerLayoutChoice chooseContainerLayout(
            boolean mixedOverlay,
            boolean hasBorder,
            boolean isActionButton,
            boolean isRoot,
            boolean pureZStack,
            boolean isRow,
            int justify,
            int alignItems,
            boolean weighted,
            boolean parentIsRow,
            TableReader layoutTable,
            int lRow) {
        final int containerId = R.id.nv_w_container;
        if (mixedOverlay) {
            return new ContainerLayoutChoice(
                    isRow ? R.layout.nv_w_overlay_row : R.layout.nv_w_overlay_col, R.id.nv_w_overlay_root, 2);
        }
        if (hasBorder && isActionButton && !pureZStack) {
            final boolean wrapBtn = parentIsRow && !isExplicitMatchWidth(layoutTable, lRow);
            return new ContainerLayoutChoice(
                    wrapBtn ? R.layout.nv_w_button_bordered_wrap : R.layout.nv_w_button_bordered_match,
                    R.id.nv_w_card_outer,
                    2);
        }
        if (hasBorder) {
            final int res = pureZStack ? R.layout.nv_w_card_bordered_frame
                    : (isRow ? R.layout.nv_w_card_bordered_row
                            : (isRoot ? R.layout.nv_w_root_card : R.layout.nv_w_card_bordered_col));
            return new ContainerLayoutChoice(res, R.id.nv_w_card_outer, 2);
        }
        if (isRoot) {
            final int res = pureZStack ? R.layout.nv_w_root_frame
                    : (isRow ? R.layout.nv_w_root_row : R.layout.nv_w_root_col);
            return new ContainerLayoutChoice(res, containerId, 1);
        }
        if (pureZStack) {
            return new ContainerLayoutChoice(R.layout.nv_w_frame_match_w, containerId, 1);
        }
        if (isActionButton) {
            return new ContainerLayoutChoice(isRow ? R.layout.nv_w_button_row : R.layout.nv_w_button_col, containerId, 1);
        }
        return new ContainerLayoutChoice(
                chooseLinearLayout(isRow, justify, alignItems, weighted, parentIsRow, layoutTable, lRow),
                containerId,
                1);
    }

    static boolean isExplicitMatchWidth(TableReader layoutTable, int lRow) {
        if (layoutTable == null || lRow < 0) return false;
        final int wWord = layoutTable.u32(lRow, NvTables.Layout.WIDTH);
        return Length.unit(wWord) == Length.PERCENT && Length.value(wWord) >= 99f;
    }

    static int dpToPx(int lengthWord, float density) {
        if (Length.unit(lengthWord) != Length.POINTS) return 0;
        final float v = Length.value(lengthWord);
        return (!Float.isFinite(v) || v <= 0f) ? 0 : Math.round(v * density);
    }

    static float resolveGapDp(TableReader layoutTable, int lRow, boolean isRow) {
        if (layoutTable == null || lRow < 0) return 0f;
        final int word = layoutTable.u32(lRow, isRow ? NvTables.Layout.COLUMN_GAP : NvTables.Layout.ROW_GAP);
        if (Length.unit(word) != Length.POINTS) return 0f;
        final float v = Length.value(word);
        return (Float.isFinite(v) && v > 0f) ? v : 0f;
    }

    static void applyPadding(SceneReader reader, TableReader layoutTable, int node, RemoteViews rv, int viewId, float density) {
        final int lRow = reader.rowOf(layoutTable, node);
        if (lRow < 0) return;
        final int left = dpToPx(layoutTable.u32(lRow, NvTables.Layout.PADDING_LEFT), density);
        final int top = dpToPx(layoutTable.u32(lRow, NvTables.Layout.PADDING_TOP), density);
        final int right = dpToPx(layoutTable.u32(lRow, NvTables.Layout.PADDING_RIGHT), density);
        final int bottom = dpToPx(layoutTable.u32(lRow, NvTables.Layout.PADDING_BOTTOM), density);
        if (left > 0 || top > 0 || right > 0 || bottom > 0) {
            rv.setViewPadding(viewId, left, top, right, bottom);
        }
    }

    static void applyOutlineRadius(
            SceneReader reader, TableReader visualTable, int node, RemoteViews rv, int viewId, boolean isRoot, int styleFlags) {
        if (Build.VERSION.SDK_INT < 31) return;
        final int vRow = reader.rowOf(visualTable, node);
        final float radiusDp = vRow >= 0 ? visualTable.f32(vRow, NvTables.Visual.BORDER_RADIUS) : 0f;
        if (isRoot) {
            rv.setViewOutlinePreferredRadiusDimen(viewId, android.R.dimen.system_app_widget_background_radius);
            rv.setBoolean(viewId, "setClipToOutline", true);
        } else if ((styleFlags & WidgetTypes.WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE) != 0) {
            rv.setViewOutlinePreferredRadiusDimen(viewId, android.R.dimen.system_app_widget_inner_radius);
            rv.setBoolean(viewId, "setClipToOutline", true);
        } else if (Float.isFinite(radiusDp) && radiusDp > 0f) {
            rv.setViewOutlinePreferredRadius(viewId, radiusDp, TypedValue.COMPLEX_UNIT_DIP);
            rv.setBoolean(viewId, "setClipToOutline", true);
        }
    }

    private static boolean isWrapWidth(TableReader layoutTable, int lRow) {
        if (layoutTable == null || lRow < 0) return false;
        final int wWord = layoutTable.u32(lRow, NvTables.Layout.WIDTH);
        return Length.unit(wWord) == Length.POINTS && Length.value(wWord) > 0f;
    }

    static boolean isDisplayNone(SceneReader reader, TableReader layoutTable, int node) {
        if (reader.facts().boxKindsAt(node) == io.github.nativeview.host.generated.NvRuntimeAbi.BOX_KIND_NONE) return true;
        final int lRow = reader.rowOf(layoutTable, node);
        return lRow >= 0 && layoutTable.u32(lRow, NvTables.Layout.DISPLAY) == NvTables.Values.Display.NONE;
    }

    static boolean isDisplayContents(SceneReader reader, TableReader layoutTable, int node) {
        if (reader.facts().boxKindsAt(node) == io.github.nativeview.host.generated.NvRuntimeAbi.BOX_KIND_CONTENTS) return true;
        final int lRow = reader.rowOf(layoutTable, node);
        return lRow >= 0 && layoutTable.u32(lRow, NvTables.Layout.DISPLAY) == NvTables.Values.Display.CONTENTS;
    }

    static boolean isAbsolutePositioned(SceneReader reader, TableReader layoutTable, int node) {
        final int lRow = reader.rowOf(layoutTable, node);
        return lRow >= 0 && layoutTable.u32(lRow, NvTables.Layout.POSITION) == NvTables.Values.Position.ABSOLUTE;
    }

    static boolean isSeparator(SceneReader reader, TableReader a11yTable, int node) {
        if (a11yTable == null) return false;
        final int row = reader.rowOf(a11yTable, node);
        return row >= 0
                && a11yTable.isPresent(row, NvTables.Accessibility.ROLE)
                && a11yTable.u32(row, NvTables.Accessibility.ROLE) == NvTables.Values.AriaRole.SEPARATOR;
    }

    static boolean isSpacer(
            Context context,
            SceneReader reader,
            TableReader layoutTable,
            TableReader visualTable,
            TableReader adaptiveTable,
            int node) {
        final int lRow = reader.rowOf(layoutTable, node);
        if (lRow < 0) return false;
        final float grow = layoutTable.f32(lRow, NvTables.Layout.FLEX_GROW);
        if (!Float.isFinite(grow) || grow <= 0f) return false;
        return !WidgetAdaptiveColors.resolveBackground(context, reader, visualTable, adaptiveTable, node).hasColor();
    }

    static java.util.List<Integer> collectVisibleChildren(SceneReader reader, TableReader layoutTable, int node) {
        final int count = reader.childCount(node);
        if (count == 0) return java.util.Collections.emptyList();
        final java.util.List<Integer> out = new java.util.ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            final int idx = reader.resolve(reader.childId(node, i));
            if (idx <= 0 || isDisplayNone(reader, layoutTable, idx)) continue;
            if (isDisplayContents(reader, layoutTable, idx)) out.addAll(collectVisibleChildren(reader, layoutTable, idx));
            else out.add(idx);
        }
        return out;
    }

    static RemoteViews buildResponsive(java.util.Map<android.util.SizeF, RemoteViews> sizeMap) {
        if (sizeMap == null || sizeMap.isEmpty()) {
            throw new IllegalArgumentException("sizeMap must not be empty");
        }
        if (sizeMap.size() == 1) {
            return sizeMap.values().iterator().next();
        }
        if (Build.VERSION.SDK_INT >= 31) {
            return new RemoteViews(sizeMap);
        }
        RemoteViews best = null;
        float bestArea = -1f;
        for (java.util.Map.Entry<android.util.SizeF, RemoteViews> entry : sizeMap.entrySet()) {
            final android.util.SizeF size = entry.getKey();
            final float area = size != null ? size.getWidth() * size.getHeight() : 0f;
            if (best == null || area > bestArea) {
                best = entry.getValue();
                bestArea = area;
            }
        }
        return best;
    }

    static boolean isTransparentWrapper(
            Context context,
            SceneReader reader,
            TableReader layoutTable,
            TableReader visualTable,
            TableReader textTable,
            TableReader imageTable,
            TableReader actionTable,
            TableReader linkTable,
            TableReader adaptiveTable,
            int styleFlags,
            float density,
            int node) {
        if ((textTable != null && reader.rowOf(textTable, node) >= 0)
                || (imageTable != null && reader.rowOf(imageTable, node) >= 0)) {
            return false;
        }
        if (reader.rowOf(actionTable, node) >= 0 || reader.rowOf(linkTable, node) >= 0) return false;
        if (styleFlags != 0) return false;
        if (WidgetAdaptiveColors.resolveBackground(context, reader, visualTable, adaptiveTable, node).hasColor()) {
            return false;
        }
        final int vRow = reader.rowOf(visualTable, node);
        if (vRow >= 0) {
            if (visualTable.u32(vRow, NvTables.Visual.VISIBILITY) == NvTables.Values.Visibility.HIDDEN) {
                return false;
            }
            if (visualTable.f32(vRow, NvTables.Visual.BORDER_WIDTH) > 0f) return false;
        }
        final int lRow = reader.rowOf(layoutTable, node);
        if (lRow >= 0) {
            final float grow = layoutTable.f32(lRow, NvTables.Layout.FLEX_GROW);
            if (Float.isFinite(grow) && grow > 0f) return false;
            if (dpToPx(layoutTable.u32(lRow, NvTables.Layout.PADDING_LEFT), density) > 0
                    || dpToPx(layoutTable.u32(lRow, NvTables.Layout.PADDING_TOP), density) > 0
                    || dpToPx(layoutTable.u32(lRow, NvTables.Layout.PADDING_RIGHT), density) > 0
                    || dpToPx(layoutTable.u32(lRow, NvTables.Layout.PADDING_BOTTOM), density) > 0) {
                return false;
            }
        }
        return true;
    }
}
