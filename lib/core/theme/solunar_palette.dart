import 'package:flutter/material.dart';

/// SolunarDesk unified design tokens aligned pixel-for-pixel with Desktop Lunar Dark & Solar Light.
@immutable
class SolunarPalette extends ThemeExtension<SolunarPalette> {
  const SolunarPalette({
    required this.bg,
    required this.surface,
    required this.surfaceElevated,
    required this.fieldBg,
    required this.text,
    required this.muted,
    required this.placeholder,
    required this.border,
    required this.borderStrong,
    required this.primary,
    required this.primaryEnd,
    required this.accent,
    required this.primarySoft,
    required this.onPrimarySoft,
    required this.ok,
    required this.okBg,
    required this.okBorder,
    required this.warn,
    required this.err,
  });

  final Color bg;
  final Color surface;
  final Color surfaceElevated;
  final Color fieldBg;
  final Color text;
  final Color muted;
  final Color placeholder;
  final Color border;
  final Color borderStrong;
  final Color primary;
  final Color primaryEnd;
  final Color accent;
  final Color primarySoft;
  final Color onPrimarySoft;
  final Color ok;
  final Color okBg;
  final Color okBorder;
  final Color warn;
  final Color err;

  /// Desktop-matched Obsidian Navy + Luminous Indigo-Violet Glow
  static const SolunarPalette lunarDark = SolunarPalette(
    bg: Color(0xFF0A0D14),
    surface: Color(0xFF111622),
    surfaceElevated: Color(0xFF171E2E),
    fieldBg: Color(0xFF0B0F18),
    text: Color(0xFFF3F6FC),
    muted: Color(0xFF8E9AB5),
    placeholder: Color(0xFF5D6882),
    border: Color(0xFF1E2638),
    borderStrong: Color(0xFF2E3A54),
    primary: Color(0xFF6E6BFF),
    primaryEnd: Color(0xFF8B6BFF),
    accent: Color(0xFF8582FF),
    primarySoft: Color(0xFF1D2240),
    onPrimarySoft: Color(0xFFD5D4FF),
    ok: Color(0xFF34D399),
    okBg: Color(0xFF0D261F),
    okBorder: Color(0xFF1B4D3B),
    warn: Color(0xFFF5B971),
    err: Color(0xFFFF7575),
  );

  static const SolunarPalette solarLight = SolunarPalette(
    bg: Color(0xFFF3F5FA),
    surface: Color(0xFFFFFFFF),
    surfaceElevated: Color(0xFFEAEFF8),
    fieldBg: Color(0xFFF8FAFE),
    text: Color(0xFF111622),
    muted: Color(0xFF54607A),
    placeholder: Color(0xFF8792AB),
    border: Color(0xFFDFE5F0),
    borderStrong: Color(0xFFC2CCE0),
    primary: Color(0xFF5B57F5),
    primaryEnd: Color(0xFF7B61FF),
    accent: Color(0xFF6E6BFF),
    primarySoft: Color(0xFFECEBFF),
    onPrimarySoft: Color(0xFF3A35B8),
    ok: Color(0xFF059669),
    okBg: Color(0xFFDFF7EE),
    okBorder: Color(0xFFA7E3CC),
    warn: Color(0xFFB45309),
    err: Color(0xFFDC2626),
  );

  static SolunarPalette of(BuildContext context) {
    final ext = Theme.of(context).extension<SolunarPalette>();
    if (ext != null) return ext;
    return Theme.of(context).brightness == Brightness.dark
        ? lunarDark
        : solarLight;
  }

  @override
  SolunarPalette copyWith({
    Color? bg,
    Color? surface,
    Color? surfaceElevated,
    Color? fieldBg,
    Color? text,
    Color? muted,
    Color? placeholder,
    Color? border,
    Color? borderStrong,
    Color? primary,
    Color? primaryEnd,
    Color? accent,
    Color? primarySoft,
    Color? onPrimarySoft,
    Color? ok,
    Color? okBg,
    Color? okBorder,
    Color? warn,
    Color? err,
  }) {
    return SolunarPalette(
      bg: bg ?? this.bg,
      surface: surface ?? this.surface,
      surfaceElevated: surfaceElevated ?? this.surfaceElevated,
      fieldBg: fieldBg ?? this.fieldBg,
      text: text ?? this.text,
      muted: muted ?? this.muted,
      placeholder: placeholder ?? this.placeholder,
      border: border ?? this.border,
      borderStrong: borderStrong ?? this.borderStrong,
      primary: primary ?? this.primary,
      primaryEnd: primaryEnd ?? this.primaryEnd,
      accent: accent ?? this.accent,
      primarySoft: primarySoft ?? this.primarySoft,
      onPrimarySoft: onPrimarySoft ?? this.onPrimarySoft,
      ok: ok ?? this.ok,
      okBg: okBg ?? this.okBg,
      okBorder: okBorder ?? this.okBorder,
      warn: warn ?? this.warn,
      err: err ?? this.err,
    );
  }

  @override
  SolunarPalette lerp(ThemeExtension<SolunarPalette>? other, double t) {
    if (other is! SolunarPalette) return this;
    return SolunarPalette(
      bg: Color.lerp(bg, other.bg, t)!,
      surface: Color.lerp(surface, other.surface, t)!,
      surfaceElevated: Color.lerp(surfaceElevated, other.surfaceElevated, t)!,
      fieldBg: Color.lerp(fieldBg, other.fieldBg, t)!,
      text: Color.lerp(text, other.text, t)!,
      muted: Color.lerp(muted, other.muted, t)!,
      placeholder: Color.lerp(placeholder, other.placeholder, t)!,
      border: Color.lerp(border, other.border, t)!,
      borderStrong: Color.lerp(borderStrong, other.borderStrong, t)!,
      primary: Color.lerp(primary, other.primary, t)!,
      primaryEnd: Color.lerp(primaryEnd, other.primaryEnd, t)!,
      accent: Color.lerp(accent, other.accent, t)!,
      primarySoft: Color.lerp(primarySoft, other.primarySoft, t)!,
      onPrimarySoft: Color.lerp(onPrimarySoft, other.onPrimarySoft, t)!,
      ok: Color.lerp(ok, other.ok, t)!,
      okBg: Color.lerp(okBg, other.okBg, t)!,
      okBorder: Color.lerp(okBorder, other.okBorder, t)!,
      warn: Color.lerp(warn, other.warn, t)!,
      err: Color.lerp(err, other.err, t)!,
    );
  }
}
