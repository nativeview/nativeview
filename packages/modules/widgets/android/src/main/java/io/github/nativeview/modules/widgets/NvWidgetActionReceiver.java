package io.github.nativeview.modules.widgets;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.widget.RemoteViews;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.SocketTimeoutException;
import java.net.URL;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;

/**
 * Zero-AndroidX {@link BroadcastReceiver} handling interactive widget actions and toggles.
 *
 * <p>Enforces:
 * <ul>
 *   <li>Checks {@code intent.hasExtra(RemoteViews.EXTRA_CHECKED)} strictly BEFORE falling back to
 *       the baked {@link #EXTRA_TARGET_VALUE} so API 31+ {@code CompoundButton} toggles honor the
 *       OS-delivered checked state while API 24–30 buttons honor the baked target.
 *   <li>On {@link WidgetTypes.WidgetActionResult.Kind#PERFORM_HTTP}, uses {@link #goAsync()} + a
 *       background {@link Executor} + OS-native {@link HttpURLConnection}, reporting the response
 *       (or error/timeout for rollback) to {@code completeHttpAction}, reloading the affected
 *       widget kind, and ALWAYS calling {@code pendingResult.finish()} inside {@code finally}.
 * </ul>
 */
public final class NvWidgetActionReceiver extends BroadcastReceiver {
    public static final String ACTION_WIDGET_DISPATCH = "io.github.nativeview.modules.widgets.ACTION_DISPATCH";
    public static final String EXTRA_WIDGET_ID = "io.github.nativeview.widgets.WIDGET_ID";
    public static final String EXTRA_ACTION_ID = "io.github.nativeview.widgets.ACTION_ID";
    public static final String EXTRA_SCHEMA_HASH = "io.github.nativeview.widgets.SCHEMA_HASH";
    public static final String EXTRA_ACTION_FLAGS = "io.github.nativeview.widgets.ACTION_FLAGS";
    public static final String EXTRA_ACTION_CODEC = "io.github.nativeview.widgets.ACTION_CODEC";
    public static final String EXTRA_ROUTE = "io.github.nativeview.widgets.ROUTE";
    public static final String EXTRA_PAYLOAD = "io.github.nativeview.widgets.PAYLOAD";
    public static final String EXTRA_TARGET_VALUE = "io.github.nativeview.widgets.TARGET_VALUE";

    // Keep connect + read strictly inside Android's 10s BroadcastReceiver.goAsync() ANR window.
    private static final int CONNECT_TIMEOUT_MS = 3_000;
    private static final int READ_TIMEOUT_MS = 4_500;
    private static final int MAX_HTTP_RESPONSE_BYTES = 64 * 1024;

    /** Pluggable HTTP transport for {@code PerformHttp} actions (defaults to {@link HttpURLConnection}). */
    @FunctionalInterface
    public interface HttpTransport {
        HttpResponse execute(String baseUrl, String method, String path, String contentType, byte[] body);
    }

    /** Outcome of one OS-native HTTP request executed for a widget RPC action. */
    public static final class HttpResponse {
        public final int statusCode;
        public final int errorKind;
        public final byte[] body;

        public HttpResponse(int statusCode, int errorKind, byte[] body) {
            this.statusCode = statusCode;
            this.errorKind = errorKind;
            this.body = body == null ? new byte[0] : body;
        }
    }

    private static volatile String configuredBaseUrl = "";
    private static volatile HttpTransport httpTransport = NvWidgetActionReceiver::executeUrlConnection;
    private static volatile Executor backgroundExecutor = Executors.newFixedThreadPool(4, r -> {
        final Thread t = new Thread(r, "nv-widget-http");
        t.setDaemon(true);
        return t;
    });

    /** Sets the base origin URL prepended to relative {@code PerformHttp.path} values (e.g. {@code "https://api.example.com"}). */
    public static void setBaseUrl(String baseUrl) {
        configuredBaseUrl = baseUrl == null ? "" : baseUrl.trim();
    }

    /** Overrides the HTTP transport (pass {@code null} to restore default {@link HttpURLConnection}). */
    public static void setHttpTransport(HttpTransport transport) {
        httpTransport = transport != null ? transport : NvWidgetActionReceiver::executeUrlConnection;
    }

    /** Overrides the background executor used for {@code goAsync()} HTTP execution (useful for deterministic tests). */
    public static void setBackgroundExecutor(Executor executor) {
        if (executor != null) {
            backgroundExecutor = executor;
        }
    }

    /**
     * Resolves the runtime toggle target value from {@code intent}: checks
     * {@code intent.hasExtra(RemoteViews.EXTRA_CHECKED)} FIRST before falling back to the baked
     * {@link #EXTRA_TARGET_VALUE}.
     */
    public static Boolean resolveToggleValue(Intent intent, int actionFlags) {
        if ((actionFlags & WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL) == 0) {
            return null;
        }
        if (intent.hasExtra(RemoteViews.EXTRA_CHECKED)) {
            return intent.getBooleanExtra(RemoteViews.EXTRA_CHECKED, false);
        }
        if (intent.hasExtra(EXTRA_TARGET_VALUE)) {
            return intent.getBooleanExtra(EXTRA_TARGET_VALUE, false);
        }
        return null;
    }

    @Override
    public void onReceive(Context context, Intent intent) {
        if (context == null || intent == null || !intent.hasExtra(EXTRA_ACTION_ID)) return;

        final NvWidgetsNativeBridge.Backend backend = NvWidgetsNativeBridge.backend();
        backend.configureContainer(NvWidgetsHost.resolveSharedContainerDir(context));

        final long actionId = intent.getLongExtra(EXTRA_ACTION_ID, 0L);
        final long schemaHash = intent.getLongExtra(EXTRA_SCHEMA_HASH, 0L);
        final int actionFlags = intent.getIntExtra(EXTRA_ACTION_FLAGS, 0);
        final byte[] payload = intent.getByteArrayExtra(EXTRA_PAYLOAD);
        final Boolean toggleValue = resolveToggleValue(intent, actionFlags);

        final WidgetTypes.WidgetActionRequest req = new WidgetTypes.WidgetActionRequest(
                actionId,
                schemaHash,
                payload != null ? payload : new byte[0],
                toggleValue,
                0L);
        final int[] status = new int[1];
        final byte[] resultBytes = backend.dispatchAction(WidgetWireCodec.encodeActionRequest(req), status);
        if (status[0] != NvRuntimeAbi.STATUS_OK || resultBytes == null) {
            return;
        }

        final WidgetTypes.WidgetActionResult result = WidgetWireCodec.decodeActionResult(resultBytes);
        final NvWidgetsHost host = new NvWidgetsHost(context);
        switch (result.kind) {
            case COMPLETED:
                if (result.reloadKind != null && !result.reloadKind.isEmpty()) {
                    host.reloadTimelines(0L, result.reloadKind);
                }
                break;
            case SCHEMA_MISMATCH:
                host.reloadTimelines(0L, result.reloadKind);
                break;
            case OPEN_APP: {
                final int widgetId = intent.getIntExtra(EXTRA_WIDGET_ID, android.appwidget.AppWidgetManager.INVALID_APPWIDGET_ID);
                if (widgetId != android.appwidget.AppWidgetManager.INVALID_APPWIDGET_ID) {
                    host.reloadWidgetId(widgetId);
                }
                openAppRoute(context, result.route);
                break;
            }
            case PERFORM_HTTP:
                handlePerformHttp(context, host, backend, result);
                break;
        }
    }

    private void handlePerformHttp(
            Context context,
            NvWidgetsHost host,
            NvWidgetsNativeBridge.Backend backend,
            WidgetTypes.WidgetActionResult action) {
        if (action.reloadOptimistic) {
            host.reloadTimelines(0L, action.reloadKind);
        }
        final PendingResult pendingResult = goAsync();
        final Context appContext = context.getApplicationContext() != null ? context.getApplicationContext() : context;
        final HttpTransport transport = httpTransport;
        final String baseUrl = configuredBaseUrl;

        try {
            backgroundExecutor.execute(() -> {
                try {
                    final HttpResponse resp = transport.execute(
                            baseUrl, action.method, action.path, action.contentType, action.body());
                    final WidgetTypes.HttpActionCompletion completion = new WidgetTypes.HttpActionCompletion(
                            action.opId,
                            action.reloadKind,
                            resp != null ? resp.statusCode : 0,
                            resp != null ? resp.errorKind : WidgetTypes.HttpCompletionErrorKind.OTHER,
                            resp != null ? resp.body : new byte[0]);
                    final int[] doneStatus = new int[1];
                    final byte[] doneBytes = backend.completeHttpAction(
                            WidgetWireCodec.encodeHttpActionCompletion(completion), doneStatus);
                    String reloadKind = action.reloadKind;
                    if (doneStatus[0] == NvRuntimeAbi.STATUS_OK && doneBytes != null) {
                        final WidgetTypes.WidgetActionResult settled = WidgetWireCodec.decodeActionResult(doneBytes);
                        if (settled.reloadKind != null) {
                            reloadKind = settled.reloadKind;
                        }
                    }
                    new NvWidgetsHost(appContext).reloadTimelines(0L, reloadKind);
                } finally {
                    if (pendingResult != null) {
                        pendingResult.finish();
                    }
                }
            });
        } catch (RuntimeException e) {
            if (pendingResult != null) {
                pendingResult.finish();
            }
            throw e;
        }
    }

    private static void openAppRoute(Context context, String route) {
        if (route == null || route.isEmpty()) return;
        final Intent intent;
        if (route.contains("://")) {
            intent = new Intent(Intent.ACTION_VIEW, Uri.parse(route));
        } else {
            final Intent launch = context.getPackageManager() != null
                    ? context.getPackageManager().getLaunchIntentForPackage(context.getPackageName())
                    : null;
            intent = launch != null ? launch : new Intent(Intent.ACTION_VIEW, Uri.parse(route));
            intent.putExtra(EXTRA_ROUTE, route);
        }
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            context.startActivity(intent);
        } catch (RuntimeException ignored) {
            // No matching activity installed.
        }
    }

    static HttpResponse executeUrlConnection(
            String baseUrl, String method, String path, String contentType, byte[] body) {
        HttpURLConnection conn = null;
        try {
            final String fullUrl = resolveUrl(baseUrl, path);
            conn = (HttpURLConnection) new URL(fullUrl).openConnection();
            conn.setConnectTimeout(CONNECT_TIMEOUT_MS);
            conn.setReadTimeout(READ_TIMEOUT_MS);
            conn.setRequestMethod(method == null || method.isEmpty() ? "POST" : method);
            conn.setUseCaches(false);
            if (contentType != null && !contentType.isEmpty()) {
                conn.setRequestProperty("Content-Type", contentType);
            }
            if (body != null && body.length > 0) {
                conn.setDoOutput(true);
                conn.setFixedLengthStreamingMode(body.length);
                try (OutputStream out = conn.getOutputStream()) {
                    out.write(body);
                }
            }
            final int status = conn.getResponseCode();
            final InputStream stream = status >= 400 ? conn.getErrorStream() : conn.getInputStream();
            final byte[] respBody = readBounded(stream);
            final int errKind = (status == 401 || status == 403)
                    ? WidgetTypes.HttpCompletionErrorKind.AUTH
                    : WidgetTypes.HttpCompletionErrorKind.NONE;
            return new HttpResponse(status, errKind, respBody);
        } catch (SocketTimeoutException e) {
            return new HttpResponse(0, WidgetTypes.HttpCompletionErrorKind.TIMEOUT, new byte[0]);
        } catch (IOException e) {
            return new HttpResponse(0, WidgetTypes.HttpCompletionErrorKind.NETWORK, new byte[0]);
        } catch (RuntimeException e) {
            return new HttpResponse(0, WidgetTypes.HttpCompletionErrorKind.OTHER, new byte[0]);
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    static String resolveUrl(String baseUrl, String path) {
        if (path != null && (path.startsWith("http://") || path.startsWith("https://"))) {
            return path;
        }
        final String base = baseUrl == null ? "" : baseUrl;
        final String p = path == null ? "" : path;
        if (base.endsWith("/") && p.startsWith("/")) {
            return base + p.substring(1);
        }
        if (!base.isEmpty() && !base.endsWith("/") && !p.startsWith("/")) {
            return base + "/" + p;
        }
        return base + p;
    }

    private static byte[] readBounded(InputStream in) throws IOException {
        if (in == null) return new byte[0];
        try (InputStream stream = in) {
            final ByteArrayOutputStream out = new ByteArrayOutputStream();
            final byte[] buf = new byte[4096];
            int total = 0;
            int n;
            while (total < MAX_HTTP_RESPONSE_BYTES
                    && (n = stream.read(buf, 0, Math.min(buf.length, MAX_HTTP_RESPONSE_BYTES - total))) > 0) {
                out.write(buf, 0, n);
                total += n;
            }
            return out.toByteArray();
        }
    }
}
