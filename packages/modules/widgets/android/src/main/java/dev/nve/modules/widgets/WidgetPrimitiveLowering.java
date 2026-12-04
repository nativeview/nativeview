package dev.nve.modules.widgets;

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
import dev.nve.host.Length;
import dev.nve.modules.image.ImageSource;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.modules.widgets.generated.NveWidgetsTables;
import dev.nve.host.generated.NveTables;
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
        final long actionId = actionTable.u64(aRow, NveWidgetsTables.WidgetAction.ACTION_ID);
        final long schemaHash = actionTable.u64(aRow, NveWidgetsTables.WidgetAction.ACTION_SCHEMA_HASH);
        final int actionFlags = actionTable.u32(aRow, NveWidgetsTables.WidgetAction.ACTION_FLAGS);
        final int codec = actionTable.u32(aRow, NveWidgetsTables.WidgetAction.CODEC);
        final String route = reader.text(actionTable, aRow, NveWidgetsTables.WidgetAction.ROUTE);
        final int payloadResId = actionTable.u32(aRow, NveWidgetsTables.WidgetAction.PAYLOAD);
        byte[] payloadBytes = new byte[0];
        if (payloadResId != 0) {
            final byte[] raw = resources.fetch(payloadResId);
            final byte[] decoded = WidgetWireCodec.decodeCanonicalActionPayload(raw);
            if (decoded != null) {
                payloadBytes = decoded;
            }
        }
        final Intent intent = new Intent(context, NveWidgetActionReceiver.class);
        intent.setAction(NveWidgetActionReceiver.ACTION_WIDGET_DISPATCH);
        intent.setData(Uri.parse(WidgetWireCodec.actionDataUri(appWidgetId, family, actionId, nodeIndex)));
        intent.putExtra(NveWidgetActionReceiver.EXTRA_WIDGET_ID, appWidgetId);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_ACTION_ID, actionId);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_SCHEMA_HASH, schemaHash);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_ACTION_FLAGS, actionFlags);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_ACTION_CODEC, codec);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_ROUTE, route);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_PAYLOAD, payloadBytes);
        if (toggleTargetValue != null) {
            intent.putExtra(NveWidgetActionReceiver.EXTRA_TARGET_VALUE, toggleTargetValue.booleanValue());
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

    static CharSequence applyTextSpans(String text, TableReader typoTable, int tRow) {
        if (typoTable == null || tRow < 0 || text.isEmpty()) return text;
        final int weight = typoTable.u32(tRow, NveTables.Typography.FONT_WEIGHT);
        final int style = typoTable.u32(tRow, NveTables.Typography.FONT_STYLE);
        final int deco = typoTable.u32(tRow, NveTables.Typography.TEXT_DECORATION);
        final boolean bold = weight >= 600;
        final boolean italic = style == NveTables.Values.FontStyle.ITALIC
                || style == NveTables.Values.FontStyle.OBLIQUE;
        final boolean underline = (deco & NveTables.Values.TextDecoration.UNDERLINE) != 0;
        final boolean strike = (deco & NveTables.Values.TextDecoration.LINE_THROUGH) != 0;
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

    static int chooseTextLayout(TableReader typoTable, int tRow) {
        final int align = (typoTable != null && tRow >= 0) ? typoTable.u32(tRow, NveTables.Typography.TEXT_ALIGN) : 0;
        if (align == NveTables.Values.TextAlign.CENTER) return R.layout.nve_w_text_center;
        if (align == NveTables.Values.TextAlign.END || align == NveTables.Values.TextAlign.RIGHT) {
            return R.layout.nve_w_text_end;
        }
        return R.layout.nve_w_text_start;
    }

    static void applyTypographyMetrics(RemoteViews rv, TableReader typoTable, int tRow) {
        if (typoTable == null || tRow < 0) return;
        final float fontSize = typoTable.f32(tRow, NveTables.Typography.FONT_SIZE);
        if (Float.isFinite(fontSize) && fontSize > 0f) {
            rv.setTextViewTextSize(R.id.nve_w_text, TypedValue.COMPLEX_UNIT_SP, fontSize);
        }
        final int whiteSpace = typoTable.u32(tRow, NveTables.Typography.WHITE_SPACE);
        final int maxLines = typoTable.isPresent(tRow, NveTables.Typography.MAX_LINES)
                ? typoTable.u32(tRow, NveTables.Typography.MAX_LINES)
                : (whiteSpace == NveTables.Values.WhiteSpace.NO_WRAP ? 1 : 0);
        if (maxLines > 0) {
            rv.setInt(R.id.nve_w_text, "setMaxLines", maxLines);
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
                rv.setImageViewUri(R.id.nve_w_image, Uri.parse(url));
            } else if (url.startsWith("file://")) {
                final String path = Uri.parse(url).getPath();
                if (path != null) {
                    final Bitmap bmp = decodeBoundedBitmap(new File(path));
                    if (bmp != null) {
                        rv.setImageViewBitmap(R.id.nve_w_image, bmp);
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
        if (layoutTable == null || lRow < 0) return R.layout.nve_w_badge_top_end;
        final boolean hasBottom = Length.unit(layoutTable.u32(lRow, NveTables.Layout.INSET_BOTTOM)) != Length.AUTO;
        final boolean hasLeft = Length.unit(layoutTable.u32(lRow, NveTables.Layout.INSET_LEFT)) != Length.AUTO;
        final boolean hasRight = Length.unit(layoutTable.u32(lRow, NveTables.Layout.INSET_RIGHT)) != Length.AUTO;
        if (hasBottom) {
            return (hasLeft && !hasRight) ? R.layout.nve_w_badge_bottom_start : R.layout.nve_w_badge_bottom_end;
        }
        return (hasLeft && !hasRight) ? R.layout.nve_w_badge_top_start : R.layout.nve_w_badge_top_end;
    }

    static int quantizedGapLayout(boolean isRow, float spacingDp) {
        final boolean compact = spacingDp <= 6f;
        if (compact) return isRow ? R.layout.nve_w_gap_h_4 : R.layout.nve_w_gap_v_4;
        if (spacingDp <= 10f) return isRow ? R.layout.nve_w_gap_h_8 : R.layout.nve_w_gap_v_8;
        if (spacingDp <= 14f) return isRow ? R.layout.nve_w_gap_h_12 : R.layout.nve_w_gap_v_12;
        return isRow ? R.layout.nve_w_gap_h_16 : R.layout.nve_w_gap_v_16;
    }

    static int chooseLinearLayout(
            boolean isRow, int alignItems, boolean weighted, boolean parentIsRow, TableReader layoutTable, int lRow) {
        final boolean wrap = !weighted && isWrapWidth(layoutTable, lRow);
        final int bucket = (alignItems == NveTables.Values.AlignItems.CENTER)
                ? 1
                : (alignItems == NveTables.Values.AlignItems.FLEX_END ? 2 : 0);
        if (isRow) {
            if (weighted && parentIsRow) {
                return bucket == 1 ? R.layout.nve_w_row_weight_center
                        : (bucket == 2 ? R.layout.nve_w_row_weight_end : R.layout.nve_w_row_weight_start);
            }
            if (wrap) {
                return bucket == 1 ? R.layout.nve_w_row_wrap_center
                        : (bucket == 2 ? R.layout.nve_w_row_wrap_end : R.layout.nve_w_row_wrap_start);
            }
            return bucket == 1 ? R.layout.nve_w_row_center
                    : (bucket == 2 ? R.layout.nve_w_row_end : R.layout.nve_w_row_start);
        }
        if (weighted && !parentIsRow) {
            return bucket == 1 ? R.layout.nve_w_col_weight_center
                    : (bucket == 2 ? R.layout.nve_w_col_weight_end : R.layout.nve_w_col_weight_start);
        }
        if (wrap) {
            return bucket == 1 ? R.layout.nve_w_col_wrap_center
                    : (bucket == 2 ? R.layout.nve_w_col_wrap_end : R.layout.nve_w_col_wrap_start);
        }
        return bucket == 1 ? R.layout.nve_w_col_center
                : (bucket == 2 ? R.layout.nve_w_col_end : R.layout.nve_w_col_start);
    }

    static int dpToPx(int lengthWord, float density) {
        if (Length.unit(lengthWord) != Length.POINTS) return 0;
        final float v = Length.value(lengthWord);
        return (!Float.isFinite(v) || v <= 0f) ? 0 : Math.round(v * density);
    }

    static float resolveGapDp(TableReader layoutTable, int lRow, boolean isRow) {
        if (layoutTable == null || lRow < 0) return 0f;
        final int word = layoutTable.u32(lRow, isRow ? NveTables.Layout.COLUMN_GAP : NveTables.Layout.ROW_GAP);
        if (Length.unit(word) != Length.POINTS) return 0f;
        final float v = Length.value(word);
        return (Float.isFinite(v) && v > 0f) ? v : 0f;
    }

    static void applyPadding(SceneReader reader, TableReader layoutTable, int node, RemoteViews rv, int viewId, float density) {
        final int lRow = reader.rowOf(layoutTable, node);
        if (lRow < 0) return;
        final int left = dpToPx(layoutTable.u32(lRow, NveTables.Layout.PADDING_LEFT), density);
        final int top = dpToPx(layoutTable.u32(lRow, NveTables.Layout.PADDING_TOP), density);
        final int right = dpToPx(layoutTable.u32(lRow, NveTables.Layout.PADDING_RIGHT), density);
        final int bottom = dpToPx(layoutTable.u32(lRow, NveTables.Layout.PADDING_BOTTOM), density);
        if (left > 0 || top > 0 || right > 0 || bottom > 0) {
            rv.setViewPadding(viewId, left, top, right, bottom);
        }
    }

    static void applyOutlineRadius(
            SceneReader reader, TableReader visualTable, int node, RemoteViews rv, int viewId, boolean isRoot, int styleFlags) {
        if (Build.VERSION.SDK_INT < 31) return;
        final int vRow = reader.rowOf(visualTable, node);
        final float radiusDp = vRow >= 0 ? visualTable.f32(vRow, NveTables.Visual.BORDER_RADIUS) : 0f;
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
        final int wWord = layoutTable.u32(lRow, NveTables.Layout.WIDTH);
        return Length.unit(wWord) == Length.POINTS && Length.value(wWord) > 0f;
    }

    static boolean isDisplayNone(SceneReader reader, TableReader layoutTable, int node) {
        if (reader.facts().boxKindsAt(node) == dev.nve.host.generated.NveRuntimeAbi.BOX_KIND_NONE) return true;
        final int lRow = reader.rowOf(layoutTable, node);
        return lRow >= 0 && layoutTable.u32(lRow, NveTables.Layout.DISPLAY) == NveTables.Values.Display.NONE;
    }

    static boolean isDisplayContents(SceneReader reader, TableReader layoutTable, int node) {
        if (reader.facts().boxKindsAt(node) == dev.nve.host.generated.NveRuntimeAbi.BOX_KIND_CONTENTS) return true;
        final int lRow = reader.rowOf(layoutTable, node);
        return lRow >= 0 && layoutTable.u32(lRow, NveTables.Layout.DISPLAY) == NveTables.Values.Display.CONTENTS;
    }

    static boolean isAbsolutePositioned(SceneReader reader, TableReader layoutTable, int node) {
        final int lRow = reader.rowOf(layoutTable, node);
        return lRow >= 0 && layoutTable.u32(lRow, NveTables.Layout.POSITION) == NveTables.Values.Position.ABSOLUTE;
    }

    static boolean isSeparator(SceneReader reader, TableReader a11yTable, int node) {
        if (a11yTable == null) return false;
        final int row = reader.rowOf(a11yTable, node);
        return row >= 0
                && a11yTable.isPresent(row, NveTables.Accessibility.ROLE)
                && a11yTable.u32(row, NveTables.Accessibility.ROLE) == NveTables.Values.AriaRole.SEPARATOR;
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
        final float grow = layoutTable.f32(lRow, NveTables.Layout.FLEX_GROW);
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
            if (visualTable.u32(vRow, NveTables.Visual.VISIBILITY) == NveTables.Values.Visibility.HIDDEN) {
                return false;
            }
            if (visualTable.f32(vRow, NveTables.Visual.BORDER_WIDTH) > 0f) return false;
        }
        final int lRow = reader.rowOf(layoutTable, node);
        if (lRow >= 0) {
            final float grow = layoutTable.f32(lRow, NveTables.Layout.FLEX_GROW);
            if (Float.isFinite(grow) && grow > 0f) return false;
            if (dpToPx(layoutTable.u32(lRow, NveTables.Layout.PADDING_LEFT), density) > 0
                    || dpToPx(layoutTable.u32(lRow, NveTables.Layout.PADDING_TOP), density) > 0
                    || dpToPx(layoutTable.u32(lRow, NveTables.Layout.PADDING_RIGHT), density) > 0
                    || dpToPx(layoutTable.u32(lRow, NveTables.Layout.PADDING_BOTTOM), density) > 0) {
                return false;
            }
        }
        return true;
    }
}
