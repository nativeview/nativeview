import 'package:flutter/material.dart';
import 'package:nativeview_camera_flutter/web.dart';

import 'controller.dart';

/// Interactive screen exercising `FlutterCameraTextureRegistry`, `CameraTextureLayerPainter`,
/// and `CameraPolicyHelpers`.
class CameraShowcaseScreen extends StatelessWidget {
  const CameraShowcaseScreen({
    super.key,
    required this.controller,
  });

  final CameraShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final dev = controller.activeDevice;
        final tex = controller.activeTexture;
        return Scaffold(
          appBar: AppBar(
            title: const Text('NV Camera Flutter Showcase'),
            actions: <Widget>[
              TextButton(
                key: const Key('cam-btn-switch-device'),
                onPressed: controller.switchDevice,
                child: const Text('Switch Camera'),
              ),
            ],
          ),
          body: SingleChildScrollView(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
              _PreviewCard(controller: controller, entry: tex),
              const SizedBox(height: 12),
              Card(
                child: Padding(
                  padding: const EdgeInsets.all(12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Text(
                        controller.statusLine,
                        key: const Key('cam-status-line'),
                        style: Theme.of(context).textTheme.bodyMedium,
                      ),
                      const SizedBox(height: 4),
                      Text(
                        controller.lastPolicyReport,
                        key: const Key('cam-policy-report'),
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 8,
                        runSpacing: 8,
                        children: <Widget>[
                          FilledButton(
                            key: const Key('cam-btn-start'),
                            onPressed: controller.startSession,
                            child: const Text('Start Session'),
                          ),
                          OutlinedButton(
                            key: const Key('cam-btn-stop'),
                            onPressed: controller.isSessionActive ? controller.stopSession : null,
                            child: const Text('Stop Session'),
                          ),
                          OutlinedButton(
                            key: const Key('cam-btn-policy-probe'),
                            onPressed: controller.runPolicyProbe,
                            child: const Text('Run Policy Probe'),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(height: 12),
              Card(
                child: Padding(
                  padding: const EdgeInsets.all(12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Text(
                        'Preview Presentation (CameraTextureLayerPainter)',
                        style: Theme.of(context).textTheme.titleSmall,
                      ),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 8,
                        runSpacing: 8,
                        children: <Widget>[
                          OutlinedButton(
                            key: const Key('cam-btn-fit'),
                            onPressed: controller.cycleFitMode,
                            child: Text('Fit: ${CameraShowcaseController.fitLabel(controller.fitMode)}'),
                          ),
                          OutlinedButton(
                            key: const Key('cam-btn-mirror'),
                            onPressed: controller.cycleMirrorMode,
                            child: Text('Mirror: ${CameraShowcaseController.mirrorLabel(controller.mirrorMode)}'),
                          ),
                          OutlinedButton(
                            key: const Key('cam-btn-orientation'),
                            onPressed: controller.cycleOrientationLock,
                            child: Text(
                              'Orient: ${CameraShowcaseController.orientationLabel(controller.orientationLock)}',
                            ),
                          ),
                          OutlinedButton(
                            key: const Key('cam-btn-sampling'),
                            onPressed: controller.cycleSampling,
                            child: Text('Sampling: ${CameraShowcaseController.samplingLabel(controller.sampling)}'),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(height: 12),
              Card(
                child: Padding(
                  padding: const EdgeInsets.all(12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Text(
                        'Optics & Policy Controls (${dev.name})',
                        style: Theme.of(context).textTheme.titleSmall,
                      ),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 8,
                        runSpacing: 8,
                        children: <Widget>[
                          for (final z in const <double>[1.0, 2.0, 5.0, 20.0])
                            OutlinedButton(
                              key: Key('cam-btn-zoom-${z.toStringAsFixed(0)}'),
                              onPressed: () => controller.applyZoom(z),
                              child: Text('Zoom ${z.toStringAsFixed(0)}x'),
                            ),
                          OutlinedButton(
                            key: const Key('cam-btn-ev-neg'),
                            onPressed: () => controller.applyExposureBias(-1.5),
                            child: const Text('EV -1.5'),
                          ),
                          OutlinedButton(
                            key: const Key('cam-btn-ev-pos'),
                            onPressed: () => controller.applyExposureBias(4.0),
                            child: const Text('EV +4.0'),
                          ),
                          OutlinedButton(
                            key: const Key('cam-btn-wb-daylight'),
                            onPressed: () => controller.applyWhiteBalance(CameraWhiteBalanceMode.manual, 5600.0, 0.0),
                            child: const Text('WB 5600K'),
                          ),
                          OutlinedButton(
                            key: const Key('cam-btn-wb-auto'),
                            onPressed: () => controller.applyWhiteBalance(CameraWhiteBalanceMode.auto, 5500.0, 0.0),
                            child: const Text('WB Auto'),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(height: 12),
              Card(
                child: Padding(
                  padding: const EdgeInsets.all(12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Row(
                        mainAxisAlignment: MainAxisAlignment.spaceBetween,
                        children: <Widget>[
                          Text('Event Log (${controller.events.length})', style: Theme.of(context).textTheme.titleSmall),
                          TextButton(
                            key: const Key('cam-btn-clear-log'),
                            onPressed: controller.clearLog,
                            child: const Text('Clear'),
                          ),
                        ],
                      ),
                      if (controller.events.isEmpty)
                        const Text('No events yet.')
                      else
                        for (final line in controller.events.take(8))
                          Padding(
                            padding: const EdgeInsets.symmetric(vertical: 2),
                            child: Text(line, style: Theme.of(context).textTheme.bodySmall),
                          ),
                    ],
                  ),
                ),
              ),
              ],
            ),
          ),
        );
      },
    );
  }
}

class _PreviewCard extends StatelessWidget {
  const _PreviewCard({
    required this.controller,
    required this.entry,
  });

  final CameraShowcaseController controller;
  final CameraTextureEntry? entry;

  @override
  Widget build(BuildContext context) {
    final hasNativeTexture = entry != null && entry!.textureId >= 0;
    return Container(
      key: const Key('cam-preview-viewport'),
      height: 200,
      decoration: BoxDecoration(
        color: const Color(0xFF0F172A),
        borderRadius: BorderRadius.circular(12),
      ),
      clipBehavior: Clip.antiAlias,
      child: LayoutBuilder(
        builder: (context, constraints) {
          final width = constraints.maxWidth.isFinite && constraints.maxWidth > 0 ? constraints.maxWidth : 320.0;
          final height = constraints.maxHeight.isFinite && constraints.maxHeight > 0 ? constraints.maxHeight : 200.0;
          final viewportRect = Rect.fromLTWH(0, 0, width, height);
          final dst = controller.computePreviewDestRect(viewportRect);
          final rot = controller.effectiveRotationDeg;
          final mirror = controller.effectiveMirrored;
          final quarterTurn = (rot % 180) != 0;
          final layerRect = quarterTurn
              ? Rect.fromCenter(center: dst.center, width: dst.height, height: dst.width)
              : dst;
          final matrix = CameraTextureLayerPainter.buildTransformMatrix(dst, rot, mirror);
          return Stack(
            fit: StackFit.expand,
            children: <Widget>[
              if (hasNativeTexture)
                Transform(
                  key: const Key('cam-preview-transform'),
                  transform: matrix,
                  child: Stack(
                    clipBehavior: Clip.none,
                    children: <Widget>[
                      Positioned.fromRect(
                        rect: layerRect,
                        child: Texture(
                          textureId: entry!.textureId,
                          filterQuality: controller.effectiveFilterQuality,
                        ),
                      ),
                    ],
                  ),
                )
              else
                Center(
                  child: Padding(
                    padding: const EdgeInsets.all(16),
                    child: Text(
                      '${controller.isSessionActive ? "ACTIVE #${controller.sessionId}" : "IDLE"} · '
                      '${controller.activeDevice.name}\n'
                      'rot=${rot}deg · '
                      'mirror=$mirror · '
                      'filter=${controller.effectiveFilterQuality.name}\n'
                      'dst=${dst.width.toStringAsFixed(0)}x${dst.height.toStringAsFixed(0)} · '
                      'zoom=${controller.zoom.toStringAsFixed(1)}x · '
                      'EV=${controller.exposureEv.toStringAsFixed(1)}',
                      key: const Key('cam-preview-readout'),
                      textAlign: TextAlign.center,
                      style: const TextStyle(color: Colors.white, fontSize: 13),
                    ),
                  ),
                ),
            ],
          );
        },
      ),
    );
  }
}
