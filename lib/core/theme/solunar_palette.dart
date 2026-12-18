import 'package:flutter/material.dart';

/// SolunarDesk unified design tokens aligned with Lunar Dark & Solar Light.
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
    required this.accent,
    required this.primarySoft,
    required this.onPrimarySoft,
    required this.ok,
    required this.okBg,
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
  final Color accent;
  final Color primarySoft;
  final Color onPrimarySoft;
  final Color ok;
  final Color okBg;
  final Color warn;
  final Color err;

  static const SolunarPalette lunarDark = SolunarPalette(
    bg: Color(0xFF0F0E13),
    surface: Color(0xFF1A1822),
    surfaceElevated: Color(0xFF252230),
    fieldBg: Color(0xFF121018),
    text: Color(0xFFF2F0FA),
    muted: Color(0xFFA9A4BC),
    placeholder: Color(0xFF746F88),
    border: Color(0xFF332F42),
    borderStrong: Color(0xFF5D5775),
    primary: Color(0xFF7B5FF0),
    accent: Color(0xFF8E75FF),
    primarySoft: Color(0xFF272042),
    onPrimarySoft: Color(0xFFDCD4FF),
    ok: Color(0xFF5FD378),
    okBg: Color(0xFF1B3123),
    warn: Color(0xFFF2B26B),
    err: Color(0xFFFF8E88),
  );

  static const SolunarPalette solarLight = SolunarPalette(
    bg: Color(0xFFF2EFF5),
    surface: Color(0xFFFCF9FE),
    surfaceElevated: Color(0xFFE7E2EE),
    fieldBg: Color(0xFFFFFFFF),
    text: Color(0xFF1A1822),
    muted: Color(0xFF494458),
    placeholder: Color(0xFF757086),
    border: Color(0xFFCDC7D8),
    borderStrong: Color(0xFF7A738C),
    primary: Color(0xFF6346D9),
    accent: Color(0xFF7C5CFF),
    primarySoft: Color(0xFFE9E2FF),
    onPrimarySoft: Color(0xFF3B248F),
    ok: Color(0xFF006E1C),
    okBg: Color(0xFFD5E8CF),
    warn: Color(0xFF8B5000),
    err: Color(0xFFBA1A1A),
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
    Color? accent,
    Color? primarySoft,
    Color? onPrimarySoft,
    Color? ok,
    Color? okBg,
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
      accent: accent ?? this.accent,
      primarySoft: primarySoft ?? this.primarySoft,
      onPrimarySoft: onPrimarySoft ?? this.onPrimarySoft,
      ok: ok ?? this.ok,
      okBg: okBg ?? this.okBg,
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
      accent: Color.lerp(accent, other.accent, t)!,
      primarySoft: Color.lerp(primarySoft, other.primarySoft, t)!,
      onPrimarySoft: Color.lerp(onPrimarySoft, other.onPrimarySoft, t)!,
      ok: Color.lerp(ok, other.ok, t)!,
      okBg: Color.lerp(okBg, other.okBg, t)!,
      warn: Color.lerp(warn, other.warn, t)!,
      err: Color.lerp(err, other.err, t)!,
    );
  }
}
