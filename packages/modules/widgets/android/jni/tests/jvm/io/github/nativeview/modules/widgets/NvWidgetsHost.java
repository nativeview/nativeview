package io.github.nativeview.modules.widgets;

import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.DirectException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * Pure-JVM test harness for {@code jni/Host.cpp} under {@code java -Xcheck:jni}.
 *
 * <p>Mirrors the exact static JNI callback signatures of production {@code NvWidgetsHost} so
 * {@code WidgetsJniTest} verifies live C++ ({@code WidgetsHybridSpec.generated.hpp} +
 * {@code Host.cpp}) to Java ({@code WidgetWireCodec}) wire parity without Android framework stubs.
 */
public final class NvWidgetsHost {
    public static final List<String> reloadKinds = new ArrayList<>();
    public static final List<WidgetTypes.LiveActivityStartRequest> starts = new ArrayList<>();
    public static final List<WidgetTypes.LiveActivityUpdateRequest> updates = new ArrayList<>();
    public static final List<WidgetTypes.LiveActivityEndRequest> ends = new ArrayList<>();

    private NvWidgetsHost() {}

    public static void resetTestState() {
        reloadKinds.clear();
        starts.clear();
        updates.clear();
        ends.clear();
    }

    public static native int nativeRegisterHost();

    public static native void nativeUnregisterHost();

    public static native void nativeEmitWidgetsChanged();

    public static native void nativeEmitLiveActivityAction(String activityId, String actionId, String url);

    static int reloadTimelinesFromNative(long surfaceToken, byte[] kindUtf8) {
        reloadKinds.add(kindUtf8 == null ? null : new String(kindUtf8, StandardCharsets.UTF_8));
        return WireCodec.ModStatus.OK.code;
    }

    static String[] activeWidgetsFromNative(long surfaceToken) {
        return new String[] {
                "todos",
                Integer.toString(WidgetTypes.WidgetFamily.SYSTEM_MEDIUM),
                "42",
                "work"
        };
    }

    static String sharedContainerDirFromNative(long surfaceToken) {
        return "/tmp/nv-widgets-host-jni";
    }

    static String startLiveActivityFromNative(long surfaceToken, byte[] requestWireBytes, int[] outStatus) {
        try {
            final WidgetTypes.LiveActivityStartRequest req =
                    WidgetWireCodec.decodeLiveActivityStartRequest(requestWireBytes);
            if ("deny".equals(req.kind)) {
                throw new SecurityException("POST_NOTIFICATIONS denied");
            }
            starts.add(req);
            if (outStatus != null && outStatus.length > 0) {
                outStatus[0] = WireCodec.ModStatus.OK.code;
            }
            return req.kind + ":" + req.instanceId;
        } catch (DirectException e) {
            if (outStatus != null && outStatus.length > 0) outStatus[0] = e.statusCode();
            return e.getMessage();
        } catch (SecurityException e) {
            if (outStatus != null && outStatus.length > 0) outStatus[0] = WireCodec.ModStatus.PERMISSION_DENIED.code;
            return e.getMessage();
        } catch (Throwable t) {
            if (outStatus != null && outStatus.length > 0) outStatus[0] = WireCodec.ModStatus.INTERNAL_ERROR.code;
            return t.getMessage();
        }
    }

    static int updateLiveActivityFromNative(long surfaceToken, byte[] requestWireBytes) {
        try {
            final WidgetTypes.LiveActivityUpdateRequest req =
                    WidgetWireCodec.decodeLiveActivityUpdateRequest(requestWireBytes);
            if ("missing".equals(req.activityId)) {
                return WireCodec.ModStatus.NOT_FOUND.code;
            }
            updates.add(req);
            return WireCodec.ModStatus.OK.code;
        } catch (DirectException e) {
            return e.statusCode();
        } catch (SecurityException e) {
            return WireCodec.ModStatus.PERMISSION_DENIED.code;
        } catch (Throwable t) {
            return WireCodec.ModStatus.INTERNAL_ERROR.code;
        }
    }

    static int endLiveActivityFromNative(long surfaceToken, byte[] requestWireBytes) {
        try {
            final WidgetTypes.LiveActivityEndRequest req =
                    WidgetWireCodec.decodeLiveActivityEndRequest(requestWireBytes);
            if ("stale".equals(req.activityId)) {
                return WireCodec.ModStatus.INVALID_ARG.code;
            }
            ends.add(req);
            return WireCodec.ModStatus.OK.code;
        } catch (DirectException e) {
            return e.statusCode();
        } catch (SecurityException e) {
            return WireCodec.ModStatus.PERMISSION_DENIED.code;
        } catch (Throwable t) {
            return WireCodec.ModStatus.INTERNAL_ERROR.code;
        }
    }

    static byte[] liveActivityCapabilitiesFromNative(long surfaceToken) {
        return WidgetWireCodec.encodeLiveActivityCapabilities(
                new LiveUpdateTypes.LiveActivityCapabilities(true, true, true, true, true));
    }

    static byte[] activeLiveActivitiesFromNative(long surfaceToken) {
        final List<LiveUpdateTypes.ActiveLiveActivityInfo> out = new ArrayList<>();
        out.add(new LiveUpdateTypes.ActiveLiveActivityInfo("daytime:berlin", "daytime", 2L, true));
        return WidgetWireCodec.encodeActiveLiveActivities(out);
    }
}
