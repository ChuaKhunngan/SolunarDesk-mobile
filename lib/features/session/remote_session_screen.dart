import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/bridge/mobile_core_bridge.dart';
import '../../core/bridge/video_surface_bridge.dart';
import '../../core/l10n/app_strings.dart';
import '../../core/models/viewer_models.dart';
import 'widgets/floating_session_dock.dart';
import 'widgets/modifier_key_bar.dart';
import 'widgets/touch_control_surface.dart';
import 'widgets/virtual_gamepad_overlay.dart';

class RemoteSessionScreen extends ConsumerStatefulWidget {
  const RemoteSessionScreen({
    super.key,
    required this.target,
    required this.password,
    required this.directIpOnly,
    required this.initialScene,
  });

  final String target;
  final String password;
  final bool directIpOnly;
  final ScenePolicy initialScene;

  @override
  ConsumerState<RemoteSessionScreen> createState() =>
      _RemoteSessionScreenState();
}

class _RemoteSessionScreenState extends ConsumerState<RemoteSessionScreen> {
  late int _sessionHandle;
  late ScenePolicy _scene;
  late TouchInputMode _touchMode;
  late bool _showHud;
  ControlOverlayPreset _overlayPreset = ControlOverlayPreset.off;
  bool _editOverlay = false;
  bool _showModifierBar = false;
  bool _muted = false;

  int? _textureId;
  String _surfaceMimeType = 'video/hevc';
  int _surfaceWidth = 1920;
  int _surfaceHeight = 1080;
  bool _receivedVideo = false;
  bool _surfaceBusy = false;

  Offset _cursorNorm = const Offset(0.5, 0.5);
  SessionTelemetry? _telemetry;
  Timer? _telemetryTimer;
  Timer? _videoPumpTimer;

  @override
  void initState() {
    super.initState();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    final settings = ref.read(viewerSettingsProvider);
    _scene = widget.initialScene;
    _touchMode = settings.touchMode;
    _showHud = settings.showHudByDefault;

    _sessionHandle = MobileCoreBridge.instance.openSession(
      target: widget.target,
      password: widget.password,
      signalServer: settings.signalServer,
      scene: _scene,
      directIpOnly: widget.directIpOnly,
    );
    _initVideoSurface();
    _pollTelemetry();
    _telemetryTimer = Timer.periodic(
      const Duration(milliseconds: 500),
      (_) => _pollTelemetry(),
    );
    _videoPumpTimer = Timer.periodic(
      const Duration(milliseconds: 4),
      (_) => _pumpVideoFrames(),
    );
  }

  Future<void> _initVideoSurface({
    String mimeType = 'video/hevc',
    int width = 1920,
    int height = 1080,
  }) async {
    if (_surfaceBusy) return;
    _surfaceBusy = true;
    try {
      final oldId = _textureId;
      final id = await VideoSurfaceBridge.createSurface(
        mimeType: mimeType,
        width: width,
        height: height,
      );
      if (!mounted) {
        if (id != null) {
          await VideoSurfaceBridge.releaseSurface(id);
        }
        return;
      }
      if (oldId != null && oldId != id) {
        await VideoSurfaceBridge.releaseSurface(oldId);
      }
      setState(() {
        _textureId = id;
        _surfaceMimeType = mimeType;
        _surfaceWidth = width;
        _surfaceHeight = height;
      });
    } finally {
      _surfaceBusy = false;
    }
  }

  Future<void> _pumpVideoFrames() async {
    if (_surfaceBusy || !mounted) return;
    final bridge = MobileCoreBridge.instance;
    for (var i = 0; i < 4; i++) {
      final pkt = bridge.pollVideoFrame(_sessionHandle);
      if (pkt == null) break;

      if (!_receivedVideo && mounted) {
        setState(() => _receivedVideo = true);
      }

      if (pkt.mimeType != _surfaceMimeType) {
        await _initVideoSurface(
          mimeType: pkt.mimeType,
          width: _surfaceWidth,
          height: _surfaceHeight,
        );
      }
      final tid = _textureId;
      if (tid != null) {
        await VideoSurfaceBridge.submitFrame(
          textureId: tid,
          data: pkt.bytes,
          ptsUs: pkt.ptsUs,
          isKey: pkt.keyframe,
        );
      }
    }
  }

  @override
  void dispose() {
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    _videoPumpTimer?.cancel();
    _telemetryTimer?.cancel();
    if (_textureId != null) {
      VideoSurfaceBridge.releaseSurface(_textureId!);
    }
    MobileCoreBridge.instance.closeSession(_sessionHandle);
    super.dispose();
  }

  void _pollTelemetry() {
    final snap = MobileCoreBridge.instance.pollTelemetry(_sessionHandle);
    if (!mounted || snap == null) return;

    if (_textureId != null &&
        snap.displayWidth >= 320 &&
        snap.displayHeight >= 240 &&
        (snap.displayWidth != _surfaceWidth ||
            snap.displayHeight != _surfaceHeight)) {
      _surfaceWidth = snap.displayWidth;
      _surfaceHeight = snap.displayHeight;
      VideoSurfaceBridge.resizeSurface(
        textureId: _textureId!,
        width: _surfaceWidth,
        height: _surfaceHeight,
      );
    }

    setState(() => _telemetry = snap);
  }

  void _changeScene(ScenePolicy policy) {
    setState(() => _scene = policy);
    MobileCoreBridge.instance.setScene(_sessionHandle, policy);
    _pollTelemetry();
  }

  void _cycleDisplay() {
    final t = _telemetry;
    if (t == null || t.displayCount <= 1) return;
    final next = (t.currentDisplay + 1) % t.displayCount;
    MobileCoreBridge.instance.switchDisplay(_sessionHandle, next);
    MobileCoreBridge.instance.refreshVideo(_sessionHandle);
  }

  String _phaseText(AppStrings s, SessionTelemetry? t) {
    if (t == null) return s.t('state_signaling');
    if (t.lastError.isNotEmpty) return t.lastError;
    return switch (t.phase) {
      1 => s.t('state_signaling'),
      2 => s.t('state_negotiating'),
      3 => s.t('state_connected'),
      5 => s.t('state_disconnected'),
      _ => s.t('state_signaling'),
    };
  }

  @override
  Widget build(BuildContext context) {
    final settings = ref.watch(viewerSettingsProvider);
    final s = AppStringsScope.of(context);
    final t = _telemetry;

    return Scaffold(
      backgroundColor: const Color(0xFF0F0E13),
      body: Stack(
        children: [
          TouchControlSurface(
            mode: _touchMode,
            cursorNorm: _cursorNorm,
            onCursorChanged: (next) => setState(() => _cursorNorm = next),
            onPointerAction: ({
              required double normX,
              required double normY,
              int buttons = 0,
              int wheelY = 0,
            }) {
              MobileCoreBridge.instance.sendPointer(
                _sessionHandle,
                normX: normX,
                normY: normY,
                buttons: buttons,
                wheelY: wheelY,
              );
            },
            child: _textureId != null && _receivedVideo
                ? Center(
                    child: AspectRatio(
                      aspectRatio: _surfaceWidth /
                          (_surfaceHeight > 0 ? _surfaceHeight : 1),
                      child: Texture(textureId: _textureId!),
                    ),
                  )
                : Container(
                    decoration: const BoxDecoration(
                      gradient: RadialGradient(
                        center: Alignment.center,
                        radius: 1.15,
                        colors: [Color(0xFF1D1830), Color(0xFF0F0E13)],
                      ),
                    ),
                    child: Center(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(
                            t != null && t.lastError.isNotEmpty
                                ? Icons.error_outline_rounded
                                : Icons.cast_connected_rounded,
                            size: 46,
                            color: t != null && t.lastError.isNotEmpty
                                ? const Color(0xFFFF6B6B)
                                : const Color(0xFF8E75FF),
                          ),
                          const SizedBox(height: 10),
                          Text(
                            widget.target,
                            style: const TextStyle(
                              color: Color(0xFFF2F0FA),
                              fontSize: 18,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          const SizedBox(height: 6),
                          Text(
                            _phaseText(s, t),
                            style: const TextStyle(
                              color: Color(0xFFA9A4BC),
                              fontSize: 12,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
          ),

          VirtualGamepadOverlay(
            preset: _overlayPreset,
            editMode: _editOverlay,
            opacity: settings.overlayOpacity,
            onKeyChanged: (code, pressed) {
              MobileCoreBridge.instance.sendKey(
                _sessionHandle,
                keyCode: code,
                pressed: pressed,
              );
            },
            onMouseButtonChanged: (mask, pressed) {
              MobileCoreBridge.instance.sendPointer(
                _sessionHandle,
                normX: _cursorNorm.dx,
                normY: _cursorNorm.dy,
                buttons: pressed ? mask : 0,
              );
            },
            onLeftStickChanged: (lx, ly) {
              MobileCoreBridge.instance.sendGamepad(
                _sessionHandle,
                lx: lx,
                ly: ly,
              );
            },
          ),

          if (_showHud && t != null)
            Positioned(
              left: 14,
              top: 14,
              child: SafeArea(
                child: Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 6,
                  ),
                  decoration: BoxDecoration(
                    color: const Color(0xCC1A1822),
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(color: const Color(0xFF332F42)),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 6,
                          vertical: 2,
                        ),
                        decoration: BoxDecoration(
                          color: const Color(0xFF1B3123),
                          borderRadius: BorderRadius.circular(5),
                        ),
                        child: Text(
                          t.secured
                              ? '${t.transportLabel} · ${s.t('e2ee_badge')}'
                              : t.transportLabel,
                          style: const TextStyle(
                            color: Color(0xFF5FD378),
                            fontSize: 10,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Text(
                        '${t.rttMs.toStringAsFixed(0)} ms  ·  '
                        '${t.fps.toStringAsFixed(0)} fps  ·  '
                        '${t.bitrateMbps.toStringAsFixed(1)} Mbps',
                        style: const TextStyle(
                          color: Color(0xFFF2F0FA),
                          fontSize: 11,
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                      ),
                      if (t.displayCount > 1) ...[
                        const SizedBox(width: 8),
                        GestureDetector(
                          onTap: _cycleDisplay,
                          child: Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 6,
                              vertical: 2,
                            ),
                            decoration: BoxDecoration(
                              color: const Color(0xFF2B2444),
                              borderRadius: BorderRadius.circular(5),
                            ),
                            child: Text(
                              '${s.t('display_label')} ${t.currentDisplay + 1}/${t.displayCount}',
                              style: const TextStyle(
                                color: Color(0xFFC8BEFF),
                                fontSize: 10,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
              ),
            ),

          if (_editOverlay)
            Positioned(
              top: 14,
              left: 0,
              right: 0,
              child: SafeArea(
                child: Center(
                  child: FilledButton.icon(
                    onPressed: () => setState(() => _editOverlay = false),
                    icon: const Icon(Icons.check_rounded, size: 18),
                    label: Text(s.t('done')),
                  ),
                ),
              ),
            ),

          FloatingSessionDock(
            scene: _scene,
            touchMode: _touchMode,
            overlayPreset: _overlayPreset,
            editOverlay: _editOverlay,
            showModifierBar: _showModifierBar,
            showHud: _showHud,
            muted: _muted,
            onSceneChanged: _changeScene,
            onTouchModeChanged: (m) => setState(() => _touchMode = m),
            onOverlayPresetChanged: (p) => setState(() {
              _overlayPreset = p;
              if (p == ControlOverlayPreset.off) _editOverlay = false;
            }),
            onToggleEditOverlay: () {
              if (_overlayPreset == ControlOverlayPreset.off) {
                setState(() {
                  _overlayPreset = ControlOverlayPreset.fps;
                  _editOverlay = true;
                });
              } else {
                setState(() => _editOverlay = !_editOverlay);
              }
            },
            onToggleModifierBar: () =>
                setState(() => _showModifierBar = !_showModifierBar),
            onToggleHud: () => setState(() => _showHud = !_showHud),
            onToggleMute: () => setState(() => _muted = !_muted),
            onDisconnect: () => Navigator.of(context).pop(),
          ),

          if (_showModifierBar)
            Positioned(
              left: 12,
              right: 12,
              bottom: 12,
              child: SafeArea(
                top: false,
                child: ModifierKeyBar(
                  onKeyTap: (code, mods) {
                    MobileCoreBridge.instance.sendKey(
                      _sessionHandle,
                      keyCode: code,
                      pressed: true,
                      modifiers: mods,
                    );
                    MobileCoreBridge.instance.sendKey(
                      _sessionHandle,
                      keyCode: code,
                      pressed: false,
                      modifiers: mods,
                    );
                  },
                  onModifierChanged: (code, active) {
                    MobileCoreBridge.instance.sendKey(
                      _sessionHandle,
                      keyCode: code,
                      pressed: active,
                    );
                  },
                ),
              ),
            ),
        ],
      ),
    );
  }
}
