import 'dart:ui';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Obsidian frosted-glass sticky modifier & desktop shortcut bar.
class ModifierKeyBar extends StatefulWidget {
  const ModifierKeyBar({
    super.key,
    required this.onKeyTap,
    required this.onModifierChanged,
  });

  final void Function(int keyCode, int activeModifiers) onKeyTap;
  final void Function(int keyCode, bool active) onModifierChanged;

  @override
  State<ModifierKeyBar> createState() => _ModifierKeyBarState();
}

class _ModifierKeyBarState extends State<ModifierKeyBar> {
  bool _ctrl = false;
  bool _alt = false;
  bool _shift = false;
  bool _meta = false;

  int get _modMask =>
      (_ctrl ? 1 : 0) |
      (_alt ? 2 : 0) |
      (_shift ? 4 : 0) |
      (_meta ? 8 : 0);

  void _toggleMod(int keyCode, bool next, VoidCallback apply) {
    HapticFeedback.selectionClick();
    setState(apply);
    widget.onModifierChanged(keyCode, next);
  }

  void _fireCombo(int keyCode, int mods) {
    HapticFeedback.selectionClick();
    widget.onKeyTap(keyCode, mods);
  }

  @override
  Widget build(BuildContext context) {
    return ClipRRect(
      borderRadius: BorderRadius.circular(14),
      child: BackdropFilter(
        filter: ImageFilter.blur(sigmaX: 16, sigmaY: 16),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
          decoration: BoxDecoration(
            color: const Color(0xE0111622),
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: const Color(0xFF26314A)),
          ),
          child: SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Row(
              children: [
                _stickyPill('Ctrl', _ctrl, () {
                  _toggleMod(0x11, !_ctrl, () => _ctrl = !_ctrl);
                }),
                _stickyPill('Alt', _alt, () {
                  _toggleMod(0x12, !_alt, () => _alt = !_alt);
                }),
                _stickyPill('Shift', _shift, () {
                  _toggleMod(0x10, !_shift, () => _shift = !_shift);
                }),
                _stickyPill('⌘/Win', _meta, () {
                  _toggleMod(0x5B, !_meta, () => _meta = !_meta);
                }),
                _divider(),
                _comboPill('Copy', 0x43, 1),
                _comboPill('Paste', 0x56, 1),
                _comboPill('Undo', 0x5A, 1),
                _divider(),
                _tapPill('Esc', 0x1B),
                _tapPill('Tab', 0x09),
                _tapPill('Del', 0x2E),
                _tapPill('←', 0x25),
                _tapPill('↑', 0x26),
                _tapPill('↓', 0x28),
                _tapPill('→', 0x27),
                _tapPill('F5', 0x74),
                _tapPill('F11', 0x7A),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _divider() {
    return Container(
      width: 1,
      height: 18,
      margin: const EdgeInsets.only(right: 6),
      color: const Color(0xFF26314A),
    );
  }

  Widget _stickyPill(String label, bool active, VoidCallback onTap) {
    return Padding(
      padding: const EdgeInsets.only(right: 6),
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 120),
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
          decoration: BoxDecoration(
            color: active ? const Color(0xFF6E6BFF) : const Color(0xFF171E2E),
            borderRadius: BorderRadius.circular(8),
            border: Border.all(
              color:
                  active ? const Color(0xFF8582FF) : const Color(0xFF26314A),
            ),
          ),
          child: Text(
            label,
            style: const TextStyle(
              color: Colors.white,
              fontSize: 12,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ),
    );
  }

  Widget _comboPill(String label, int keyCode, int mods) {
    return Padding(
      padding: const EdgeInsets.only(right: 6),
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: () => _fireCombo(keyCode, mods),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
          decoration: BoxDecoration(
            color: const Color(0xFF1D2240),
            borderRadius: BorderRadius.circular(8),
            border: Border.all(
              color: const Color(0xFF6E6BFF).withValues(alpha: 0.35),
            ),
          ),
          child: Text(
            label,
            style: const TextStyle(
              color: Color(0xFFD5D4FF),
              fontSize: 12,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ),
    );
  }

  Widget _tapPill(String label, int keyCode) {
    return Padding(
      padding: const EdgeInsets.only(right: 6),
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: () {
          HapticFeedback.selectionClick();
          widget.onKeyTap(keyCode, _modMask);
        },
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
          decoration: BoxDecoration(
            color: const Color(0xFF171E2E),
            borderRadius: BorderRadius.circular(8),
            border: Border.all(color: const Color(0xFF26314A)),
          ),
          child: Text(
            label,
            style: const TextStyle(
              color: Color(0xFFF3F6FC),
              fontSize: 12,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ),
    );
  }
}
