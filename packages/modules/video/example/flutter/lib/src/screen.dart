import 'package:flutter/material.dart';
import 'package:nativeview_video_flutter/web.dart';

import 'controller.dart';
import 'presets.dart';

/// Interactive Material 3 Flutter showcase exercising `nativeview_video_flutter/web.dart`
/// (`InMemoryVideoBackend`, `FlutterVideoChannelBackend`, `NvVideoUriPolicy`, `NvVideoPolicy`,
/// and wire-encoded/decoded video events).
class VideoShowcaseScreen extends StatefulWidget {
  const VideoShowcaseScreen({
    super.key,
    required this.controller,
  });

  final VideoShowcaseController controller;

  @override
  State<VideoShowcaseScreen> createState() => _VideoShowcaseScreenState();
}

class _VideoShowcaseScreenState extends State<VideoShowcaseScreen> {
  final TextEditingController _uriController = TextEditingController(
    text: kVideoSourcePresets.first.uri,
  );

  @override
  void dispose() {
    _uriController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedBuilder(
      animation: widget.controller,
      builder: (context, _) {
        final ctrl = widget.controller;
        return Scaffold(
          appBar: AppBar(
            title: const Text('NativeView Video Showcase'),
            actions: <Widget>[
              TextButton.icon(
                key: const Key('btn-capabilities'),
                onPressed: ctrl.queryCapabilities,
                icon: const Icon(Icons.info_outline),
                label: const Text('Capabilities'),
              ),
              TextButton.icon(
                key: const Key('btn-close-session'),
                onPressed: ctrl.sessionId == 0 ? null : ctrl.closeSession,
                icon: const Icon(Icons.stop_circle_outlined),
                label: const Text('Close'),
              ),
            ],
          ),
          body: SingleChildScrollView(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                _buildDriverAndStatusCard(context, ctrl),
                const SizedBox(height: 12),
                _buildCapabilitiesCard(context, ctrl),
                const SizedBox(height: 12),
                _buildStageCard(context, ctrl),
                const SizedBox(height: 12),
                _buildSourceCard(context, ctrl),
                const SizedBox(height: 12),
                _buildTransportCard(context, ctrl),
                const SizedBox(height: 12),
                _buildSnapshotCard(context, ctrl),
                const SizedBox(height: 12),
                _buildValidationCard(context, ctrl),
                const SizedBox(height: 12),
                _buildEventLogCard(context, ctrl),
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _buildDriverAndStatusCard(BuildContext context, VideoShowcaseController ctrl) {
    final scheme = Theme.of(context).colorScheme;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Wrap(
              spacing: 12,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                SegmentedButton<VideoDriverMode>(
                  key: const Key('driver-mode-toggle'),
                  segments: <ButtonSegment<VideoDriverMode>>[
                    for (final mode in VideoDriverMode.values)
                      ButtonSegment<VideoDriverMode>(value: mode, label: Text(mode.label)),
                  ],
                  selected: <VideoDriverMode>{ctrl.driverMode},
                  onSelectionChanged: (selection) => ctrl.switchDriverMode(selection.first),
                ),
                FilledButton.icon(
                  key: const Key('btn-create-session'),
                  onPressed: () => ctrl.createSession(_uriController.text),
                  icon: const Icon(Icons.add_circle_outline),
                  label: const Text('Create Session'),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Expanded(
                  child: Text(
                    'Last Operation: ${ctrl.lastOperation}',
                    key: const Key('status-last-op'),
                    style: Theme.of(context).textTheme.titleSmall,
                  ),
                ),
                Text(
                  ctrl.sessionId == 0 ? 'Session: none' : 'Session #${ctrl.sessionId}',
                  key: const Key('status-session-id'),
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ],
            ),
            if (ctrl.lastError case final error?) ...<Widget>[
              const SizedBox(height: 8),
              Container(
                key: const Key('status-error-banner'),
                width: double.infinity,
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: scheme.errorContainer,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(error, style: TextStyle(color: scheme.onErrorContainer)),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildCapabilitiesCard(BuildContext context, VideoShowcaseController ctrl) {
    final caps = ctrl.capabilities;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Host Capabilities', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            if (caps == null)
              const Text('Capabilities not queried')
            else
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: <Widget>[
                  Chip(
                    key: const Key('cap-supported'),
                    label: Text('supported: ${caps.supported ? 'yes' : 'no'}'),
                  ),
                  Chip(
                    key: const Key('cap-hw-decode'),
                    label: Text('hwDecode: ${caps.supportsHardwareDecode ? 'yes' : 'no'}'),
                  ),
                  Chip(
                    key: const Key('cap-ext-tex'),
                    label: Text('extTexture: ${caps.supportsExternalTexture ? 'yes' : 'no'}'),
                  ),
                  Chip(
                    key: const Key('cap-rate-ctrl'),
                    label: Text('rateControl: ${caps.supportsRateControl ? 'yes' : 'no'}'),
                  ),
                  Chip(
                    key: const Key('cap-pip'),
                    label: Text('pip: ${caps.supportsPip ? 'yes' : 'no'}'),
                  ),
                ],
              ),
          ],
        ),
      ),
    );
  }

  Widget _buildStageCard(BuildContext context, VideoShowcaseController ctrl) {
    final scheme = Theme.of(context).colorScheme;
    final snap = ctrl.snapshot;
    final boxFit = videoResizeModeToBoxFit(ctrl.fitMode);
    final progress = (snap != null && snap.durationMs > 0)
        ? (snap.positionMs / snap.durationMs).clamp(0.0, 1.0)
        : 0.0;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Player Surface & Resize Mode', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 10),
            Container(
              key: const Key('video-stage'),
              height: 148,
              width: double.infinity,
              decoration: BoxDecoration(
                color: scheme.surfaceContainerHighest,
                borderRadius: BorderRadius.circular(10),
                border: Border.all(color: scheme.outlineVariant),
              ),
              padding: const EdgeInsets.all(14),
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                children: <Widget>[
                  Text(
                    ctrl.sessionId == 0
                        ? 'No Active Video Session'
                        : 'Session #${ctrl.sessionId} • ${snap == null ? 'Idle' : formatPlaybackState(snap.state)}',
                    key: const Key('stage-title'),
                    style: Theme.of(context).textTheme.titleMedium,
                  ),
                  const SizedBox(height: 4),
                  Text(
                    'Fit: ${videoResizeModeLabel(ctrl.fitMode)} (${boxFit.name}) • Controls: ${ctrl.showControls ? 'on' : 'off'}',
                    key: const Key('stage-fit-summary'),
                    style: Theme.of(context).textTheme.bodySmall,
                  ),
                  if (ctrl.activeSource.isNotEmpty) ...<Widget>[
                    const SizedBox(height: 4),
                    Text(
                      ctrl.activeSource,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context).textTheme.bodySmall,
                    ),
                  ],
                  const SizedBox(height: 10),
                  LinearProgressIndicator(value: progress),
                ],
              ),
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                for (final option in kVideoFitOptions)
                  ChoiceChip(
                    key: Key(option.keyName),
                    label: Text(option.label),
                    selected: ctrl.fitMode == option.mode,
                    onSelected: (_) => ctrl.setFitMode(option.mode),
                  ),
                const SizedBox(width: 8),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    const Text('Controls Hint'),
                    Switch(
                      key: const Key('switch-controls'),
                      value: ctrl.showControls,
                      onChanged: ctrl.setShowControls,
                    ),
                  ],
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildSourceCard(BuildContext context, VideoShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Media Source URI (Max ${NvVideoUriPolicy.maxUriBytes} B, Rate ${NvVideoUriPolicy.minPlaybackRate}x..${NvVideoUriPolicy.maxPlaybackRate}x)',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final preset in kVideoSourcePresets)
                  OutlinedButton(
                    key: Key(preset.keyName),
                    onPressed: () {
                      _uriController.text = preset.uri;
                      ctrl.setSource(preset.uri);
                    },
                    child: Text(preset.label),
                  ),
              ],
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('field-source-uri'),
              controller: _uriController,
              decoration: const InputDecoration(
                border: OutlineInputBorder(),
                labelText: 'Media URI (https://, http://, file://)',
              ),
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-set-source'),
                  onPressed: () => ctrl.setSource(_uriController.text),
                  child: const Text('Apply Source'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildTransportCard(BuildContext context, VideoShowcaseController ctrl) {
    final hasSession = ctrl.sessionId != 0;
    final snap = ctrl.snapshot;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Transport, Audio & Speed', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-play'),
                  onPressed: hasSession ? ctrl.play : null,
                  child: const Text('Play'),
                ),
                OutlinedButton(
                  key: const Key('btn-pause'),
                  onPressed: hasSession ? ctrl.pause : null,
                  child: const Text('Pause'),
                ),
                OutlinedButton(
                  key: const Key('btn-seek-0'),
                  onPressed: hasSession ? () => ctrl.seekMs(0) : null,
                  child: const Text('Seek 0s'),
                ),
                OutlinedButton(
                  key: const Key('btn-seek-15'),
                  onPressed: hasSession ? () => ctrl.seekMs(VideoShowcaseController.demoSeekTargetMs) : null,
                  child: const Text('Seek 15s'),
                ),
                OutlinedButton(
                  key: const Key('btn-refresh-state'),
                  onPressed: hasSession ? ctrl.refreshPlaybackState : null,
                  child: const Text('Refresh State'),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Row(
              children: <Widget>[
                const Text('Volume'),
                Expanded(
                  child: Slider(
                    key: const Key('slider-volume'),
                    value: ctrl.volumeDraft,
                    onChanged: hasSession ? ctrl.setVolume : null,
                  ),
                ),
                Text('${(ctrl.volumeDraft * 100).round()}%'),
              ],
            ),
            Wrap(
              spacing: 16,
              runSpacing: 4,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    const Text('Muted'),
                    Switch(
                      key: const Key('switch-muted'),
                      value: snap?.muted ?? false,
                      onChanged: hasSession ? ctrl.setMuted : null,
                    ),
                  ],
                ),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    const Text('Looping'),
                    Switch(
                      key: const Key('switch-looping'),
                      value: snap?.looping ?? false,
                      onChanged: hasSession ? ctrl.setLooping : null,
                    ),
                  ],
                ),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    const Text('Background Audio'),
                    Switch(
                      key: const Key('switch-bg-audio'),
                      value: snap?.allowBackgroundAudio ?? false,
                      onChanged: hasSession ? ctrl.setAllowBackgroundAudio : null,
                    ),
                  ],
                ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final rate in kSpeedOptions)
                  ChoiceChip(
                    key: Key('rate-$rate'),
                    label: Text('${rate}x'),
                    selected: snap != null && (snap.playbackRate - rate).abs() < 0.01,
                    onSelected: hasSession ? (_) => ctrl.setPlaybackRate(rate) : null,
                  ),
                if (ctrl.driverMode == VideoDriverMode.inMemory) ...<Widget>[
                  OutlinedButton(
                    key: const Key('btn-sim-progress'),
                    onPressed: hasSession ? ctrl.simulateProgress : null,
                    child: const Text('Sim Progress'),
                  ),
                  OutlinedButton(
                    key: const Key('btn-sim-ended'),
                    onPressed: hasSession ? ctrl.simulateEnded : null,
                    child: const Text('Sim Ended'),
                  ),
                  OutlinedButton(
                    key: const Key('btn-sim-error'),
                    onPressed: hasSession ? ctrl.simulateError : null,
                    child: const Text('Sim Error'),
                  ),
                ],
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildSnapshotCard(BuildContext context, VideoShowcaseController ctrl) {
    final snap = ctrl.snapshot;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Playback State Snapshot', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            if (snap == null)
              const Text('State: (no active session)', key: Key('readout-state'))
            else ...<Widget>[
              Text('State: ${formatPlaybackState(snap.state)}', key: const Key('readout-state')),
              Text(
                'Time: ${formatDurationMs(snap.positionMs)} / ${formatDurationMs(snap.durationMs)} (buffered ${formatDurationMs(snap.bufferedMs)})',
                key: const Key('readout-time'),
              ),
              Text(
                'Audio: vol=${snap.volume.toStringAsFixed(2)}, rate=${snap.playbackRate.toStringAsFixed(2)}x, muted=${snap.muted}, loop=${snap.looping}',
                key: const Key('readout-audio'),
              ),
              Text(
                'Dimensions: ${snap.videoWidth}x${snap.videoHeight}',
                key: const Key('readout-dims'),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildValidationCard(BuildContext context, VideoShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Validation Rejection Probes (Preserves Active Session)',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final probe in VideoValidationProbe.values)
                  OutlinedButton(
                    key: Key(probe.keyName),
                    onPressed: () => ctrl.runValidationProbe(probe),
                    child: Text(probe.label),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildEventLogCard(BuildContext context, VideoShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text(
                  'Live Wire-Decoded Events (${ctrl.eventLog.length})',
                  key: const Key('event-log-header'),
                  style: Theme.of(context).textTheme.titleMedium,
                ),
                TextButton(
                  key: const Key('btn-clear-events'),
                  onPressed: ctrl.eventLog.isEmpty ? null : ctrl.clearEventLog,
                  child: const Text('Clear'),
                ),
              ],
            ),
            const SizedBox(height: 6),
            if (ctrl.eventLog.isEmpty)
              const Text('No events recorded yet')
            else
              for (final entry in ctrl.eventLog.take(12))
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 2),
                  child: Text('[${entry.kind}] ${entry.summary}'),
                ),
          ],
        ),
      ),
    );
  }
}
