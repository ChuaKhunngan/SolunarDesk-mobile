import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/l10n/app_strings.dart';
import '../../core/models/viewer_models.dart';

class SettingsScreen extends ConsumerStatefulWidget {
  const SettingsScreen({super.key});

  @override
  ConsumerState<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends ConsumerState<SettingsScreen> {
  late final TextEditingController _serverController;

  @override
  void initState() {
    super.initState();
    _serverController = TextEditingController(
      text: ref.read(viewerSettingsProvider).signalServer,
    );
  }

  @override
  void dispose() {
    _serverController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final settings = ref.watch(viewerSettingsProvider);
    final notifier = ref.read(viewerSettingsProvider.notifier);
    final s = AppStringsScope.of(context);

    return Scaffold(
      appBar: AppBar(title: Text(s.t('tab_settings'))),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 28),
        children: [
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(s.t('theme'),
                      style: Theme.of(context).textTheme.titleSmall),
                  const SizedBox(height: 12),
                  SegmentedButton<ThemeMode>(
                    segments: [
                      ButtonSegment(
                        value: ThemeMode.dark,
                        label: Text(s.t('theme_dark')),
                      ),
                      ButtonSegment(
                        value: ThemeMode.light,
                        label: Text(s.t('theme_light')),
                      ),
                      ButtonSegment(
                        value: ThemeMode.system,
                        label: Text(s.t('theme_system')),
                      ),
                    ],
                    selected: {settings.themeMode},
                    onSelectionChanged: (sel) =>
                        notifier.setThemeMode(sel.first),
                  ),
                  const SizedBox(height: 14),
                  ListTile(
                    contentPadding: EdgeInsets.zero,
                    title: Text(s.t('language')),
                    trailing: DropdownButton<AppLanguage>(
                      value: settings.language,
                      underline: const SizedBox.shrink(),
                      onChanged: (v) {
                        if (v != null) notifier.setLanguage(v);
                      },
                      items: [
                        for (final lang in AppLanguage.values)
                          DropdownMenuItem(
                            value: lang,
                            child: Text(lang.nativeName),
                          ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 12),
          Card(
            child: Column(
              children: [
                ListTile(
                  title: Text(s.t('default_scene')),
                  subtitle: Text(settings.defaultScene.spec),
                  trailing: DropdownButton<ScenePolicy>(
                    value: settings.defaultScene,
                    underline: const SizedBox.shrink(),
                    onChanged: (v) {
                      if (v != null) notifier.setDefaultScene(v);
                    },
                    items: [
                      for (final p in ScenePolicy.values)
                        DropdownMenuItem(
                          value: p,
                          child: Text(s.t(p.l10nKey)),
                        ),
                    ],
                  ),
                ),
                const Divider(height: 1),
                ListTile(
                  title: Text(s.t('default_touch')),
                  trailing: DropdownButton<TouchInputMode>(
                    value: settings.touchMode,
                    underline: const SizedBox.shrink(),
                    onChanged: (v) {
                      if (v != null) notifier.setTouchMode(v);
                    },
                    items: [
                      for (final m in TouchInputMode.values)
                        DropdownMenuItem(
                          value: m,
                          child: Text(s.t(m.l10nKey)),
                        ),
                    ],
                  ),
                ),
                const Divider(height: 1),
                SwitchListTile(
                  title: Text(s.t('show_hud')),
                  value: settings.showHudByDefault,
                  onChanged: notifier.setShowHudByDefault,
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(s.t('network'),
                      style: Theme.of(context).textTheme.titleSmall),
                  const SizedBox(height: 10),
                  TextField(
                    controller: _serverController,
                    onChanged: notifier.setSignalServer,
                    decoration: InputDecoration(
                      labelText: s.t('signal_server'),
                      hintText: s.t('signal_hint'),
                    ),
                  ),
                  const SizedBox(height: 6),
                  SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: Text(s.t('probe_443')),
                    value: settings.preferPort443Probe,
                    onChanged: notifier.setPreferPort443Probe,
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 12),
          Card(
            child: ListTile(
              leading: const Icon(Icons.verified_outlined),
              title: Text('${s.t('brand')} v0.2.0'),
              trailing: Text(s.t('license')),
            ),
          ),
        ],
      ),
    );
  }
}
