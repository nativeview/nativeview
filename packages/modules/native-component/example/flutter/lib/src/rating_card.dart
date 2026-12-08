/// Registered Flutter widgets mounted by [NvNativeComponentFlutterOverlay] for `RatingCard` and
/// the swappable secondary banner node.
library;

import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:nativeview_native_component_flutter/nativeview_native_component_flutter.dart';

import 'codec.dart';
import 'state.dart';

/// Registers the showcase's default Flutter component builders (`RatingCard` and `StatusBanner`),
/// intentionally leaving `LegacyUnregisteredBanner` unregistered so the placeholder renders first.
void registerDefaultShowcaseComponents(
  NvNativeComponentRegistry<NvNativeComponentBuilder> registry, {
  void Function(NvNativeComponentEmit emit)? onRatingCardBuilt,
}) {
  registry
    ..register(kRatingCardComponent, (context, props, emit) {
      onRatingCardBuilt?.call(emit);
      return RatingCardView(
        props: decodeRatingCardProps(props),
        emit: emit,
      );
    })
    ..register(
      kStatusBannerComponent,
      (context, props, emit) => StatusBannerView(
        componentName: kStatusBannerComponent,
        propsBytes: props,
      ),
    );
}

/// Interactive Flutter host widget for `specs/RatingCardNativeComponent.ts`.
///
/// Decodes `NvBinValue` props, emits `onRate` / `onReset` via [NvNativeComponentEmit], and keeps
/// its [RatingCardViewState] across prop updates when the node's component name stays `'RatingCard'`.
final class RatingCardView extends StatefulWidget {
  const RatingCardView({
    super.key,
    required this.props,
    required this.emit,
  });

  final RatingCardProps props;
  final NvNativeComponentEmit emit;

  @override
  State<RatingCardView> createState() => RatingCardViewState();
}

/// Public state for [RatingCardView], exposing [didUpdateCount] so callers and tests can verify
/// in-place prop updates without state recreation.
final class RatingCardViewState extends State<RatingCardView> {
  int didUpdateCount = 0;

  @override
  void didUpdateWidget(covariant RatingCardView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.props != widget.props) {
      didUpdateCount++;
    }
  }

  void _handleStarTap(int star) {
    if (!widget.props.interactive) return;
    widget.emit(
      'onRate',
      encodeRatingCardRateEvent(
        rating: star,
        previousRating: widget.props.rating,
        source: 'flutter',
      ),
    );
  }

  void _handleResetTap() {
    if (!widget.props.interactive) return;
    widget.emit('onReset');
  }

  @override
  Widget build(BuildContext context) {
    final p = widget.props;
    final baseAccent = NvNativeComponentPlaceholder.rgbaColor(p.accentColor);
    final accent = baseAccent.withValues(alpha: (baseAccent.a * p.highlightOpacity).clamp(0.15, 1.0));
    final compact = p.isCompact;

    return Material(
      color: compact ? const Color(0xFF161E2E) : const Color(0xFF111827),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(10.0),
        side: BorderSide(color: accent, width: 1.5),
      ),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: EdgeInsets.symmetric(horizontal: 14.0, vertical: compact ? 10.0 : 12.0),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: <Widget>[
            Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    p.title,
                    key: const Key('rating-card-title'),
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      color: Color(0xFFF8FAFC),
                      fontSize: 15.0,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                const SizedBox(width: 8.0),
                _Pill(
                  key: const Key('rating-card-variant'),
                  label: p.variant,
                  color: const Color(0xFF334155),
                  textColor: const Color(0xFFE2E8F0),
                ),
                const SizedBox(width: 6.0),
                _Pill(
                  key: const Key('rating-card-mode'),
                  label: p.interactive ? 'interactive' : 'readonly',
                  color: p.interactive ? const Color(0xFF14532D) : const Color(0xFF475569),
                  textColor: const Color(0xFFF8FAFC),
                ),
              ],
            ),
            if (!compact)
              Text(
                'Score ${p.rating}/${p.maxRating} • opacity ${p.highlightOpacity.toStringAsFixed(2)} • '
                'updates $didUpdateCount',
                key: const Key('rating-card-detail'),
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(color: Color(0xFF94A3B8), fontSize: 12.0),
              ),
            Row(
              children: <Widget>[
                for (var star = 1; star <= p.maxRating; star++)
                  Padding(
                    padding: const EdgeInsets.only(right: 4.0),
                    child: InkWell(
                      key: Key('rating-star-$star'),
                      borderRadius: BorderRadius.circular(6.0),
                      onTap: p.interactive ? () => _handleStarTap(star) : null,
                      child: Padding(
                        padding: const EdgeInsets.all(4.0),
                        child: Icon(
                          star <= p.rating ? Icons.star_rounded : Icons.star_outline_rounded,
                          size: compact ? 22.0 : 26.0,
                          color: star <= p.rating ? accent : const Color(0xFF64748B),
                        ),
                      ),
                    ),
                  ),
                const SizedBox(width: 8.0),
                Text(
                  '${p.rating}/${p.maxRating}',
                  key: const Key('rating-card-score'),
                  style: TextStyle(
                    color: accent,
                    fontSize: 14.0,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const Spacer(),
                OutlinedButton(
                  key: const Key('rating-reset'),
                  onPressed: p.interactive ? _handleResetTap : null,
                  style: OutlinedButton.styleFrom(
                    visualDensity: VisualDensity.compact,
                    side: BorderSide(color: p.interactive ? accent : const Color(0xFF475569)),
                    foregroundColor: const Color(0xFFF8FAFC),
                  ),
                  child: const Text('Reset'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

final class _Pill extends StatelessWidget {
  const _Pill({
    super.key,
    required this.label,
    required this.color,
    required this.textColor,
  });

  final String label;
  final Color color;
  final Color textColor;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8.0, vertical: 2.0),
      decoration: BoxDecoration(
        color: color,
        borderRadius: BorderRadius.circular(999.0),
      ),
      child: Text(
        label,
        style: TextStyle(color: textColor, fontSize: 11.0, fontWeight: FontWeight.w500),
      ),
    );
  }
}

/// Registered Flutter banner mounted when the secondary node resolves to a registered component.
final class StatusBannerView extends StatelessWidget {
  const StatusBannerView({
    super.key,
    required this.componentName,
    required this.propsBytes,
  });

  final String componentName;
  final Uint8List propsBytes;

  @override
  Widget build(BuildContext context) {
    final decoded = decodeBannerProps(propsBytes);
    return DecoratedBox(
      key: Key('registered-banner-$componentName'),
      decoration: BoxDecoration(
        color: const Color(0xFF0F2922),
        borderRadius: BorderRadius.circular(8.0),
        border: Border.all(color: const Color(0xFF10B981)),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 14.0, vertical: 10.0),
        child: Row(
          children: <Widget>[
            const Icon(Icons.check_circle_outline, color: Color(0xFF34D399), size: 18.0),
            const SizedBox(width: 10.0),
            Expanded(
              child: Text(
                'Registered Flutter widget: $componentName (${decoded.reason})',
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(color: Color(0xFFD1FAE5), fontSize: 12.5),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
