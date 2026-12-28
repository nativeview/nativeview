import CNvAbi
import NativeViewHost

// The generated C structs satisfy the zero-dependency `NativeViewHost` reader protocols unchanged.
extension NvTableView: TableViewABI {}
extension NvNodeRow: NodeRowABI {}
extension NvLayoutRect: LayoutRectABI {}
extension NvScrollOffset: ScrollOffsetABI {}
extension NvTextRun: TextRunABI {}
extension NvParagraphSpan: ParagraphSpanABI {}
extension NvOverlayItem: OverlayItemABI {}
extension NvParamOverride: ParamOverrideABI {}
extension NvSceneView: SceneViewABI {}
extension NvSceneFact: SceneFactABI {}

/// Validated zero-copy reader over the scene borrowed from `scene_acquire`.
public typealias NvScene = SceneReader<NvSceneView>
