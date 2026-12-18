import 'package:flutter/material.dart';

import '../../../core/l10n/app_strings.dart';
import '../../../core/models/viewer_models.dart';

/// Draggable edge-docked orb & dark-glass session control panel.
class FloatingSessionDock extends StatefulWidget {
  const FloatingSessionDock({
    super.key,
    required this.scene,
    required this.touchMode,
    required this.overlayPreset,
    required this.editOverlay,
    required this.showModifierBar,
    required this.showHud,
    required this.muted,
    required this.onSceneChanged,
    required this.onTouchModeChanged,
    required this.onOverlayPresetChanged,
    required this.onToggleEditOverlay,
    required this.onToggleModifierBar,
    required this.onToggleHud,
    required this.onToggleMute,
    required this.onDisconnect,
  });

  final ScenePolicy scene;
  final TouchInputMode touchMode;
  final ControlOverlayPreset overlayPreset;
  final bool editOverlay;
  final bool showModifierBar;
  final bool showHud;
  final bool muted;

  final ValueChanged<ScenePolicy> onSceneChanged;
  final ValueChanged<TouchInputMode> onTouchModeChanged;
  final ValueChanged<ControlOverlayPreset> onOverlayPresetChanged;
  final VoidCallback onToggleEditOverlay;
  final VoidCallback onToggleModifierBar;
  final VoidCallback onToggleHud;
  final VoidCallback onToggleMute;
  final VoidCallback onDisconnect;

  @override
  State<FloatingSessionDock> createState() => _FloatingSessionDockState();
}

class _FloatingSessionDockState extends State<FloatingSessionDock> {
  bool _expanded = false;
  Offset _orbOffset = const Offset(16, 16);

  @override
  Widget build(BuildContext context) {
    final s = AppStringsScope.of(context);

    return Positioned(
      right: _orbOffset.dx,
      top: _orbOffset.dy,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          GestureDetector(
            onPanUpdate: (d) {
              setState(() {
                _orbOffset = Offset(
                  (_orbOffset.dx - d.delta.dx).clamp(8.0, 320.0),
                  (_orbOffset.dy + d.delta.dy).clamp(8.0, 520.0),
                );
              });
            },
            onTap: () => setState(() => _expanded = !_expanded),
            child: Container(
              width: 44,
              height: 44,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: const Color(0xDD1A1822),
                border: Border.all(color: const Color(0xFF7B5FF0), width: 1.6),
                boxShadow: const [
                  BoxShadow(color: Colors.black54, blurRadius: 10),
                ],
              ),
              child: Icon(
                _expanded ? Icons.close_rounded : Icons.tune_rounded,
                color: Colors.white,
                size: 20,
              ),
            ),
          ),
          if (_expanded) ...[
            const SizedBox(height: 8),
            Container(
              width: 264,
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: const Color(0xEC1A1822),
                borderRadius: BorderRadius.circular(18),
                border: Border.all(color: const Color(0xFF332F42)),
                boxShadow: const [
                  BoxShadow(color: Colors.black54, blurRadius: 16),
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
                  const SizedBox(height: 10),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: [
                      _iconAction(
                        Icons.keyboard_outlined,
                        active: widget.showModifierBar,
                        onTap: widget.onToggleModifierBar,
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
          ],
        ],
      ),
    );
  }

  Widget _sectionLabel(String text) {
    return Text(
      text,
      style: const TextStyle(
        color: Color(0xFFA9A4BC),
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
          color: selected ? const Color(0xFF7B5FF0) : const Color(0xFF252230),
          borderRadius: BorderRadius.circular(8),
          border: Border.all(
            color: selected ? const Color(0xFF8E75FF) : const Color(0xFF332F42),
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
        ? const Color(0xFF3B1B1D)
        : active
            ? const Color(0xFF272042)
            : const Color(0xFF252230);
    final fg = danger
        ? const Color(0xFFFF8E88)
        : active
            ? const Color(0xFF8E75FF)
            : Colors.white70;

    return InkWell(
      borderRadius: BorderRadius.circular(10),
      onTap: onTap,
      child: Container(
        width: 42,
        height: 36,
        decoration: BoxDecoration(
          color: bg,
          borderRadius: BorderRadius.circular(10),
        ),
        child: Icon(icon, color: fg, size: 19),
      ),
    );
  }
}
