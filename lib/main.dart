import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'core/l10n/app_strings.dart';
import 'core/models/viewer_models.dart';
import 'core/theme/app_theme.dart';
import 'core/theme/solunar_palette.dart';
import 'features/home/home_screen.dart';
import 'features/settings/settings_screen.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  SystemChrome.setSystemUIOverlayStyle(
    const SystemUiOverlayStyle(
      statusBarColor: Colors.transparent,
      systemNavigationBarColor: Colors.transparent,
    ),
  );
  runApp(const ProviderScope(child: SolunarDeskApp()));
}

class SolunarDeskApp extends ConsumerWidget {
  const SolunarDeskApp({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final settings = ref.watch(viewerSettingsProvider);
    final strings = AppStrings(settings.language);

    return AppStringsScope(
      strings: strings,
      child: MaterialApp(
        title: strings.t('brand'),
        debugShowCheckedModeBanner: false,
        theme: AppTheme.solarLight(),
        darkTheme: AppTheme.lunarDark(),
        themeMode: settings.themeMode,
        home: const _RootShell(),
      ),
    );
  }
}

class _RootShell extends StatefulWidget {
  const _RootShell();

  @override
  State<_RootShell> createState() => _RootShellState();
}

class _RootShellState extends State<_RootShell> {
  int _tabIndex = 0;

  @override
  Widget build(BuildContext context) {
    final s = AppStringsScope.of(context);
    final p = SolunarPalette.of(context);
    return Scaffold(
      body: IndexedStack(
        index: _tabIndex,
        children: const [
          HomeScreen(),
          SettingsScreen(),
        ],
      ),
      bottomNavigationBar: Container(
        decoration: BoxDecoration(
          color: p.surface,
          border: Border(top: BorderSide(color: p.border, width: 1)),
        ),
        child: NavigationBar(
          selectedIndex: _tabIndex,
          onDestinationSelected: (index) => setState(() => _tabIndex = index),
          destinations: [
            NavigationDestination(
              icon: const Icon(Icons.desktop_mac_outlined),
              selectedIcon: Icon(Icons.desktop_mac_rounded, color: p.accent),
              label: s.t('tab_connect'),
            ),
            NavigationDestination(
              icon: const Icon(Icons.tune_outlined),
              selectedIcon: Icon(Icons.tune_rounded, color: p.accent),
              label: s.t('tab_settings'),
            ),
          ],
        ),
      ),
    );
  }
}
