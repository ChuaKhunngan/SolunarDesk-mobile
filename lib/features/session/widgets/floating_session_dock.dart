import 'dart:ui';

import 'package:flutter/material.dart';

import '../../../core/l10n/app_strings.dart';
import '../../../core/models/viewer_models.dart';

/// Draggable frosted-glass orb & floating session control panel.
class FloatingSessionDock extends StatefulWidget {
  const FloatingSessionDock({
    super.key,
    required this.scene,
    required this.touchMode,
    required this.overlayPreset,
    required this.editOverlay,
    required this.showModifierBar,
    required this.showSoftKeyboard,
    required this.showHud,
    required this.muted,
    required this.isLandscape,
    required this.onSceneChanged,
    required this.onTouchModeChanged,
    required this.onOverlayPresetChanged,
    required this.onToggleEditOverlay,
    required this.onToggleModifierBar,
    required this.onToggleSoftKeyboard,
    required this.onToggleHud,
    required this.onToggleMute,
    required this.onToggleOrientation,
    required this.onDisconnect,
  });

  final ScenePolicy scene;
  final TouchInputMode touchMode;
  final ControlOverlayPreset overlayPreset;
  final bool editOverlay;
  final bool showModifierBar;
  final bool showSoftKeyboard;
  final bool showHud;
  final bool muted;
  final bool isLandscape;

  final ValueChanged<ScenePolicy> onSceneChanged;
  final ValueChanged<TouchInputMode> onTouchModeChanged;
  final ValueChanged<ControlOverlayPreset> onOverlayPresetChanged;
  final VoidCallback onToggleEditOverlay;
  final VoidCallback onToggleModifierBar;
  final VoidCallback onToggleSoftKeyboard;
  final VoidCallback onToggleHud;
  final VoidCallback onToggleMute;
  final VoidCallback onToggleOrientation;
  final VoidCallback onDisconnect;

  @override
  State<FloatingSessionDock> createState() => _FloatingSessionDockState();
}

class _FloatingSessionDockState extends State<FloatingSessionDock> {
  bool _expanded = false;
  Offset _orbOffset = const Offset(14, 14);

  @override
  Widget build(BuildContext context) {
    final s = AppStringsScope.of(context);
    final screen = MediaQuery.sizeOf(context);

    return Positioned(
      right: _orbOffset.dx.clamp(8.0, (screen.width - 56).clamp(8.0, 999.0)),
      top: _orbOffset.dy.clamp(8.0, (screen.height - 64).clamp(8.0, 999.0)),
      child: SafeArea(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            GestureDetector(
              onPanUpdate: (d) {
                setState(() {
                  _orbOffset = Offset(
                    (_orbOffset.dx - d.delta.dx)
                        .clamp(8.0, (screen.width - 56).clamp(8.0, 999.0)),
                    (_orbOffset.dy + d.delta.dy)
                        .clamp(8.0, (screen.height - 64).clamp(8.0, 999.0)),
                  );
                });
              },
              onTap: () => setState(() => _expanded = !_expanded),
              child: ClipOval(
                child: BackdropFilter(
                  filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
                  child: Container(
                    width: 44,
                    height: 44,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      color: const Color(0xCC111622),
                      border: Border.all(
                        color: const Color(0xFF6E6BFF),
                        width: 1.5,
                      ),
                      boxShadow: [
                        BoxShadow(
                          color: const Color(0xFF6E6BFF).withValues(alpha: 0.35),
                          blurRadius: 12,
                        ),
                      ],
                    ),
                    child: Icon(
                      _expanded ? Icons.close_rounded : Icons.tune_rounded,
                      color: Colors.white,
                      size: 20,
                    ),
                  ),
                ),
              ),
            ),
            if (_expanded) ...[
              const SizedBox(height: 8),
              ClipRRect(
                borderRadius: BorderRadius.circular(18),
                child: BackdropFilter(
                  filter: ImageFilter.blur(sigmaX: 16, sigmaY: 16),
                  child: Container(
                    width: 300,
                    padding: const EdgeInsets.all(12),
                    decoration: BoxDecoration(
                      color: const Color(0xE0111622),
                      borderRadius: BorderRadius.circular(18),
                      border: Border.all(color: const Color(0xFF26314A)),
                      boxShadow: const [
                        BoxShadow(color: Colors.black54, blurRadius: 20),
                      ],
                    ),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        _sectionLabel(s.t('default_scene')),
                        const SizedBox(height: 6),
                        Wrap(
                          spacing: 6,
                          runSpacing: 6,
                          children: [
                            for (final p in ScenePolicy.values)
                              _choiceChip(
                                s.t(p.l10nKey),
                                selected: widget.scene == p,
                                onTap: () => widget.onSceneChanged(p),
                              ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        _sectionLabel(s.t('default_touch')),
                        const SizedBox(height: 6),
                        Wrap(
                          spacing: 6,
                          runSpacing: 6,
                          children: [
                            for (final m in TouchInputMode.values)
                              _choiceChip(
                                s.t(m.l10nKey),
                                selected: widget.touchMode == m,
                                onTap: () => widget.onTouchModeChanged(m),
                              ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        Wrap(
                          spacing: 6,
                          runSpacing: 6,
                          children: [
                            for (final o in ControlOverlayPreset.values)
                              _choiceChip(
                                s.t(o.l10nKey),
                                selected: widget.overlayPreset == o,
                                onTap: () => widget.onOverlayPresetChanged(o),
                              ),
                          ],
                        ),
                        const SizedBox(height: 12),
                        Row(
                          mainAxisAlignment: MainAxisAlignment.spaceBetween,
                          children: [
                            _iconAction(
                              Icons.keyboard_alt_outlined,
                              active: widget.showSoftKeyboard,
                              onTap: () {
                                setState(() => _expanded = false);
                                widget.onToggleSoftKeyboard();
                              },
                            ),
                            _iconAction(
                              Icons.keyboard_command_key_rounded,
                              active: widget.showModifierBar,
                              onTap: widget.onToggleModifierBar,
                            ),
                            _iconAction(
                              Icons.screen_rotation_rounded,
                              active: widget.isLandscape,
                              onTap: widget.onToggleOrientation,
                            ),
                            _iconAction(
                              Icons.open_with_rounded,
                              active: widget.editOverlay,
                              onTap: widget.onToggleEditOverlay,
                            ),
                            _iconAction(
                              Icons.monitor_heart_outlined,
                              active: widget.showHud,
                              onTap: widget.onToggleHud,
                            ),
                            _iconAction(
                              widget.muted
                                  ? Icons.volume_off_outlined
                                  : Icons.volume_up_outlined,
                              active: !widget.muted,
                              onTap: widget.onToggleMute,
                            ),
                            _iconAction(
                              Icons.call_end_rounded,
                              danger: true,
                              onTap: widget.onDisconnect,
                            ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _sectionLabel(String text) {
    return Text(
      text,
      style: const TextStyle(
        color: Color(0xFF8E9AB5),
        fontSize: 11,
        fontWeight: FontWeight.w600,
      ),
    );
  }

  Widget _choiceChip(
    String label, {
    required bool selected,
    required VoidCallback onTap,
  }) {
    return InkWell(
      borderRadius: BorderRadius.circular(8),
      onTap: onTap,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 5),
        decoration: BoxDecoration(
          color: selected ? const Color(0xFF6E6BFF) : const Color(0xFF171E2E),
          borderRadius: BorderRadius.circular(8),
          border: Border.all(
            color: selected ? const Color(0xFF8582FF) : const Color(0xFF26314A),
          ),
        ),
        child: Text(
          label,
          style: const TextStyle(
            color: Colors.white,
            fontSize: 11,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    );
  }

  Widget _iconAction(
    IconData icon, {
    bool active = false,
    bool danger = false,
    required VoidCallback onTap,
  }) {
    final bg = danger
        ? const Color(0xFF3A1A20)
        : active
            ? const Color(0xFF1D2240)
            : const Color(0xFF171E2E);
    final fg = danger
        ? const Color(0xFFFF7575)
        : active
            ? const Color(0xFF8582FF)
            : Colors.white70;

    return InkWell(
      borderRadius: BorderRadius.circular(10),
      onTap: onTap,
      child: Container(
        width: 34,
        height: 34,
        decoration: BoxDecoration(
          color: bg,
          borderRadius: BorderRadius.circular(10),
          border: Border.all(
            color: danger
                ? const Color(0xFF6B2832)
                : active
                    ? const Color(0xFF6E6BFF).withValues(alpha: 0.45)
                    : const Color(0xFF26314A),
          ),
        ),
        child: Icon(icon, color: fg, size: 16),
      ),
    );
  }
}
