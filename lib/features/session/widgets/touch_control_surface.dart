import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../core/models/viewer_models.dart';

/// Multi-mode touch input surface designed for both office precision and low-latency gaming.
///
/// - Trackpad: accelerated relative pointer, tap=LMB, double-tap-hold=drag,
///   two-finger tap=RMB, two-finger drag=smooth scroll, pinch=zoom.
/// - DirectTouch: direct coordinate click, long-press=RMB with haptic feedback.
/// - FpsLook: raw high-sensitivity relative look delta.
class TouchControlSurface extends StatefulWidget {
  const TouchControlSurface({
    super.key,
    required this.mode,
    required this.cursorNorm,
    required this.onCursorChanged,
    required this.onPointerAction,
    required this.child,
  });

  final TouchInputMode mode;
  final Offset cursorNorm;
  final ValueChanged<Offset> onCursorChanged;
  final void Function({
    required double normX,
    required double normY,
    int buttons,
    int wheelY,
  }) onPointerAction;
  final Widget child;

  @override
  State<TouchControlSurface> createState() => _TouchControlSurfaceState();
}

class _TouchControlSurfaceState extends State<TouchControlSurface> {
  final TransformationController _transformController =
      TransformationController();

  final Map<int, Offset> _activePointers = {};
  Offset? _lastFocal;
  int _maxPointersInGesture = 0;
  DateTime? _gestureStart;
  DateTime? _lastSingleTapUp;
  bool _isDraggingSelection = false;
  double _scrollAccumulator = 0.0;

  @override
  void dispose() {
    _transformController.dispose();
    super.dispose();
  }

  double _applyAcceleration(double delta) {
    final mag = delta.abs();
    final gain = mag < 4.0 ? 1.0 : (1.0 + math.min(mag * 0.06, 1.8));
    return delta * gain;
  }

  void _handlePointerDown(PointerDownEvent e, Size viewport) {
    _activePointers[e.pointer] = e.localPosition;
    if (_activePointers.length == 1) {
      _gestureStart = DateTime.now();
      _maxPointersInGesture = 1;
      _lastFocal = e.localPosition;
      _scrollAccumulator = 0.0;

      // Double-tap-and-hold initiates left-button drag (text selection / window drag)
      if (widget.mode == TouchInputMode.trackpad && _lastSingleTapUp != null) {
        final gap = DateTime.now().difference(_lastSingleTapUp!);
        if (gap.inMilliseconds <= 260) {
          _isDraggingSelection = true;
          HapticFeedback.selectionClick();
          widget.onPointerAction(
            normX: widget.cursorNorm.dx,
            normY: widget.cursorNorm.dy,
            buttons: 1,
          );
        }
      }
    } else {
      _maxPointersInGesture =
          math.max(_maxPointersInGesture, _activePointers.length);
      _lastFocal = _centroid();
    }
  }

  void _handlePointerMove(PointerMoveEvent e, Size viewport) {
    _activePointers[e.pointer] = e.localPosition;
    if (viewport.width <= 0 || viewport.height <= 0) return;

    if (_activePointers.length == 1) {
      final prev = _lastFocal ?? e.localPosition;
      final delta = e.localPosition - prev;
      _lastFocal = e.localPosition;

      if (widget.mode == TouchInputMode.trackpad ||
          widget.mode == TouchInputMode.fpsLook) {
        final gain = widget.mode == TouchInputMode.fpsLook ? 1.6 : 1.0;
        final dx = _applyAcceleration(delta.dx) * gain / viewport.width;
        final dy = _applyAcceleration(delta.dy) * gain / viewport.height;
        final next = Offset(
          (widget.cursorNorm.dx + dx).clamp(0.0, 1.0),
          (widget.cursorNorm.dy + dy).clamp(0.0, 1.0),
        );
        widget.onCursorChanged(next);
        widget.onPointerAction(
          normX: next.dx,
          normY: next.dy,
          buttons: _isDraggingSelection ? 1 : 0,
        );
      } else {
        final next = Offset(
          (e.localPosition.dx / viewport.width).clamp(0.0, 1.0),
          (e.localPosition.dy / viewport.height).clamp(0.0, 1.0),
        );
        widget.onCursorChanged(next);
        widget.onPointerAction(normX: next.dx, normY: next.dy);
      }
    } else if (_activePointers.length == 2) {
      // Two-finger vertical drag -> smooth mouse wheel scroll
      final center = _centroid();
      final prev = _lastFocal ?? center;
      final dy = center.dy - prev.dy;
      _lastFocal = center;
      _scrollAccumulator += dy;
      if (_scrollAccumulator.abs() >= 14.0) {
        final steps = (_scrollAccumulator / 14.0).truncate();
        _scrollAccumulator -= steps * 14.0;
        widget.onPointerAction(
          normX: widget.cursorNorm.dx,
          normY: widget.cursorNorm.dy,
          wheelY: steps * 120,
        );
      }
    }
  }

  void _handlePointerUp(PointerUpEvent e, Size viewport) {
    _activePointers.remove(e.pointer);
    if (_activePointers.isNotEmpty) return;

    if (_isDraggingSelection) {
      _isDraggingSelection = false;
      widget.onPointerAction(
        normX: widget.cursorNorm.dx,
        normY: widget.cursorNorm.dy,
        buttons: 0,
      );
      return;
    }

    final elapsed = _gestureStart == null
        ? const Duration(seconds: 1)
        : DateTime.now().difference(_gestureStart!);

    if (elapsed.inMilliseconds < 220) {
      if (_maxPointersInGesture == 1) {
        if (widget.mode == TouchInputMode.directTouch &&
            viewport.width > 0 &&
            viewport.height > 0) {
          final next = Offset(
            (e.localPosition.dx / viewport.width).clamp(0.0, 1.0),
            (e.localPosition.dy / viewport.height).clamp(0.0, 1.0),
          );
          widget.onCursorChanged(next);
          _click(next, buttonMask: 1);
        } else {
          _click(widget.cursorNorm, buttonMask: 1);
        }
        _lastSingleTapUp = DateTime.now();
      } else if (_maxPointersInGesture == 2) {
        // Two-finger tap -> right click
        HapticFeedback.lightImpact();
        _click(widget.cursorNorm, buttonMask: 2);
      }
    }
  }

  void _handleLongPress(LongPressStartDetails details, Size viewport) {
    if (widget.mode != TouchInputMode.directTouch) return;
    if (viewport.width <= 0 || viewport.height <= 0) return;
    final next = Offset(
      (details.localPosition.dx / viewport.width).clamp(0.0, 1.0),
      (details.localPosition.dy / viewport.height).clamp(0.0, 1.0),
    );
    HapticFeedback.mediumImpact();
    widget.onCursorChanged(next);
    _click(next, buttonMask: 2);
  }

  void _click(Offset norm, {required int buttonMask}) {
    widget.onPointerAction(normX: norm.dx, normY: norm.dy, buttons: buttonMask);
    widget.onPointerAction(normX: norm.dx, normY: norm.dy, buttons: 0);
  }

  Offset _centroid() {
    var x = 0.0;
    var y = 0.0;
    for (final p in _activePointers.values) {
      x += p.dx;
      y += p.dy;
    }
    return Offset(x / _activePointers.length, y / _activePointers.length);
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final viewport = constraints.biggest;
        return Listener(
          behavior: HitTestBehavior.opaque,
          onPointerDown: (e) => _handlePointerDown(e, viewport),
          onPointerMove: (e) => _handlePointerMove(e, viewport),
          onPointerUp: (e) => _handlePointerUp(e, viewport),
          onPointerCancel: (e) => _activePointers.remove(e.pointer),
          child: GestureDetector(
            behavior: HitTestBehavior.translucent,
            onLongPressStart: (d) => _handleLongPress(d, viewport),
            child: Stack(
              children: [
                InteractiveViewer(
                  transformationController: _transformController,
                  minScale: 1.0,
                  maxScale: 4.0,
                  panEnabled: false,
                  scaleEnabled: widget.mode != TouchInputMode.fpsLook,
                  child: SizedBox.expand(child: widget.child),
                ),
                if (widget.mode == TouchInputMode.trackpad)
                  Positioned(
                    left: widget.cursorNorm.dx * viewport.width - 7,
                    top: widget.cursorNorm.dy * viewport.height - 7,
                    child: IgnorePointer(
                      child: Container(
                        width: 14,
                        height: 14,
                        decoration: BoxDecoration(
                          color: _isDraggingSelection
                              ? const Color(0xFF8E75FF)
                              : Colors.white,
                          shape: BoxShape.circle,
                          border: Border.all(
                            color: const Color(0xFF0F0E13),
                            width: 2,
                          ),
                          boxShadow: const [
                            BoxShadow(color: Colors.black54, blurRadius: 4),
                          ],
                        ),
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
