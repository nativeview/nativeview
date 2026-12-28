package io.github.nativeview.modules.context_menu;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuPolicy;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuWirePolicy;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Pure-Java flat-word codec and value model for {@code nv.context_menu}, {@code ContextMenuSpec},
 * and {@code ContextMenuDeferred} (wire v3), backed by generated {@link NvContextMenuTables},
 * {@link NvContextMenuPolicy}, and {@link NvContextMenuWirePolicy}.
 */
public final class ContextMenuModel {
    public static final int WIRE_VERSION = NvContextMenuWirePolicy.CONTEXT_MENU_WIRE_VERSION;
    public static final int MAX_ITEMS = NvContextMenuWirePolicy.CONTEXT_MENU_MAX_ITEMS;
    public static final int MAX_DEPTH = NvContextMenuWirePolicy.CONTEXT_MENU_MAX_DEPTH;
    public static final int MAX_STR_BYTES = NvContextMenuWirePolicy.CONTEXT_MENU_MAX_STR_BYTES;
    public static final int MAX_DEFERRED_ENTRIES = NvContextMenuWirePolicy.CONTEXT_MENU_MAX_DEFERRED_ENTRIES;
    public static final int MAX_ACCESSORIES = NvContextMenuWirePolicy.CONTEXT_MENU_MAX_ACCESSORIES;
    public static final int MAX_TRANSITION_DELAY_MS = NvContextMenuWirePolicy.CONTEXT_MENU_MAX_TRANSITION_DELAY_MS;
    public static final int ACCESSORY_WORDS = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_WORDS;
    public static final int SPEC_HEADER_WORDS = NvContextMenuWirePolicy.CONTEXT_MENU_SPEC_HEADER_WORDS;

    public static final int SPEC_FLAG_HAS_PREVIEW = NvContextMenuWirePolicy.CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW;
    public static final int SPEC_FLAG_HAS_ACCESSORIES = NvContextMenuWirePolicy.CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES;
    public static final int SPEC_FLAG_HAS_PREVIEW_BG_COLOR =
            NvContextMenuWirePolicy.CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR;

    public static final int ELEMENT_SIZE_DEFAULT = NvContextMenuWirePolicy.CONTEXT_MENU_ELEMENT_SIZE_DEFAULT;
    public static final int ELEMENT_SIZE_SMALL = NvContextMenuWirePolicy.CONTEXT_MENU_ELEMENT_SIZE_SMALL;
    public static final int ELEMENT_SIZE_MEDIUM = NvContextMenuWirePolicy.CONTEXT_MENU_ELEMENT_SIZE_MEDIUM;
    public static final int ELEMENT_SIZE_LARGE = NvContextMenuWirePolicy.CONTEXT_MENU_ELEMENT_SIZE_LARGE;

    public static final int ICON_RENDERING_AUTOMATIC = NvContextMenuWirePolicy.CONTEXT_MENU_ICON_RENDERING_AUTOMATIC;
    public static final int ICON_RENDERING_MONOCHROME = NvContextMenuWirePolicy.CONTEXT_MENU_ICON_RENDERING_MONOCHROME;
    public static final int ICON_RENDERING_HIERARCHICAL =
            NvContextMenuWirePolicy.CONTEXT_MENU_ICON_RENDERING_HIERARCHICAL;
    public static final int ICON_RENDERING_MULTICOLOR = NvContextMenuWirePolicy.CONTEXT_MENU_ICON_RENDERING_MULTICOLOR;

    public static final int ACCESSORY_LOCATION_PREVIEW = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_LOCATION_PREVIEW;
    public static final int ACCESSORY_LOCATION_MENU = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_LOCATION_MENU;
    public static final int ACCESSORY_EDGE_TOP = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_EDGE_TOP;
    public static final int ACCESSORY_EDGE_BOTTOM = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_EDGE_BOTTOM;
    public static final int ACCESSORY_EDGE_LEADING = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_EDGE_LEADING;
    public static final int ACCESSORY_EDGE_TRAILING = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_EDGE_TRAILING;
    public static final int ACCESSORY_EDGE_AUTO = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_EDGE_AUTO;
    public static final int ACCESSORY_ALIGNMENT_START = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_ALIGNMENT_START;
    public static final int ACCESSORY_ALIGNMENT_CENTER = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_ALIGNMENT_CENTER;
    public static final int ACCESSORY_ALIGNMENT_END = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_ALIGNMENT_END;
    public static final int ACCESSORY_ALIGNMENT_STRETCH_TARGET =
            NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_TARGET;
    public static final int ACCESSORY_ALIGNMENT_STRETCH_SCREEN =
            NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_SCREEN;
    public static final int ACCESSORY_TRANSITION_FADE_SCALE =
            NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_TRANSITION_FADE_SCALE;
    public static final int ACCESSORY_TRANSITION_NONE = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_TRANSITION_NONE;
    public static final int ACCESSORY_TRANSITION_FADE = NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_TRANSITION_FADE;
    public static final int ACCESSORY_TRANSITION_SLIDE =
            NvContextMenuWirePolicy.CONTEXT_MENU_ACCESSORY_TRANSITION_SLIDE;

    public static final int KIND_ACTION = NvContextMenuWirePolicy.CONTEXT_MENU_ELEMENT_ACTION;
    public static final int KIND_SUBMENU = NvContextMenuWirePolicy.CONTEXT_MENU_ELEMENT_SUBMENU;
    public static final int KIND_SEPARATOR = NvContextMenuWirePolicy.CONTEXT_MENU_ELEMENT_SEPARATOR;
    public static final int KIND_DEFERRED = NvContextMenuWirePolicy.CONTEXT_MENU_ELEMENT_DEFERRED;

    public static final int ATTR_DESTRUCTIVE = 1 << 0;
    public static final int ATTR_DISABLED = 1 << 1;
    public static final int ATTR_HIDDEN = 1 << 2;
    public static final int ATTR_KEEPS_PRESENTED = 1 << 3;
    public static final int ATTR_ALL = 0b1111;

    public static final int SUB_OPT_DISPLAY_INLINE = 1 << 0;
    public static final int SUB_OPT_DESTRUCTIVE = 1 << 1;
    public static final int SUB_OPT_SINGLE_SELECTION = 1 << 2;
    public static final int SUB_OPT_ALL = 0b111;

    public static final int STATE_OFF = NvContextMenuWirePolicy.CONTEXT_MENU_ITEM_STATE_OFF;
    public static final int STATE_ON = NvContextMenuWirePolicy.CONTEXT_MENU_ITEM_STATE_ON;
    public static final int STATE_MIXED = NvContextMenuWirePolicy.CONTEXT_MENU_ITEM_STATE_MIXED;

    public static final int PREVIEW_COMMIT_DISMISS = NvContextMenuWirePolicy.CONTEXT_MENU_PREVIEW_COMMIT_DISMISS;
    public static final int PREVIEW_COMMIT_POP = NvContextMenuWirePolicy.CONTEXT_MENU_PREVIEW_COMMIT_POP;
    public static final int PREVIEW_SIZE_INHERIT = NvContextMenuWirePolicy.CONTEXT_MENU_PREVIEW_SIZE_INHERIT;
    public static final int PREVIEW_SIZE_STRETCH = NvContextMenuWirePolicy.CONTEXT_MENU_PREVIEW_SIZE_STRETCH;

    public static final class MenuItem {
        public final int kind;
        public final int id;
        public final int flags;
        public final int state;
        public final int preferredElementSize;
        public final Integer iconColor;
        public final int iconRendering;
        public final String title;
        public final String subtitle;
        public final String icon;
        public final List<MenuItem> children;

        public MenuItem(
                int kind,
                int id,
                int flags,
                int state,
                int preferredElementSize,
                Integer iconColor,
                int iconRendering,
                String title,
                String subtitle,
                String icon,
                List<MenuItem> children) {
            this.kind = kind;
            this.id = id;
            this.flags = flags;
            this.state = state;
            this.preferredElementSize = preferredElementSize;
            this.iconColor = iconColor;
            this.iconRendering = iconRendering;
            this.title = title;
            this.subtitle = subtitle;
            this.icon = icon;
            this.children = children;
        }

        public boolean isDestructive() {
            return kind == KIND_ACTION
                    ? (flags & ATTR_DESTRUCTIVE) != 0
                    : (flags & SUB_OPT_DESTRUCTIVE) != 0;
        }

        public boolean isDisabled() {
            return kind == KIND_ACTION && (flags & ATTR_DISABLED) != 0;
        }

        public boolean isHidden() {
            return kind == KIND_ACTION && (flags & ATTR_HIDDEN) != 0;
        }

        public boolean keepsMenuPresented() {
            return kind == KIND_ACTION && (flags & ATTR_KEEPS_PRESENTED) != 0;
        }

        public boolean isDisplayInline() {
            return kind == KIND_SUBMENU && (flags & SUB_OPT_DISPLAY_INLINE) != 0;
        }
    }

    public static final class MenuAccessory {
        public final int nodeId;
        public final int location;
        public final int edge;
        public final int alignment;
        public final float offsetX;
        public final float offsetY;
        public final boolean interactive;
        public final int transition;
        public final int transitionDelayMs;

        public MenuAccessory(
                int nodeId,
                int location,
                int edge,
                int alignment,
                float offsetX,
                float offsetY,
                boolean interactive,
                int transition,
                int transitionDelayMs) {
            this.nodeId = nodeId;
            this.location = location;
            this.edge = edge;
            this.alignment = alignment;
            this.offsetX = offsetX;
            this.offsetY = offsetY;
            this.interactive = interactive;
            this.transition = transition;
            this.transitionDelayMs = transitionDelayMs;
        }
    }

    public static final class PreviewConfig {
        public final int customNodeId;
        public final int targetNodeId;
        public final float width;
        public final float height;
        public final float borderRadius;
        public final Integer backgroundColor;
        public final int commitStyle;
        public final int sizeMode;

        public PreviewConfig(
                int customNodeId,
                int targetNodeId,
                float width,
                float height,
                float borderRadius,
                Integer backgroundColor,
                int commitStyle,
                int sizeMode) {
            this.customNodeId = customNodeId;
            this.targetNodeId = targetNodeId;
            this.width = width;
            this.height = height;
            this.borderRadius = borderRadius;
            this.backgroundColor = backgroundColor;
            this.commitStyle = commitStyle;
            this.sizeMode = sizeMode;
        }
    }

    public static final class Spec {
        public static final Spec EMPTY =
                new Spec("", Collections.emptyList(), null, Collections.emptyList(), ELEMENT_SIZE_DEFAULT);
        public final String title;
        public final List<MenuItem> items;
        public final PreviewConfig preview;
        public final List<MenuAccessory> accessories;
        public final int preferredElementSize;

        public Spec(
                String title,
                List<MenuItem> items,
                PreviewConfig preview,
                List<MenuAccessory> accessories,
                int preferredElementSize) {
            this.title = title;
            this.items = items;
            this.preview = preview;
            this.accessories = accessories;
            this.preferredElementSize = preferredElementSize;
        }
    }

    public static final class Deferred {
        public static final Deferred EMPTY = new Deferred(0, Collections.emptyMap());
        public final int revision;
        public final Map<Integer, List<MenuItem>> entries;

        public Deferred(int revision, Map<Integer, List<MenuItem>> entries) {
            this.revision = revision;
            this.entries = entries;
        }
    }

    private final int specResourceId;
    private final int deferredResourceId;
    private final boolean disabled;
    private final String label;
    private final int dismissRevision;

    private ContextMenuModel(
            int specResourceId,
            int deferredResourceId,
            boolean disabled,
            String label,
            int dismissRevision) {
        this.specResourceId = specResourceId;
        this.deferredResourceId = deferredResourceId;
        this.disabled = disabled;
        this.label = label;
        this.dismissRevision = dismissRevision;
    }

    public int specResourceId() {
        return specResourceId;
    }

    public int deferredResourceId() {
        return deferredResourceId;
    }

    public boolean disabled() {
        return disabled;
    }

    public String label() {
        return label;
    }

    public int dismissRevision() {
        return dismissRevision;
    }

    public static int destructiveRgba(boolean dark) {
        return (int) (dark
                ? NvContextMenuPolicy.CONTEXT_MENU_DARK_DESTRUCTIVE_RGBA
                : NvContextMenuPolicy.CONTEXT_MENU_DESTRUCTIVE_RGBA);
    }

    public static ContextMenuModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final int specRes = table.u32(row, NvContextMenuTables.ContextMenu.SPEC);
        final int defRes = table.u32(row, NvContextMenuTables.ContextMenu.DEFERRED_RESOLUTION);
        final boolean disabled = table.bool(row, NvContextMenuTables.ContextMenu.DISABLED);
        final String label = scene.text(table, row, NvContextMenuTables.ContextMenu.LABEL);
        final int dismissRev = table.u32(row, NvContextMenuTables.ContextMenu.DISMISS_REVISION);
        return new ContextMenuModel(specRes, defRes, disabled, label != null ? label : "", dismissRev);
    }

    public static Spec decodeSpec(ByteBuffer raw) {
        if (raw == null || raw.remaining() < (SPEC_HEADER_WORDS + 2) * 4 || (raw.remaining() % 4) != 0) {
            return null;
        }
        final ByteBuffer buf = raw.slice().order(ByteOrder.LITTLE_ENDIAN);
        final int totalWords = buf.remaining() / 4;
        if (buf.getInt(0) != WIRE_VERSION) return null;
        final int flags = buf.getInt(4);
        final int allFlags = SPEC_FLAG_HAS_PREVIEW | SPEC_FLAG_HAS_ACCESSORIES | SPEC_FLAG_HAS_PREVIEW_BG_COLOR;
        if ((flags & ~allFlags) != 0) return null;
        final boolean hasPreview = (flags & SPEC_FLAG_HAS_PREVIEW) != 0;
        final boolean hasAcc = (flags & SPEC_FLAG_HAS_ACCESSORIES) != 0;
        final boolean hasPvBg = (flags & SPEC_FLAG_HAS_PREVIEW_BG_COLOR) != 0;
        if (hasPvBg && !hasPreview) return null;
        final int accCount = buf.getInt(8);
        if (accCount < 0 || accCount > MAX_ACCESSORIES || (!hasAcc && accCount != 0) || (hasAcc && accCount == 0)) {
            return null;
        }
        final int elemSize = buf.getInt(12);
        if (elemSize < 0 || elemSize > ELEMENT_SIZE_LARGE) return null;
        final int pvNode = buf.getInt(16);
        final int pvTarget = buf.getInt(20);
        final float pvW = Float.intBitsToFloat(buf.getInt(24));
        final float pvH = Float.intBitsToFloat(buf.getInt(28));
        final float pvR = Float.intBitsToFloat(buf.getInt(32));
        final int pvBg = buf.getInt(36);
        final int pvMeta = buf.getInt(40);
        final int commit = pvMeta & 0xFF;
        final int pvSize = (pvMeta >>> 8) & 0xFF;
        if (!Float.isFinite(pvW) || pvW < 0f || !Float.isFinite(pvH) || pvH < 0f
                || !Float.isFinite(pvR) || commit > PREVIEW_COMMIT_POP
                || pvSize > PREVIEW_SIZE_STRETCH || (pvMeta >>> 16) != 0) {
            return null;
        }
        final PreviewConfig preview = hasPreview
                ? new PreviewConfig(pvNode, pvTarget, pvW, pvH, pvR, hasPvBg ? pvBg : null, commit, pvSize)
                : null;
        final int[] pos = new int[] {SPEC_HEADER_WORDS};
        final int accWords = accCount * ACCESSORY_WORDS;
        if (pos[0] + accWords + 2 > totalWords) return null;
        final List<MenuAccessory> accessories = new ArrayList<>(accCount);
        for (int i = 0; i < accCount; i++) {
            final int nodeId = buf.getInt(pos[0] * 4);
            final int packed = buf.getInt((pos[0] + 1) * 4);
            final float ox = Float.intBitsToFloat(buf.getInt((pos[0] + 2) * 4));
            final float oy = Float.intBitsToFloat(buf.getInt((pos[0] + 3) * 4));
            final int packedTr = buf.getInt((pos[0] + 4) * 4);
            pos[0] += ACCESSORY_WORDS;
            final int loc = packed & 0xFF;
            final int edge = (packed >>> 8) & 0xFF;
            final int align = (packed >>> 16) & 0xFF;
            final int interactive = (packed >>> 24) & 0xFF;
            final int tr = packedTr & 0xFF;
            final int trReserved = (packedTr >>> 8) & 0xFF;
            final int delayMs = (packedTr >>> 16) & 0xFFFF;
            if (nodeId == 0
                    || loc > ACCESSORY_LOCATION_MENU
                    || edge > ACCESSORY_EDGE_AUTO
                    || align > ACCESSORY_ALIGNMENT_STRETCH_SCREEN
                    || interactive > 1
                    || !Float.isFinite(ox)
                    || !Float.isFinite(oy)
                    || tr > ACCESSORY_TRANSITION_SLIDE
                    || trReserved != 0
                    || delayMs > MAX_TRANSITION_DELAY_MS) {
                return null;
            }
            accessories.add(new MenuAccessory(nodeId, loc, edge, align, ox, oy, interactive != 0, tr, delayMs));
        }
        final String title = readStr(buf, totalWords, pos);
        if (title == null || pos[0] >= totalWords) return null;
        final int count = buf.getInt(pos[0] * 4);
        pos[0]++;
        final int[] total = new int[] {0};
        final List<MenuItem> items = decodeItems(buf, totalWords, pos, count, 0, total, true);
        if (items == null || pos[0] != totalWords) return null;
        return new Spec(
                title,
                Collections.unmodifiableList(items),
                preview,
                Collections.unmodifiableList(accessories),
                elemSize);
    }

    public static Deferred decodeDeferred(ByteBuffer raw) {
        if (raw == null || raw.remaining() < 12 || (raw.remaining() % 4) != 0) {
            return null;
        }
        final ByteBuffer buf = raw.slice().order(ByteOrder.LITTLE_ENDIAN);
        final int totalWords = buf.remaining() / 4;
        if (buf.getInt(0) != WIRE_VERSION) return null;
        final int revision = buf.getInt(4);
        final int entryCount = buf.getInt(8);
        if (entryCount < 0 || entryCount > MAX_DEFERRED_ENTRIES) return null;
        final int[] pos = new int[] {3};
        final int[] total = new int[] {0};
        final Map<Integer, List<MenuItem>> map = new HashMap<>(entryCount);
        for (int i = 0; i < entryCount; i++) {
            if (pos[0] + 2 > totalWords) return null;
            final int defId = buf.getInt(pos[0] * 4);
            final int count = buf.getInt((pos[0] + 1) * 4);
            pos[0] += 2;
            final List<MenuItem> items = decodeItems(buf, totalWords, pos, count, 0, total, false);
            if (items == null) return null;
            map.putIfAbsent(defId, Collections.unmodifiableList(items));
        }
        if (pos[0] != totalWords) return null;
        return new Deferred(revision, Collections.unmodifiableMap(map));
    }

    private static List<MenuItem> decodeItems(
            ByteBuffer buf,
            int totalWords,
            int[] pos,
            int count,
            int depth,
            int[] total,
            boolean allowDeferred) {
        if (depth > MAX_DEPTH || count < 0) return null;
        final List<MenuItem> out = new ArrayList<>(Math.min(count, MAX_ITEMS));
        for (int i = 0; i < count; i++) {
            if (++total[0] > MAX_ITEMS || pos[0] >= totalWords) return null;
            final int kind = buf.getInt(pos[0] * 4);
            pos[0]++;
            if (kind == KIND_ACTION) {
                if (pos[0] + 4 > totalWords) return null;
                final int id = buf.getInt(pos[0] * 4);
                final int attrs = buf.getInt((pos[0] + 1) * 4);
                final int packed = buf.getInt((pos[0] + 2) * 4);
                final int rawColor = buf.getInt((pos[0] + 3) * 4);
                final int state = packed & 0xFF;
                final int rendering = (packed >>> 8) & 0xFF;
                final int hasColor = (packed >>> 16) & 0xFF;
                final int reserved = (packed >>> 24) & 0xFF;
                if ((attrs & ~ATTR_ALL) != 0
                        || state > STATE_MIXED
                        || rendering > ICON_RENDERING_MULTICOLOR
                        || hasColor > 1
                        || reserved != 0
                        || (hasColor == 0 && rawColor != 0)) {
                    return null;
                }
                pos[0] += 4;
                final String title = readStr(buf, totalWords, pos);
                final String sub = readStr(buf, totalWords, pos);
                final String icon = readStr(buf, totalWords, pos);
                if (title == null || sub == null || icon == null) return null;
                out.add(new MenuItem(
                        kind,
                        id,
                        attrs,
                        state,
                        ELEMENT_SIZE_DEFAULT,
                        hasColor != 0 ? rawColor : null,
                        rendering,
                        title,
                        sub,
                        icon,
                        Collections.emptyList()));
            } else if (kind == KIND_SUBMENU) {
                if (pos[0] + 5 > totalWords || depth + 1 > MAX_DEPTH) return null;
                final int id = buf.getInt(pos[0] * 4);
                final int opts = buf.getInt((pos[0] + 1) * 4);
                final int childCount = buf.getInt((pos[0] + 2) * 4);
                final int packed = buf.getInt((pos[0] + 3) * 4);
                final int rawColor = buf.getInt((pos[0] + 4) * 4);
                final int elemSize = packed & 0xFF;
                final int rendering = (packed >>> 8) & 0xFF;
                final int hasColor = (packed >>> 16) & 0xFF;
                final int reserved = (packed >>> 24) & 0xFF;
                if ((opts & ~SUB_OPT_ALL) != 0
                        || elemSize > ELEMENT_SIZE_LARGE
                        || rendering > ICON_RENDERING_MULTICOLOR
                        || hasColor > 1
                        || reserved != 0
                        || (hasColor == 0 && rawColor != 0)) {
                    return null;
                }
                pos[0] += 5;
                final String title = readStr(buf, totalWords, pos);
                final String sub = readStr(buf, totalWords, pos);
                final String icon = readStr(buf, totalWords, pos);
                if (title == null || sub == null || icon == null) return null;
                final List<MenuItem> kids =
                        decodeItems(buf, totalWords, pos, childCount, depth + 1, total, allowDeferred);
                if (kids == null) return null;
                out.add(new MenuItem(
                        kind,
                        id,
                        opts,
                        STATE_OFF,
                        elemSize,
                        hasColor != 0 ? rawColor : null,
                        rendering,
                        title,
                        sub,
                        icon,
                        Collections.unmodifiableList(kids)));
            } else if (kind == KIND_SEPARATOR) {
                out.add(new MenuItem(
                        kind, 0, 0, STATE_OFF, ELEMENT_SIZE_DEFAULT, null, ICON_RENDERING_AUTOMATIC,
                        "", "", "", Collections.emptyList()));
            } else if (kind == KIND_DEFERRED) {
                if (!allowDeferred || pos[0] >= totalWords) return null;
                final int defId = buf.getInt(pos[0] * 4);
                pos[0]++;
                out.add(new MenuItem(
                        kind, defId, 0, STATE_OFF, ELEMENT_SIZE_DEFAULT, null, ICON_RENDERING_AUTOMATIC,
                        "", "", "", Collections.emptyList()));
            } else {
                return null;
            }
        }
        return out;
    }

    private static String readStr(ByteBuffer buf, int totalWords, int[] pos) {
        if (pos[0] >= totalWords) return null;
        final int byteLen = buf.getInt(pos[0] * 4);
        pos[0]++;
        if (byteLen < 0 || byteLen > MAX_STR_BYTES) return null;
        final int strWords = (byteLen + 3) / 4;
        if (strWords > totalWords - pos[0]) return null;
        final int start = pos[0] * 4;
        final int paddedEnd = start + strWords * 4;
        for (int i = start + byteLen; i < paddedEnd; i++) {
            if (buf.get(i) != 0) return null;
        }
        final byte[] bytes = new byte[byteLen];
        for (int i = 0; i < byteLen; i++) {
            bytes[i] = buf.get(start + i);
        }
        try {
            final String decoded = StandardCharsets.UTF_8
                    .newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT)
                    .decode(ByteBuffer.wrap(bytes))
                    .toString();
            pos[0] += strWords;
            return decoded;
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    public static float minWidthDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_MIN_WIDTH_PX;
    }

    public static float maxWidthDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_MAX_WIDTH_PX;
    }

    public static float itemHeightDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_ITEM_HEIGHT_PX;
    }

    public static float touchItemHeightDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_TOUCH_ITEM_HEIGHT_PX;
    }

    public static float separatorHeightDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_SEPARATOR_HEIGHT_PX;
    }

    public static float cornerRadiusDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_CORNER_RADIUS_PX;
    }

    public static float paddingYDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_PADDING_Y_PX;
    }

    public static float paddingXDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_PADDING_X_PX;
    }

    public static float viewportMarginDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_VIEWPORT_MARGIN_PX;
    }

    public static int longPressMs() {
        return NvContextMenuPolicy.CONTEXT_MENU_LONG_PRESS_MS;
    }

    public static float previewDefaultRadiusDp() {
        return (float) NvContextMenuPolicy.CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX;
    }

    public static float disabledAlpha() {
        return NvContextMenuPolicy.CONTEXT_MENU_DISABLED_ALPHA_PCT / 100.0f;
    }

    public static int bgRgba(boolean dark) {
        return (int) (dark ? NvContextMenuPolicy.CONTEXT_MENU_DARK_BG_RGBA : NvContextMenuPolicy.CONTEXT_MENU_BG_RGBA);
    }

    public static int borderRgba(boolean dark) {
        return (int) (dark ? NvContextMenuPolicy.CONTEXT_MENU_DARK_BORDER_RGBA : NvContextMenuPolicy.CONTEXT_MENU_BORDER_RGBA);
    }

    public static int textRgba(boolean dark) {
        return (int) (dark ? NvContextMenuPolicy.CONTEXT_MENU_DARK_TEXT_RGBA : NvContextMenuPolicy.CONTEXT_MENU_TEXT_RGBA);
    }

    public static int subtitleRgba(boolean dark) {
        return (int) (dark ? NvContextMenuPolicy.CONTEXT_MENU_DARK_SUBTITLE_RGBA : NvContextMenuPolicy.CONTEXT_MENU_SUBTITLE_RGBA);
    }

    public static int hoverBgRgba(boolean dark) {
        return (int) (dark ? NvContextMenuPolicy.CONTEXT_MENU_DARK_HOVER_BG_RGBA : NvContextMenuPolicy.CONTEXT_MENU_HOVER_BG_RGBA);
    }

    public static int separatorRgba(boolean dark) {
        return (int) (dark ? NvContextMenuPolicy.CONTEXT_MENU_DARK_SEPARATOR_RGBA : NvContextMenuPolicy.CONTEXT_MENU_SEPARATOR_RGBA);
    }

    public static int backdropRgba(boolean dark) {
        return (int) (dark ? NvContextMenuPolicy.CONTEXT_MENU_DARK_BACKDROP_RGBA : NvContextMenuPolicy.CONTEXT_MENU_BACKDROP_RGBA);
    }
}
