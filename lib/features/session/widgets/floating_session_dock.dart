import 'dart:async';
import 'dart:math' as math;
import 'dart:ui';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../core/l10n/app_strings.dart';
import '../../../core/models/viewer_models.dart';
import 'remote_keyboard_deck.dart';

/// UU-Remote-inspired edge-snapping floating orb with auto-idle dimming
/// and a clear labeled Quick Control Sheet.
class FloatingSessionDock extends StatefulWidget {
  const FloatingSessionDock({
    super.key,
    required this.expanded,
    required this.onExpandedChanged,
    required this.scene,
    required this.touchMode,
    required this.overlayPreset,
    required this.editOverlay,
    required this.keyboardMode,
    required this.showHud,
    required this.muted,
    required this.orientationMode,
    required this.fillScreen,
    required this.privacyMode,
    required this.lockAfterEnd,
    required this.blockRemoteInput,
    required this.muteRemoteSpeakers,
    required this.viewOnly,
    required this.onSceneChanged,
    required this.onTouchModeChanged,
    required this.onOverlayPresetChanged,
    required this.onToggleEditOverlay,
    required this.onSelectKeyboardMode,
    required this.onToggleHud,
    required this.onToggleMute,
    required this.onToggleOrientation,
    required this.onResetAutoOrientation,
    required this.onToggleFillScreen,
    required this.onTogglePrivacyMode,
    required this.onToggleLockAfterEnd,
    required this.onToggleBlockRemoteInput,
    required this.onToggleMuteRemoteSpeakers,
    required this.onToggleViewOnly,
    required this.onLockScreenNow,
    required this.onSendCtrlAltDel,
    required this.onRestartRemote,
    required this.onDisconnect,
  });

  final bool expanded;
  final ValueChanged<bool> onExpandedChanged;
  final ScenePolicy scene;
  final TouchInputMode touchMode;
  final ControlOverlayPreset overlayPreset;
  final bool editOverlay;
  final KeyboardDeckMode? keyboardMode;
  final bool showHud;
  final bool muted;
  final SessionOrientationMode orientationMode;
  final bool fillScreen;
  final bool privacyMode;
  final bool lockAfterEnd;
  final bool blockRemoteInput;
  final bool muteRemoteSpeakers;
  final bool viewOnly;

  final ValueChanged<ScenePolicy> onSceneChanged;
  final ValueChanged<TouchInputMode> onTouchModeChanged;
  final ValueChanged<ControlOverlayPreset> onOverlayPresetChanged;
  final VoidCallback onToggleEditOverlay;
  final ValueChanged<KeyboardDeckMode?> onSelectKeyboardMode;
  final VoidCallback onToggleHud;
  final VoidCallback onToggleMute;
  final VoidCallback onToggleOrientation;
  final VoidCallback onResetAutoOrientation;
  final VoidCallback onToggleFillScreen;
  final VoidCallback onTogglePrivacyMode;
  final VoidCallback onToggleLockAfterEnd;
  final VoidCallback onToggleBlockRemoteInput;
  final VoidCallback onToggleMuteRemoteSpeakers;
  final VoidCallback onToggleViewOnly;
  final VoidCallback onLockScreenNow;
  final VoidCallback onSendCtrlAltDel;
  final VoidCallback onRestartRemote;
  final VoidCallback onDisconnect;

  @override
  State<FloatingSessionDock> createState() => _FloatingSessionDockState();
}

class _FloatingSessionDockState extends State<FloatingSessionDock> {
  bool get _expanded => widget.expanded;
  bool _snappedRight = true;
  double _topOffset = 56;
  double? _dragLeft;
  bool _idle = false;
  Timer? _idleTimer;

  @override
  void initState() {
    super.initState();
    _armIdleTimer();
  }

  @override
  void didUpdateWidget(covariant FloatingSessionDock oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.expanded && !widget.expanded) {
      _armIdleTimer();
    } else if (!oldWidget.expanded && widget.expanded) {
      _idleTimer?.cancel();
      if (_idle) setState(() => _idle = false);
    }
  }

  @override
  void dispose() {
    _idleTimer?.cancel();
    super.dispose();
  }

  void _armIdleTimer() {
    _idleTimer?.cancel();
    if (_idle) setState(() => _idle = false);
    if (_expanded) return;
    _idleTimer = Timer(const Duration(seconds: 3), () {
      if (mounted && !_expanded) {
        setState(() => _idle = true);
      }
    });
  }

  void _toggleExpanded() {
    HapticFeedback.selectionClick();
    final next = !_expanded;
    setState(() => _idle = false);
    widget.onExpandedChanged(next);
    if (!next) _armIdleTimer();
  }

  void _openKb(KeyboardDeckMode target) {
    HapticFeedback.selectionClick();
    final next = widget.keyboardMode == target ? null : target;
    widget.onExpandedChanged(false);
    widget.onSelectKeyboardMode(next);
    _armIdleTimer();
  }

  @override
  Widget build(BuildContext context) {
    final s = AppStringsScope.of(context);
    final screen = MediaQuery.sizeOf(context);
    final pad = MediaQuery.paddingOf(context);
    const orbSize = 44.0;
    const edgeMargin = 12.0;

    final minX = pad.left + edgeMargin;
    final maxX =
        math.max(minX, screen.width - pad.right - orbSize - edgeMargin);
    final minY = pad.top + edgeMargin;
    final maxY =
        math.max(minY, screen.height - pad.bottom - orbSize - edgeMargin);

    final clampedTop = _topOffset.clamp(minY, maxY).toDouble();
    final leftPos = (_dragLeft ?? (_snappedRight ? maxX : minX))
        .clamp(minX, maxX)
        .toDouble();

    return Positioned.fill(
      child: Stack(
        children: [
          if (_expanded)
            Positioned.fill(
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: _toggleExpanded,
                child: Container(color: Colors.black.withValues(alpha: 0.25)),
              ),
            ),

          // Edge-snapping floating orb (strictly inside landscape/portrait safe bounds)
          AnimatedPositioned(
            duration: _dragLeft != null
                ? Duration.zero
                : const Duration(milliseconds: 220),
            curve: Curves.easeOutCubic,
            left: leftPos,
            top: clampedTop,
            child: AnimatedOpacity(
              duration: const Duration(milliseconds: 280),
              opacity: (_idle && !_expanded) ? 0.78 : 1.0,
              child: GestureDetector(
                onPanStart: (_) {
                  _idleTimer?.cancel();
                  setState(() {
                    _idle = false;
                    _dragLeft = leftPos;
                  });
                },
                onPanUpdate: (d) {
                  setState(() {
                    _dragLeft = ((_dragLeft ?? leftPos) + d.delta.dx)
                        .clamp(minX, maxX)
                        .toDouble();
                    _topOffset = (_topOffset + d.delta.dy)
                        .clamp(minY, maxY)
                        .toDouble();
                  });
                },
                onPanEnd: (_) {
                  final currentX = _dragLeft ?? leftPos;
                  setState(() {
                    _snappedRight =
                        (currentX + orbSize * 0.5) >= screen.width * 0.5;
                    _dragLeft = null;
                  });
                  _armIdleTimer();
                },
                onTap: _toggleExpanded,
                child: ClipOval(
                  child: BackdropFilter(
                    filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
                    child: Container(
                      width: orbSize,
                      height: orbSize,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: const Color(0xE0111622),
                        border: Border.all(
                          color: _expanded
                              ? const Color(0xFF9B98FF)
                              : const Color(0xFF6E6BFF),
                          width: 1.5,
                        ),
                        boxShadow: [
                          BoxShadow(
                            color:
                                const Color(0xFF6E6BFF).withValues(alpha: 0.35),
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
            ),
          ),

          // Expanded UU-style Quick Control Sheet
          if (_expanded)
            Positioned(
              right: _snappedRight ? pad.right + 12 : null,
              left: _snappedRight ? null : pad.left + 12,
              top: pad.top + 10,
              bottom: pad.bottom + 10,
              child: Align(
                alignment:
                    _snappedRight ? Alignment.centerRight : Alignment.centerLeft,
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(20),
                  child: BackdropFilter(
                    filter: ImageFilter.blur(sigmaX: 18, sigmaY: 18),
                    child: Container(
                      width: 316,
                      constraints: BoxConstraints(
                        maxHeight: math.max(
                          180.0,
                          screen.height - pad.top - pad.bottom - 20,
                        ),
                      ),
                      padding: const EdgeInsets.all(14),
                      decoration: BoxDecoration(
                        color: const Color(0xEB101522),
                        borderRadius: BorderRadius.circular(20),
                        border: Border.all(color: const Color(0xFF283450)),
                        boxShadow: const [
                          BoxShadow(color: Colors.black54, blurRadius: 24),
                        ],
                      ),
                      child: SingleChildScrollView(
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            // Header
                            Row(
                              children: [
                                Text(
                                  s.t('quick_actions'),
                                  style: const TextStyle(
                                    color: Color(0xFFF3F6FC),
                                    fontSize: 13,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                                const Spacer(),
                                InkWell(
                                  borderRadius: BorderRadius.circular(8),
                                  onTap: _toggleExpanded,
                                  child: const Padding(
                                    padding: EdgeInsets.all(4),
                                    child: Icon(
                                      Icons.close_rounded,
                                      size: 18,
                                      color: Color(0xFF8E9AB5),
                                    ),
                                  ),
                                ),
                              ],
                            ),
                            const SizedBox(height: 10),

                            // 4x2 Labeled Quick Action Grid (UU style)
                            GridView.count(
                              crossAxisCount: 4,
                              shrinkWrap: true,
                              physics: const NeverScrollableScrollPhysics(),
                              mainAxisSpacing: 8,
                              crossAxisSpacing: 8,
                              childAspectRatio: 0.96,
                              children: [
                                _actionTile(
                                  icon: Icons.keyboard_outlined,
                                  label: s.t('kb_pc'),
                                  active: widget.keyboardMode ==
                                      KeyboardDeckMode.pc,
                                  onTap: () => _openKb(KeyboardDeckMode.pc),
                                ),
                                _actionTile(
                                  icon: Icons.translate_rounded,
                                  label: s.t('kb_ime'),
                                  active: widget.keyboardMode ==
                                      KeyboardDeckMode.ime,
                                  onTap: () => _openKb(KeyboardDeckMode.ime),
                                ),
                                _actionTile(
                                  icon: Icons.bolt_rounded,
                                  label: s.t('kb_shortcuts'),
                                  active: widget.keyboardMode ==
                                      KeyboardDeckMode.shortcuts,
                                  onTap: () =>
                                      _openKb(KeyboardDeckMode.shortcuts),
                                ),
                                _actionTile(
                                  icon: Icons.sports_esports_outlined,
                                  label: s.t('gamepad_label'),
                                  active: widget.overlayPreset !=
                                      ControlOverlayPreset.off,
                                  onTap: () {
                                    HapticFeedback.selectionClick();
                                    final next = widget.overlayPreset ==
                                            ControlOverlayPreset.off
                                        ? ControlOverlayPreset.fps
                                        : ControlOverlayPreset.off;
                                    widget.onOverlayPresetChanged(next);
                                  },
                                ),
                                _actionTile(
                                  icon: widget.fillScreen
                                      ? Icons.fit_screen_rounded
                                      : Icons.fullscreen_rounded,
                                  label: widget.fillScreen
                                      ? s.t('fill_screen')
                                      : s.t('fit_screen'),
                                  active: !widget.fillScreen,
                                  onTap: () {
                                    HapticFeedback.selectionClick();
                                    widget.onToggleFillScreen();
                                  },
                                ),
                                _actionTile(
                                  icon: switch (widget.orientationMode) {
                                    SessionOrientationMode.auto =>
                                      Icons.screen_rotation_rounded,
                                    SessionOrientationMode.landscape =>
                                      Icons.screen_lock_landscape_rounded,
                                    SessionOrientationMode.portrait =>
                                      Icons.screen_lock_portrait_rounded,
                                  },
                                  label: s.t(widget.orientationMode.l10nKey),
                                  active: widget.orientationMode !=
                                      SessionOrientationMode.auto,
                                  onTap: () {
                                    HapticFeedback.selectionClick();
                                    widget.onToggleOrientation();
                                  },
                                  onLongPress: widget.orientationMode ==
                                          SessionOrientationMode.auto
                                      ? null
                                      : () {
                                          HapticFeedback.mediumImpact();
                                          widget.onResetAutoOrientation();
                                        },
                                ),
                                _actionTile(
                                  icon: widget.muted
                                      ? Icons.volume_off_outlined
                                      : Icons.volume_up_outlined,
                                  label: s.t('audio'),
                                  active: !widget.muted,
                                  onTap: () {
                                    HapticFeedback.selectionClick();
                                    widget.onToggleMute();
                                  },
                                ),
                                _actionTile(
                                  icon: Icons.monitor_heart_outlined,
                                  label: s.t('hud'),
                                  active: widget.showHud,
                                  onTap: () {
                                    HapticFeedback.selectionClick();
                                    widget.onToggleHud();
                                  },
                                ),
                              ],
                            ),

                            const SizedBox(height: 12),
                            _sectionLabel(s.t('remote_security')),
                            const SizedBox(height: 6),
                            Wrap(
                              spacing: 6,
                              runSpacing: 6,
                              children: [
                                _toggleChip(
                                  icon: Icons.visibility_off_outlined,
                                  label: s.t('privacy_mode'),
                                  selected: widget.privacyMode,
                                  onTap: widget.onTogglePrivacyMode,
                                ),
                                _toggleChip(
                                  icon: Icons.lock_clock_outlined,
                                  label: s.t('lock_after_end'),
                                  selected: widget.lockAfterEnd,
                                  onTap: widget.onToggleLockAfterEnd,
                                ),
                                _toggleChip(
                                  icon: Icons.do_not_touch_outlined,
                                  label: s.t('view_only'),
                                  selected: widget.viewOnly,
                                  accentColor: const Color(0xFFD97706),
                                  onTap: widget.onToggleViewOnly,
                                ),
                                _toggleChip(
                                  icon: Icons.phonelink_lock_outlined,
                                  label: s.t('block_remote_input'),
                                  selected: widget.blockRemoteInput,
                                  onTap: widget.onToggleBlockRemoteInput,
                                ),
                                _toggleChip(
                                  icon: Icons.volume_mute_outlined,
                                  label: s.t('mute_remote_speakers'),
                                  selected: widget.muteRemoteSpeakers,
                                  onTap: widget.onToggleMuteRemoteSpeakers,
                                ),
                              ],
                            ),

                            const SizedBox(height: 10),
                            _sectionLabel(s.t('remote_system')),
                            const SizedBox(height: 6),
                            Row(
                              children: [
                                Expanded(
                                  child: _systemBtn(
                                    icon: Icons.lock_outline_rounded,
                                    label: s.t('lock_now'),
                                    onTap: widget.onLockScreenNow,
                                  ),
                                ),
                                const SizedBox(width: 6),
                                Expanded(
                                  child: _systemBtn(
                                    icon: Icons.admin_panel_settings_outlined,
                                    label: s.t('ctrl_alt_del'),
                                    onTap: widget.onSendCtrlAltDel,
                                  ),
                                ),
                                const SizedBox(width: 6),
                                Expanded(
                                  child: _systemBtn(
                                    icon: Icons.restart_alt_rounded,
                                    label: s.t('restart_remote'),
                                    danger: true,
                                    onTap: widget.onRestartRemote,
                                  ),
                                ),
                              ],
                            ),

                            const SizedBox(height: 12),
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
                            Row(
                              children: [
                                _sectionLabel(s.t('gamepad_label')),
                                const Spacer(),
                                GestureDetector(
                                  onTap: () {
                                    widget.onExpandedChanged(false);
                                    widget.onToggleEditOverlay();
                                  },
                                  child: Text(
                                    s.t('edit_layout'),
                                    style: const TextStyle(
                                      color: Color(0xFF8B88FF),
                                      fontSize: 11,
                                      fontWeight: FontWeight.w600,
                                    ),
                                  ),
                                ),
                              ],
                            ),
                            const SizedBox(height: 6),
                            Wrap(
                              spacing: 6,
                              runSpacing: 6,
                              children: [
                                for (final o in ControlOverlayPreset.values)
                                  _choiceChip(
                                    s.t(o.l10nKey),
                                    selected: widget.overlayPreset == o,
                                    onTap: () =>
                                        widget.onOverlayPresetChanged(o),
                                  ),
                              ],
                            ),

                            const SizedBox(height: 12),
                            SizedBox(
                              width: double.infinity,
                              child: OutlinedButton.icon(
                                style: OutlinedButton.styleFrom(
                                  backgroundColor: const Color(0xFF2B141A),
                                  foregroundColor: const Color(0xFFFF7B7B),
                                  side: const BorderSide(
                                    color: Color(0xFF6B2832),
                                  ),
                                  padding:
                                      const EdgeInsets.symmetric(vertical: 9),
                                  shape: RoundedRectangleBorder(
                                    borderRadius: BorderRadius.circular(11),
                                  ),
                                ),
                                onPressed: widget.onDisconnect,
                                icon: const Icon(
                                  Icons.call_end_rounded,
                                  size: 16,
                                ),
                                label: Text(
                                  s.t('disconnect'),
                                  style: const TextStyle(
                                    fontSize: 12,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }

  Widget _actionTile({
    required IconData icon,
    required String label,
    required bool active,
    required VoidCallback onTap,
    VoidCallback? onLongPress,
  }) {
    return InkWell(
      borderRadius: BorderRadius.circular(12),
      onTap: onTap,
      onLongPress: onLongPress,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 6),
        decoration: BoxDecoration(
          color: active ? const Color(0xFF1F2747) : const Color(0xFF171E2E),
          borderRadius: BorderRadius.circular(12),
          border: Border.all(
            color: active
                ? const Color(0xFF6E6BFF).withValues(alpha: 0.65)
                : const Color(0xFF26314A),
          ),
        ),
        child: Column(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Icon(
              icon,
              size: 18,
              color: active ? const Color(0xFF9E9BFF) : const Color(0xFFC8D2E8),
            ),
            const SizedBox(height: 5),
            Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: active ? Colors.white : const Color(0xFFA8B4CE),
                fontSize: 10,
                fontWeight: active ? FontWeight.w700 : FontWeight.w500,
              ),
            ),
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

  Widget _toggleChip({
    required IconData icon,
    required String label,
    required bool selected,
    required VoidCallback onTap,
    Color accentColor = const Color(0xFF6E6BFF),
  }) {
    return InkWell(
      borderRadius: BorderRadius.circular(8),
      onTap: () {
        HapticFeedback.selectionClick();
        onTap();
      },
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
        decoration: BoxDecoration(
          color: selected ? accentColor : const Color(0xFF171E2E),
          borderRadius: BorderRadius.circular(8),
          border: Border.all(
            color: selected
                ? accentColor.withValues(alpha: 0.9)
                : const Color(0xFF26314A),
          ),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              icon,
              size: 13,
              color: selected ? Colors.white : const Color(0xFFB4C0DA),
            ),
            const SizedBox(width: 4),
            Text(
              label,
              style: const TextStyle(
                color: Colors.white,
                fontSize: 11,
                fontWeight: FontWeight.w600,
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _systemBtn({
    required IconData icon,
    required String label,
    required VoidCallback onTap,
    bool danger = false,
  }) {
    return InkWell(
      borderRadius: BorderRadius.circular(9),
      onTap: () {
        HapticFeedback.selectionClick();
        onTap();
      },
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 7),
        decoration: BoxDecoration(
          color: danger ? const Color(0xFF2A1920) : const Color(0xFF171E2E),
          borderRadius: BorderRadius.circular(9),
          border: Border.all(
            color: danger ? const Color(0xFF5E2A36) : const Color(0xFF26314A),
          ),
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              icon,
              size: 15,
              color:
                  danger ? const Color(0xFFFF8A8A) : const Color(0xFFC8D2E8),
            ),
            const SizedBox(height: 3),
            Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: danger ? const Color(0xFFFFB4B4) : Colors.white,
                fontSize: 10,
                fontWeight: FontWeight.w600,
              ),
            ),
          ],
        ),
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
      onTap: () {
        HapticFeedback.selectionClick();
        onTap();
      },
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
}
