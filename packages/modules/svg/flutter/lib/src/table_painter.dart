/// Opt-in [NvTablePainter] for `nv.svg` ([SvgTable]) painting `nv.res.svg_picture` payloads
/// via [NvSvgPicturePainter] inside `packages/backends/flutter`'s [NvScenePainter].
library;

import 'dart:typed_data';

import 'package:flutter/foundation.dart' show visibleForTesting;
import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

import 'picture_painter.dart';

/// `nv.svg` (`packages/modules/svg`): `picture: Res<SvgPicture>` (`nv.res.svg_picture`) and
/// `tint: Option<Rgba>`, driven by the generated [SvgTable] mirror and painted through `dart:ui`
/// paths by [NvSvgPicturePainter].
///
/// Untinted `currentColor` paints resolve against the node's inherited text color
/// (`nv.typography.color`), while tint-invariant pictures skip typography lookup and pass a `null`
/// tint.
final class NvSvgTablePainter extends NvTablePainter {
  NvSvgTablePainter([NvSvgPicturePainter? painter, this.maxCacheEntries = 512])
      : _painter = painter ?? NvSvgPicturePainter();

  static const Key64 key = SvgTable.key;
  static final FieldSpec picture = SvgTable.picture;
  static final FieldSpec tint = SvgTable.tint;

  final NvSvgPicturePainter _painter;
  final int maxCacheEntries;
  final Expando<ResourceVersions> _versionsByResources =
      Expando<ResourceVersions>('NvSvgTablePainter.versions');
  final Map<(int, int), bool> _hasCurrentColorCache = <(int, int), bool>{};
  int _validateCount = 0;
  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotResolved = false;
  int _typoSlot = -1;

  @visibleForTesting
  int get validateCount => _validateCount;

  @visibleForTesting
  int get cacheLength => _hasCurrentColorCache.length;

  @override
  Key64 get tableKey => SvgTable.key;

  ResourceVersions _versionsFor(NvSceneResources resources) =>
      _versionsByResources[resources] ??= ResourceVersions();

  void _evictVersion(int retiredVersion) {
    _hasCurrentColorCache.removeWhere((key, _) => key.$2 == retiredVersion);
  }

  TableReader? _typographyTable(SceneReader s) {
    if (!_slotResolved || _resolvedEpoch != s.sceneEpoch || _resolvedLayoutHash != s.tableLayoutHash) {
      _resolvedEpoch = s.sceneEpoch;
      _resolvedLayoutHash = s.tableLayoutHash;
      _slotResolved = true;
      _typoSlot = s.findTable(TypographyTable.key)?.slot ?? -1;
    }
    return _typoSlot >= 0 ? s.tableAtSlot(_typoSlot) : null;
  }

  bool _hasCurrentColor((int, int) key, Uint8List bytes) {
    final cached = _hasCurrentColorCache.remove(key);
    if (cached != null) {
      _hasCurrentColorCache[key] = cached;
      return cached;
    }
    _validateCount++;
    final (err, seenFlags) = NvSvgPicture.validateWithFlags(bytes);
    final has = err == null && (seenFlags & (nvSvgPaintFillCurrentColor | nvSvgPaintStrokeCurrentColor)) != 0;
    if (_hasCurrentColorCache.length >= maxCacheEntries) {
      _hasCurrentColorCache.remove(_hasCurrentColorCache.keys.first);
    }
    _hasCurrentColorCache[key] = has;
    return has;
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
  void onMemoryPressure(NvMemoryPressureLevel level) {
    if (level != NvMemoryPressureLevel.moderate) {
      _hasCurrentColorCache.clear();
    }
  }

  @override
  void dispose() {
    _hasCurrentColorCache.clear();
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final resources = ctx.resources;
    if (resources == null) return;
    final resId = table.resource(row, SvgTable.picture);
    if (resId == 0) return;
    final bytes = resources.payload(resId, expectedKind: SvgTable.pictureResourceKind);
    if (bytes != null && bytes.isNotEmpty) {
      final s = ctx.tree.s;
      final versions = _versionsFor(resources);
      versions.observe(s.sceneEpoch, s.frameId, s.dirtyResources, onRetired: _evictVersion);
      final key = (resId, versions.versionOf(resId));
      final int? effectiveTint;
      if (_hasCurrentColor(key, bytes)) {
        effectiveTint = table.optColor(row, SvgTable.tint)?.packed ??
            nvInheritedTextColor(s, _typographyTable(s), index);
      } else {
        effectiveTint = null;
      }
      final mirror = table.boolean(row, SvgTable.mirrorDirectional) &&
          s.facts.layoutDirectionAt(index) == nvLayoutDirRtl;
      _painter.paint(ctx.canvas, rect, bytes, tint: effectiveTint, borderRadius: radius, mirror: mirror);
    }
  }
}
