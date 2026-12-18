import 'package:flutter/material.dart';

import 'solunar_palette.dart';

class AppTheme {
  AppTheme._();

  static const double radiusSm = 10;
  static const double radiusMd = 14;
  static const double radiusLg = 18;

  static ThemeData lunarDark() => _build(SolunarPalette.lunarDark, true);
  static ThemeData solarLight() => _build(SolunarPalette.solarLight, false);

  static ThemeData _build(SolunarPalette p, bool isDark) {
    final scheme = isDark
        ? ColorScheme.dark(
            primary: p.primary,
            onPrimary: Colors.white,
            secondary: p.accent,
            onSecondary: Colors.white,
            surface: p.surface,
            onSurface: p.text,
            error: p.err,
            onError: Colors.white,
          )
        : ColorScheme.light(
            primary: p.primary,
            onPrimary: Colors.white,
            secondary: p.accent,
            onSecondary: Colors.white,
            surface: p.surface,
            onSurface: p.text,
            error: p.err,
            onError: Colors.white,
          );

    return ThemeData(
      useMaterial3: true,
      brightness: isDark ? Brightness.dark : Brightness.light,
      colorScheme: scheme,
      scaffoldBackgroundColor: p.bg,
      dividerColor: p.border,
      appBarTheme: AppBarTheme(
        backgroundColor: p.bg,
        foregroundColor: p.text,
        elevation: 0,
        scrolledUnderElevation: 0,
      ),
      cardTheme: CardThemeData(
        color: p.surface,
        elevation: 0,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(radiusLg),
          side: BorderSide(color: p.border),
        ),
      ),
      inputDecorationTheme: InputDecorationTheme(
        filled: true,
        fillColor: p.fieldBg,
        hintStyle: TextStyle(color: p.placeholder, fontSize: 14),
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radiusMd),
          borderSide: BorderSide(color: p.borderStrong),
        ),
        enabledBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radiusMd),
          borderSide: BorderSide(color: p.border),
        ),
        focusedBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radiusMd),
          borderSide: BorderSide(color: p.accent, width: 1.8),
        ),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          backgroundColor: p.primary,
          foregroundColor: Colors.white,
          shape: const StadiumBorder(),
        ),
      ),
      navigationBarTheme: NavigationBarThemeData(
        backgroundColor: p.surface,
        indicatorColor: p.primarySoft,
        labelTextStyle: WidgetStatePropertyAll(
          TextStyle(fontSize: 12, fontWeight: FontWeight.w600, color: p.text),
        ),
      ),
      extensions: [p],
    );
  }
}
