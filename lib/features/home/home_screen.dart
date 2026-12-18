import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/bridge/mobile_core_bridge.dart';
import '../../core/l10n/app_strings.dart';
import '../../core/models/viewer_models.dart';
import '../../core/theme/solunar_palette.dart';
import '../session/remote_session_screen.dart';

class HomeScreen extends ConsumerStatefulWidget {
  const HomeScreen({super.key});

  @override
  ConsumerState<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends ConsumerState<HomeScreen> {
  final TextEditingController _targetController = TextEditingController();
  final TextEditingController _passwordController = TextEditingController();
  bool _directIpOnly = false;
  bool _obscurePassword = true;

  @override
  void dispose() {
    _targetController.dispose();
    _passwordController.dispose();
    super.dispose();
  }

  Future<void> _promptPasswordAndLaunch(HostEndpoint host) async {
    final s = AppStringsScope.of(context);
    final controller = TextEditingController();
    final password = await showDialog<String>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(s.t('password_dialog_title')),
        content: TextField(
          controller: controller,
          autofocus: true,
          obscureText: true,
          textInputAction: TextInputAction.go,
          onSubmitted: (v) => Navigator.of(ctx).pop(v),
          decoration: InputDecoration(
            hintText: s.t('password_hint'),
            prefixIcon: const Icon(Icons.lock_outline_rounded),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: Text(s.t('cancel')),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(controller.text),
            child: Text(s.t('connect_action')),
          ),
        ],
      ),
    );
    controller.dispose();
    if (password == null || !mounted) return;
    _launchSession(
      host.id,
      password: password,
      directIpOnly: host.directIpOnly,
    );
  }

  void _launchSession(
    String target, {
    required String password,
    required bool directIpOnly,
  }) {
    final cleaned = target.trim();
    if (cleaned.isEmpty) return;

    ref
        .read(hostListProvider.notifier)
        .recordConnection(cleaned, directIpOnly: directIpOnly);

    final settings = ref.read(viewerSettingsProvider);
    Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => RemoteSessionScreen(
          target: cleaned,
          password: password,
          directIpOnly: directIpOnly,
          initialScene: settings.defaultScene,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final hosts = ref.watch(hostListProvider);
    final settings = ref.watch(viewerSettingsProvider);
    final favorites = hosts.where((h) => h.isFavorite).toList();
    final nativeLoaded = MobileCoreBridge.instance.isNativeLoaded;
    final p = SolunarPalette.of(context);
    final s = AppStringsScope.of(context);

    return Scaffold(
      appBar: AppBar(
        title: Text(
          s.t('brand'),
          style: const TextStyle(fontWeight: FontWeight.w800),
        ),
        actions: [
          Padding(
            padding: const EdgeInsets.only(right: 16),
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
              decoration: BoxDecoration(
                color: nativeLoaded ? p.okBg : p.primarySoft,
                borderRadius: BorderRadius.circular(999),
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(
                    Icons.bolt_rounded,
                    size: 14,
                    color: nativeLoaded ? p.ok : p.onPrimarySoft,
                  ),
                  const SizedBox(width: 4),
                  Text(
                    nativeLoaded ? s.t('core_native') : s.t('core_mock'),
                    style: TextStyle(
                      fontSize: 11,
                      fontWeight: FontWeight.w700,
                      color: nativeLoaded ? p.ok : p.onPrimarySoft,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 24),
        children: [
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    s.t('connect_title'),
                    style: Theme.of(context).textTheme.titleMedium?.copyWith(
                          fontWeight: FontWeight.w700,
                        ),
                  ),
                  const SizedBox(height: 12),
                  TextField(
                    controller: _targetController,
                    textInputAction: TextInputAction.next,
                    decoration: InputDecoration(
                      hintText: s.t('connect_hint'),
                      prefixIcon: const Icon(Icons.desktop_windows_outlined),
                    ),
                  ),
                  const SizedBox(height: 10),
                  TextField(
                    controller: _passwordController,
                    obscureText: _obscurePassword,
                    textInputAction: TextInputAction.go,
                    onSubmitted: (_) => _launchSession(
                      _targetController.text,
                      password: _passwordController.text,
                      directIpOnly: _directIpOnly,
                    ),
                    decoration: InputDecoration(
                      hintText: s.t('password_hint'),
                      prefixIcon: const Icon(Icons.lock_outline_rounded),
                      suffixIcon: IconButton(
                        icon: Icon(
                          _obscurePassword
                              ? Icons.visibility_outlined
                              : Icons.visibility_off_outlined,
                          size: 20,
                        ),
                        onPressed: () => setState(
                          () => _obscurePassword = !_obscurePassword,
                        ),
                      ),
                    ),
                  ),
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      FilterChip(
                        label: Text(s.t('direct_ip')),
                        selected: _directIpOnly,
                        onSelected: (v) => setState(() => _directIpOnly = v),
                      ),
                      const SizedBox(width: 8),
                      Chip(
                        label: Text(s.t(settings.defaultScene.l10nKey)),
                        visualDensity: VisualDensity.compact,
                      ),
                      const Spacer(),
                      FilledButton.icon(
                        onPressed: () => _launchSession(
                          _targetController.text,
                          password: _passwordController.text,
                          directIpOnly: _directIpOnly,
                        ),
                        icon: const Icon(Icons.play_arrow_rounded),
                        label: Text(s.t('connect_action')),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
          if (favorites.isNotEmpty) ...[
            const SizedBox(height: 20),
            _SectionHeader(title: s.t('favorites'), count: favorites.length),
            const SizedBox(height: 8),
            for (final host in favorites)
              _HostCard(
                host: host,
                onConnect: () => _promptPasswordAndLaunch(host),
                onToggleFavorite: () =>
                    ref.read(hostListProvider.notifier).toggleFavorite(host.id),
              ),
          ],
          const SizedBox(height: 20),
          _SectionHeader(title: s.t('recent'), count: hosts.length),
          const SizedBox(height: 8),
          for (final host in hosts)
            _HostCard(
              host: host,
              onConnect: () => _promptPasswordAndLaunch(host),
              onToggleFavorite: () =>
                  ref.read(hostListProvider.notifier).toggleFavorite(host.id),
            ),
        ],
      ),
    );
  }
}

class _SectionHeader extends StatelessWidget {
  const _SectionHeader({required this.title, required this.count});

  final String title;
  final int count;

  @override
  Widget build(BuildContext context) {
    final p = SolunarPalette.of(context);
    return Row(
      children: [
        Text(
          title,
          style: Theme.of(context).textTheme.titleSmall?.copyWith(
                fontWeight: FontWeight.w700,
              ),
        ),
        const SizedBox(width: 6),
        Text(
          '$count',
          style: TextStyle(fontSize: 12, color: p.muted),
        ),
      ],
    );
  }
}

class _HostCard extends StatelessWidget {
  const _HostCard({
    required this.host,
    required this.onConnect,
    required this.onToggleFavorite,
  });

  final HostEndpoint host;
  final VoidCallback onConnect;
  final VoidCallback onToggleFavorite;

  @override
  Widget build(BuildContext context) {
    final p = SolunarPalette.of(context);
    return Card(
      margin: const EdgeInsets.only(bottom: 10),
      child: ListTile(
        contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 6),
        leading: CircleAvatar(
          backgroundColor: p.primarySoft,
          foregroundColor: p.onPrimarySoft,
          child: const Icon(Icons.computer_rounded),
        ),
        title: Text(
          host.alias,
          style: const TextStyle(fontWeight: FontWeight.w600),
        ),
        subtitle: Text(
          '${host.id} · ${host.platform}',
          style: TextStyle(color: p.muted, fontSize: 12),
        ),
        trailing: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            IconButton(
              icon: Icon(
                host.isFavorite ? Icons.star_rounded : Icons.star_border_rounded,
                color: host.isFavorite ? p.warn : p.muted,
              ),
              onPressed: onToggleFavorite,
            ),
            IconButton.filledTonal(
              icon: const Icon(Icons.arrow_forward_rounded),
              onPressed: onConnect,
            ),
          ],
        ),
        onTap: onConnect,
      ),
    );
  }
}
