import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../core/models/viewer_models.dart';

enum _TwoFingerIntent { undecided, scroll, zoom }

/// Multi-mode touch input surface designed for both office precision and low-latency gaming.
///
/// - Trackpad: accelerated relative pointer, tap=LMB, double-tap-hold=drag,
///   two-finger tap=RMB, three-finger tap=toggle soft keyboard,
///   two-finger vertical drag=scroll (at 1x) or pan (when zoomed),
///   two-finger pinch=smooth 1x-4x focal-anchored zoom.
/// - DirectTouch: exact unprojected coordinate click across zoom & FIT/FILL bounds,
///   single-finger drag=LMB drag, long-press=RMB with haptic feedback,
///   two-finger scroll/pinch-zoom/pan.
/// - FpsLook: raw high-sensitivity relative look delta.
class TouchControlSurface extends StatefulWidget {
  const TouchControlSurface({
    super.key,
    required this.mode,
    required this.cursorNorm,
    required this.contentAspectRatio,
    required this.zoomNotifier,
    required this.onCursorChanged,
    required this.onPointerAction,
    this.onThreeFingerTap,
    this.showCursor = true,
    this.fillScreen = false,
    this.readOnly = false,
    required this.child,
  });

  final TouchInputMode mode;
  final Offset cursorNorm;
  final double contentAspectRatio;
  final ValueNotifier<double> zoomNotifier;
  final ValueChanged<Offset> onCursorChanged;
  final void Function({
    required double normX,
    required double normY,
    int buttons,
    int wheelY,
  }) onPointerAction;
  final VoidCallback? onThreeFingerTap;
  final bool showCursor;
  final bool fillScreen;
  final bool readOnly;
  final Widget child;

  @override
  State<TouchControlSurface> createState() => _TouchControlSurfaceState();
}

class _TouchControlSurfaceState extends State<TouchControlSurface>
    with SingleTickerProviderStateMixin {
  static const double _tapSlopPx = 18.0;
  static const int _maxTapMs = 450;
  static const Duration _clickHoldDuration = Duration(milliseconds: 35);

  double _scale = 1.0;
  Offset _pan = Offset.zero;

  final Map<int, Offset> _activePointers = {};
  Offset? _lastFocal;
  Offset? _gestureStartFocal;
  double? _lastPinchDist;
  double? _initialPinchDist;
  double _totalTravelPx = 0.0;
  int _maxPointersInGesture = 0;
  DateTime? _gestureStart;
  DateTime? _lastSingleTapUp;
  bool _isDraggingSelection = false;
  bool _directDragActive = false;
  bool _longPressFired = false;
  _TwoFingerIntent _twoFingerIntent = _TwoFingerIntent.undecided;
  double _scrollAccumulator = 0.0;

  late final AnimationController _rippleController;
  Offset? _rippleScreenPos;
  bool _rippleIsRightClick = false;

  @override
  void initState() {
    super.initState();
    _rippleController = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 280),
    );
    widget.zoomNotifier.addListener(_onExternalZoomReset);
  }

  @override
  void dispose() {
    widget.zoomNotifier.removeListener(_onExternalZoomReset);
    _rippleController.dispose();
    super.dispose();
  }

  void _triggerRipple(Offset screenPos, {required bool isRightClick}) {
    setState(() {
      _rippleScreenPos = screenPos;
      _rippleIsRightClick = isRightClick;
    });
    _rippleController.forward(from: 0.0);
  }

  void _onExternalZoomReset() {
    if ((widget.zoomNotifier.value - 1.0).abs() < 0.01 &&
        (_scale != 1.0 || _pan != Offset.zero)) {
      setState(() {
        _scale = 1.0;
        _pan = Offset.zero;
      });
    }
  }

  Rect _fittedContentRect(Size viewport) {
    final ar = widget.contentAspectRatio > 0.1
        ? widget.contentAspectRatio
        : (16.0 / 9.0);
    final viewAr =
        viewport.height > 0 ? viewport.width / viewport.height : ar;
    if (widget.fillScreen) {
      // Matches BoxFit.cover
      if (viewAr > ar) {
        final w = viewport.width;
        final h = w / ar;
        return Rect.fromLTWH(0, (viewport.height - h) * 0.5, w, h);
      } else {
        final h = viewport.height;
        final w = h * ar;
        return Rect.fromLTWH((viewport.width - w) * 0.5, 0, w, h);
      }
    } else {
      // Matches BoxFit.contain
      if (viewAr > ar) {
        final h = viewport.height;
        final w = h * ar;
        return Rect.fromLTWH((viewport.width - w) * 0.5, 0, w, h);
      } else {
        final w = viewport.width;
        final h = w / ar;
        return Rect.fromLTWH(0, (viewport.height - h) * 0.5, w, h);
      }
    }
  }

  Offset _screenToNorm(Offset screenPos, Size viewport) {
    final cx = viewport.width * 0.5;
    final cy = viewport.height * 0.5;
    final unscaled = Offset(
      (screenPos.dx - cx - _pan.dx) / _scale + cx,
      (screenPos.dy - cy - _pan.dy) / _scale + cy,
    );
    final rect = _fittedContentRect(viewport);
    final nx = ((unscaled.dx - rect.left) / rect.width).clamp(0.0, 1.0);
    final ny = ((unscaled.dy - rect.top) / rect.height).clamp(0.0, 1.0);
    return Offset(nx, ny);
  }

  Offset _normToScreen(Offset norm, Size viewport) {
    final rect = _fittedContentRect(viewport);
    final contentPt = Offset(
      rect.left + norm.dx * rect.width,
      rect.top + norm.dy * rect.height,
    );
    final cx = viewport.width * 0.5;
    final cy = viewport.height * 0.5;
    return Offset(
      (contentPt.dx - cx) * _scale + cx + _pan.dx,
      (contentPt.dy - cy) * _scale + cy + _pan.dy,
    );
  }

  Offset _clampPan(Offset rawPan, double scale, Size viewport) {
    if (scale <= 1.01) return Offset.zero;
    final maxDx = viewport.width * (scale - 1.0) * 0.5;
    final maxDy = viewport.height * (scale - 1.0) * 0.5;
    return Offset(
      rawPan.dx.clamp(-maxDx, maxDx),
      rawPan.dy.clamp(-maxDy, maxDy),
    );
  }

  double _applyAcceleration(double delta) {
    final mag = delta.abs();
    final gain = mag < 4.0 ? 1.0 : (1.0 + math.min(mag * 0.06, 1.8));
    return delta * gain;
  }

  double _twoFingerDistance() {
    if (_activePointers.length < 2) return 0.0;
    final pts = _activePointers.values.toList(growable: false);
    return (pts[0] - pts[1]).distance;
  }

  void _releaseActiveDrag() {
    if (_isDraggingSelection || _directDragActive) {
      _isDraggingSelection = false;
      _directDragActive = false;
      widget.onPointerAction(
        normX: widget.cursorNorm.dx,
        normY: widget.cursorNorm.dy,
        buttons: 0,
      );
    }
  }

  void _handlePointerDown(PointerDownEvent e, Size viewport) {
    _activePointers[e.pointer] = e.localPosition;
    if (_activePointers.length == 1) {
      _gestureStart = DateTime.now();
      _maxPointersInGesture = 1;
      _lastFocal = e.localPosition;
      _gestureStartFocal = e.localPosition;
      _totalTravelPx = 0.0;
      _lastPinchDist = null;
      _initialPinchDist = null;
      _twoFingerIntent = _TwoFingerIntent.undecided;
      _scrollAccumulator = 0.0;
      _directDragActive = false;
      _longPressFired = false;

      if (!widget.readOnly) {
        if (widget.mode == TouchInputMode.directTouch &&
            viewport.width > 0 &&
            viewport.height > 0) {
          final downNorm = _screenToNorm(e.localPosition, viewport);
          widget.onCursorChanged(downNorm);
          widget.onPointerAction(
            normX: downNorm.dx,
            normY: downNorm.dy,
            buttons: 0,
          );
        } else if (widget.mode == TouchInputMode.trackpad &&
            _lastSingleTapUp != null) {
          final gap = DateTime.now().difference(_lastSingleTapUp!);
          if (gap.inMilliseconds <= 280) {
            _isDraggingSelection = true;
            HapticFeedback.selectionClick();
            widget.onPointerAction(
              normX: widget.cursorNorm.dx,
              normY: widget.cursorNorm.dy,
              buttons: 1,
            );
          }
        }
      }
    } else {
      // Transitioning from 1 finger to 2+ fingers: release any active single-finger drag.
      _releaseActiveDrag();
      _maxPointersInGesture =
          math.max(_maxPointersInGesture, _activePointers.length);
      final center = _centroid();
      final dist = _twoFingerDistance();
      _lastFocal = center;
      _gestureStartFocal = center;
      _lastPinchDist = dist;
      _initialPinchDist = dist;
      _twoFingerIntent =
          _scale > 1.02 ? _TwoFingerIntent.zoom : _TwoFingerIntent.undecided;
    }
  }

  void _handlePointerMove(PointerMoveEvent e, Size viewport) {
    _activePointers[e.pointer] = e.localPosition;
    if (viewport.width <= 0 || viewport.height <= 0) return;

    if (_activePointers.length == 1) {
      // Ignore residual single-finger move after lifting one finger from a multi-touch gesture.
      if (_maxPointersInGesture > 1) return;

      final prev = _lastFocal ?? e.localPosition;
      final delta = e.localPosition - prev;
      _lastFocal = e.localPosition;
      _totalTravelPx += delta.distance;

      if (widget.readOnly) {
        // In View-Only mode, single-finger drag smoothly pans when zoomed in.
        if (_scale > 1.02) {
          final nextPan = _clampPan(_pan + delta, _scale, viewport);
          setState(() => _pan = nextPan);
        }
        return;
      }

      if (widget.mode == TouchInputMode.trackpad ||
          widget.mode == TouchInputMode.fpsLook) {
        final gain = widget.mode == TouchInputMode.fpsLook ? 1.6 : (1.0 / _scale);
        final rect = _fittedContentRect(viewport);
        final dx = _applyAcceleration(delta.dx) * gain / rect.width;
        final dy = _applyAcceleration(delta.dy) * gain / rect.height;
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
        // DirectTouch: once moved past tap slop, hold LMB for natural window/slider drag.
        if (_longPressFired) return;
        final next = _screenToNorm(e.localPosition, viewport);
        if (!_directDragActive && _totalTravelPx >= _tapSlopPx) {
          _directDragActive = true;
          final startNorm = _screenToNorm(
            _gestureStartFocal ?? e.localPosition,
            viewport,
          );
          widget.onCursorChanged(startNorm);
          widget.onPointerAction(
            normX: startNorm.dx,
            normY: startNorm.dy,
            buttons: 1,
          );
        }
        widget.onCursorChanged(next);
        if (_directDragActive) {
          widget.onPointerAction(
            normX: next.dx,
            normY: next.dy,
            buttons: 1,
          );
        }
      }
    } else if (_activePointers.length == 2) {
      final center = _centroid();
      final prevCenter = _lastFocal ?? center;
      final dist = _twoFingerDistance();
      final prevDist = _lastPinchDist ?? dist;
      _lastFocal = center;
      _lastPinchDist = dist;

      final panDelta = center - prevCenter;
      _totalTravelPx += panDelta.distance + (dist - prevDist).abs();

      if (widget.mode == TouchInputMode.fpsLook) {
        if (!widget.readOnly) _emitScroll(panDelta.dy);
        return;
      }

      if (_twoFingerIntent == _TwoFingerIntent.undecided) {
        final pinchSpread = (dist - (_initialPinchDist ?? dist)).abs();
        final verticalShift =
            (center.dy - (_gestureStartFocal?.dy ?? center.dy)).abs();
        if (widget.readOnly || pinchSpread > 18.0) {
          _twoFingerIntent = _TwoFingerIntent.zoom;
        } else if (verticalShift > 10.0) {
          _twoFingerIntent = _TwoFingerIntent.scroll;
        } else {
          return;
        }
      }

      if (_twoFingerIntent == _TwoFingerIntent.zoom && prevDist > 20.0) {
        final nextScale = (_scale * (dist / prevDist)).clamp(1.0, 4.0);
        final ratio = nextScale / _scale;
        final focalFromCenter =
            center - Offset(viewport.width * 0.5, viewport.height * 0.5);
        final anchoredPan =
            focalFromCenter * (1.0 - ratio) + _pan * ratio + panDelta;
        final clampedScale = nextScale < 1.03 ? 1.0 : nextScale;
        final nextPan = _clampPan(anchoredPan, clampedScale, viewport);
        setState(() {
          _scale = clampedScale;
          _pan = _scale == 1.0 ? Offset.zero : nextPan;
        });
        widget.zoomNotifier.value = _scale;
      } else if (_twoFingerIntent == _TwoFingerIntent.scroll &&
          !widget.readOnly) {
        _emitScroll(panDelta.dy);
      }
    }
  }

  void _emitScroll(double dy) {
    _scrollAccumulator += dy;
    const stepPx = 16.0;
    if (_scrollAccumulator.abs() >= stepPx) {
      final steps = (_scrollAccumulator / stepPx).truncate();
      _scrollAccumulator -= steps * stepPx;
      // Protocol A expects scroll notch units (desktop multiplies by WHEEL_DELTA on Windows
      // and passes directly to enigo on macOS/Linux).
      widget.onPointerAction(
        normX: widget.cursorNorm.dx,
        normY: widget.cursorNorm.dy,
        wheelY: steps * 2,
      );
    }
  }

  void _handlePointerUp(PointerUpEvent e, Size viewport) {
    _activePointers.remove(e.pointer);
    if (_activePointers.isNotEmpty) {
      _lastFocal = _centroid();
      _lastPinchDist = null;
      return;
    }

    if (_isDraggingSelection || _directDragActive) {
      _releaseActiveDrag();
      return;
    }

    if (_longPressFired) {
      _longPressFired = false;
      return;
    }

    if (widget.readOnly) return;

    final elapsed = _gestureStart == null
        ? const Duration(seconds: 1)
        : DateTime.now().difference(_gestureStart!);

    // Only treat as a tap if finger(s) did not drag/scroll/pinch beyond tap slop.
    if (elapsed.inMilliseconds < _maxTapMs && _totalTravelPx < _tapSlopPx) {
      if (_maxPointersInGesture == 1) {
        if (widget.mode == TouchInputMode.directTouch &&
            viewport.width > 0 &&
            viewport.height > 0) {
          final next = _screenToNorm(e.localPosition, viewport);
          widget.onCursorChanged(next);
          _click(next, buttonMask: 1);
          _triggerRipple(e.localPosition, isRightClick: false);
        } else {
          _click(widget.cursorNorm, buttonMask: 1);
          _triggerRipple(
            _normToScreen(widget.cursorNorm, viewport),
            isRightClick: false,
          );
        }
        _lastSingleTapUp = DateTime.now();
      } else if (_maxPointersInGesture == 2) {
        HapticFeedback.lightImpact();
        _click(widget.cursorNorm, buttonMask: 2);
        _triggerRipple(
          _normToScreen(widget.cursorNorm, viewport),
          isRightClick: true,
        );
      } else if (_maxPointersInGesture >= 3) {
        HapticFeedback.mediumImpact();
        widget.onThreeFingerTap?.call();
      }
    }
  }

  void _handlePointerCancel(PointerCancelEvent e) {
    _activePointers.remove(e.pointer);
    if (_activePointers.isEmpty) {
      _releaseActiveDrag();
    }
  }

  void _handleLongPress(LongPressStartDetails details, Size viewport) {
    if (widget.readOnly) return;
    if (widget.mode != TouchInputMode.directTouch) return;
    if (_maxPointersInGesture > 1 || _totalTravelPx >= _tapSlopPx) return;
    if (viewport.width <= 0 || viewport.height <= 0) return;
    _longPressFired = true;
    final next = _screenToNorm(details.localPosition, viewport);
    HapticFeedback.mediumImpact();
    widget.onCursorChanged(next);
    _click(next, buttonMask: 2);
    _triggerRipple(details.localPosition, isRightClick: true);
  }

  void _click(Offset norm, {required int buttonMask}) {
    widget.onPointerAction(normX: norm.dx, normY: norm.dy, buttons: buttonMask);
    Future<void>.delayed(_clickHoldDuration, () {
      if (!mounted) return;
      widget.onPointerAction(normX: norm.dx, normY: norm.dy, buttons: 0);
    });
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
        final cursorPt = _normToScreen(widget.cursorNorm, viewport);

        return Listener(
          behavior: HitTestBehavior.opaque,
          onPointerDown: (e) => _handlePointerDown(e, viewport),
          onPointerMove: (e) => _handlePointerMove(e, viewport),
          onPointerUp: (e) => _handlePointerUp(e, viewport),
          onPointerCancel: _handlePointerCancel,
          child: GestureDetector(
            behavior: HitTestBehavior.translucent,
            onLongPressStart: (d) => _handleLongPress(d, viewport),
            child: Stack(
              children: [
                ClipRect(
                  child: Transform.translate(
                    offset: _pan,
                    child: Transform.scale(
                      scale: _scale,
                      alignment: Alignment.center,
                      child: SizedBox.expand(child: widget.child),
                    ),
                  ),
                ),
                if (_rippleScreenPos != null)
                  AnimatedBuilder(
                    animation: _rippleController,
                    builder: (_, __) {
                      final t = _rippleController.value;
                      if (t <= 0.0 || t >= 1.0) return const SizedBox.shrink();
                      final radius = 8.0 + 20.0 * Curves.easeOut.transform(t);
                      final color = _rippleIsRightClick
                          ? const Color(0xFF34D399)
                          : const Color(0xFF8582FF);
                      return Positioned(
                        left: _rippleScreenPos!.dx - radius,
                        top: _rippleScreenPos!.dy - radius,
                        child: IgnorePointer(
                          child: Container(
                            width: radius * 2,
                            height: radius * 2,
                            decoration: BoxDecoration(
                              shape: BoxShape.circle,
                              border: Border.all(
                                color: color.withValues(alpha: (1.0 - t) * 0.9),
                                width: 2.0,
                              ),
                              color: color.withValues(alpha: (1.0 - t) * 0.16),
                            ),
                          ),
                        ),
                      );
                    },
                  ),
                if (widget.showCursor && widget.mode == TouchInputMode.trackpad)
                  Positioned(
                    left: cursorPt.dx - 7,
                    top: cursorPt.dy - 7,
                    child: IgnorePointer(
                      child: Container(
                        width: 14,
                        height: 14,
                        decoration: BoxDecoration(
                          color: _isDraggingSelection
                              ? const Color(0xFF8582FF)
                              : Colors.white,
                          shape: BoxShape.circle,
                          border: Border.all(
                            color: const Color(0xFF0A0D14),
                            width: 2,
                          ),
                          boxShadow: const [
                            BoxShadow(color: Colors.black54, blurRadius: 5),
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
