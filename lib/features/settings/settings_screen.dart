import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/l10n/app_strings.dart';
import '../../core/models/viewer_models.dart';
import '../../core/theme/solunar_brand_mark.dart';
import '../../core/theme/solunar_palette.dart';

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
    final p = SolunarPalette.of(context);

    return Scaffold(
      appBar: AppBar(
        titleSpacing: 16,
        title: Text(
          s.t('tab_settings'),
          style: TextStyle(
            color: p.text,
            fontSize: 18,
            fontWeight: FontWeight.w800,
          ),
        ),
      ),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 28),
        children: [
          _SettingsCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  s.t('theme'),
                  style: TextStyle(
                    color: p.muted,
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 10),
                SizedBox(
                  width: double.infinity,
                  child: SegmentedButton<ThemeMode>(
                    showSelectedIcon: false,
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
                ),
                const SizedBox(height: 14),
                Divider(height: 1, color: p.border),
                const SizedBox(height: 6),
                Row(
                  children: [
                    Text(
                      s.t('language'),
                      style: TextStyle(
                        color: p.text,
                        fontSize: 14,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    const Spacer(),
                    DropdownButton<AppLanguage>(
                      value: settings.language,
                      dropdownColor: p.surfaceElevated,
                      underline: const SizedBox.shrink(),
                      onChanged: (v) {
                        if (v != null) notifier.setLanguage(v);
                      },
                      items: [
                        for (final lang in AppLanguage.values)
                          DropdownMenuItem(
                            value: lang,
                            child: Text(
                              lang.nativeName,
                              style: TextStyle(color: p.text, fontSize: 13),
                            ),
                          ),
                      ],
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          _SettingsCard(
            padding: EdgeInsets.zero,
            child: Column(
              children: [
                ListTile(
                  title: Text(
                    s.t('default_scene'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  subtitle: Text(
                    settings.defaultScene.spec,
                    style: TextStyle(color: p.muted, fontSize: 11),
                  ),
                  trailing: DropdownButton<ScenePolicy>(
                    value: settings.defaultScene,
                    dropdownColor: p.surfaceElevated,
                    underline: const SizedBox.shrink(),
                    onChanged: (v) {
                      if (v != null) notifier.setDefaultScene(v);
                    },
                    items: [
                      for (final policy in ScenePolicy.values)
                        DropdownMenuItem(
                          value: policy,
                          child: Text(
                            s.t(policy.l10nKey),
                            style: TextStyle(color: p.text, fontSize: 13),
                          ),
                        ),
                    ],
                  ),
                ),
                Divider(height: 1, color: p.border),
                ListTile(
                  title: Text(
                    s.t('default_touch'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  trailing: DropdownButton<TouchInputMode>(
                    value: settings.touchMode,
                    dropdownColor: p.surfaceElevated,
                    underline: const SizedBox.shrink(),
                    onChanged: (v) {
                      if (v != null) notifier.setTouchMode(v);
                    },
                    items: [
                      for (final m in TouchInputMode.values)
                        DropdownMenuItem(
                          value: m,
                          child: Text(
                            s.t(m.l10nKey),
                            style: TextStyle(color: p.text, fontSize: 13),
                          ),
                        ),
                    ],
                  ),
                ),
                Divider(height: 1, color: p.border),
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 12, 16, 6),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Text(
                            s.t('opacity'),
                            style: TextStyle(
                              color: p.text,
                              fontSize: 14,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          const Spacer(),
                          Text(
                            '${(settings.overlayOpacity * 100).round()}%',
                            style: TextStyle(
                              color: p.muted,
                              fontSize: 12,
                              fontFeatures: const [
                                FontFeature.tabularFigures(),
                              ],
                            ),
                          ),
                        ],
                      ),
                      Slider(
                        value: settings.overlayOpacity,
                        min: 0.25,
                        max: 1.0,
                        activeColor: p.primary,
                        onChanged: notifier.setOverlayOpacity,
                      ),
                    ],
                  ),
                ),
                Divider(height: 1, color: p.border),
                SwitchListTile(
                  title: Text(
                    s.t('show_hud'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  value: settings.showHudByDefault,
                  onChanged: notifier.setShowHudByDefault,
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          _SettingsCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  s.t('network'),
                  style: TextStyle(
                    color: p.muted,
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 10),
                TextField(
                  controller: _serverController,
                  onChanged: notifier.setSignalServer,
                  style: TextStyle(color: p.text, fontSize: 14),
                  decoration: InputDecoration(
                    labelText: s.t('signal_server'),
                    hintText: s.t('signal_hint'),
                    prefixIcon:
                        Icon(Icons.dns_outlined, size: 19, color: p.muted),
                  ),
                ),
                const SizedBox(height: 8),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: Text(
                    s.t('probe_443'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  value: settings.preferPort443Probe,
                  onChanged: notifier.setPreferPort443Probe,
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          _SettingsCard(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
            child: Row(
              children: [
                const SolunarBrandMark(size: 26),
                const SizedBox(width: 12),
                Text(
                  '${s.t('brand')} v0.2.1',
                  style: TextStyle(
                    color: p.text,
                    fontSize: 14,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const Spacer(),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 3,
                  ),
                  decoration: BoxDecoration(
                    color: p.surfaceElevated,
                    borderRadius: BorderRadius.circular(8),
                    border: Border.all(color: p.border),
                  ),
                  child: Text(
                    s.t('license'),
                    style: TextStyle(
                      color: p.muted,
                      fontSize: 11,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _SettingsCard extends StatelessWidget {
  const _SettingsCard({
    required this.child,
    this.padding = const EdgeInsets.all(16),
  });

  final Widget child;
  final EdgeInsetsGeometry padding;

  @override
  Widget build(BuildContext context) {
    final p = SolunarPalette.of(context);
    return Material(
      color: p.surface,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(18),
        side: BorderSide(color: p.border),
      ),
      child: Padding(
        padding: padding,
        child: child,
      ),
    );
  }
}
