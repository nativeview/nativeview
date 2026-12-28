import NativeViewFontsApple

func registerBrandFont(path: String) async throws -> RegisteredFont {
    // #region register
    let font = try await FontsClient().registerFile(family: "Brand Sans", path: path)
    // #endregion register
    return font
}
