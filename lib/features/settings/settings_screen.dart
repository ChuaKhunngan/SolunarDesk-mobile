import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/l10n/app_strings.dart';
import '../../core/models/viewer_models.dart';
import '../../core/services/secure_password_store.dart';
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

  Future<void> _confirmClearAllPasswords() async {
    final s = AppStringsScope.of(context);
    final p = SolunarPalette.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(s.t('clear_all_passwords')),
        content: Text(s.t('clear_all_passwords_confirm')),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: Text(s.t('cancel')),
          ),
          FilledButton(
            style: FilledButton.styleFrom(backgroundColor: p.err),
            onPressed: () => Navigator.of(ctx).pop(true),
            child: Text(s.t('clear')),
          ),
        ],
      ),
    );
    if (confirmed == true) {
      await ref.read(savedPasswordIdsProvider.notifier).clearAll();
    }
  }

  @override
  Widget build(BuildContext context) {
    final settings = ref.watch(viewerSettingsProvider);
    final notifier = ref.read(viewerSettingsProvider.notifier);
    final savedIds = ref.watch(savedPasswordIdsProvider);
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
        padding: const EdgeInsets.fromLTRB(16, 4, 16, 44),
        children: [
          _SectionHeading(label: s.t('appearance')),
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
                _ObsidianThemeBar(
                  selected: settings.themeMode,
                  onSelected: notifier.setThemeMode,
                ),
                const SizedBox(height: 14),
                Divider(height: 1, color: p.border),
                const SizedBox(height: 4),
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
          const SizedBox(height: 16),
          _SectionHeading(label: s.t('streaming_controls')),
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
                    style: TextStyle(
                      color: p.muted,
                      fontSize: 11,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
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
                SwitchListTile(
                  title: Text(
                    s.t('prefer_hw_decode'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  subtitle: Text(
                    s.t('prefer_hw_decode_sub'),
                    style: TextStyle(color: p.muted, fontSize: 11),
                  ),
                  value: settings.preferHardwareDecode,
                  onChanged: notifier.setPreferHardwareDecode,
                ),
                Divider(height: 1, color: p.border),
                SwitchListTile(
                  title: Text(
                    s.t('keep_screen_on'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  value: settings.keepScreenOn,
                  onChanged: notifier.setKeepScreenOn,
                ),
                Divider(height: 1, color: p.border),
                SwitchListTile(
                  title: Text(
                    s.t('mute_by_default'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  value: settings.muteAudioByDefault,
                  onChanged: notifier.setMuteAudioByDefault,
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
              ],
            ),
          ),
          const SizedBox(height: 16),
          _SectionHeading(label: s.t('network')),
          _SettingsCard(
            padding: EdgeInsets.zero,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SwitchListTile(
                  title: Text(
                    s.t('auto_privacy_mode'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  subtitle: Text(
                    s.t('auto_privacy_mode_sub'),
                    style: TextStyle(color: p.muted, fontSize: 11),
                  ),
                  value: settings.autoPrivacyMode,
                  onChanged: notifier.setAutoPrivacyMode,
                ),
                Divider(height: 1, color: p.border),
                SwitchListTile(
                  title: Text(
                    s.t('lock_after_end'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  subtitle: Text(
                    s.t('lock_after_end_sub'),
                    style: TextStyle(color: p.muted, fontSize: 11),
                  ),
                  value: settings.lockAfterSessionEnd,
                  onChanged: notifier.setLockAfterSessionEnd,
                ),
                Divider(height: 1, color: p.border),
                SwitchListTile(
                  title: Text(
                    s.t('mute_remote_speakers'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  subtitle: Text(
                    s.t('mute_remote_speakers_sub'),
                    style: TextStyle(color: p.muted, fontSize: 11),
                  ),
                  value: settings.muteRemoteSpeakers,
                  onChanged: notifier.setMuteRemoteSpeakers,
                ),
                Divider(height: 1, color: p.border),
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 14, 16, 12),
                  child: TextField(
                    controller: _serverController,
                    onChanged: notifier.setSignalServer,
                    keyboardType: TextInputType.url,
                    autocorrect: false,
                    enableSuggestions: false,
                    style: TextStyle(color: p.text, fontSize: 14),
                    decoration: InputDecoration(
                      labelText: s.t('signal_server'),
                      hintText: s.t('signal_hint'),
                      prefixIcon:
                          Icon(Icons.dns_outlined, size: 19, color: p.muted),
                    ),
                  ),
                ),
                Divider(height: 1, color: p.border),
                ListTile(
                  leading: Icon(Icons.key_outlined, size: 20, color: p.muted),
                  title: Text(
                    s.t('clear_all_passwords'),
                    style: TextStyle(
                      color: p.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  subtitle: Text(
                    savedIds.isEmpty
                        ? s.t('clear_all_passwords_empty')
                        : '${savedIds.length}',
                    style: TextStyle(
                      color: p.muted,
                      fontSize: 12,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                  trailing: TextButton(
                    onPressed:
                        savedIds.isEmpty ? null : _confirmClearAllPasswords,
                    child: Text(
                      s.t('clear'),
                      style: TextStyle(
                        color: savedIds.isEmpty ? p.placeholder : p.err,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 16),
          _SettingsCard(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
            child: Row(
              children: [
                const SolunarBrandMark(size: 26),
                const SizedBox(width: 12),
                Text(
                  '${s.t('brand')} v1.0.0',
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

class _SectionHeading extends StatelessWidget {
  const _SectionHeading({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final p = SolunarPalette.of(context);
    return Padding(
      padding: const EdgeInsets.only(left: 4, bottom: 8),
      child: Text(
        label,
        style: TextStyle(
          color: p.muted,
          fontSize: 12,
          fontWeight: FontWeight.w700,
          letterSpacing: 0.4,
        ),
      ),
    );
  }
}

class _ObsidianThemeBar extends StatelessWidget {
  const _ObsidianThemeBar({
    required this.selected,
    required this.onSelected,
  });

  final ThemeMode selected;
  final ValueChanged<ThemeMode> onSelected;

  @override
  Widget build(BuildContext context) {
    final s = AppStringsScope.of(context);
    final p = SolunarPalette.of(context);
    final items = <(ThemeMode, String, IconData)>[
      (ThemeMode.dark, s.t('theme_dark'), Icons.dark_mode_outlined),
      (ThemeMode.light, s.t('theme_light'), Icons.light_mode_outlined),
      (ThemeMode.system, s.t('theme_system'), Icons.contrast_rounded),
    ];

    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: p.bg,
        borderRadius: BorderRadius.circular(13),
        border: Border.all(color: p.border),
      ),
      child: Row(
        children: [
          for (final (mode, label, icon) in items)
            Expanded(
              child: InkWell(
                borderRadius: BorderRadius.circular(9),
                onTap: () => onSelected(mode),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 160),
                  padding: const EdgeInsets.symmetric(vertical: 9),
                  decoration: BoxDecoration(
                    gradient: mode == selected
                        ? LinearGradient(colors: [p.primary, p.primaryEnd])
                        : null,
                    borderRadius: BorderRadius.circular(9),
                  ),
                  child: Row(
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: [
                      Icon(
                        icon,
                        size: 15,
                        color: mode == selected ? Colors.white : p.muted,
                      ),
                      const SizedBox(width: 5),
                      Text(
                        label,
                        style: TextStyle(
                          color: mode == selected ? Colors.white : p.muted,
                          fontSize: 12,
                          fontWeight: mode == selected
                              ? FontWeight.w700
                              : FontWeight.w600,
                        ),
                      ),
                    ],
                  ),
                ),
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
