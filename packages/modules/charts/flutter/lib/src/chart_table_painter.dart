/// Opt-in [NvTablePainter] for `nv.chart` ([ChartTable]) decoding `nv.res.chart_spec` and
/// `nv.res.chart_palette` resources (with bounded LRU caching keyed by resource id + version)
/// and painting them via [NvChartPainter].
library;

import 'package:flutter/foundation.dart' show visibleForTesting;
import 'package:flutter/rendering.dart';
import 'package:nativeview_charts_dart/nativeview_charts_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'chart_painter.dart';

typedef _ChartCacheKey = (int specId, int specVer, int palId, int palVer);
typedef _ChartCacheEntry = (NvChartSpecData? spec, NvChartPalette palette);

/// `nv.chart` (`packages/modules/charts`): reads `spec: Res<ChartSpec>` and optional
/// `palette: Res<ChartPalette>` using generated [ChartTable] specs and renders through
/// [NvChartPainter]. Decoded `(spec, palette)` pairs are LRU-cached by
/// `(specId, specVersion, paletteId, paletteVersion)` so warm frames do zero XXH64/decode work.
final class NvChartTablePainter extends NvTablePainter {
  NvChartTablePainter([NvChartPainter? painter, this.maxCacheEntries = 64])
      : assert(maxCacheEntries > 0, 'maxCacheEntries must be positive'),
        _painter = painter ?? NvChartPainter();

  final NvChartPainter _painter;
  final int maxCacheEntries;
  final Map<_ChartCacheKey, _ChartCacheEntry> _cache = <_ChartCacheKey, _ChartCacheEntry>{};
  final Expando<ResourceVersions> _versionsByResources =
      Expando<ResourceVersions>('NvChartTablePainter.versions');
  int _decodeCount = 0;

  @visibleForTesting
  int get decodeCount => _decodeCount;

  @visibleForTesting
  int get cacheLength => _cache.length;

  @override
  Key64 get tableKey => ChartTable.key;

  ResourceVersions _versionsFor(NvSceneResources resources) =>
      _versionsByResources[resources] ??= ResourceVersions();

  void _evictVersion(int retiredVersion) {
    _cache.removeWhere((key, _) => key.$2 == retiredVersion || key.$4 == retiredVersion);
  }

  @override
  void onFrame(NvSceneTree tree, NvSceneResources? resources) {
    if (resources == null) return;
    final s = tree.s;
    _versionsFor(resources).observe(
      s.sceneEpoch,
      s.frameId,
      s.dirtyResources,
      onRetired: _evictVersion,
    );
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final resources = ctx.resources;
    if (resources == null) {
      return;
    }
    final s = ctx.tree.s;
    final versions = _versionsFor(resources);
    versions.observe(s.sceneEpoch, s.frameId, s.dirtyResources, onRetired: _evictVersion);
    final specId = table.resource(row, ChartTable.spec);
    if (specId == 0) {
      return;
    }
    final palId = table.resource(row, ChartTable.palette);
    final key = (specId, versions.versionOf(specId), palId, palId == 0 ? 0 : versions.versionOf(palId));

    final hit = _cache.remove(key);
    final _ChartCacheEntry entry;
    if (hit != null) {
      _cache[key] = hit;
      entry = hit;
    } else {
      _decodeCount++;
      final specBytes = resources.payload(specId, expectedKind: ChartTable.specResourceKind);
      final spec = (specBytes != null && specBytes.isNotEmpty) ? NvChartSpecData.decode(specBytes) : null;
      final palBytes =
          palId == 0 ? null : resources.payload(palId, expectedKind: ChartTable.paletteResourceKind);
      final palette = (palBytes != null ? NvChartPalette.decode(palBytes) : null) ??
          NvChartPalette.defaultDark;
      entry = (spec, palette);
      if (_cache.length >= maxCacheEntries) {
        _cache.remove(_cache.keys.first);
      }
      _cache[key] = entry;
    }

    final spec = entry.$1;
    if (spec == null) {
      return;
    }
    final NvChartSelection? selected;
    if (ChartTable.selectedGroup.fits(table.words) && ChartTable.selectedItem.fits(table.words)) {
      final selGroup = table.optU32(row, ChartTable.selectedGroup);
      final selItem = table.optU32(row, ChartTable.selectedItem);
      selected = (selGroup != null &&
              selItem != null &&
              selGroup <= 0xFFFF &&
              selItem <= 0xFFFF)
          ? NvChartSelection(selGroup, selItem)
          : null;
    } else {
      selected = null;
    }
    _painter.paint(ctx.canvas, rect, spec, entry.$2, borderRadius: radius, selected: selected);
  }
}
