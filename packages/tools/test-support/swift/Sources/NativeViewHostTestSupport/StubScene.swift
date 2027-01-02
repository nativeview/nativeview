import NativeViewHost

/// Pure-Swift in-memory `NodeRowABI` stub for unit tests that only depend on `NativeViewHost`.
public struct StubNodeRow: NodeRowABI {
    public var table_set: (UInt32, UInt32, UInt32, UInt32)
    public var parent: UInt32
    public var child_off: UInt32
    public var child_len: UInt32
    public var generation: UInt8
    public var primary_slot: UInt8
    public var effects: UInt8
    public var flags: UInt8

    public init(
        table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0),
        parent: UInt32 = 0,
        child_off: UInt32 = 0,
        child_len: UInt32 = 0,
        generation: UInt8 = 0,
        primary_slot: UInt8 = primarySlotNone,
        effects: UInt8 = 0,
        flags: UInt8 = 0
    ) {
        self.table_set = table_set
        self.parent = parent
        self.child_off = child_off
        self.child_len = child_len
        self.generation = generation
        self.primary_slot = primary_slot
        self.effects = effects
        self.flags = flags
    }
}

public struct StubLayoutRect: LayoutRectABI {
    public var x: Float
    public var y: Float
    public var width: Float
    public var height: Float

    public init(x: Float = 0, y: Float = 0, width: Float = 0, height: Float = 0) {
        self.x = x; self.y = y; self.width = width; self.height = height
    }
}

public struct StubScrollOffset: ScrollOffsetABI {
    public var node_id: UInt32
    public var x: Float
    public var y: Float

    public init(node_id: UInt32 = 0, x: Float = 0, y: Float = 0) {
        self.node_id = node_id; self.x = x; self.y = y
    }
}

public struct StubTextRun: TextRunABI {
    public var text_off: UInt32
    public var text_len: UInt32
    public var node_id: UInt32
    public var color: UInt32
    public var background: UInt32
    public var font_size: Float
    public var letter_spacing: Float
    public var line_height: Float
    public var font_family_off: UInt32
    public var font_family_len: UInt32
    public var font_weight: UInt16
    public var line_height_unit: UInt8
    public var font_style: UInt8
    public var text_decoration: UInt8
    public var text_decoration_style: UInt8
    public var text_decoration_set: UInt8
    public var text_decoration_color: UInt32
    public var text_decoration_thickness: Float
    public var text_underline_offset: Float
    public var run_flags: UInt8
    public var font_family: UInt32
    public var font_variations: UInt32
    public var font_var_off: UInt16
    public var font_var_len: UInt16
    public var font_features: UInt32
    public var font_feat_off: UInt16
    public var font_feat_len: UInt16
    public var baseline_shift: Float

    public init(
        text_off: UInt32 = 0, text_len: UInt32 = 0, node_id: UInt32 = 0,
        color: UInt32 = 0, background: UInt32 = 0, font_size: Float = 0,
        letter_spacing: Float = 0, line_height: Float = 0,
        font_family_off: UInt32 = 0, font_family_len: UInt32 = 0,
        font_weight: UInt16 = 400, line_height_unit: UInt8 = 0,
        font_style: UInt8 = 0, text_decoration: UInt8 = 0, text_decoration_style: UInt8 = 0,
        text_decoration_set: UInt8 = 0, text_decoration_color: UInt32 = 0,
        text_decoration_thickness: Float = 0, text_underline_offset: Float = 0,
        run_flags: UInt8 = 0, font_family: UInt32 = 0,
        font_variations: UInt32 = 0, font_var_off: UInt16 = 0, font_var_len: UInt16 = 0,
        font_features: UInt32 = 0, font_feat_off: UInt16 = 0, font_feat_len: UInt16 = 0,
        baseline_shift: Float = 0
    ) {
        self.text_off = text_off; self.text_len = text_len; self.node_id = node_id
        self.color = color; self.background = background; self.font_size = font_size
        self.letter_spacing = letter_spacing; self.line_height = line_height
        self.font_family_off = font_family_off; self.font_family_len = font_family_len
        self.font_weight = font_weight; self.line_height_unit = line_height_unit
        self.font_style = font_style; self.text_decoration = text_decoration
        self.text_decoration_style = text_decoration_style
        self.text_decoration_set = text_decoration_set
        self.text_decoration_color = text_decoration_color
        self.text_decoration_thickness = text_decoration_thickness
        self.text_underline_offset = text_underline_offset
        self.run_flags = run_flags
        self.font_family = font_family
        self.font_variations = font_variations; self.font_var_off = font_var_off; self.font_var_len = font_var_len
        self.font_features = font_features; self.font_feat_off = font_feat_off; self.font_feat_len = font_feat_len
        self.baseline_shift = baseline_shift
    }
}

public struct StubParagraphSpan: ParagraphSpanABI {
    public var owner_node_id: UInt32
    public var text_off: UInt32
    public var text_len: UInt32
    public var run_off: UInt32
    public var run_len: UInt32
    public var max_lines: UInt32
    public var text_align: UInt8
    public var white_space: UInt8
    public var word_break: UInt8
    public var overflow_wrap: UInt8
    public var base_direction: UInt8
    public var flags: UInt8
    public var full_text_off: UInt32
    public var full_text_len: UInt32

    public init(
        owner_node_id: UInt32 = 0, text_off: UInt32 = 0, text_len: UInt32 = 0,
        run_off: UInt32 = 0, run_len: UInt32 = 0, max_lines: UInt32 = 0,
        text_align: UInt8 = 0, white_space: UInt8 = 0, word_break: UInt8 = 0,
        overflow_wrap: UInt8 = 0, base_direction: UInt8 = 0, flags: UInt8 = 0,
        full_text_off: UInt32 = 0, full_text_len: UInt32 = 0
    ) {
        self.owner_node_id = owner_node_id; self.text_off = text_off; self.text_len = text_len
        self.run_off = run_off; self.run_len = run_len; self.max_lines = max_lines
        self.text_align = text_align; self.white_space = white_space; self.word_break = word_break
        self.overflow_wrap = overflow_wrap; self.base_direction = base_direction; self.flags = flags
        self.full_text_off = full_text_off; self.full_text_len = full_text_len
    }
}

public struct StubOverlayItem: OverlayItemABI {
    public var node_id: UInt32
    public var x: Float
    public var y: Float
    public var width: Float
    public var height: Float
    public var flags: UInt16
    public var layer: UInt8
    public var placement: UInt8
    public var backdrop_color: UInt32
    public var anchor_node_id: UInt32

    public init(
        node_id: UInt32 = 0, x: Float = 0, y: Float = 0, width: Float = 0, height: Float = 0,
        flags: UInt16 = 0, layer: UInt8 = 0, placement: UInt8 = 0,
        backdrop_color: UInt32 = 0, anchor_node_id: UInt32 = 0
    ) {
        self.node_id = node_id; self.x = x; self.y = y; self.width = width; self.height = height
        self.flags = flags; self.layer = layer; self.placement = placement
        self.backdrop_color = backdrop_color; self.anchor_node_id = anchor_node_id
    }
}

public struct StubSceneFact: SceneFactABI {
    public var fact_id: UInt64
    public var stride: UInt32
    public var count: UInt32
    public var data: UnsafePointer<UInt8>!

    public init(fact_id: UInt64, stride: UInt32, count: UInt32, data: UnsafePointer<UInt8>!) {
        self.fact_id = fact_id; self.stride = stride; self.count = count; self.data = data
    }
}

public struct StubTableView: TableViewABI {
    public var key_lo: UInt32
    public var key_hi: UInt32
    public var slot: UInt32
    public var words: UInt32
    public var row_count: UInt32
    public var dirty_count: UInt32
    public var detached_count: UInt32
    public var row_index_dir_len: UInt32
    public var row_index_page_count: UInt32
    public var rows: UnsafePointer<UInt32>!
    public var owners: UnsafePointer<UInt32>!
    public var dirty_owners: UnsafePointer<UInt32>!
    public var detached_owners: UnsafePointer<UInt32>!
    public var row_index_dir: UnsafePointer<UInt32>!
    public var row_index_pages: UnsafePointer<UInt32>!

    public init(
        key_lo: UInt32, key_hi: UInt32, slot: UInt32, words: UInt32,
        row_count: UInt32, dirty_count: UInt32 = 0, detached_count: UInt32 = 0,
        row_index_dir_len: UInt32 = 0, row_index_page_count: UInt32 = 0,
        rows: UnsafePointer<UInt32>!, owners: UnsafePointer<UInt32>! = nil,
        dirty_owners: UnsafePointer<UInt32>! = nil, detached_owners: UnsafePointer<UInt32>! = nil,
        row_index_dir: UnsafePointer<UInt32>! = nil, row_index_pages: UnsafePointer<UInt32>! = nil
    ) {
        self.key_lo = key_lo; self.key_hi = key_hi; self.slot = slot; self.words = words
        self.row_count = row_count; self.dirty_count = dirty_count; self.detached_count = detached_count
        self.row_index_dir_len = row_index_dir_len; self.row_index_page_count = row_index_page_count
        self.rows = rows; self.owners = owners
        self.dirty_owners = dirty_owners; self.detached_owners = detached_owners
        self.row_index_dir = row_index_dir; self.row_index_pages = row_index_pages
    }
}

public struct StubParamOverride: ParamOverrideABI {
    public var node_id: UInt32
    public var kind: UInt32
    public var key: UInt64
    public var values: (Float, Float, Float, Float)

    public init(node_id: UInt32 = 0, kind: UInt32 = 0, key: UInt64 = 0, values: (Float, Float, Float, Float) = (0, 0, 0, 0)) {
        self.node_id = node_id; self.kind = kind; self.key = key; self.values = values
    }
}

public struct StubSceneView: SceneViewABI {
    public typealias Row = StubNodeRow
    public typealias Rect = StubLayoutRect
    public typealias Table = StubTableView
    public typealias Scroll = StubScrollOffset
    public typealias ParagraphSpan = StubParagraphSpan
    public typealias TextRun = StubTextRun
    public typealias OverlayItem = StubOverlayItem
    public typealias Fact = StubSceneFact
    public typealias ParamOverride = StubParamOverride

    public var schema_hash: UInt64
    public var frame_id: UInt64
    public var node_capacity: UInt32
    public var dirty_count: UInt32
    public var removed_count: UInt32
    public var text_slab_len: UInt32
    public var children_slab_len: UInt32
    public var table_count: UInt32
    public var scroll_count: UInt32
    public var scene_epoch: UInt32
    public var dirty_resource_count: UInt32
    public var moved_count: UInt32
    public var paragraph_count: UInt32
    public var paragraph_run_count: UInt32
    public var paragraph_text_len: UInt32
    public var overlay_count: UInt32
    public var text_slab_epoch: UInt64
    public var paragraph_epoch: UInt64
    public var rows: UnsafePointer<Row>!
    public var rects: UnsafePointer<Rect>!
    public var text_slab: UnsafePointer<UInt8>!
    public var children_slab: UnsafePointer<UInt32>!
    public var dirty_indices: UnsafePointer<UInt32>!
    public var removed_ids: UnsafePointer<UInt32>!
    public var tables: UnsafePointer<Table>!
    public var scroll_offsets: UnsafePointer<Scroll>!
    public var dirty_resources: UnsafePointer<UInt32>!
    public var moved_indices: UnsafePointer<UInt32>!
    public var node_to_paragraph: UnsafePointer<UInt32>!
    public var paragraphs: UnsafePointer<ParagraphSpan>!
    public var paragraph_runs: UnsafePointer<TextRun>!
    public var paragraph_text: UnsafePointer<UInt8>!
    public var overlays: UnsafePointer<OverlayItem>!
    public var facts: UnsafePointer<Fact>!
    public var fact_count: UInt32
    public var param_override_count: UInt32
    public var param_overrides: UnsafePointer<ParamOverride>!

    public init(
        schema_hash: UInt64, frame_id: UInt64 = 1, node_capacity: UInt32,
        dirty_count: UInt32 = 0, removed_count: UInt32 = 0, text_slab_len: UInt32 = 0,
        children_slab_len: UInt32 = 0, table_count: UInt32, scroll_count: UInt32 = 0,
        scene_epoch: UInt32 = 1, dirty_resource_count: UInt32 = 0, moved_count: UInt32 = 0,
        paragraph_count: UInt32 = 0, paragraph_run_count: UInt32 = 0, paragraph_text_len: UInt32 = 0,
        overlay_count: UInt32 = 0, text_slab_epoch: UInt64 = 0, paragraph_epoch: UInt64 = 0,
        rows: UnsafePointer<Row>!, rects: UnsafePointer<Rect>!,
        text_slab: UnsafePointer<UInt8>! = nil, children_slab: UnsafePointer<UInt32>! = nil,
        dirty_indices: UnsafePointer<UInt32>! = nil, removed_ids: UnsafePointer<UInt32>! = nil,
        tables: UnsafePointer<Table>!, scroll_offsets: UnsafePointer<Scroll>! = nil,
        dirty_resources: UnsafePointer<UInt32>! = nil, moved_indices: UnsafePointer<UInt32>! = nil,
        node_to_paragraph: UnsafePointer<UInt32>! = nil, paragraphs: UnsafePointer<ParagraphSpan>! = nil,
        paragraph_runs: UnsafePointer<TextRun>! = nil, paragraph_text: UnsafePointer<UInt8>! = nil,
        overlays: UnsafePointer<OverlayItem>! = nil, facts: UnsafePointer<Fact>!, fact_count: UInt32,
        param_override_count: UInt32 = 0, param_overrides: UnsafePointer<ParamOverride>! = nil
    ) {
        self.schema_hash = schema_hash; self.frame_id = frame_id; self.node_capacity = node_capacity
        self.dirty_count = dirty_count; self.removed_count = removed_count; self.text_slab_len = text_slab_len
        self.children_slab_len = children_slab_len; self.table_count = table_count; self.scroll_count = scroll_count
        self.scene_epoch = scene_epoch; self.dirty_resource_count = dirty_resource_count; self.moved_count = moved_count
        self.paragraph_count = paragraph_count; self.paragraph_run_count = paragraph_run_count
        self.paragraph_text_len = paragraph_text_len; self.overlay_count = overlay_count
        self.text_slab_epoch = text_slab_epoch; self.paragraph_epoch = paragraph_epoch
        self.rows = rows; self.rects = rects; self.text_slab = text_slab; self.children_slab = children_slab
        self.dirty_indices = dirty_indices; self.removed_ids = removed_ids; self.tables = tables
        self.scroll_offsets = scroll_offsets; self.dirty_resources = dirty_resources; self.moved_indices = moved_indices
        self.node_to_paragraph = node_to_paragraph; self.paragraphs = paragraphs
        self.paragraph_runs = paragraph_runs; self.paragraph_text = paragraph_text
        self.overlays = overlays; self.facts = facts; self.fact_count = fact_count
        self.param_override_count = param_override_count; self.param_overrides = param_overrides
    }
}

/// Convenience helper for building a zeroed `SceneFactsTable<StubSceneFact>`.
public func stubSceneFacts(nodeCapacity: Int) -> SceneFactsTable<StubSceneFact> {
    SceneFactsTable<StubSceneFact>(nodeCapacity: nodeCapacity) {
        StubSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
    }
}
