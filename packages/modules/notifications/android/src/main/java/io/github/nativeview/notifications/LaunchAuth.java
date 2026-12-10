package io.github.nativeview.notifications;

import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.util.Base64;

import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.security.SecureRandom;

import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;

/**
 * Authenticates notification launch intents. The launch Activity is exported, so any app can send
 * it an intent carrying the launch extras; only intents whose HMAC-SHA256 (keyed by a per-install
 * 256-bit secret kept in private preferences) matches their payload are dispatched.
 */
final class LaunchAuth {
    private LaunchAuth() {}

    private static final String PREFS = "nv_notifications_secret";
    private static final String KEY_SECRET = "launch_hmac_key";
    private static final String ALGORITHM = "HmacSHA256";
    private static final Object LOCK = new Object();
    private static volatile byte[] cached;

    private static byte[] secret(Context ctx) {
        byte[] key = cached;
        if (key != null) return key;
        synchronized (LOCK) {
            if (cached != null) return cached;
            final SharedPreferences prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
            final String stored = prefs.getString(KEY_SECRET, null);
            key = stored != null ? Base64.decode(stored, Base64.NO_WRAP) : null;
            if (key == null || key.length != 32) {
                key = new byte[32];
                new SecureRandom().nextBytes(key);
                prefs.edit().putString(KEY_SECRET, Base64.encodeToString(key, Base64.NO_WRAP)).commit();
            }
            cached = key;
            return key;
        }
    }

    /** Attaches the payload MAC; call after every payload extra is set. */
    static void sign(Context ctx, Intent intent) {
        intent.putExtra(NotificationActionReceiver.EXTRA_AUTH, mac(ctx, intent));
    }

    /**
     * Verifies and strips the MAC. Requires a non-zero nonce; comparison is constant-time.
     */
    static boolean verify(Context ctx, Intent intent) {
        final byte[] presented = intent.getByteArrayExtra(NotificationActionReceiver.EXTRA_AUTH);
        intent.removeExtra(NotificationActionReceiver.EXTRA_AUTH);
        if (presented == null || intent.getLongExtra(NotificationActionReceiver.EXTRA_NONCE, 0L) == 0L) {
            return false;
        }
        return MessageDigest.isEqual(presented, mac(ctx, intent));
    }

    private static byte[] mac(Context ctx, Intent intent) {
        try {
            final Mac mac = Mac.getInstance(ALGORITHM);
            mac.init(new SecretKeySpec(secret(ctx), ALGORITHM));
            field(mac, intent.getStringExtra(NotificationActionReceiver.EXTRA_ID));
            field(mac, intent.getStringExtra(NotificationActionReceiver.EXTRA_ACTION_ID));
            field(mac, Integer.toString(intent.getIntExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, -1)));
            field(mac, Long.toString(intent.getLongExtra(NotificationActionReceiver.EXTRA_NONCE, 0L)));
            field(mac, intent.getStringExtra(NotificationActionReceiver.EXTRA_URL));
            field(mac, Boolean.toString(intent.getBooleanExtra(NotificationActionReceiver.EXTRA_IS_REMOTE, false)));
            field(mac, Boolean.toString(intent.getBooleanExtra(NotificationActionReceiver.EXTRA_FOREGROUND, true)));
            fields(mac, intent.getStringArrayExtra(NotificationActionReceiver.EXTRA_DATA_KEYS));
            fields(mac, intent.getStringArrayExtra(NotificationActionReceiver.EXTRA_DATA_VALUES));
            return mac.doFinal();
        } catch (GeneralSecurityException e) {
            throw new IllegalStateException("HmacSHA256 unavailable", e);
        }
    }

    /** Length-prefixed, null-distinguishing field encoding (no ambiguity between fields). */
    private static void field(Mac mac, String value) {
        if (value == null) {
            mac.update((byte) 0);
            return;
        }
        final byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        mac.update((byte) 1);
        mac.update(new byte[] {
                (byte) (bytes.length >>> 24), (byte) (bytes.length >>> 16), (byte) (bytes.length >>> 8), (byte) bytes.length,
        });
        mac.update(bytes);
    }

    private static void fields(Mac mac, String[] values) {
        if (values == null) {
            field(mac, null);
            return;
        }
        field(mac, Integer.toString(values.length));
        for (String v : values) field(mac, v);
    }
}
