import 'dart:ui';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../core/l10n/app_strings.dart';

enum KeyboardDeckMode { pc, ime, shortcuts }

enum _ModLatch { off, oneshot, locked }

/// UU-Remote-inspired 3-mode floating keyboard deck for mobile remote desktop:
/// 1. Full PC QWERTY virtual keyboard (with Fn/F1-F12, sticky/locked modifiers,
///    press-and-hold keycaps, and translucent glass mode).
/// 2. Real-time System IME streaming (Chinese/English/Voice sent live without
///    needing a "Send" button) paired with a floating accessory key strip.
/// 3. OS-aware Shortcut Palette (auto-detects macOS vs Windows/Linux).
class RemoteKeyboardDeck extends StatefulWidget {
  const RemoteKeyboardDeck({
    super.key,
    required this.mode,
    required this.remotePlatform,
    required this.onModeChanged,
    required this.onKeyEvent,
    required this.onSendText,
    required this.onClose,
  });

  final KeyboardDeckMode mode;
  final String remotePlatform;
  final ValueChanged<KeyboardDeckMode> onModeChanged;
  final void Function({
    required int keyCode,
    required bool pressed,
    int modifiers,
  }) onKeyEvent;
  final ValueChanged<String> onSendText;
  final VoidCallback onClose;

  @override
  State<RemoteKeyboardDeck> createState() => _RemoteKeyboardDeckState();
}

class _RemoteKeyboardDeckState extends State<RemoteKeyboardDeck>
    with WidgetsBindingObserver {
  static const String _sentinel = '\u200B';

  _ModLatch _ctrl = _ModLatch.off;
  _ModLatch _alt = _ModLatch.off;
  _ModLatch _shift = _ModLatch.off;
  _ModLatch _meta = _ModLatch.off;
  bool _caps = false;
  bool _fnMode = false;
  bool _translucent = true;
  bool? _macOverride;

  final TextEditingController _imeController =
      TextEditingController(text: _sentinel);
  final FocusNode _imeFocusNode = FocusNode();
  bool _resettingIme = false;
  bool _imeWasVisible = false;

  bool get _isMacHost {
    if (_macOverride != null) return _macOverride!;
    final p = widget.remotePlatform.toLowerCase();
    return p.contains('mac') || p.contains('darwin') || p.contains('osx');
  }

  int get _modMask =>
      (_ctrl != _ModLatch.off ? 1 : 0) |
      (_alt != _ModLatch.off ? 2 : 0) |
      (_shift != _ModLatch.off ? 4 : 0) |
      (_meta != _ModLatch.off ? 8 : 0);

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _imeController.selection = const TextSelection.collapsed(offset: 1);
    _imeController.addListener(_handleImeChanged);
    if (widget.mode == KeyboardDeckMode.ime) {
      _requestImeFocus();
    }
  }

  @override
  void didUpdateWidget(covariant RemoteKeyboardDeck oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.mode == KeyboardDeckMode.ime &&
        oldWidget.mode != KeyboardDeckMode.ime) {
      _imeWasVisible = false;
      _requestImeFocus();
    } else if (widget.mode != KeyboardDeckMode.ime &&
        oldWidget.mode == KeyboardDeckMode.ime) {
      _imeWasVisible = false;
      _imeFocusNode.unfocus();
      SystemChannels.textInput.invokeMethod<void>('TextInput.hide');
    }
  }

  @override
  void didChangeMetrics() {
    if (!mounted || widget.mode != KeyboardDeckMode.ime) return;
    final views = WidgetsBinding.instance.platformDispatcher.views;
    if (views.isEmpty) return;
    final view = views.first;
    final bottomInset = view.viewInsets.bottom / view.devicePixelRatio;
    if (bottomInset > 80) {
      _imeWasVisible = true;
    } else if (_imeWasVisible && bottomInset <= 0) {
      _imeWasVisible = false;
      widget.onClose();
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _releaseAllModifiers();
    _imeController.removeListener(_handleImeChanged);
    _imeController.dispose();
    _imeFocusNode.dispose();
    super.dispose();
  }

  void _requestImeFocus() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && widget.mode == KeyboardDeckMode.ime) {
        _imeFocusNode.requestFocus();
        SystemChannels.textInput.invokeMethod<void>('TextInput.show');
      }
    });
  }

  void _handleImeChanged() {
    if (_resettingIme) return;
    final val = _imeController.value;
    // Wait until Pinyin / Wubi / handwriting IME finishes composing a word.
    if (!val.composing.isCollapsed) return;

    final text = val.text;
    if (text == _sentinel) return;

    if (text.isEmpty) {
      // User tapped Backspace on Android system or third-party IME.
      _tapKey(0x08);
    } else {
      final committed = text.replaceAll(_sentinel, '');
      if (committed.isNotEmpty) {
        final parts = committed.split('\n');
        for (var i = 0; i < parts.length; i++) {
          if (parts[i].isNotEmpty) {
            widget.onSendText(parts[i]);
          }
          if (i < parts.length - 1) {
            _tapKey(0x0D);
          }
        }
      }
    }

    _resettingIme = true;
    _imeController.value = const TextEditingValue(
      text: _sentinel,
      selection: TextSelection.collapsed(offset: 1),
    );
    _resettingIme = false;
  }

  void _releaseAllModifiers() {
    if (_ctrl != _ModLatch.off) {
      widget.onKeyEvent(keyCode: 0x11, pressed: false);
    }
    if (_alt != _ModLatch.off) {
      widget.onKeyEvent(keyCode: 0x12, pressed: false);
    }
    if (_shift != _ModLatch.off) {
      widget.onKeyEvent(keyCode: 0x10, pressed: false);
    }
    if (_meta != _ModLatch.off) {
      widget.onKeyEvent(keyCode: 0xE05B, pressed: false);
    }
  }

  void _cycleModifier(int keyCode, _ModLatch current, ValueChanged<_ModLatch> set) {
    HapticFeedback.selectionClick();
    final next = switch (current) {
      _ModLatch.off => _ModLatch.oneshot,
      _ModLatch.oneshot => _ModLatch.locked,
      _ModLatch.locked => _ModLatch.off,
    };
    setState(() => set(next));
    if (current == _ModLatch.off && next != _ModLatch.off) {
      widget.onKeyEvent(keyCode: keyCode, pressed: true);
    } else if (current != _ModLatch.off && next == _ModLatch.off) {
      widget.onKeyEvent(keyCode: keyCode, pressed: false);
    }
  }

  void _consumeOneshotModifiers() {
    var changed = false;
    if (_ctrl == _ModLatch.oneshot) {
      _ctrl = _ModLatch.off;
      widget.onKeyEvent(keyCode: 0x11, pressed: false);
      changed = true;
    }
    if (_alt == _ModLatch.oneshot) {
      _alt = _ModLatch.off;
      widget.onKeyEvent(keyCode: 0x12, pressed: false);
      changed = true;
    }
    if (_shift == _ModLatch.oneshot) {
      _shift = _ModLatch.off;
      widget.onKeyEvent(keyCode: 0x10, pressed: false);
      changed = true;
    }
    if (_meta == _ModLatch.oneshot) {
      _meta = _ModLatch.off;
      widget.onKeyEvent(keyCode: 0xE05B, pressed: false);
      changed = true;
    }
    if (changed && mounted) setState(() {});
  }

  void _tapKey(int keyCode, {int? overrideMods}) {
    HapticFeedback.selectionClick();
    final mods = overrideMods ?? _modMask;
    widget.onKeyEvent(keyCode: keyCode, pressed: true, modifiers: mods);
    widget.onKeyEvent(keyCode: keyCode, pressed: false, modifiers: mods);
    if (overrideMods == null) {
      _consumeOneshotModifiers();
    }
  }

  Future<void> _pastePhoneClipboard() async {
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    final text = data?.text ?? '';
    if (text.isEmpty) return;
    HapticFeedback.lightImpact();
    widget.onSendText(text);
  }

  @override
  Widget build(BuildContext context) {
    final s = AppStringsScope.of(context);
    final bgAlpha = _translucent ? 0.78 : 0.96;

    return ClipRRect(
      borderRadius: const BorderRadius.vertical(top: Radius.circular(18)),
      child: BackdropFilter(
        filter: ImageFilter.blur(
          sigmaX: _translucent ? 14 : 20,
          sigmaY: _translucent ? 14 : 20,
        ),
        child: Container(
          decoration: BoxDecoration(
            color: const Color(0xFF0E1320).withValues(alpha: bgAlpha),
            border: const Border(
              top: BorderSide(color: Color(0xFF283450), width: 1),
            ),
          ),
          child: SafeArea(
            top: false,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                _buildHeaderBar(s),
                if (widget.mode == KeyboardDeckMode.pc) _buildPcKeyboard(),
                if (widget.mode == KeyboardDeckMode.ime) _buildImeBar(s),
                if (widget.mode == KeyboardDeckMode.shortcuts)
                  _buildShortcutPalette(s),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildHeaderBar(AppStrings s) {
    return Container(
      height: 40,
      padding: const EdgeInsets.symmetric(horizontal: 10),
      decoration: const BoxDecoration(
        border: Border(
          bottom: BorderSide(color: Color(0xFF1E273D), width: 1),
        ),
      ),
      child: Row(
        children: [
          _modeTab(
            label: s.t('kb_pc'),
            icon: Icons.keyboard_outlined,
            active: widget.mode == KeyboardDeckMode.pc,
            onTap: () => widget.onModeChanged(KeyboardDeckMode.pc),
          ),
          const SizedBox(width: 6),
          _modeTab(
            label: s.t('kb_ime'),
            icon: Icons.translate_rounded,
            active: widget.mode == KeyboardDeckMode.ime,
            onTap: () => widget.onModeChanged(KeyboardDeckMode.ime),
          ),
          const SizedBox(width: 6),
          _modeTab(
            label: s.t('kb_shortcuts'),
            icon: Icons.bolt_rounded,
            active: widget.mode == KeyboardDeckMode.shortcuts,
            onTap: () => widget.onModeChanged(KeyboardDeckMode.shortcuts),
          ),
          const Spacer(),
          _headerIconBtn(
            icon: Icons.content_paste_go_rounded,
            tooltip: s.t('kb_paste_clip'),
            onTap: _pastePhoneClipboard,
          ),
          const SizedBox(width: 4),
          _headerIconBtn(
            icon: _translucent
                ? Icons.blur_on_rounded
                : Icons.blur_off_rounded,
            active: _translucent,
            tooltip: s.t('kb_translucent'),
            onTap: () => setState(() => _translucent = !_translucent),
          ),
          const SizedBox(width: 4),
          _headerIconBtn(
            icon: Icons.keyboard_hide_rounded,
            onTap: widget.onClose,
          ),
        ],
      ),
    );
  }

  Widget _modeTab({
    required String label,
    required IconData icon,
    required bool active,
    required VoidCallback onTap,
  }) {
    return GestureDetector(
      onTap: () {
        HapticFeedback.selectionClick();
        onTap();
      },
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 140),
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
        decoration: BoxDecoration(
          color: active ? const Color(0xFF6E6BFF) : const Color(0xFF171E2E),
          borderRadius: BorderRadius.circular(8),
          border: Border.all(
            color: active ? const Color(0xFF8B88FF) : const Color(0xFF26314A),
          ),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icon, size: 13, color: Colors.white),
            const SizedBox(width: 5),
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

  Widget _headerIconBtn({
    required IconData icon,
    bool active = false,
    String? tooltip,
    required VoidCallback onTap,
  }) {
    final btn = InkWell(
      borderRadius: BorderRadius.circular(8),
      onTap: onTap,
      child: Container(
        width: 30,
        height: 28,
        decoration: BoxDecoration(
          color: active ? const Color(0xFF1F2747) : const Color(0xFF171E2E),
          borderRadius: BorderRadius.circular(8),
          border: Border.all(
            color: active
                ? const Color(0xFF6E6BFF).withValues(alpha: 0.6)
                : const Color(0xFF26314A),
          ),
        ),
        child: Icon(
          icon,
          size: 15,
          color: active ? const Color(0xFF9E9BFF) : const Color(0xFFB7C2DC),
        ),
      ),
    );
    return tooltip == null ? btn : Tooltip(message: tooltip, child: btn);
  }

  // ---------------------------------------------------------------------------
  // Mode 1: Full PC Virtual Keyboard
  // ---------------------------------------------------------------------------

  Widget _buildPcKeyboard() {
    final isLandscape =
        MediaQuery.sizeOf(context).width > MediaQuery.sizeOf(context).height;
    final rowHeight = isLandscape ? 31.0 : 38.0;
    final shifted = _shift != _ModLatch.off;
    final upper = shifted ^ _caps;
    final metaLabel = _isMacHost ? '⌘' : 'Win';
    final isMac = _isMacHost;
    final primaryMod = isMac ? 8 : 1;

    return Padding(
      padding: const EdgeInsets.fromLTRB(5, 4, 5, 6),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          // UU-style scrollable Function & Quick Macro Strip (F1-F12 + Nav + OS combos)
          SizedBox(
            height: 27,
            child: ListView(
              scrollDirection: Axis.horizontal,
              children: [
                if (isMac) ...[
                  _fnPill('⌘C', () => _tapKey(0x63, overrideMods: primaryMod)),
                  _fnPill('⌘V', () => _tapKey(0x76, overrideMods: primaryMod)),
                  _fnPill('⌘Z', () => _tapKey(0x7A, overrideMods: primaryMod)),
                  _fnPill('⌘A', () => _tapKey(0x61, overrideMods: primaryMod)),
                  _fnPill('⌘S', () => _tapKey(0x73, overrideMods: primaryMod)),
                  _fnPill('⌘␣', () => _tapKey(0x20, overrideMods: 8)),
                  _fnPill('⌘⇥', () => _tapKey(0x09, overrideMods: 8)),
                  _fnPill('⌃↑', () => _tapKey(0xE026, overrideMods: 1)),
                  _fnPill('⌃␣', () => _tapKey(0x20, overrideMods: 1)),
                  _fnPill('⇧⌘4', () => _tapKey(0x34, overrideMods: 8 | 4)),
                  _fnPill('⌥⌘⎋', () => _tapKey(0x1B, overrideMods: 8 | 2)),
                  _fnPill('⌘W', () => _tapKey(0x77, overrideMods: 8)),
                ] else ...[
                  _fnPill('Ctrl+C', () => _tapKey(0x63, overrideMods: 1)),
                  _fnPill('Ctrl+V', () => _tapKey(0x76, overrideMods: 1)),
                  _fnPill('Ctrl+Z', () => _tapKey(0x7A, overrideMods: 1)),
                  _fnPill('Ctrl+A', () => _tapKey(0x61, overrideMods: 1)),
                  _fnPill('Ctrl+S', () => _tapKey(0x73, overrideMods: 1)),
                  _fnPill('Alt+Tab', () => _tapKey(0x09, overrideMods: 2)),
                  _fnPill('Win+D', () => _tapKey(0x64, overrideMods: 8)),
                  _fnPill('Alt+F4', () => _tapKey(0xE073, overrideMods: 2)),
                  _fnPill('CAD', () => _tapKey(0xF100, overrideMods: 0)),
                ],
                _fnPill('Home', () => _tapKey(0xE024)),
                _fnPill('End', () => _tapKey(0xE023)),
                _fnPill('PgUp', () => _tapKey(0xE021)),
                _fnPill('PgDn', () => _tapKey(0xE022)),
                _fnPill('Ins', () => _tapKey(0xE02D)),
                _fnPill('PrtSc', () => _tapKey(0xE02C)),
                for (var i = 0; i < 12; i++)
                  _fnPill('F${i + 1}', () => _tapKey(0xE070 + i)),
              ],
            ),
          ),
          const SizedBox(height: 4),
          // Row 1: Esc + Numbers (or F1-F12 in Fn mode) + Backspace
          SizedBox(
            height: rowHeight,
            child: Row(
              children: _fnMode
                  ? [
                      _key('Esc', 0x1B, flex: 12, accent: true),
                      _key('F1', 0xE070, flex: 10),
                      _key('F2', 0xE071, flex: 10),
                      _key('F3', 0xE072, flex: 10),
                      _key('F4', 0xE073, flex: 10),
                      _key('F5', 0xE074, flex: 10),
                      _key('F6', 0xE075, flex: 10),
                      _key('F7', 0xE076, flex: 10),
                      _key('F8', 0xE077, flex: 10),
                      _key('F9', 0xE078, flex: 10),
                      _key('F10', 0xE079, flex: 10),
                      _key('F11', 0xE07A, flex: 10),
                      _key('F12', 0xE07B, flex: 10),
                      _key('Del', 0xE02E, flex: 14, accent: true),
                    ]
                  : [
                      _key('Esc', 0x1B, flex: 12, accent: true),
                      _charKey(shifted ? '~' : '`', flex: 9),
                      _charKey(shifted ? '!' : '1', flex: 10),
                      _charKey(shifted ? '@' : '2', flex: 10),
                      _charKey(shifted ? '#' : '3', flex: 10),
                      _charKey(shifted ? '\$' : '4', flex: 10),
                      _charKey(shifted ? '%' : '5', flex: 10),
                      _charKey(shifted ? '^' : '6', flex: 10),
                      _charKey(shifted ? '&' : '7', flex: 10),
                      _charKey(shifted ? '*' : '8', flex: 10),
                      _charKey(shifted ? '(' : '9', flex: 10),
                      _charKey(shifted ? ')' : '0', flex: 10),
                      _charKey(shifted ? '_' : '-', flex: 9),
                      _charKey(shifted ? '+' : '=', flex: 9),
                      _key('⌫', 0x08, flex: 15, accent: true),
                    ],
            ),
          ),
          const SizedBox(height: 4),
          // Row 2: Tab + QWERTYUIOP + []\
          SizedBox(
            height: rowHeight,
            child: Row(
              children: [
                _key('Tab', 0x09, flex: 14, accent: true),
                for (final c in const [
                  'q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p'
                ])
                  _charKey(upper ? c.toUpperCase() : c, flex: 10),
                _charKey(shifted ? '{' : '[', flex: 10),
                _charKey(shifted ? '}' : ']', flex: 10),
                _charKey(shifted ? '|' : '\\', flex: 11),
              ],
            ),
          ),
          const SizedBox(height: 4),
          // Row 3: Caps + ASDFGHJKL + ;' + Enter
          SizedBox(
            height: rowHeight,
            child: Row(
              children: [
                _toggleCap(
                  'Caps',
                  active: _caps,
                  flex: 16,
                  onTap: () {
                    setState(() => _caps = !_caps);
                    _tapKey(0x14);
                  },
                ),
                for (final c in const ['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l'])
                  _charKey(upper ? c.toUpperCase() : c, flex: 10),
                _charKey(shifted ? ':' : ';', flex: 10),
                _charKey(shifted ? '"' : "'", flex: 10),
                _key('Enter', 0x0D, flex: 19, primary: true),
              ],
            ),
          ),
          const SizedBox(height: 4),
          // Row 4: Shift + ZXCVBNM + ,./ + Up + Del/Home
          SizedBox(
            height: rowHeight,
            child: Row(
              children: [
                _modKey('Shift', _shift, 0x10, flex: 18, onChanged: (v) => _shift = v),
                for (final c in const ['z', 'x', 'c', 'v', 'b', 'n', 'm'])
                  _charKey(upper ? c.toUpperCase() : c, flex: 10),
                _charKey(shifted ? '<' : ',', flex: 10),
                _charKey(shifted ? '>' : '.', flex: 10),
                _charKey(shifted ? '?' : '/', flex: 10),
                _key('↑', 0xE026, flex: 11, accent: true),
                _key(_fnMode ? 'Home' : 'Del', _fnMode ? 0xE024 : 0xE02E,
                    flex: 14, accent: true),
              ],
            ),
          ),
          const SizedBox(height: 4),
          // Row 5: Fn + Ctrl + Meta + Alt + Space + Arrows
          SizedBox(
            height: rowHeight,
            child: Row(
              children: [
                _toggleCap(
                  'Fn',
                  active: _fnMode,
                  flex: 11,
                  onTap: () {
                    HapticFeedback.selectionClick();
                    setState(() => _fnMode = !_fnMode);
                  },
                ),
                _modKey('Ctrl', _ctrl, 0x11, flex: 13, onChanged: (v) => _ctrl = v),
                _modKey(metaLabel, _meta, 0xE05B,
                    flex: 12, onChanged: (v) => _meta = v),
                _modKey(_isMacHost ? 'Opt' : 'Alt', _alt, 0x12,
                    flex: 12, onChanged: (v) => _alt = v),
                _key('Space', 0x20, flex: 44),
                _key(_fnMode ? 'PgUp' : '←', _fnMode ? 0xE021 : 0xE025,
                    flex: 11, accent: true),
                _key(_fnMode ? 'PgDn' : '↓', _fnMode ? 0xE022 : 0xE028,
                    flex: 11, accent: true),
                _key(_fnMode ? 'End' : '→', _fnMode ? 0xE023 : 0xE027,
                    flex: 11, accent: true),
              ],
            ),
          ),
        ],
      ),
    );
  }

  Widget _fnPill(String label, VoidCallback onTap) {
    return Padding(
      padding: const EdgeInsets.only(right: 5),
      child: InkWell(
        borderRadius: BorderRadius.circular(6),
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 9),
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: const Color(0xFF171F33),
            borderRadius: BorderRadius.circular(6),
            border: Border.all(color: const Color(0xFF2B3752)),
          ),
          child: Text(
            label,
            style: const TextStyle(
              color: Color(0xFFD5DCED),
              fontSize: 10.5,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ),
    );
  }

  Widget _charKey(String ch, {int flex = 10}) {
    final code = ch.codeUnitAt(0);
    return _key(ch, code, flex: flex);
  }

  Widget _key(
    String label,
    int keyCode, {
    int flex = 10,
    bool accent = false,
    bool primary = false,
  }) {
    return Expanded(
      flex: flex,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 2),
        child: _PressHoldKeycap(
          label: label,
          accent: accent,
          primary: primary,
          onDown: () {
            HapticFeedback.selectionClick();
            widget.onKeyEvent(
              keyCode: keyCode,
              pressed: true,
              modifiers: _modMask,
            );
          },
          onUp: () {
            widget.onKeyEvent(
              keyCode: keyCode,
              pressed: false,
              modifiers: _modMask,
            );
            _consumeOneshotModifiers();
          },
        ),
      ),
    );
  }

  Widget _modKey(
    String label,
    _ModLatch latch,
    int keyCode, {
    required int flex,
    required ValueChanged<_ModLatch> onChanged,
  }) {
    final active = latch != _ModLatch.off;
    final locked = latch == _ModLatch.locked;
    return Expanded(
      flex: flex,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 2),
        child: GestureDetector(
          onTap: () => _cycleModifier(keyCode, latch, onChanged),
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 100),
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: locked
                  ? const Color(0xFF6E6BFF)
                  : active
                      ? const Color(0xFF3E4299)
                      : const Color(0xFF1A2236),
              borderRadius: BorderRadius.circular(7),
              border: Border.all(
                color: locked
                    ? const Color(0xFFB3B0FF)
                    : active
                        ? const Color(0xFF6E6BFF)
                        : const Color(0xFF2B3752),
                width: locked ? 1.4 : 1,
              ),
            ),
            child: Stack(
              alignment: Alignment.center,
              children: [
                Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.clip,
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 11,
                    fontWeight: active ? FontWeight.w700 : FontWeight.w600,
                  ),
                ),
                if (active)
                  Positioned(
                    top: 3,
                    right: 4,
                    child: Container(
                      width: 4,
                      height: 4,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: locked
                            ? const Color(0xFF34D399)
                            : const Color(0xFFD5D4FF),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _toggleCap(
    String label, {
    required bool active,
    required int flex,
    required VoidCallback onTap,
  }) {
    return Expanded(
      flex: flex,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 2),
        child: GestureDetector(
          onTap: onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 100),
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: active ? const Color(0xFF6E6BFF) : const Color(0xFF1A2236),
              borderRadius: BorderRadius.circular(7),
              border: Border.all(
                color: active
                    ? const Color(0xFF9B98FF)
                    : const Color(0xFF2B3752),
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
        ),
      ),
    );
  }

  // ---------------------------------------------------------------------------
  // Mode 2: Real-Time System IME + UU Accessory Strip
  // ---------------------------------------------------------------------------

  Widget _buildImeBar(AppStrings s) {
    final metaLabel = _isMacHost ? '⌘' : 'Win';
    return Padding(
      padding: const EdgeInsets.fromLTRB(8, 5, 8, 6),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          // Compact accessory strip right above system / third-party IME
          SizedBox(
            height: 30,
            child: ListView(
              scrollDirection: Axis.horizontal,
              children: [
                _stripMod('Ctrl', _ctrl, 0x11, (v) => _ctrl = v),
                _stripMod(metaLabel, _meta, 0xE05B, (v) => _meta = v),
                _stripMod(_isMacHost ? 'Opt' : 'Alt', _alt, 0x12,
                    (v) => _alt = v),
                if (!_isMacHost) _stripTap('CAD', 0xF100),
                _stripTap('Esc', 0x1B),
                _stripTap('Tab', 0x09),
                _stripTap('←', 0xE025),
                _stripTap('↑', 0xE026),
                _stripTap('↓', 0xE028),
                _stripTap('→', 0xE027),
                _stripTap('Del', 0xE02E),
                _stripTap('⌫', 0x08),
                _stripTap('⏎', 0x0D),
              ],
            ),
          ),
          const SizedBox(height: 5),
          GestureDetector(
            onTap: _requestImeFocus,
            child: Container(
              height: 34,
              padding: const EdgeInsets.symmetric(horizontal: 10),
              decoration: BoxDecoration(
                color: const Color(0xFF151C2C),
                borderRadius: BorderRadius.circular(9),
                border: Border.all(color: const Color(0xFF283450)),
              ),
              child: Row(
                children: [
                  const Icon(
                    Icons.bolt_rounded,
                    size: 14,
                    color: Color(0xFF34D399),
                  ),
                  const SizedBox(width: 6),
                  Expanded(
                    child: TextField(
                      controller: _imeController,
                      focusNode: _imeFocusNode,
                      autofocus: true,
                      maxLines: 1,
                      keyboardType: TextInputType.text,
                      autocorrect: false,
                      enableSuggestions: true,
                      textInputAction: TextInputAction.send,
                      onSubmitted: (_) {
                        _tapKey(0x0D);
                        _requestImeFocus();
                      },
                      style: const TextStyle(
                        color: Color(0xFFF3F6FC),
                        fontSize: 13,
                      ),
                      decoration: InputDecoration(
                        isDense: true,
                        contentPadding: EdgeInsets.zero,
                        filled: false,
                        border: InputBorder.none,
                        enabledBorder: InputBorder.none,
                        focusedBorder: InputBorder.none,
                        hintText: s.t('kb_ime_live_hint'),
                        hintStyle: const TextStyle(
                          color: Color(0xFF6B7896),
                          fontSize: 12,
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  // ---------------------------------------------------------------------------
  // Mode 3: OS-Aware Shortcut Palette
  // ---------------------------------------------------------------------------

  Widget _buildShortcutPalette(AppStrings s) {
    final isMac = _isMacHost;
    final primaryMod = isMac ? 8 : 1; // Meta on macOS, Ctrl on Win/Linux
    final modSymbol = isMac ? '⌘' : 'Ctrl';

    final items = isMac
        ? <_ShortcutSpec>[
            _ShortcutSpec('$modSymbol C', s.t('sc_copy'), 0x63, primaryMod),
            _ShortcutSpec('$modSymbol V', s.t('sc_paste'), 0x76, primaryMod),
            _ShortcutSpec('$modSymbol X', s.t('sc_cut'), 0x78, primaryMod),
            _ShortcutSpec('$modSymbol Z', s.t('sc_undo'), 0x7A, primaryMod),
            _ShortcutSpec(
                '⇧$modSymbol Z', s.t('sc_redo'), 0x7A, primaryMod | 4),
            _ShortcutSpec('$modSymbol A', s.t('sc_select_all'), 0x61, primaryMod),
            _ShortcutSpec('$modSymbol S', s.t('sc_save'), 0x73, primaryMod),
            _ShortcutSpec('$modSymbol F', s.t('sc_find'), 0x66, primaryMod),
            _ShortcutSpec('$modSymbol ⇥', s.t('sc_switch_app'), 0x09, 8),
            _ShortcutSpec('$modSymbol ␣', s.t('sc_spotlight'), 0x20, 8),
            _ShortcutSpec('$modSymbol W', s.t('sc_close_win'), 0x77, 8),
            _ShortcutSpec('$modSymbol Q', s.t('sc_quit_app'), 0x71, 8),
            _ShortcutSpec('$modSymbol R', s.t('sc_refresh'), 0x72, 8),
            _ShortcutSpec('⌃⌘Q', s.t('sc_lock'), 0xF101, 0),
          ]
        : <_ShortcutSpec>[
            _ShortcutSpec('Ctrl+C', s.t('sc_copy'), 0x63, 1),
            _ShortcutSpec('Ctrl+V', s.t('sc_paste'), 0x76, 1),
            _ShortcutSpec('Ctrl+X', s.t('sc_cut'), 0x78, 1),
            _ShortcutSpec('Ctrl+Z', s.t('sc_undo'), 0x7A, 1),
            _ShortcutSpec('Ctrl+Y', s.t('sc_redo'), 0x79, 1),
            _ShortcutSpec('Ctrl+A', s.t('sc_select_all'), 0x61, 1),
            _ShortcutSpec('Ctrl+S', s.t('sc_save'), 0x73, 1),
            _ShortcutSpec('Ctrl+F', s.t('sc_find'), 0x66, 1),
            _ShortcutSpec('Alt+Tab', s.t('sc_switch_app'), 0x09, 2),
            _ShortcutSpec('Win+D', s.t('sc_desktop'), 0x64, 8),
            _ShortcutSpec('Alt+F4', s.t('sc_close_win'), 0xE073, 2),
            _ShortcutSpec('Ctrl+⇧+Esc', s.t('sc_task_mgr'), 0x1B, 1 | 4),
            _ShortcutSpec('F5', s.t('sc_refresh'), 0xE074, 0),
            _ShortcutSpec('Ctrl+Alt+Del', 'CAD', 0xF100, 0),
            _ShortcutSpec('Win+L', s.t('sc_lock'), 0xF101, 0),
          ];

    return Padding(
      padding: const EdgeInsets.fromLTRB(10, 8, 10, 10),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            children: [
              _stripMod('Ctrl', _ctrl, 0x11, (v) => _ctrl = v),
              _stripMod(isMac ? '⌘' : 'Win', _meta, 0xE05B, (v) => _meta = v),
              _stripMod(isMac ? 'Opt' : 'Alt', _alt, 0x12, (v) => _alt = v),
              _stripMod('Shift', _shift, 0x10, (v) => _shift = v),
              const Spacer(),
              GestureDetector(
                onTap: () {
                  HapticFeedback.selectionClick();
                  setState(() => _macOverride = !isMac);
                },
                child: Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                  decoration: BoxDecoration(
                    color: const Color(0xFF1D2240),
                    borderRadius: BorderRadius.circular(7),
                    border: Border.all(
                      color: const Color(0xFF6E6BFF).withValues(alpha: 0.45),
                    ),
                  ),
                  child: Text(
                    isMac ? 'macOS ⌘' : 'Win Ctrl',
                    style: const TextStyle(
                      color: Color(0xFFD5D4FF),
                      fontSize: 11,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          SizedBox(
            height: 92,
            child: GridView.builder(
              scrollDirection: Axis.horizontal,
              gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(
                crossAxisCount: 2,
                mainAxisSpacing: 6,
                crossAxisSpacing: 6,
                childAspectRatio: 0.42,
              ),
              itemCount: items.length,
              itemBuilder: (_, idx) {
                final item = items[idx];
                return InkWell(
                  borderRadius: BorderRadius.circular(10),
                  onTap: () => _tapKey(item.keyCode, overrideMods: item.mods),
                  child: Container(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    decoration: BoxDecoration(
                      color: const Color(0xFF171E2E),
                      borderRadius: BorderRadius.circular(10),
                      border: Border.all(color: const Color(0xFF283450)),
                    ),
                    child: Column(
                      mainAxisAlignment: MainAxisAlignment.center,
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          item.keys,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: Color(0xFF9E9BFF),
                            fontSize: 11,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        const SizedBox(height: 1),
                        Text(
                          item.label,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: Color(0xFFF3F6FC),
                            fontSize: 11,
                            fontWeight: FontWeight.w500,
                          ),
                        ),
                      ],
                    ),
                  ),
                );
              },
            ),
          ),
        ],
      ),
    );
  }

  Widget _stripMod(
    String label,
    _ModLatch latch,
    int keyCode,
    ValueChanged<_ModLatch> set,
  ) {
    final active = latch != _ModLatch.off;
    return Padding(
      padding: const EdgeInsets.only(right: 6),
      child: GestureDetector(
        onTap: () => _cycleModifier(keyCode, latch, set),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
          decoration: BoxDecoration(
            color: active ? const Color(0xFF6E6BFF) : const Color(0xFF171E2E),
            borderRadius: BorderRadius.circular(8),
            border: Border.all(
              color:
                  active ? const Color(0xFF9B98FF) : const Color(0xFF283450),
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
      ),
    );
  }

  Widget _stripTap(String label, int keyCode) {
    return Padding(
      padding: const EdgeInsets.only(right: 6),
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: () => _tapKey(keyCode),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
          decoration: BoxDecoration(
            color: const Color(0xFF171E2E),
            borderRadius: BorderRadius.circular(8),
            border: Border.all(color: const Color(0xFF283450)),
          ),
          child: Text(
            label,
            style: const TextStyle(
              color: Color(0xFFF3F6FC),
              fontSize: 11,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ),
    );
  }
}

class _ShortcutSpec {
  const _ShortcutSpec(this.keys, this.label, this.keyCode, this.mods);

  final String keys;
  final String label;
  final int keyCode;
  final int mods;
}

class _PressHoldKeycap extends StatefulWidget {
  const _PressHoldKeycap({
    required this.label,
    required this.onDown,
    required this.onUp,
    this.accent = false,
    this.primary = false,
  });

  final String label;
  final VoidCallback onDown;
  final VoidCallback onUp;
  final bool accent;
  final bool primary;

  @override
  State<_PressHoldKeycap> createState() => _PressHoldKeycapState();
}

class _PressHoldKeycapState extends State<_PressHoldKeycap> {
  bool _down = false;

  void _press() {
    if (_down) return;
    setState(() => _down = true);
    widget.onDown();
  }

  void _release() {
    if (!_down) return;
    setState(() => _down = false);
    widget.onUp();
  }

  @override
  Widget build(BuildContext context) {
    final bg = _down
        ? const Color(0xFF6E6BFF)
        : widget.primary
            ? const Color(0xFF3E4299)
            : widget.accent
                ? const Color(0xFF1A2236)
                : const Color(0xFF212B42);
    final border = _down
        ? const Color(0xFFB3B0FF)
        : widget.primary
            ? const Color(0xFF6E6BFF)
            : const Color(0xFF2F3C5A);

    return Listener(
      behavior: HitTestBehavior.opaque,
      onPointerDown: (_) => _press(),
      onPointerUp: (_) => _release(),
      onPointerCancel: (_) => _release(),
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 60),
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: bg,
          borderRadius: BorderRadius.circular(7),
          border: Border.all(color: border, width: 1),
          boxShadow: _down
              ? [
                  BoxShadow(
                    color: const Color(0xFF6E6BFF).withValues(alpha: 0.45),
                    blurRadius: 8,
                  ),
                ]
              : const [
                  BoxShadow(
                    color: Color(0x55000000),
                    offset: Offset(0, 1.5),
                    blurRadius: 1,
                  ),
                ],
        ),
        child: Text(
          widget.label,
          maxLines: 1,
          overflow: TextOverflow.clip,
          style: TextStyle(
            color: Colors.white,
            fontSize: widget.label.length > 2 ? 10 : 12,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    );
  }
}
