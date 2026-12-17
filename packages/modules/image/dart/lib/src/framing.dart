import 'package:nativeview_host/nativeview_host.dart' show TableReader;
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart';

import 'nv_image_tables.generated.dart';

/// The `nv.image` row's framing (`fit`, `position_*`, `view_*`).
NvFraming readImageFraming(TableReader table, int row) => NvFraming(
      table.enumValue(row, ImageTable.fit),
      position: NvObjectPosition(table.f32(row, ImageTable.positionX), table.f32(row, ImageTable.positionY)),
      viewBox: NvViewBox(
        table.f32(row, ImageTable.viewX),
        table.f32(row, ImageTable.viewY),
        table.f32(row, ImageTable.viewW),
        table.f32(row, ImageTable.viewH),
      ),
    );
