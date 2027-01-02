import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/bridge/mobile_core_bridge.dart';
import '../../core/l10n/app_strings.dart';
import '../../core/models/viewer_models.dart';
import '../../core/services/secure_password_store.dart';
import '../../core/theme/solunar_brand_mark.dart';
import '../../core/theme/solunar_palette.dart';
import '../session/remote_session_screen.dart';

class HomeScreen extends ConsumerStatefulWidget {
  const HomeScreen({super.key});

  @override
  ConsumerState<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends ConsumerState<HomeScreen>
    with WidgetsBindingObserver {
  final TextEditingController _targetController = TextEditingController();
  final TextEditingController _passwordController = TextEditingController();
  bool _directIpOnly = false;
  bool _rememberPassword = true;
  bool _obscurePassword = true;
  int _listTab = 0; // 0 = Recent, 1 = Favorites
  Set<String> _onlineIds = const {};
  bool _presenceChecked = false;
  bool _refreshingOnline = false;
  bool _isForeground = true;
  bool _inRemoteSession = false;
  Timer? _onlineTimer;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    WidgetsBinding.instance.addPostFrameCallback((_) => _refreshOnlineStatus());
    _onlineTimer = Timer.periodic(
      const Duration(seconds: 90),
      (_) => _refreshOnlineStatus(),
    );
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    final resumed = state == AppLifecycleState.resumed;
    _isForeground = resumed;
    if (resumed && !_inRemoteSession) {
      unawaited(_refreshOnlineStatus());
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _onlineTimer?.cancel();
    _targetController.dispose();
    _passwordController.dispose();
    super.dispose();
  }

  static String _normalizePeerKey(String raw) =>
      raw.replaceAll(RegExp(r'\s+'), '').trim();

  Future<void> _refreshOnlineStatus() async {
    if (_refreshingOnline || !mounted || !_isForeground || _inRemoteSession) {
      return;
    }
    final hosts = ref.read(hostListProvider);
    final ids = hosts
        .map((h) => _normalizePeerKey(h.id))
        .where((id) => id.isNotEmpty)
        .toSet()
        .toList();
    if (ids.isEmpty) return;
    _refreshingOnline = true;
    try {
      final signalServer = ref.read(viewerSettingsProvider).signalServer;
      final online = await MobileCoreBridge.instance.queryOnlinePeers(
        ids,
        signalServer: signalServer,
      );
      if (!mounted) return;
      setState(() {
        _onlineIds = online;
        _presenceChecked = true;
      });
    } finally {
      _refreshingOnline = false;
    }
  }

  Future<void> _showSceneSheet() async {
    final s = AppStringsScope.of(context);
    final p = SolunarPalette.of(context);
    final current = ref.read(viewerSettingsProvider).defaultScene;

    final picked = await showModalBottomSheet<ScenePolicy>(
      context: context,
      builder: (ctx) => SafeArea(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 14, 16, 20),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Center(
                child: Container(
                  width: 36,
                  height: 4,
                  decoration: BoxDecoration(
                    color: p.borderStrong,
                    borderRadius: BorderRadius.circular(99),
                  ),
                ),
              ),
              const SizedBox(height: 14),
              Text(
                s.t('default_scene'),
                style: TextStyle(
                  color: p.text,
                  fontSize: 16,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 12),
              for (final policy in ScenePolicy.values)
                Padding(
                  padding: const EdgeInsets.only(bottom: 8),
                  child: InkWell(
                    borderRadius: BorderRadius.circular(14),
                    onTap: () => Navigator.of(ctx).pop(policy),
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 14,
                        vertical: 12,
                      ),
                      decoration: BoxDecoration(
                        color: policy == current
                            ? p.primarySoft
                            : p.surfaceElevated,
                        borderRadius: BorderRadius.circular(14),
                        border: Border.all(
                          color: policy == current ? p.primary : p.border,
                        ),
                      ),
                      child: Row(
                        children: [
                          Icon(
                            policy == ScenePolicy.gamingLowLatency
                                ? Icons.sports_esports_rounded
                                : policy == ScenePolicy.editing444
                                    ? Icons.palette_outlined
                                    : policy == ScenePolicy.officeEco
                                        ? Icons.work_outline_rounded
                                        : Icons.movie_outlined,
                            size: 20,
                            color: policy == current ? p.accent : p.muted,
                          ),
                          const SizedBox(width: 12),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  s.t(policy.l10nKey),
                                  style: TextStyle(
                                    color: p.text,
                                    fontSize: 14,
                                    fontWeight: FontWeight.w600,
                                  ),
                                ),
                                const SizedBox(height: 2),
                                Text(
                                  policy.spec,
                                  style: TextStyle(
                                    color: p.muted,
                                    fontSize: 11,
                                    fontFeatures: const [
                                      FontFeature.tabularFigures(),
                                    ],
                                  ),
                                ),
                              ],
                            ),
                          ),
                          if (policy == current)
                            Icon(
                              Icons.check_circle_rounded,
                              color: p.primary,
                              size: 20,
                            ),
                        ],
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
    if (picked != null) {
      ref.read(viewerSettingsProvider.notifier).setDefaultScene(picked);
    }
  }

  void _dismissKeyboard() {
    FocusManager.instance.primaryFocus?.unfocus();
    SystemChannels.textInput.invokeMethod<void>('TextInput.hide');
  }

  Future<void> _connectHost(HostEndpoint host) async {
    final saved = await ref.read(savedPasswordIdsProvider.notifier).read(host.id);
    if (!mounted) return;
    if (saved != null && saved.isNotEmpty) {
      await _launchSession(
        host.id,
        password: saved,
        directIpOnly: host.directIpOnly,
        rememberPassword: false,
      );
      return;
    }
    await _promptPasswordAndLaunch(host);
  }

  Future<void> _promptPasswordAndLaunch(HostEndpoint host) async {
    final s = AppStringsScope.of(context);
    final controller = TextEditingController();
    var obscure = true;
    var remember = true;
    final result = await showDialog<(String, bool)>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setDialogState) => AlertDialog(
          title: Text(s.t('password_dialog_title')),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              TextField(
                controller: controller,
                autofocus: true,
                obscureText: obscure,
                keyboardType: TextInputType.visiblePassword,
                autocorrect: false,
                enableSuggestions: false,
                enableIMEPersonalizedLearning: false,
                textInputAction: TextInputAction.go,
                onSubmitted: (v) {
                  _dismissKeyboard();
                  Navigator.of(ctx).pop((v, remember));
                },
                decoration: InputDecoration(
                  hintText: s.t('password_hint'),
                  prefixIcon: const Icon(Icons.lock_outline_rounded, size: 20),
                  suffixIcon: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      IconButton(
                        icon: const Icon(Icons.content_paste_rounded, size: 18),
                        onPressed: () async {
                          final data = await Clipboard.getData(
                            Clipboard.kTextPlain,
                          );
                          final text = data?.text?.trim() ?? '';
                          if (text.isNotEmpty) {
                            controller.text = text;
                            controller.selection = TextSelection.collapsed(
                              offset: text.length,
                            );
                          }
                        },
                      ),
                      IconButton(
                        icon: Icon(
                          obscure
                              ? Icons.visibility_outlined
                              : Icons.visibility_off_outlined,
                          size: 18,
                        ),
                        onPressed: () =>
                            setDialogState(() => obscure = !obscure),
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(height: 8),
              CheckboxListTile(
                contentPadding: EdgeInsets.zero,
                dense: true,
                controlAffinity: ListTileControlAffinity.leading,
                title: Text(
                  s.t('remember_password'),
                  style: const TextStyle(fontSize: 13),
                ),
                value: remember,
                onChanged: (v) => setDialogState(() => remember = v ?? true),
              ),
            ],
          ),
          actions: [
            TextButton(
              onPressed: () {
                _dismissKeyboard();
                Navigator.of(ctx).pop();
              },
              child: Text(s.t('cancel')),
            ),
            FilledButton(
              onPressed: () {
                _dismissKeyboard();
                Navigator.of(ctx).pop((controller.text, remember));
              },
              child: Text(s.t('connect_action')),
            ),
          ],
        ),
      ),
    );
    controller.dispose();
    _dismissKeyboard();
    if (result == null || !mounted) return;
    await _launchSession(
      host.id,
      password: result.$1,
      directIpOnly: host.directIpOnly,
      rememberPassword: result.$2,
    );
  }

  Future<void> _launchSession(
    String target, {
    required String password,
    required bool directIpOnly,
    required bool rememberPassword,
  }) async {
    final cleaned = target.trim();
    if (cleaned.isEmpty) return;
    _dismissKeyboard();

    var effectivePassword = password;
    if (effectivePassword.isEmpty) {
      final saved =
          await ref.read(savedPasswordIdsProvider.notifier).read(cleaned);
      if (saved != null && saved.isNotEmpty) {
        effectivePassword = saved;
      }
    } else if (rememberPassword) {
      await ref
          .read(savedPasswordIdsProvider.notifier)
          .save(cleaned, effectivePassword);
    }

    if (!mounted) return;

    ref
        .read(hostListProvider.notifier)
        .recordConnection(cleaned, directIpOnly: directIpOnly);

    final settings = ref.read(viewerSettingsProvider);
    _inRemoteSession = true;
    try {
      await Navigator.of(context).push(
        MaterialPageRoute<void>(
          builder: (_) => RemoteSessionScreen(
            target: cleaned,
            password: effectivePassword,
            directIpOnly: directIpOnly,
            initialScene: settings.defaultScene,
          ),
        ),
      );
    } finally {
      _inRemoteSession = false;
    }
    if (mounted) {
      unawaited(_refreshOnlineStatus());
    }
  }

  @override
  Widget build(BuildContext context) {
    ref.listen<List<HostEndpoint>>(hostListProvider, (prev, next) {
      final prevIds = (prev ?? const <HostEndpoint>[])
          .map((h) => _normalizePeerKey(h.id))
          .where((id) => id.isNotEmpty)
          .toSet();
      final nextIds = next
          .map((h) => _normalizePeerKey(h.id))
          .where((id) => id.isNotEmpty)
          .toSet();
      if (prevIds.length != nextIds.length || !prevIds.containsAll(nextIds)) {
        unawaited(_refreshOnlineStatus());
      }
    });
    final hosts = ref.watch(hostListProvider);
    final settings = ref.watch(viewerSettingsProvider);
    final savedIds = ref.watch(savedPasswordIdsProvider);
    final favorites = hosts.where((h) => h.isFavorite).toList();
    final displayed = _listTab == 0 ? hosts : favorites;
    final nativeLoaded = MobileCoreBridge.instance.isNativeLoaded;
    final p = SolunarPalette.of(context);
    final s = AppStringsScope.of(context);
    final isDark = Theme.of(context).brightness == Brightness.dark;

    return Scaffold(
      appBar: AppBar(
        titleSpacing: 16,
        title: Row(
          children: [
            const SolunarBrandMark(size: 28),
            const SizedBox(width: 10),
            RichText(
              text: TextSpan(
                style: TextStyle(
                  fontSize: 18,
                  letterSpacing: -0.3,
                  color: p.text,
                ),
                children: [
                  const TextSpan(
                    text: 'Solunar',
                    style: TextStyle(fontWeight: FontWeight.w800),
                  ),
                  TextSpan(
                    text: 'Desk',
                    style: TextStyle(
                      fontWeight: FontWeight.w500,
                      color: p.muted,
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
        actions: [
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
            decoration: BoxDecoration(
              color: nativeLoaded ? p.okBg : p.primarySoft,
              borderRadius: BorderRadius.circular(999),
              border: Border.all(
                color: nativeLoaded ? p.okBorder : p.borderStrong,
              ),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 7,
                  height: 7,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    color: nativeLoaded ? p.ok : p.accent,
                    boxShadow: [
                      BoxShadow(
                        color: (nativeLoaded ? p.ok : p.accent)
                            .withValues(alpha: 0.7),
                        blurRadius: 6,
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: 6),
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
          const SizedBox(width: 6),
          IconButton(
            visualDensity: VisualDensity.compact,
            icon: Icon(
              isDark ? Icons.dark_mode_outlined : Icons.light_mode_outlined,
              size: 20,
              color: p.muted,
            ),
            onPressed: () {
              ref.read(viewerSettingsProvider.notifier).setThemeMode(
                    isDark ? ThemeMode.light : ThemeMode.dark,
                  );
            },
          ),
          const SizedBox(width: 8),
        ],
      ),
      body: GestureDetector(
        behavior: HitTestBehavior.translucent,
        onTap: _dismissKeyboard,
        child: RefreshIndicator(
          onRefresh: _refreshOnlineStatus,
          child: ListView(
            physics: const AlwaysScrollableScrollPhysics(),
            keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
            padding: const EdgeInsets.fromLTRB(16, 10, 16, 36),
            children: [
          Container(
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(20),
              gradient: LinearGradient(
                begin: Alignment.topLeft,
                end: Alignment.bottomRight,
                colors: isDark
                    ? const [Color(0xFF151C2D), Color(0xFF101521)]
                    : [p.surface, p.surface],
              ),
              border: Border.all(color: p.border),
              boxShadow: isDark
                  ? [
                      BoxShadow(
                        color: p.primary.withValues(alpha: 0.08),
                        blurRadius: 28,
                        offset: const Offset(0, 10),
                      ),
                    ]
                  : null,
            ),
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Text(
                      s.t('connect_title'),
                      style: TextStyle(
                        color: p.text,
                        fontSize: 15,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    const Spacer(),
                    InkWell(
                      borderRadius: BorderRadius.circular(8),
                      onTap: _showSceneSheet,
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 9,
                          vertical: 4,
                        ),
                        decoration: BoxDecoration(
                          color: p.surfaceElevated,
                          borderRadius: BorderRadius.circular(8),
                          border: Border.all(color: p.border),
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              Icons.bolt_rounded,
                              size: 13,
                              color: p.accent,
                            ),
                            const SizedBox(width: 4),
                            Text(
                              s.t(settings.defaultScene.l10nKey),
                              style: TextStyle(
                                color: p.text,
                                fontSize: 11,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                            const SizedBox(width: 2),
                            Icon(
                              Icons.keyboard_arrow_down_rounded,
                              size: 14,
                              color: p.muted,
                            ),
                          ],
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 14),
                TextField(
                  controller: _targetController,
                  keyboardType: TextInputType.visiblePassword,
                  autocorrect: false,
                  enableSuggestions: false,
                  enableIMEPersonalizedLearning: false,
                  textInputAction: TextInputAction.next,
                  style: TextStyle(
                    color: p.text,
                    fontSize: 16,
                    fontWeight: FontWeight.w600,
                    letterSpacing: 0.6,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                  decoration: InputDecoration(
                    hintText: s.t('connect_hint'),
                    prefixIcon: Icon(
                      Icons.desktop_windows_rounded,
                      size: 20,
                      color: p.muted,
                    ),
                    suffixIcon: IconButton(
                      icon: Icon(
                        Icons.content_paste_rounded,
                        size: 18,
                        color: p.muted,
                      ),
                      onPressed: () async {
                        final data = await Clipboard.getData(
                          Clipboard.kTextPlain,
                        );
                        final text = data?.text?.trim() ?? '';
                        if (text.isNotEmpty && mounted) {
                          _targetController.text = text;
                        }
                      },
                    ),
                  ),
                ),
                const SizedBox(height: 10),
                TextField(
                  controller: _passwordController,
                  obscureText: _obscurePassword,
                  keyboardType: TextInputType.visiblePassword,
                  autocorrect: false,
                  enableSuggestions: false,
                  enableIMEPersonalizedLearning: false,
                  textInputAction: TextInputAction.go,
                  style: TextStyle(
                    color: p.text,
                    fontSize: 15,
                    fontWeight: FontWeight.w500,
                  ),
                  onSubmitted: (_) => _launchSession(
                    _targetController.text,
                    password: _passwordController.text,
                    directIpOnly: _directIpOnly,
                    rememberPassword: _rememberPassword,
                  ),
                  decoration: InputDecoration(
                    hintText: s.t('password_hint'),
                    prefixIcon: Icon(
                      Icons.lock_outline_rounded,
                      size: 20,
                      color: p.muted,
                    ),
                    suffixIcon: IconButton(
                      icon: Icon(
                        _obscurePassword
                            ? Icons.visibility_outlined
                            : Icons.visibility_off_outlined,
                        size: 19,
                        color: p.muted,
                      ),
                      onPressed: () => setState(
                        () => _obscurePassword = !_obscurePassword,
                      ),
                    ),
                  ),
                ),
                const SizedBox(height: 14),
                Row(
                  children: [
                    _PillToggle(
                      label: s.t('direct_ip'),
                      icon: Icons.lan_outlined,
                      selected: _directIpOnly,
                      onTap: () =>
                          setState(() => _directIpOnly = !_directIpOnly),
                    ),
                    const SizedBox(width: 8),
                    _PillToggle(
                      label: s.t('remember_password'),
                      icon: Icons.key_outlined,
                      selected: _rememberPassword,
                      onTap: () => setState(
                        () => _rememberPassword = !_rememberPassword,
                      ),
                    ),
                    const Spacer(),
                    _GlowConnectButton(
                      label: s.t('connect_action'),
                      onTap: () => _launchSession(
                        _targetController.text,
                        password: _passwordController.text,
                        directIpOnly: _directIpOnly,
                        rememberPassword: _rememberPassword,
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: 20),

          Container(
            padding: const EdgeInsets.all(4),
            decoration: BoxDecoration(
              color: p.surface,
              borderRadius: BorderRadius.circular(14),
              border: Border.all(color: p.border),
            ),
            child: Row(
              children: [
                Expanded(
                  child: _SegmentTab(
                    label: s.t('recent'),
                    count: hosts.length,
                    active: _listTab == 0,
                    onTap: () => setState(() => _listTab = 0),
                  ),
                ),
                const SizedBox(width: 4),
                Expanded(
                  child: _SegmentTab(
                    label: s.t('favorites'),
                    count: favorites.length,
                    active: _listTab == 1,
                    onTap: () => setState(() => _listTab = 1),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),

          if (displayed.isEmpty)
            Container(
              padding: const EdgeInsets.symmetric(vertical: 42, horizontal: 20),
              decoration: BoxDecoration(
                color: p.surface,
                borderRadius: BorderRadius.circular(18),
                border: Border.all(color: p.border),
              ),
              child: Column(
                children: [
                  Container(
                    width: 48,
                    height: 48,
                    decoration: BoxDecoration(
                      color: p.surfaceElevated,
                      borderRadius: BorderRadius.circular(14),
                      border: Border.all(color: p.border),
                    ),
                    child: Icon(
                      _listTab == 0
                          ? Icons.desktop_windows_outlined
                          : Icons.star_border_rounded,
                      size: 24,
                      color: p.placeholder,
                    ),
                  ),
                  const SizedBox(height: 12),
                  Text(
                    _listTab == 0
                        ? s.t('empty_recent')
                        : s.t('empty_favorites'),
                    style: TextStyle(
                      color: p.muted,
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ],
              ),
            )
          else
            for (final host in displayed)
              _HostCard(
                host: host,
                hasSavedPassword: savedIds.contains(
                  SecurePasswordStore.normalizePeerId(host.id),
                ),
                isOnline: _presenceChecked
                    ? _onlineIds.contains(_normalizePeerKey(host.id))
                    : null,
                onConnect: () => _connectHost(host),
                onToggleFavorite: () =>
                    ref.read(hostListProvider.notifier).toggleFavorite(host.id),
                onRename: (alias) => ref
                    .read(hostListProvider.notifier)
                    .renameHost(host.id, alias),
                onClearPassword: () => ref
                    .read(savedPasswordIdsProvider.notifier)
                    .delete(host.id),
                onRemove: () {
                  MobileCoreBridge.instance.resetPinnedHostKey(host.id);
                  ref.read(savedPasswordIdsProvider.notifier).delete(host.id);
                  ref.read(hostListProvider.notifier).removeHost(host.id);
                },
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _GlowConnectButton extends StatelessWidget {
  const _GlowConnectButton({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final p = SolunarPalette.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          colors: [p.primary, p.primaryEnd],
        ),
        borderRadius: BorderRadius.circular(12),
        boxShadow: [
          BoxShadow(
            color: p.primary.withValues(alpha: 0.40),
            blurRadius: 16,
            offset: const Offset(0, 5),
          ),
        ],
      ),
      child: Material(
        color: Colors.transparent,
        child: InkWell(
          borderRadius: BorderRadius.circular(12),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 11),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                const Icon(Icons.add_rounded, color: Colors.white, size: 18),
                const SizedBox(width: 6),
                Text(
                  label,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 14,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _PillToggle extends StatelessWidget {
  const _PillToggle({
    required this.label,
    required this.icon,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final IconData icon;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final p = SolunarPalette.of(context);
    return InkWell(
      borderRadius: BorderRadius.circular(10),
      onTap: onTap,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 160),
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
        decoration: BoxDecoration(
          color: selected ? p.primarySoft : p.surfaceElevated,
          borderRadius: BorderRadius.circular(10),
          border: Border.all(
            color: selected ? p.primary : p.border,
          ),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              icon,
              size: 14,
              color: selected ? p.accent : p.muted,
            ),
            const SizedBox(width: 5),
            Text(
              label,
              style: TextStyle(
                color: selected ? p.onPrimarySoft : p.muted,
                fontSize: 11.5,
                fontWeight: FontWeight.w600,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _SegmentTab extends StatelessWidget {
  const _SegmentTab({
    required this.label,
    required this.count,
    required this.active,
    required this.onTap,
  });

  final String label;
  final int count;
  final bool active;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final p = SolunarPalette.of(context);
    return InkWell(
      borderRadius: BorderRadius.circular(10),
      onTap: onTap,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 160),
        padding: const EdgeInsets.symmetric(vertical: 9),
        decoration: BoxDecoration(
          color: active ? p.surfaceElevated : Colors.transparent,
          borderRadius: BorderRadius.circular(10),
          border: Border.all(
            color: active ? p.borderStrong : Colors.transparent,
          ),
        ),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Text(
              label,
              style: TextStyle(
                color: active ? p.text : p.muted,
                fontSize: 13,
                fontWeight: active ? FontWeight.w700 : FontWeight.w600,
              ),
            ),
            const SizedBox(width: 6),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
              decoration: BoxDecoration(
                color: active ? p.primarySoft : p.bg,
                borderRadius: BorderRadius.circular(99),
              ),
              child: Text(
                '$count',
                style: TextStyle(
                  color: active ? p.onPrimarySoft : p.muted,
                  fontSize: 11,
                  fontWeight: FontWeight.w700,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _HostCard extends StatelessWidget {
  const _HostCard({
    required this.host,
    required this.hasSavedPassword,
    required this.onConnect,
    required this.onToggleFavorite,
    required this.onRename,
    required this.onClearPassword,
    required this.onRemove,
    this.isOnline,
  });

  final HostEndpoint host;
  final bool hasSavedPassword;
  final bool? isOnline;
  final VoidCallback onConnect;
  final VoidCallback onToggleFavorite;
  final ValueChanged<String> onRename;
  final VoidCallback onClearPassword;
  final VoidCallback onRemove;

  IconData _platformIcon(String platform) {
    final lower = platform.toLowerCase();
    if (lower.contains('mac')) return Icons.laptop_mac_rounded;
    if (lower.contains('win')) return Icons.desktop_windows_rounded;
    if (lower.contains('linux')) return Icons.terminal_rounded;
    return Icons.computer_rounded;
  }

  Future<void> _showRenameDialog(BuildContext context) async {
    final s = AppStringsScope.of(context);
    final ctrl = TextEditingController(
      text: host.alias != host.id ? host.alias : '',
    );
    final renamed = await showDialog<String>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(s.t('rename')),
        content: TextField(
          controller: ctrl,
          autofocus: true,
          textInputAction: TextInputAction.done,
          onSubmitted: (v) => Navigator.of(ctx).pop(v),
          decoration: InputDecoration(hintText: s.t('alias_hint')),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: Text(s.t('cancel')),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(ctrl.text),
            child: Text(s.t('save')),
          ),
        ],
      ),
    );
    ctrl.dispose();
    if (renamed != null && renamed.trim().isNotEmpty) {
      onRename(renamed.trim());
    }
  }

  @override
  Widget build(BuildContext context) {
    final p = SolunarPalette.of(context);
    final s = AppStringsScope.of(context);
    final title = host.alias != host.id ? host.alias : host.displayId;
    final subtitle = host.alias != host.id
        ? '${host.displayId} · ${host.platform}'
        : host.platform;

    return Padding(
      padding: const EdgeInsets.only(bottom: 10),
      child: InkWell(
        borderRadius: BorderRadius.circular(16),
        onTap: onConnect,
        onLongPress: () {
          showModalBottomSheet<void>(
            context: context,
            builder: (ctx) => SafeArea(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  ListTile(
                    leading: Icon(Icons.edit_outlined, color: p.text),
                    title: Text(
                      s.t('rename'),
                      style: TextStyle(
                        color: p.text,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      _showRenameDialog(context);
                    },
                  ),
                  if (hasSavedPassword)
                    ListTile(
                      leading: Icon(Icons.key_off_outlined, color: p.warn),
                      title: Text(
                        s.t('clear_saved_password'),
                        style: TextStyle(
                          color: p.warn,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      onTap: () {
                        Navigator.of(ctx).pop();
                        onClearPassword();
                      },
                    ),
                  ListTile(
                    leading: Icon(Icons.delete_outline_rounded, color: p.err),
                    title: Text(
                      s.t('remove'),
                      style: TextStyle(
                        color: p.err,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      onRemove();
                    },
                  ),
                ],
              ),
            ),
          );
        },
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
          decoration: BoxDecoration(
            color: p.surface,
            borderRadius: BorderRadius.circular(16),
            border: Border.all(color: p.border),
          ),
          child: Row(
            children: [
              Stack(
                clipBehavior: Clip.none,
                children: [
                  Container(
                    width: 42,
                    height: 42,
                    decoration: BoxDecoration(
                      color: p.primarySoft,
                      borderRadius: BorderRadius.circular(12),
                      border: Border.all(
                        color: p.primary.withValues(alpha: 0.25),
                      ),
                    ),
                    child: Icon(
                      _platformIcon(host.platform),
                      color: p.accent,
                      size: 21,
                    ),
                  ),
                  if (isOnline != null)
                    Positioned(
                      right: -2,
                      bottom: -2,
                      child: Container(
                        width: 11,
                        height: 11,
                        decoration: BoxDecoration(
                          shape: BoxShape.circle,
                          color: isOnline! ? p.ok : p.placeholder,
                          border: Border.all(color: p.surface, width: 1.8),
                          boxShadow: isOnline!
                              ? [
                                  BoxShadow(
                                    color: p.ok.withValues(alpha: 0.55),
                                    blurRadius: 5,
                                  ),
                                ]
                              : null,
                        ),
                      ),
                    ),
                ],
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            title,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              color: p.text,
                              fontSize: 14,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                        ),
                        if (hasSavedPassword) ...[
                          const SizedBox(width: 6),
                          Icon(
                            Icons.key_rounded,
                            size: 13,
                            color: p.ok,
                          ),
                        ],
                      ],
                    ),
                    const SizedBox(height: 3),
                    Text(
                      subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        color: p.muted,
                        fontSize: 12,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
              ),
              IconButton(
                visualDensity: VisualDensity.compact,
                icon: Icon(
                  host.isFavorite
                      ? Icons.star_rounded
                      : Icons.star_border_rounded,
                  color: host.isFavorite ? p.warn : p.placeholder,
                  size: 20,
                ),
                onPressed: onToggleFavorite,
              ),
              const SizedBox(width: 2),
              Container(
                width: 34,
                height: 34,
                decoration: BoxDecoration(
                  color: p.surfaceElevated,
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(color: p.borderStrong),
                ),
                child: Icon(
                  Icons.arrow_forward_rounded,
                  size: 17,
                  color: p.text,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
