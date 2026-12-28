package io.github.nativeview.fonts.example

import io.github.nativeview.hybrid.*

suspend fun registerBrandFont(path: String): RegisteredFont {
    // #region register
    val font = FontsClient().registerFile("Brand Sans", path)
    // #endregion register
    return font
}
