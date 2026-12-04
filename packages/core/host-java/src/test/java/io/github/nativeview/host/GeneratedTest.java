package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import java.nio.ByteBuffer;

/**
 * {@code nv codegen abi} output against this package's static runtime: every generated table key
 * is {@code xxh64(name)}, every field spec fits its row, and a {@code TableReader} reads a
 * generated default row with a generated field spec.
 */
final class GeneratedTest {
    private GeneratedTest() {}

    static void run(Check c) {
        for (NvTables.Info t : NvTables.all()) table(c, t.key, t.name, t.words, t.fields());
        c.eq(NvRuntimeAbi.STATUS_OK, 0, "NvRuntimeStatus values are STATUS_*");
        c.eq(NvAbi.MOD_INVALID_ARG, -4, "NvModStatus.InvalidArg is -4 (not STATUS_INVALID_ARG == +1)");
        c.that(NvAbi.MOD_INVALID_ARG != NvRuntimeAbi.STATUS_INVALID_ARG,
                "MOD_INVALID_ARG must remain distinct from STATUS_INVALID_ARG");
        c.eq(NvRuntimeAbi.SIZEOF_NODE_ROW, 32, "NvNodeRow stride");
        c.eq(NvAbi.SIZEOF_EVENT, 64, "NvEvent stride");
        c.eq(NvAbi.EVENT_OFFSET_PAYLOAD, 32, "NvEvent.payload @32");
        c.eq(NvAbi.EVENT_OFFSET_BYTES, 56, "NvEvent.bytes @56");
        c.eq(NvAbi.SIZEOF_TABLE_VIEW_64, 40 + 6 * 8, "NvTableView 64-bit size");
        c.eq(NvAbi.SIZEOF_TABLE_VIEW_32, 40 + 6 * 4, "NvTableView 32-bit size");
        c.eq(NvAbi.TABLE_VIEW_OFFSET_DETACHED_COUNT, 24, "NvTableView.detached_count @24");
        c.eq(NvAbi.TABLE_VIEW_OFFSET_ROW_INDEX_DIR_LEN, 28, "NvTableView.row_index_dir_len @28");
        c.eq(NvAbi.TABLE_VIEW_OFFSET_ROW_INDEX_PAGE_COUNT, 32, "NvTableView.row_index_page_count @32");
        c.eq(NvAbi.TABLE_VIEW_OFFSET_ROWS, 40, "NvTableView.rows @40");
        c.eq(NvAbi.TABLE_VIEW_OFFSET_ROW_INDEX_PAGES_64, 40 + 5 * 8, "NvTableView.row_index_pages is last (64-bit)");
        c.eq(NvAbi.TABLE_VIEW_OFFSET_ROW_INDEX_PAGES_32, 40 + 5 * 4, "NvTableView.row_index_pages is last (32-bit)");

        final int[] defaults = NvTables.Layout.defaults();
        final ByteBuffer rows = TableSceneTest.words(defaults);
        final TableReader layout = new TableReader()
                .attach(NvTables.Layout.KEY, 0, NvTables.Layout.WORDS, 1, rows, null, null, 0, null, 0, null, 0, null, 0);
        c.that(layout.f32(0, NvTables.Layout.FLEX_SHRINK) == 1.0f, "Layout.flex_shrink default is 1.0");
        c.that(!layout.isPresent(0, NvTables.Layout.ASPECT_RATIO), "Layout.aspect_ratio default is absent");
        c.eq(NvTables.Layout.EVENTS_WORD, 0, "Layout events word is 0");
        defaults[NvTables.Layout.WIDTH.word] = 7;
        c.eq(NvTables.Layout.defaults()[NvTables.Layout.WIDTH.word], 2, "defaults() returns a fresh copy");

        c.that(NvTables.Typography.INHERITED && NvTables.Typography.COLOR.explicitBit == 0 && NvTables.Typography.COLOR.inherits,
                "Typography is inherited with word-0 explicit bits");
        c.eq(NvTables.Interaction.EVENTS_WORD, 0, "Interaction events word is 0");
        c.eq(NvTables.Values.InteractionEventSet.PRESS, 1, "InteractionEventSet.PRESS");

        // A generated two-word STR spec reads its (offset, len) span.
        final FieldSpec label = NvTables.Accessibility.LABEL;
        final int[] row = new int[NvTables.Accessibility.WORDS];
        row[label.word] = 5;
        row[label.word + 1] = 7;
        final TableReader a11y = new TableReader()
                .attach(NvTables.Accessibility.KEY, 0, NvTables.Accessibility.WORDS, 1, TableSceneTest.words(row), null, null, 0, null, 0, null, 0, null, 0);
        c.eq(a11y.strOffset(0, label), 5, "Accessibility.label offset");
        c.eq(a11y.strLen(0, label), 7, "Accessibility.label len");
        c.that(!a11y.isPresent(0, NvTables.Accessibility.ROLE), "Accessibility.role default absent");
    }

    private static void table(Check c, Key64 key, String name, int words, FieldSpec[] fields) {
        c.that(key.equals(Key64.of(name)), name + " key is xxh64(name)");
        c.that(words >= 1 && words <= TableReader.MAX_WORDS, name + " word count");
        for (FieldSpec f : fields) c.that(f.fits(words), name + " field fits its row");
    }
}
