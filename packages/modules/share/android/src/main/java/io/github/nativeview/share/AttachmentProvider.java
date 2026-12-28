package io.github.nativeview.share;

import io.github.nativeview.share.generated.NvSharePolicy;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.FileChannel;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.TimeUnit;
import java.util.regex.Pattern;

/** Only the exact content URI granted to a chooser recipient can open the cached file.
 * No untrusted display name is ever interpreted as a filesystem path. */
public final class AttachmentProvider extends ContentProvider {
    private static final Pattern NAME = Pattern.compile(
            "[<>:\"/\\\\|?*]|[. ]$|^(con|prn|aux|nul|(com|lpt)[0-9\\u00b9\\u00b2\\u00b3])( *\\.|$)",
            Pattern.CASE_INSENSITIVE);
    private static final Pattern MIME = Pattern.compile("[A-Za-z0-9!#$&^_.+-]{1,127}/[A-Za-z0-9!#$&^_.+-]{1,127}");
    private static final Pattern KEY = Pattern.compile("[0-9a-f-]{36}");

    private static File root(Context context) { return new File(context.getCacheDir(), "nv-share"); }

    static boolean isValid(String name, String mime) {
        return ShareValidator.isValidFilePath(name)
                && ShareValidator.utf8Length(name) <= NvSharePolicy.MAX_SHARE_FILE_NAME_BYTES
                && !NAME.matcher(name).find()
                && mime != null && MIME.matcher(mime).matches();
    }

    static String stage(Context context, String name, String mime, ByteBuffer bytes) throws IOException {
        if (!isValid(name, mime)) throw new IllegalArgumentException("Invalid attachment");
        File dir = root(context);
        if (!dir.mkdirs() && !dir.isDirectory()) throw new IOException("Share cache unavailable");
        File[] entries = dir.listFiles();
        long cutoff = System.currentTimeMillis() - TimeUnit.DAYS.toMillis(1);
        if (entries != null) {
            for (File old : entries) if (old.lastModified() < cutoff) old.delete();
        }
        File file = new File(dir, UUID.randomUUID().toString());
        if (!file.createNewFile()) throw new IOException("Share cache collision");
        try (FileChannel out = new FileOutputStream(file).getChannel()) {
            while (bytes.hasRemaining()) out.write(bytes);
        } catch (IOException e) {
            file.delete();
            throw e;
        }
        return new Uri.Builder().scheme("content").authority(context.getPackageName() + ".nv.share")
                .appendPath(file.getName()).appendPath(mime).appendPath(name).build().toString();
    }

    static void discard(Context context, String staged) {
        if (staged == null) return;
        List<String> parts = Uri.parse(staged).getPathSegments();
        if (parts.size() == 3 && KEY.matcher(parts.get(0)).matches()) {
            new File(root(context), parts.get(0)).delete();
        }
    }

    private File resolve(Uri uri) {
        List<String> parts = uri.getPathSegments();
        if (parts.size() != 3 || !KEY.matcher(parts.get(0)).matches() ||
                !MIME.matcher(parts.get(1)).matches() || getContext() == null) return null;
        File file = new File(root(getContext()), parts.get(0));
        return file.isFile() ? file : null;
    }

    @Override public boolean onCreate() { return true; }
    @Override public String getType(Uri uri) { return resolve(uri) == null ? null : uri.getPathSegments().get(1); }
    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        File file = resolve(uri);
        if (file == null || !"r".equals(mode)) throw new FileNotFoundException();
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
    }
    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] args, String order) {
        File file = resolve(uri);
        if (file == null) return null;
        if (projection == null) projection = new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        MatrixCursor cursor = new MatrixCursor(projection, 1);
        MatrixCursor.RowBuilder row = cursor.newRow();
        for (String column : projection) {
            if (OpenableColumns.DISPLAY_NAME.equals(column)) row.add(uri.getLastPathSegment());
            else if (OpenableColumns.SIZE.equals(column)) row.add(file.length());
            else row.add(null);
        }
        return cursor;
    }
    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) { throw new UnsupportedOperationException(); }
}
