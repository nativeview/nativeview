package io.github.nativeview.share;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * Pure Android SDK share sheet host (zero AndroidX) built on {@link Intent#ACTION_SEND},
 * {@link Intent#ACTION_SEND_MULTIPLE}, and {@link Intent#createChooser(Intent, CharSequence)}.
 *
 * <p>On Android API 24+, file shares must use {@code content://} URIs (raw {@code file://} URIs
 * or bare filesystem paths are rejected with {@link #STATUS_INVALID_ARG} instead of crashing with
 * {@code FileUriExposedException}).
 */
public final class NativeShareHost {
    public static final int STATUS_OK = 0;
    public static final int STATUS_UNSUPPORTED = -2;
    public static final int STATUS_PERMISSION_DENIED = -3;
    public static final int STATUS_INVALID_ARG = -4;
    public static final int STATUS_CANCELLED = -6;
    public static final int STATUS_IO_ERROR = -7;
    public static final int STATUS_INTERNAL_ERROR = -8;

    public static final int OUTCOME_COMPLETED = 1;
    public static final int OUTCOME_DISMISSED = 2;

    private final Context appContext;

    public NativeShareHost(Context context) {
        if (context == null) {
            throw new IllegalArgumentException("context must not be null");
        }
        Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
    }

    /**
     * Checks via {@link PackageManager#resolveActivity(Intent, int)} whether at least one
     * share target can handle {@link Intent#ACTION_SEND} for plain text.
     */
    public boolean canShare() {
        PackageManager pm = appContext.getPackageManager();
        if (pm == null) return false;
        Intent probe = new Intent(Intent.ACTION_SEND);
        probe.setType("text/plain");
        return resolveActivityCompat(pm, probe);
    }

    /**
     * Builds the validated Android chooser {@link Intent} for the supplied payload, or returns
     * {@code null} when the payload is invalid or contains disallowed raw {@code file://} paths.
     */
    public Intent buildChooserIntent(
            String title,
            String text,
            String url,
            List<String> filePaths,
            String subject) {
        if (!ShareValidator.isValidPayload(title, text, url, filePaths, subject)) {
            return null;
        }

        ArrayList<Uri> streamUris = new ArrayList<>();
        if (filePaths != null && !filePaths.isEmpty()) {
            for (String raw : filePaths) {
                String lower = raw.toLowerCase(Locale.ROOT);
                // Enforce content:// URIs on API 24+ so FileUriExposedException is never thrown.
                if (!lower.startsWith("content://")) {
                    return null;
                }
                Uri parsed = Uri.parse(raw);
                if (parsed == null || !"content".equalsIgnoreCase(parsed.getScheme())) {
                    return null;
                }
                streamUris.add(parsed);
            }
        }

        final Intent sendIntent;
        if (streamUris.size() > 1) {
            sendIntent = new Intent(Intent.ACTION_SEND_MULTIPLE);
            sendIntent.setType("*/*");
            sendIntent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, streamUris);
            sendIntent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        } else if (streamUris.size() == 1) {
            sendIntent = new Intent(Intent.ACTION_SEND);
            sendIntent.setType("*/*");
            sendIntent.putExtra(Intent.EXTRA_STREAM, streamUris.get(0));
            sendIntent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        } else {
            sendIntent = new Intent(Intent.ACTION_SEND);
            sendIntent.setType("text/plain");
        }

        String combinedText = combineTextAndUrl(text, url);
        if (combinedText != null) {
            sendIntent.putExtra(Intent.EXTRA_TEXT, combinedText);
        }
        String effectiveSubject = (subject != null && !subject.isEmpty()) ? subject : title;
        if (effectiveSubject != null && !effectiveSubject.isEmpty()) {
            sendIntent.putExtra(Intent.EXTRA_SUBJECT, effectiveSubject);
        }
        if (title != null && !title.isEmpty()) {
            sendIntent.putExtra(Intent.EXTRA_TITLE, title);
        }

        CharSequence chooserTitle = (title != null && !title.isEmpty()) ? title : null;
        return Intent.createChooser(sendIntent, chooserTitle);
    }

    /**
     * Launches the native Android share chooser using {@code activity} when attached (via
     * {@link Activity#startActivityForResult(Intent, int)} if {@code requestCode > 0}), or
     * falls back to {@code appContext} with {@link Intent#FLAG_ACTIVITY_NEW_TASK}.
     */
    public int launchShare(
            Activity activity,
            int requestCode,
            String title,
            String text,
            String url,
            List<String> filePaths,
            String subject) {
        if (!ShareValidator.isValidPayload(title, text, url, filePaths, subject)) {
            return STATUS_INVALID_ARG;
        }
        Intent chooser = buildChooserIntent(title, text, url, filePaths, subject);
        if (chooser == null) {
            return STATUS_INVALID_ARG;
        }
        PackageManager pm = appContext.getPackageManager();
        if (pm == null || !resolveActivityCompat(pm, chooser)) {
            return STATUS_UNSUPPORTED;
        }
        try {
            if (activity != null && !activity.isFinishing() && !activity.isDestroyed()) {
                if (requestCode > 0) {
                    activity.startActivityForResult(chooser, requestCode);
                } else {
                    activity.startActivity(chooser);
                }
            } else {
                chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                appContext.startActivity(chooser);
            }
            return STATUS_OK;
        } catch (ActivityNotFoundException e) {
            return STATUS_UNSUPPORTED;
        } catch (SecurityException e) {
            return STATUS_PERMISSION_DENIED;
        } catch (Throwable t) {
            return STATUS_IO_ERROR;
        }
    }

    public static String combineTextAndUrl(String text, String url) {
        boolean hasText = text != null && ShareValidator.hasVisibleContent(text);
        boolean hasUrl = url != null && !url.isEmpty();
        if (hasText && hasUrl) {
            return text + "\n" + url;
        }
        if (hasText) return text;
        if (hasUrl) return url;
        return null;
    }

    @SuppressWarnings("deprecation")
    private static boolean resolveActivityCompat(PackageManager pm, Intent intent) {
        if (Build.VERSION.SDK_INT >= 33) {
            return pm.resolveActivity(intent, PackageManager.ResolveInfoFlags.of(0L)) != null;
        }
        return pm.resolveActivity(intent, 0) != null;
    }
}
