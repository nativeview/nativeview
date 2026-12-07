package io.github.nativeview.modules.nativecomponent;

import android.content.Context;
import android.graphics.drawable.GradientDrawable;
import android.util.Log;
import android.view.Gravity;
import android.widget.TextView;

import io.github.nativeview.host.Key64;
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentPolicy;
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Shared {@code nv.native_component} helpers of the Android Views and Compose leaves: the placeholder
 * of unregistered names (label, colors, one diagnostic per name) and the props resource copy.
 */
public final class NvNativeComponentSupport {
    private static final String TAG = "NvNativeComponent";
    private static final byte[] NO_PROPS = new byte[0];
    private static final Set<String> WARNED = ConcurrentHashMap.newKeySet();

    private NvNativeComponentSupport() {}

    /** Text every host shows (and logs once per name) for a component no factory is registered for. */
    public static String label(String name) {
        return "Unregistered native component: " + name;
    }

    /** Logs {@link #label} once per {@code name} per process; {@code true} when this call logged. */
    public static boolean warnOnce(String name) {
        if (!WARNED.add(name)) return false;
        Log.w(TAG, label(name));
        return true;
    }

    /** Placeholder fill as an Android ARGB color. */
    public static int fillArgb() {
        return argb(NvNativeComponentPolicy.NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA);
    }

    /** Placeholder border and label color as an Android ARGB color. */
    public static int strokeArgb() {
        return argb(NvNativeComponentPolicy.NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA);
    }

    /** Converts a packed engine {@code Rgba} word ({@code r | g << 8 | b << 16 | a << 24}) to Android ARGB. */
    public static int argb(long rgba) {
        final int r = (int) (rgba & 0xFF), g = (int) ((rgba >>> 8) & 0xFF);
        final int b = (int) ((rgba >>> 16) & 0xFF), a = (int) ((rgba >>> 24) & 0xFF);
        return a << 24 | r << 16 | g << 8 | b;
    }

    /** The placeholder view: {@code label} centered in a magenta-tinted box with a {@code density}-scaled border. */
    public static TextView create(Context context, String label, float density) {
        final TextView view = new TextView(context);
        view.setText(label);
        view.setGravity(Gravity.CENTER);
        view.setTextColor(strokeArgb());
        final GradientDrawable box = new GradientDrawable();
        box.setColor(fillArgb());
        box.setStroke(Math.max(1, Math.round(density)), strokeArgb());
        view.setBackground(box);
        return view;
    }

    /**
     * Unwraps a {@code NativeComponentProps} {@code FlatResource} blob
     * ({@code [u32 byte_len, payload, 0-pad to 4 B]}) when {@code kind} is the
     * {@code nv.native_component} props kind and it passes Rust {@code NativeComponentProps::validate};
     * else empty props.
     */
    public static byte[] props(Key64 kind, ByteBuffer bytes) {
        if (bytes == null || !NativeComponent.PROPS_RESOURCE_KIND.equals(kind)) return NO_PROPS;
        final int rem = bytes.remaining();
        if (rem < 4 || (rem & 3) != 0) return NO_PROPS;
        final ByteBuffer dup = bytes.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int len = dup.getInt();
        if (len <= 0 || len > NvNativeComponentPolicy.NATIVE_COMPONENT_MAX_PROPS_BYTES) return NO_PROPS;
        final int padded = (len + 3) & ~3;
        if (rem != 4 + padded) return NO_PROPS;
        final byte[] out = new byte[len];
        dup.get(out);
        for (int i = len; i < padded; i++) {
            if (dup.get() != 0) return NO_PROPS;
        }
        return out;
    }

    /**
     * Wraps raw {@code NvBinValue} props bytes into the 4-byte-aligned {@code FlatResource} wire
     * layout ({@code [u32 byte_len, payload, 0-pad to 4 B]}) produced by Rust
     * {@code NativeComponentProps::write_words}.
     */
    public static byte[] encodePropsWords(byte[] raw) {
        if (raw == null || raw.length > NvNativeComponentPolicy.NATIVE_COMPONENT_MAX_PROPS_BYTES) {
            return NO_PROPS;
        }
        final int padded = (raw.length + 3) & ~3;
        final ByteBuffer out = ByteBuffer.allocate(4 + padded).order(ByteOrder.LITTLE_ENDIAN);
        out.putInt(raw.length);
        out.put(raw);
        return out.array();
    }
}
