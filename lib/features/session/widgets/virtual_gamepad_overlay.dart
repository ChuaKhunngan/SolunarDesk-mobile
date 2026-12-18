import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../core/models/viewer_models.dart';

class _VirtualButtonSpec {
  _VirtualButtonSpec({
    required this.id,
    required this.label,
    required this.keyCode,
    required this.normPos,
    this.isMouseButton = false,
  });

  final String id;
  final String label;
  final int keyCode;
  final bool isMouseButton;
  Offset normPos;
}

/// Editable virtual joystick & floating hotkey HUD for mobile gaming & office shortcuts.
class VirtualGamepadOverlay extends StatefulWidget {
  const VirtualGamepadOverlay({
    super.key,
    required this.preset,
    required this.editMode,
    required this.opacity,
    required this.onKeyChanged,
    required this.onMouseButtonChanged,
    required this.onLeftStickChanged,
  });

  final ControlOverlayPreset preset;
  final bool editMode;
  final double opacity;
  final void Function(int keyCode, bool pressed) onKeyChanged;
  final void Function(int buttonMask, bool pressed) onMouseButtonChanged;
  final void Function(int lx, int ly) onLeftStickChanged;

  @override
  State<VirtualGamepadOverlay> createState() => _VirtualGamepadOverlayState();
}

class _VirtualGamepadOverlayState extends State<VirtualGamepadOverlay> {
  late List<_VirtualButtonSpec> _buttons;
  Offset _stickCenterNorm = const Offset(0.14, 0.72);
  Offset _stickKnob = Offset.zero;

  @override
  void initState() {
    super.initState();
    _buttons = _presetButtons(widget.preset);
  }

  @override
  void didUpdateWidget(covariant VirtualGamepadOverlay oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.preset != widget.preset) {
      _buttons = _presetButtons(widget.preset);
      _stickKnob = Offset.zero;
    }
  }

  List<_VirtualButtonSpec> _presetButtons(ControlOverlayPreset preset) {
    return switch (preset) {
      ControlOverlayPreset.off => [],
      ControlOverlayPreset.office => [
          _VirtualButtonSpec(
              id: 'lmb',
              label: 'L',
              keyCode: 1,
              isMouseButton: true,
              normPos: const Offset(0.08, 0.78)),
          _VirtualButtonSpec(
              id: 'rmb',
              label: 'R',
              keyCode: 2,
              isMouseButton: true,
              normPos: const Offset(0.18, 0.78)),
          _VirtualButtonSpec(
              id: 'esc',
              label: 'ESC',
              keyCode: 0x1B,
              normPos: const Offset(0.90, 0.78)),
        ],
      ControlOverlayPreset.fps => [
          _VirtualButtonSpec(
              id: 'fire',
              label: 'FIRE',
              keyCode: 1,
              isMouseButton: true,
              normPos: const Offset(0.86, 0.68)),
          _VirtualButtonSpec(
              id: 'ads',
              label: 'ADS',
              keyCode: 2,
              isMouseButton: true,
              normPos: const Offset(0.75, 0.56)),
          _VirtualButtonSpec(
              id: 'jump',
              label: 'SPC',
              keyCode: 0x20,
              normPos: const Offset(0.88, 0.48)),
          _VirtualButtonSpec(
              id: 'reload',
              label: 'R',
              keyCode: 0x52,
              normPos: const Offset(0.75, 0.76)),
          _VirtualButtonSpec(
              id: 'sprint',
              label: 'SHF',
              keyCode: 0x10,
              normPos: const Offset(0.14, 0.48)),
        ],
      ControlOverlayPreset.actionRpg => [
          _VirtualButtonSpec(
              id: 'atk',
              label: 'LMB',
              keyCode: 1,
              isMouseButton: true,
              normPos: const Offset(0.87, 0.72)),
          _VirtualButtonSpec(
              id: 'dodge',
              label: 'SPC',
              keyCode: 0x20,
              normPos: const Offset(0.76, 0.78)),
          _VirtualButtonSpec(
              id: 'skill_e',
              label: 'E',
              keyCode: 0x45,
              normPos: const Offset(0.77, 0.58)),
          _VirtualButtonSpec(
              id: 'skill_q',
              label: 'Q',
              keyCode: 0x51,
              normPos: const Offset(0.88, 0.52)),
        ],
    };
  }

  bool get _hasStick =>
      widget.preset == ControlOverlayPreset.fps ||
      widget.preset == ControlOverlayPreset.actionRpg;

  @override
  Widget build(BuildContext context) {
    if (widget.preset == ControlOverlayPreset.off) {
      return const SizedBox.shrink();
    }

    return LayoutBuilder(
      builder: (context, constraints) {
        final size = constraints.biggest;
        return Opacity(
          opacity: widget.opacity,
          child: Stack(
            children: [
              if (_hasStick) _buildStick(size),
              for (final btn in _buttons) _buildButton(btn, size),
            ],
          ),
        );
      },
    );
  }

  Widget _buildStick(Size size) {
    const outerRadius = 56.0;
    const knobRadius = 22.0;
    final left = (_stickCenterNorm.dx * size.width - outerRadius)
        .clamp(8.0, math.max(8.0, size.width - outerRadius * 2 - 8.0))
        .toDouble();
    final top = (_stickCenterNorm.dy * size.height - outerRadius)
        .clamp(8.0, math.max(8.0, size.height - outerRadius * 2 - 8.0))
        .toDouble();

    return Positioned(
      left: left,
      top: top,
      child: GestureDetector(
        onPanUpdate: (d) {
          if (widget.editMode) {
            setState(() {
              _stickCenterNorm = Offset(
                (_stickCenterNorm.dx + d.delta.dx / size.width)
                    .clamp(0.08, 0.92),
                (_stickCenterNorm.dy + d.delta.dy / size.height)
                    .clamp(0.15, 0.88),
              );
            });
            return;
          }
          final maxDist = outerRadius - knobRadius;
          var next = _stickKnob + d.delta;
          final dist = next.distance;
          if (dist > maxDist && dist > 0) {
            next = next * (maxDist / dist);
          }
          setState(() => _stickKnob = next);
          final lx = ((next.dx / maxDist) * 32767).round().clamp(-32768, 32767);
          final ly = ((-next.dy / maxDist) * 32767).round().clamp(-32768, 32767);
          widget.onLeftStickChanged(lx, ly);
        },
        onPanEnd: (_) {
          if (widget.editMode) return;
          setState(() => _stickKnob = Offset.zero);
          widget.onLeftStickChanged(0, 0);
        },
        child: Container(
          width: outerRadius * 2,
          height: outerRadius * 2,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: const Color(0x881A1822),
            border: Border.all(
              color: widget.editMode
                  ? const Color(0xFF8E75FF)
                  : Colors.white.withValues(alpha: 0.28),
              width: widget.editMode ? 2.2 : 1.4,
            ),
          ),
          child: Center(
            child: Transform.translate(
              offset: _stickKnob,
              child: Container(
                width: knobRadius * 2,
                height: knobRadius * 2,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: const Color(0xCC7B5FF0),
                  border: Border.all(color: Colors.white70, width: 1.5),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildButton(_VirtualButtonSpec spec, Size size) {
    const diameter = 54.0;
    final left = (spec.normPos.dx * size.width - diameter / 2)
        .clamp(6.0, math.max(6.0, size.width - diameter - 6.0))
        .toDouble();
    final top = (spec.normPos.dy * size.height - diameter / 2)
        .clamp(6.0, math.max(6.0, size.height - diameter - 6.0))
        .toDouble();

    return Positioned(
      left: left,
      top: top,
      child: GestureDetector(
        onPanUpdate: widget.editMode
            ? (d) {
                setState(() {
                  spec.normPos = Offset(
                    (spec.normPos.dx + d.delta.dx / size.width)
                        .clamp(0.05, 0.95),
                    (spec.normPos.dy + d.delta.dy / size.height)
                        .clamp(0.10, 0.92),
                  );
                });
              }
            : null,
        onTapDown: widget.editMode
            ? null
            : (_) {
                HapticFeedback.selectionClick();
                if (spec.isMouseButton) {
                  widget.onMouseButtonChanged(spec.keyCode, true);
                } else {
                  widget.onKeyChanged(spec.keyCode, true);
                }
              },
        onTapUp: widget.editMode
            ? null
            : (_) {
                if (spec.isMouseButton) {
                  widget.onMouseButtonChanged(spec.keyCode, false);
                } else {
                  widget.onKeyChanged(spec.keyCode, false);
                }
              },
        onTapCancel: widget.editMode
            ? null
            : () {
                if (spec.isMouseButton) {
                  widget.onMouseButtonChanged(spec.keyCode, false);
                } else {
                  widget.onKeyChanged(spec.keyCode, false);
                }
              },
        child: Container(
          width: diameter,
          height: diameter,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: const Color(0xAA1A1822),
            border: Border.all(
              color: widget.editMode
                  ? const Color(0xFF8E75FF)
                  : Colors.white.withValues(alpha: 0.34),
              width: widget.editMode ? 2.2 : 1.4,
            ),
          ),
          alignment: Alignment.center,
          child: Text(
            spec.label,
            style: const TextStyle(
              color: Colors.white,
              fontSize: 12,
              fontWeight: FontWeight.w700,
              letterSpacing: 0.3,
            ),
          ),
        ),
      ),
    );
  }
}
