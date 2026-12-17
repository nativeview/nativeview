package io.github.nativeview.modules.image;

import io.github.nativeview.host.TableReader;
import io.github.nativeview.mediafit.MediaFitPlacement;
import io.github.nativeview.modules.image.generated.NvImageTables;

/** Reads the {@code nv.image} row's framing, shared by the Views and Compose leaves. */
public final class ImageFraming {
    private ImageFraming() {}

    /** The row's {@code fit}, {@code position_*} and {@code view_*} as one framing. */
    public static MediaFitPlacement.Framing read(TableReader table, int row) {
        return new MediaFitPlacement.Framing(
                table.u32(row, NvImageTables.Image.FIT),
                table.f32(row, NvImageTables.Image.POSITION_X),
                table.f32(row, NvImageTables.Image.POSITION_Y),
                table.f32(row, NvImageTables.Image.VIEW_X),
                table.f32(row, NvImageTables.Image.VIEW_Y),
                table.f32(row, NvImageTables.Image.VIEW_W),
                table.f32(row, NvImageTables.Image.VIEW_H));
    }
}
