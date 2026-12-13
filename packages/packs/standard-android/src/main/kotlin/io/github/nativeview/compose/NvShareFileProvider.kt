package io.github.nativeview.compose

import android.content.Context
import androidx.core.content.FileProvider
import io.github.nativeview.share.NativeShareHost

/** Read grants for individual files explicitly staged under cacheDir/nv_share. */
class NvShareFileProvider : FileProvider() {
    internal companion object {
        fun host(context: Context): NativeShareHost {
            val app = context.applicationContext ?: context
            val authority = "${app.packageName}.nativeview.share"
            return NativeShareHost(app) { file ->
                require(file.isFile) { "Expected a staged file" }
                // FileProvider canonicalizes before checking the configured cache root.
                FileProvider.getUriForFile(app, authority, file)
            }
        }
    }
}
