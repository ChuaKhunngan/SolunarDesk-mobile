import 'dart:async';
import 'dart:ui';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../core/bridge/audio_player_bridge.dart';
import '../../core/bridge/mobile_core_bridge.dart';
import '../../core/bridge/video_surface_bridge.dart';
import '../../core/l10n/app_strings.dart';
import '../../core/models/viewer_models.dart';
import '../../core/services/secure_password_store.dart';
import '../../core/theme/solunar_brand_mark.dart';
import 'widgets/floating_session_dock.dart';
import 'widgets/remote_keyboard_deck.dart';
import 'widgets/touch_control_surface.dart';
import 'widgets/virtual_gamepad_overlay.dart';

class RemoteSessionScreen extends ConsumerStatefulWidget {
  const RemoteSessionScreen({
    super.key,
    required this.target,
    required this.password,
    required this.directIpOnly,
    required this.initialScene,
  });

  final String target;
  final String password;
  final bool directIpOnly;
  final ScenePolicy initialScene;

  @override
  ConsumerState<RemoteSessionScreen> createState() =>
      _RemoteSessionScreenState();
}

class _RemoteSessionScreenState extends ConsumerState<RemoteSessionScreen>
    with WidgetsBindingObserver {
  int _sessionHandle = 0;
  int _preferredCodec = 1;
  late String _password;
  late ScenePolicy _scene;
  late TouchInputMode _touchMode;
  late bool _showHud;
  ControlOverlayPreset _overlayPreset = ControlOverlayPreset.off;
  bool _editOverlay = false;
  bool _dockExpanded = false;
  int _overlayResetVersion = 0;
  KeyboardDeckMode? _keyboardMode;
  bool _muted = false;
  bool _fillScreen = false;
  SessionOrientationMode _orientationMode = SessionOrientationMode.auto;
  Orientation? _orientationCycleOrigin;
  bool _privacyMode = false;
  bool _lockAfterEnd = false;
  bool _blockRemoteInput = false;
  bool _muteRemoteSpeakers = false;
  bool _viewOnly = false;
  bool _autoPrivacyApplied = false;
  bool _showGestureTip = false;
  bool _peerMetaSynced = false;
  String _remotePlatform = '';

  DateTime? _lastBackPress;
  bool _showBackToast = false;
  Timer? _backToastTimer;

  String _lastSyncedClipboard = '';
  String? _statusToastText;
  Timer? _statusToastTimer;

  int _autoReconnectAttempts = 0;
  Timer? _autoReconnectTimer;

  int? _textureId;
  bool _isHardwareDecode = false;
  String _surfaceMimeType = 'video/avc';
  int _surfaceWidth = 1920;
  int _surfaceHeight = 1080;
  bool _receivedVideo = false;
  bool _surfaceBusy = false;
  bool _pumpingAudio = false;
  int _surfaceStatTick = 0;

  Offset _cursorNorm = const Offset(0.5, 0.5);
  final ValueNotifier<double> _zoomNotifier = ValueNotifier<double>(1.0);

  SessionTelemetry? _telemetry;
  Timer? _telemetryTimer;
  Timer? _audioPumpTimer;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    FocusManager.instance.primaryFocus?.unfocus();
    SystemChannels.textInput.invokeMethod<void>('TextInput.hide');
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    // Allow automatic sensor rotation between portrait and landscape.
    SystemChrome.setPreferredOrientations(const [
      DeviceOrientation.portraitUp,
      DeviceOrientation.landscapeLeft,
      DeviceOrientation.landscapeRight,
    ]);

    final settings = ref.read(viewerSettingsProvider);
    VideoSurfaceBridge.setKeepScreenOn(settings.keepScreenOn);

    _password = widget.password;
    _scene = widget.initialScene;
    _touchMode = settings.touchMode;
    _showHud = settings.showHudByDefault;
    _muted = settings.muteAudioByDefault;
    _lockAfterEnd = settings.lockAfterSessionEnd;
    _muteRemoteSpeakers = settings.muteRemoteSpeakers;
    if (_muted) {
      AudioPlayerBridge.setMuted(true);
    }

    _loadGestureTipState();
    _bootstrapSession();
    _telemetryTimer = Timer.periodic(
      const Duration(milliseconds: 500),
      (_) => _pollTelemetry(),
    );
    _audioPumpTimer = Timer.periodic(
      const Duration(milliseconds: 10),
      (_) => _pumpAudioFrames(),
    );
  }

  Future<void> _loadGestureTipState() async {
    final prefs = await SharedPreferences.getInstance();
    if (!mounted) return;
    if (!(prefs.getBool('solunar_gesture_tip_seen_v1') ?? false)) {
      setState(() => _showGestureTip = true);
    }
  }

  Future<void> _dismissGestureTip() async {
    setState(() => _showGestureTip = false);
    final prefs = await SharedPreferences.getInstance();
    await prefs.setBool('solunar_gesture_tip_seen_v1', true);
  }

  Future<void> _bootstrapSession() async {
    final preferHw = ref.read(viewerSettingsProvider).preferHardwareDecode;
    final codec = await VideoSurfaceBridge.queryPreferredCodec(
      preferHardware: preferHw,
    );
    if (!mounted) return;
    _preferredCodec = codec;
    _openNativeSession();
    await _initVideoSurface(
      mimeType: codec == 2 ? 'video/hevc' : 'video/avc',
    );
    _pollTelemetry();
  }

  void _openNativeSession() {
    final settings = ref.read(viewerSettingsProvider);
    _peerMetaSynced = false;
    _autoPrivacyApplied = false;
    _privacyMode = false;
    _blockRemoteInput = false;
    _sessionHandle = MobileCoreBridge.instance.openSession(
      target: widget.target,
      password: _password,
      signalServer: settings.signalServer,
      scene: _scene,
      directIpOnly: widget.directIpOnly,
      preferredCodec: _preferredCodec,
    );
    if (_sessionHandle != 0) {
      VideoSurfaceBridge.setActiveSessionHandle(_viewOnly ? 0 : _sessionHandle);
      if (_muted) {
        MobileCoreBridge.instance.setAudioMuted(_sessionHandle, true);
      }
      if (_lockAfterEnd) {
        MobileCoreBridge.instance.setLockAfterEnd(_sessionHandle, true);
      }
      if (_muteRemoteSpeakers) {
        MobileCoreBridge.instance.setMuteRemoteSpeakers(_sessionHandle, true);
      }
      final tid = _textureId;
      if (tid != null) {
        VideoSurfaceBridge.attachSession(
          textureId: tid,
          sessionHandle: _sessionHandle,
        );
      }
    }
  }

  Future<void> _promptNewPasswordAndReconnect() async {
    final s = AppStringsScope.of(context);
    final ctrl = TextEditingController();
    var obscure = true;
    var remember = true;
    final res = await showDialog<(String, bool)>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setDialogState) => AlertDialog(
          title: Text(s.t('password_dialog_title')),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              TextField(
                controller: ctrl,
                autofocus: true,
                obscureText: obscure,
                keyboardType: TextInputType.visiblePassword,
                autocorrect: false,
                enableSuggestions: false,
                textInputAction: TextInputAction.go,
                onSubmitted: (v) => Navigator.of(ctx).pop((v, remember)),
                decoration: InputDecoration(
                  hintText: s.t('password_hint'),
                  prefixIcon: const Icon(Icons.lock_outline_rounded, size: 20),
                  suffixIcon: IconButton(
                    icon: Icon(
                      obscure
                          ? Icons.visibility_outlined
                          : Icons.visibility_off_outlined,
                      size: 18,
                    ),
                    onPressed: () => setDialogState(() => obscure = !obscure),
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
              onPressed: () => Navigator.of(ctx).pop(),
              child: Text(s.t('cancel')),
            ),
            FilledButton(
              onPressed: () => Navigator.of(ctx).pop((ctrl.text, remember)),
              child: Text(s.t('connect_action')),
            ),
          ],
        ),
      ),
    );
    ctrl.dispose();
    if (res == null || !mounted) return;
    _password = res.$1;
    if (res.$2 && _password.isNotEmpty) {
      await ref.read(savedPasswordIdsProvider.notifier).save(widget.target, _password);
    } else {
      await ref.read(savedPasswordIdsProvider.notifier).delete(widget.target);
    }
    if (!mounted) return;
    _reconnect(manual: true);
  }

  void _reconnect({bool manual = true}) {
    _autoReconnectTimer?.cancel();
    _autoReconnectTimer = null;
    if (manual) {
      _autoReconnectAttempts = 0;
      HapticFeedback.mediumImpact();
    }
    if (_sessionHandle != 0) {
      MobileCoreBridge.instance.closeSession(_sessionHandle);
    }
    setState(() {
      _receivedVideo = false;
      _telemetry = null;
    });
    _openNativeSession();
    _pollTelemetry();
  }

  void _showTransientToast(String text) {
    if (!mounted) return;
    setState(() => _statusToastText = text);
    _statusToastTimer?.cancel();
    _statusToastTimer = Timer(const Duration(milliseconds: 1800), () {
      if (mounted) setState(() => _statusToastText = null);
    });
  }

  bool _isAuthRejection(String err) {
    final lower = err.toLowerCase();
    return lower.contains('password') ||
        lower.contains('rejected') ||
        lower.contains('denied') ||
        lower.contains('not exist');
  }

  Future<void> _pushLocalClipboardIfChanged() async {
    if (_telemetry?.phase != 3) return;
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    final text = data?.text;
    if (text == null || text.isEmpty || text == _lastSyncedClipboard) return;
    _lastSyncedClipboard = text;
    MobileCoreBridge.instance.sendClipboard(_sessionHandle, text);
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) {
      _pushLocalClipboardIfChanged();
    }
  }

  void _applyOrientationMode(
    SessionOrientationMode mode, {
    bool showToast = true,
  }) {
    final orientations = switch (mode) {
      SessionOrientationMode.auto => const [
          DeviceOrientation.portraitUp,
          DeviceOrientation.landscapeLeft,
          DeviceOrientation.landscapeRight,
        ],
      SessionOrientationMode.landscape => const [
          DeviceOrientation.landscapeLeft,
          DeviceOrientation.landscapeRight,
        ],
      SessionOrientationMode.portrait => const [
          DeviceOrientation.portraitUp,
        ],
    };
    SystemChrome.setPreferredOrientations(orientations);
    if (mounted) {
      setState(() => _orientationMode = mode);
      if (showToast) {
        _showTransientToast(AppStringsScope.of(context).t(mode.toastKey));
      }
    }
  }

  void _cycleOrientationMode() {
    final currentOrientation = MediaQuery.orientationOf(context);
    final (nextMode, nextOrigin) = SessionOrientationMode.cycleNext(
      currentMode: _orientationMode,
      currentOrientation: currentOrientation,
      cycleOrigin: _orientationCycleOrigin,
    );
    _orientationCycleOrigin = nextOrigin;
    _applyOrientationMode(nextMode);
  }

  void _resetAutoOrientation() {
    _orientationCycleOrigin = null;
    _applyOrientationMode(SessionOrientationMode.auto);
  }

  Future<void> _initVideoSurface({
    String mimeType = 'video/avc',
    int width = 1920,
    int height = 1080,
  }) async {
    if (_surfaceBusy) return;
    _surfaceBusy = true;
    try {
      final oldId = _textureId;
      final preferHw = ref.read(viewerSettingsProvider).preferHardwareDecode;
      final surfaceInfo = await VideoSurfaceBridge.createSurface(
        mimeType: mimeType,
        width: width,
        height: height,
        preferHardware: preferHw,
      );
      final id = surfaceInfo?.textureId;
      if (!mounted) {
        if (id != null) {
          await VideoSurfaceBridge.releaseSurface(id);
        }
        return;
      }
      if (oldId != null && oldId != id) {
        await VideoSurfaceBridge.releaseSurface(oldId);
      }
      setState(() {
        _textureId = id;
        _isHardwareDecode = surfaceInfo?.isHardware ?? false;
        _surfaceMimeType = mimeType;
        _surfaceWidth = width;
        _surfaceHeight = height;
      });
      if (id != null && _sessionHandle != 0) {
        await VideoSurfaceBridge.attachSession(
          textureId: id,
          sessionHandle: _sessionHandle,
        );
      }
    } finally {
      _surfaceBusy = false;
    }
  }

  Future<void> _pumpAudioFrames() async {
    if (_pumpingAudio || _sessionHandle == 0 || !mounted) return;
    _pumpingAudio = true;
    try {
      final bridge = MobileCoreBridge.instance;
      for (var i = 0; i < 4; i++) {
        final audio = bridge.pollAudioFrame(_sessionHandle);
        if (audio == null) break;
        if (!_muted) {
          AudioPlayerBridge.submitPacket(
            data: audio.bytes,
            sampleRate: audio.sampleRate,
            channels: audio.channels,
          );
        }
      }
      if (!_receivedVideo && _textureId != null && (++_surfaceStatTick % 6 == 0)) {
        await _syncSurfaceStats();
      }
    } finally {
      _pumpingAudio = false;
    }
  }

  Future<void> _syncSurfaceStats() async {
    final tid = _textureId;
    if (tid == null || !mounted) return;
    final stats = await VideoSurfaceBridge.getSurfaceStats(tid);
    if (stats == null || !mounted) return;
    final hasVideo = stats.renderedFrames > 0;
    if ((hasVideo && !_receivedVideo) ||
        stats.mimeType != _surfaceMimeType ||
        stats.isHardware != _isHardwareDecode) {
      setState(() {
        if (hasVideo) _receivedVideo = true;
        _surfaceMimeType = stats.mimeType;
        _isHardwareDecode = stats.isHardware;
      });
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _backToastTimer?.cancel();
    _statusToastTimer?.cancel();
    _autoReconnectTimer?.cancel();
    FocusManager.instance.primaryFocus?.unfocus();
    SystemChannels.textInput.invokeMethod<void>('TextInput.hide');
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    SystemChrome.setPreferredOrientations(DeviceOrientation.values);
    _zoomNotifier.dispose();
    _audioPumpTimer?.cancel();
    _telemetryTimer?.cancel();
    VideoSurfaceBridge.setActiveSessionHandle(0);
    VideoSurfaceBridge.setKeepScreenOn(false);
    AudioPlayerBridge.release();
    if (_textureId != null) {
      VideoSurfaceBridge.releaseSurface(_textureId!);
    }
    if (_sessionHandle != 0) {
      MobileCoreBridge.instance.closeSession(_sessionHandle);
    }
    super.dispose();
  }

  String get _activeCodecLabel {
    final base = switch (_surfaceMimeType) {
      'video/hevc' => 'H.265',
      'video/av01' => 'AV1',
      'video/x-vnd.on2.vp9' => 'VP9',
      'video/x-vnd.on2.vp8' => 'VP8',
      _ => 'H.264',
    };
    return '$base ${_isHardwareDecode ? 'HW' : 'SW'}';
  }

  void _requestKeyframeRefresh() {
    if (_sessionHandle == 0) return;
    HapticFeedback.lightImpact();
    MobileCoreBridge.instance.refreshVideo(_sessionHandle);
    _showTransientToast('已请求刷新关键帧');
  }

  void _pollTelemetry() {
    if (_sessionHandle == 0) return;
    final snap = MobileCoreBridge.instance.pollTelemetry(_sessionHandle);
    if (!mounted || snap == null) return;

    final prev = _telemetry;
    if (prev == null ||
        prev.phase != snap.phase ||
        prev.lastError != snap.lastError) {
      debugPrint(
        '[SolunarSession] target=${widget.target} phase=${snap.phase} '
        'transport=${snap.transportLabel} rtt=${snap.rttMs.toStringAsFixed(0)}ms '
        'err="${snap.lastError}"',
      );
    }

    if (snap.phase == 3) {
      if (_autoReconnectAttempts != 0 || _autoReconnectTimer != null) {
        _autoReconnectAttempts = 0;
        _autoReconnectTimer?.cancel();
        _autoReconnectTimer = null;
      }
      final remoteClip = MobileCoreBridge.instance.pollClipboard(_sessionHandle);
      if (remoteClip != null &&
          remoteClip.isNotEmpty &&
          remoteClip != _lastSyncedClipboard) {
        _lastSyncedClipboard = remoteClip;
        Clipboard.setData(ClipboardData(text: remoteClip));
        _showTransientToast('已同步远程剪贴板');
      }
      if (!_autoPrivacyApplied) {
        _autoPrivacyApplied = true;
        if (ref.read(viewerSettingsProvider).autoPrivacyMode) {
          MobileCoreBridge.instance.setPrivacyMode(_sessionHandle, true);
        }
      }
      _drainBackNotices();
    } else if (snap.phase == 5 &&
        _receivedVideo &&
        !_isAuthRejection(snap.lastError) &&
        _autoReconnectTimer == null &&
        _autoReconnectAttempts < 3) {
      final delaySec = 2 << _autoReconnectAttempts;
      _autoReconnectAttempts++;
      _showTransientToast('连接波动，${delaySec}s 后自动重连 ($_autoReconnectAttempts/3)');
      _autoReconnectTimer = Timer(Duration(seconds: delaySec), () {
        _autoReconnectTimer = null;
        if (mounted) _reconnect(manual: false);
      });
    }

    if (!_peerMetaSynced && snap.phase == 3) {
      final meta = MobileCoreBridge.instance.readPeerMeta(_sessionHandle);
      if (meta != null) {
        _peerMetaSynced = true;
        _remotePlatform = meta.$2;
        ref.read(hostListProvider.notifier).updatePeerMeta(
              widget.target,
              hostname: meta.$1,
              platform: meta.$2,
            );
      }
      _pushLocalClipboardIfChanged();
    }

    if (_textureId != null &&
        snap.displayWidth >= 320 &&
        snap.displayHeight >= 240 &&
        (snap.displayWidth != _surfaceWidth ||
            snap.displayHeight != _surfaceHeight)) {
      _surfaceWidth = snap.displayWidth;
      _surfaceHeight = snap.displayHeight;
      VideoSurfaceBridge.resizeSurface(
        textureId: _textureId!,
        width: _surfaceWidth,
        height: _surfaceHeight,
      );
    }

    setState(() => _telemetry = snap);
    unawaited(_syncSurfaceStats());
  }

  void _changeScene(ScenePolicy policy) {
    setState(() => _scene = policy);
    MobileCoreBridge.instance.setScene(_sessionHandle, policy);
    _pollTelemetry();
  }

  void _cycleDisplay() {
    final t = _telemetry;
    if (t == null || t.displayCount <= 1) return;
    final next = (t.currentDisplay + 1) % t.displayCount;
    MobileCoreBridge.instance.switchDisplay(_sessionHandle, next);
    MobileCoreBridge.instance.refreshVideo(_sessionHandle);
  }

  void _drainBackNotices() {
    if (_sessionHandle == 0 || !mounted) return;
    final s = AppStringsScope.of(context);
    for (var i = 0; i < 4; i++) {
      final code = MobileCoreBridge.instance.pollNotice(_sessionHandle);
      if (code == null) break;
      switch (code) {
        case 'prv_on':
          setState(() => _privacyMode = true);
          _showTransientToast(s.t('notice_prv_on'));
        case 'prv_off':
          setState(() => _privacyMode = false);
          _showTransientToast(s.t('notice_prv_off'));
        case 'prv_off_peer':
          setState(() => _privacyMode = false);
          _showTransientToast(s.t('notice_prv_off_peer'));
        case 'prv_unsupported':
          setState(() => _privacyMode = false);
          _showTransientToast(s.t('notice_prv_unsupported'));
        case 'prv_denied':
          setState(() => _privacyMode = false);
          _showTransientToast(s.t('notice_prv_denied'));
        case 'prv_other':
          setState(() => _privacyMode = false);
          _showTransientToast(s.t('notice_prv_other'));
        case 'prv_failed':
        case 'prv_off_failed':
          _showTransientToast(s.t('notice_prv_failed'));
        case 'blk_on':
          setState(() => _blockRemoteInput = true);
          _showTransientToast(s.t('notice_blk_on'));
        case 'blk_off':
          setState(() => _blockRemoteInput = false);
          _showTransientToast(s.t('notice_blk_off'));
        case 'blk_failed':
        case 'blk_off_failed':
          _showTransientToast(s.t('notice_blk_failed'));
      }
    }
  }

  void _toggleMute() {
    final next = !_muted;
    setState(() => _muted = next);
    AudioPlayerBridge.setMuted(next);
    MobileCoreBridge.instance.setAudioMuted(_sessionHandle, next);
  }

  void _togglePrivacyMode() {
    if (_sessionHandle == 0) return;
    final next = !_privacyMode;
    setState(() => _privacyMode = next);
    MobileCoreBridge.instance.setPrivacyMode(_sessionHandle, next);
  }

  void _toggleLockAfterEnd() {
    final next = !_lockAfterEnd;
    setState(() => _lockAfterEnd = next);
    if (_sessionHandle != 0) {
      MobileCoreBridge.instance.setLockAfterEnd(_sessionHandle, next);
    }
    final s = AppStringsScope.of(context);
    _showTransientToast(
      next ? s.t('toast_lock_after_on') : s.t('toast_lock_after_off'),
    );
  }

  void _toggleBlockRemoteInput() {
    if (_sessionHandle == 0) return;
    final next = !_blockRemoteInput;
    setState(() => _blockRemoteInput = next);
    MobileCoreBridge.instance.setBlockInput(_sessionHandle, next);
  }

  void _toggleMuteRemoteSpeakers() {
    final next = !_muteRemoteSpeakers;
    setState(() => _muteRemoteSpeakers = next);
    if (_sessionHandle != 0) {
      MobileCoreBridge.instance.setMuteRemoteSpeakers(_sessionHandle, next);
    }
    final s = AppStringsScope.of(context);
    _showTransientToast(
      next ? s.t('toast_mute_remote_on') : s.t('toast_mute_remote_off'),
    );
  }

  void _toggleViewOnly() {
    final next = !_viewOnly;
    setState(() {
      _viewOnly = next;
      if (next) {
        _keyboardMode = null;
        _overlayPreset = ControlOverlayPreset.off;
        _editOverlay = false;
      }
    });
    VideoSurfaceBridge.setActiveSessionHandle(next ? 0 : _sessionHandle);
    final s = AppStringsScope.of(context);
    _showTransientToast(
      next ? s.t('toast_view_only_on') : s.t('toast_view_only_off'),
    );
  }

  void _sendSpecialControlKey(int keyCode, String toastKey) {
    if (_sessionHandle == 0) return;
    HapticFeedback.mediumImpact();
    MobileCoreBridge.instance.sendKey(
      _sessionHandle,
      keyCode: keyCode,
      pressed: true,
    );
    MobileCoreBridge.instance.sendKey(
      _sessionHandle,
      keyCode: keyCode,
      pressed: false,
    );
    setState(() => _dockExpanded = false);
    _showTransientToast(AppStringsScope.of(context).t(toastKey));
  }

  Future<void> _confirmRestartRemote() async {
    if (_sessionHandle == 0) return;
    final s = AppStringsScope.of(context);
    setState(() => _dockExpanded = false);
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(s.t('restart_remote_title')),
        content: Text(s.t('restart_remote_confirm')),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: Text(s.t('cancel')),
          ),
          FilledButton(
            style: FilledButton.styleFrom(
              backgroundColor: const Color(0xFFD93848),
            ),
            onPressed: () => Navigator.of(ctx).pop(true),
            child: Text(s.t('restart_action')),
          ),
        ],
      ),
    );
    if (ok == true && mounted && _sessionHandle != 0) {
      MobileCoreBridge.instance.restartRemoteDevice(_sessionHandle);
      _showTransientToast(s.t('toast_restart_sent'));
    }
  }

  void _togglePcKeyboard() {
    if (_viewOnly) {
      _showTransientToast(AppStringsScope.of(context).t('toast_view_only_on'));
      return;
    }
    setState(() {
      _keyboardMode = _keyboardMode == null ? KeyboardDeckMode.pc : null;
    });
  }

  void _handleSessionBack(bool isDisconnectedOrError) {
    if (_keyboardMode != null) {
      FocusManager.instance.primaryFocus?.unfocus();
      SystemChannels.textInput.invokeMethod<void>('TextInput.hide');
      setState(() => _keyboardMode = null);
      return;
    }
    if (_dockExpanded) {
      setState(() => _dockExpanded = false);
      return;
    }
    if (_editOverlay) {
      setState(() => _editOverlay = false);
      return;
    }
    if (isDisconnectedOrError || !_receivedVideo) {
      Navigator.of(context).pop();
      return;
    }
    final now = DateTime.now();
    if (_lastBackPress != null &&
        now.difference(_lastBackPress!) <= const Duration(seconds: 2)) {
      _backToastTimer?.cancel();
      Navigator.of(context).pop();
      return;
    }
    _lastBackPress = now;
    HapticFeedback.lightImpact();
    setState(() => _showBackToast = true);
    _backToastTimer?.cancel();
    _backToastTimer = Timer(const Duration(seconds: 2), () {
      if (mounted) setState(() => _showBackToast = false);
    });
  }

  String _phaseText(AppStrings s, SessionTelemetry? t) {
    if (t == null) return s.t('state_signaling');
    if (t.lastError.isNotEmpty) return t.lastError;
    return switch (t.phase) {
      1 => s.t('state_signaling'),
      2 => s.t('state_negotiating'),
      3 => s.t('state_connected'),
      5 => s.t('state_disconnected'),
      _ => s.t('state_signaling'),
    };
  }

  @override
  Widget build(BuildContext context) {
    final settings = ref.watch(viewerSettingsProvider);
    final s = AppStringsScope.of(context);
    final t = _telemetry;
    final contentAr = _surfaceWidth / (_surfaceHeight > 0 ? _surfaceHeight : 1);
    final isDisconnectedOrError =
        t != null && (t.phase == 5 || t.lastError.isNotEmpty);

    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _handleSessionBack(isDisconnectedOrError);
      },
      child: Scaffold(
      backgroundColor: const Color(0xFF0A0D14),
      resizeToAvoidBottomInset: true,
      body: Stack(
        children: [
          TouchControlSurface(
            mode: _touchMode,
            cursorNorm: _cursorNorm,
            contentAspectRatio: contentAr,
            zoomNotifier: _zoomNotifier,
            showCursor: _receivedVideo && !_viewOnly,
            fillScreen: _fillScreen,
            readOnly: _viewOnly,
            onCursorChanged: (next) => setState(() => _cursorNorm = next),
            onThreeFingerTap: _viewOnly ? null : _togglePcKeyboard,
            onPointerAction: ({
              required double normX,
              required double normY,
              int buttons = 0,
              int wheelY = 0,
            }) {
              if (_viewOnly) return;
              MobileCoreBridge.instance.sendPointer(
                _sessionHandle,
                normX: normX,
                normY: normY,
                buttons: buttons,
                wheelY: wheelY,
              );
            },
            child: _textureId != null && _receivedVideo
                ? SizedBox.expand(
                    child: FittedBox(
                      fit: _fillScreen ? BoxFit.cover : BoxFit.contain,
                      alignment: Alignment.center,
                      child: SizedBox(
                        width: _surfaceWidth.toDouble(),
                        height: _surfaceHeight.toDouble(),
                        child: Texture(textureId: _textureId!),
                      ),
                    ),
                  )
                : Container(
                    decoration: const BoxDecoration(
                      gradient: RadialGradient(
                        center: Alignment.center,
                        radius: 1.15,
                        colors: [Color(0xFF151C2F), Color(0xFF0A0D14)],
                      ),
                    ),
                    child: Center(
                      child: Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 24),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            if (isDisconnectedOrError)
                              Container(
                                width: 56,
                                height: 56,
                                decoration: BoxDecoration(
                                  color: const Color(0xFF3A1A20),
                                  shape: BoxShape.circle,
                                  border: Border.all(
                                    color: const Color(0xFF6B2832),
                                  ),
                                ),
                                child: const Icon(
                                  Icons.link_off_rounded,
                                  size: 28,
                                  color: Color(0xFFFF7575),
                                ),
                              )
                            else
                              const SolunarBrandMark(size: 52),
                            const SizedBox(height: 14),
                            Text(
                              widget.target,
                              style: const TextStyle(
                                color: Color(0xFFF3F6FC),
                                fontSize: 18,
                                fontWeight: FontWeight.w700,
                                letterSpacing: 0.6,
                                fontFeatures: [FontFeature.tabularFigures()],
                              ),
                            ),
                            const SizedBox(height: 6),
                            Text(
                              _phaseText(s, t),
                              textAlign: TextAlign.center,
                              style: const TextStyle(
                                color: Color(0xFF8E9AB5),
                                fontSize: 12,
                                fontWeight: FontWeight.w500,
                              ),
                            ),
                            const SizedBox(height: 18),
                            if (isDisconnectedOrError)
                              Wrap(
                                spacing: 10,
                                runSpacing: 8,
                                alignment: WrapAlignment.center,
                                children: [
                                  OutlinedButton.icon(
                                    onPressed: () =>
                                        Navigator.of(context).pop(),
                                    icon: const Icon(
                                      Icons.arrow_back_rounded,
                                      size: 16,
                                    ),
                                    label: Text(s.t('back')),
                                  ),
                                  if (_isAuthRejection(t.lastError))
                                    FilledButton.icon(
                                      onPressed: _promptNewPasswordAndReconnect,
                                      icon: const Icon(
                                        Icons.key_rounded,
                                        size: 16,
                                      ),
                                      label: Text(s.t('enter_new_password')),
                                    )
                                  else
                                    FilledButton.icon(
                                      onPressed: _reconnect,
                                      icon: const Icon(
                                        Icons.refresh_rounded,
                                        size: 16,
                                      ),
                                      label: Text(s.t('reconnect')),
                                    ),
                                ],
                              )
                            else
                              const SizedBox(
                                width: 120,
                                child: LinearProgressIndicator(
                                  minHeight: 2.5,
                                  backgroundColor: Color(0xFF1E2638),
                                  color: Color(0xFF6E6BFF),
                                ),
                              ),
                          ],
                        ),
                      ),
                    ),
                  ),
          ),

          if (!_viewOnly)
            VirtualGamepadOverlay(
              preset: _overlayPreset,
              editMode: _editOverlay,
              opacity: settings.overlayOpacity,
              resetVersion: _overlayResetVersion,
              onKeyChanged: (code, pressed) {
                MobileCoreBridge.instance.sendKey(
                  _sessionHandle,
                  keyCode: code,
                  pressed: pressed,
                );
              },
              onMouseButtonChanged: (mask, pressed) {
                MobileCoreBridge.instance.sendPointer(
                  _sessionHandle,
                  normX: _cursorNorm.dx,
                  normY: _cursorNorm.dy,
                  buttons: pressed ? mask : 0,
                );
              },
              onLeftStickChanged: (lx, ly) {
                MobileCoreBridge.instance.sendGamepad(
                  _sessionHandle,
                  lx: lx,
                  ly: ly,
                );
              },
            ),

          if (_showHud && t != null)
            Positioned(
              left: 14,
              top: 14,
              child: SafeArea(
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(12),
                  child: BackdropFilter(
                    filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 10,
                        vertical: 6,
                      ),
                      decoration: BoxDecoration(
                        color: const Color(0xC8111622),
                        borderRadius: BorderRadius.circular(12),
                        border: Border.all(color: const Color(0xFF26314A)),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 6,
                              vertical: 2,
                            ),
                            decoration: BoxDecoration(
                              color: const Color(0xFF0D261F),
                              borderRadius: BorderRadius.circular(5),
                              border:
                                  Border.all(color: const Color(0xFF1B4D3B)),
                            ),
                            child: Text(
                              t.secured
                                  ? '${t.transportLabel} · ${s.t('e2ee_badge')}'
                                  : t.transportLabel,
                              style: const TextStyle(
                                color: Color(0xFF34D399),
                                fontSize: 10,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ),
                          if (_privacyMode) ...[
                            const SizedBox(width: 6),
                            GestureDetector(
                              onTap: _togglePrivacyMode,
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 6,
                                  vertical: 2,
                                ),
                                decoration: BoxDecoration(
                                  color: const Color(0xFF281D47),
                                  borderRadius: BorderRadius.circular(5),
                                  border: Border.all(
                                    color: const Color(0xFF6E6BFF),
                                  ),
                                ),
                                child: Text(
                                  s.t('privacy_mode'),
                                  style: const TextStyle(
                                    color: Color(0xFFD5D4FF),
                                    fontSize: 10,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                            ),
                          ],
                          if (_viewOnly) ...[
                            const SizedBox(width: 6),
                            GestureDetector(
                              onTap: _toggleViewOnly,
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 6,
                                  vertical: 2,
                                ),
                                decoration: BoxDecoration(
                                  color: const Color(0xFF3A2710),
                                  borderRadius: BorderRadius.circular(5),
                                  border: Border.all(
                                    color: const Color(0xFFD97706),
                                  ),
                                ),
                                child: Text(
                                  s.t('view_only_badge'),
                                  style: const TextStyle(
                                    color: Color(0xFFFCD34D),
                                    fontSize: 10,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                            ),
                          ],
                          const SizedBox(width: 8),
                          Text(
                            '$_activeCodecLabel · '
                            '${t.rttMs.toStringAsFixed(0)} ms · '
                            '${t.fps.toStringAsFixed(0)} fps · '
                            '${t.bitrateMbps.toStringAsFixed(1)} Mbps',
                            style: const TextStyle(
                              color: Color(0xFFF3F6FC),
                              fontSize: 11,
                              fontFeatures: [FontFeature.tabularFigures()],
                            ),
                          ),
                          Padding(
                            padding: const EdgeInsets.only(left: 6),
                            child: GestureDetector(
                              onTap: _requestKeyframeRefresh,
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 5,
                                  vertical: 2,
                                ),
                                decoration: BoxDecoration(
                                  color: const Color(0xFF1D2240),
                                  borderRadius: BorderRadius.circular(5),
                                  border: Border.all(
                                    color: const Color(0xFF6E6BFF)
                                        .withValues(alpha: 0.4),
                                  ),
                                ),
                                child: const Icon(
                                  Icons.refresh_rounded,
                                  size: 12,
                                  color: Color(0xFFD5D4FF),
                                ),
                              ),
                            ),
                          ),
                          if (t.displayCount > 1) ...[
                            const SizedBox(width: 8),
                            GestureDetector(
                              onTap: _cycleDisplay,
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 7,
                                  vertical: 2,
                                ),
                                decoration: BoxDecoration(
                                  color: const Color(0xFF1D2240),
                                  borderRadius: BorderRadius.circular(5),
                                  border: Border.all(
                                    color: const Color(0xFF6E6BFF)
                                        .withValues(alpha: 0.4),
                                  ),
                                ),
                                child: Text(
                                  '${s.t('display_label')} ${t.currentDisplay + 1}/${t.displayCount}',
                                  style: const TextStyle(
                                    color: Color(0xFFD5D4FF),
                                    fontSize: 10,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                            ),
                          ],
                          Padding(
                            padding: const EdgeInsets.only(left: 8),
                            child: GestureDetector(
                              onTap: () {
                                _zoomNotifier.value = 1.0;
                                setState(() => _fillScreen = !_fillScreen);
                              },
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 6,
                                  vertical: 2,
                                ),
                                decoration: BoxDecoration(
                                  color: _fillScreen
                                      ? const Color(0xFF6E6BFF)
                                      : const Color(0xFF1D2240),
                                  borderRadius: BorderRadius.circular(5),
                                  border: Border.all(
                                    color: const Color(0xFF6E6BFF)
                                        .withValues(alpha: 0.45),
                                  ),
                                ),
                                child: Text(
                                  _fillScreen ? 'FILL' : 'FIT',
                                  style: const TextStyle(
                                    color: Colors.white,
                                    fontSize: 10,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                            ),
                          ),
                          Padding(
                            padding: const EdgeInsets.only(left: 6),
                            child: GestureDetector(
                              onTap: _togglePcKeyboard,
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 6,
                                  vertical: 2,
                                ),
                                decoration: BoxDecoration(
                                  color: _keyboardMode != null
                                      ? const Color(0xFF6E6BFF)
                                      : const Color(0xFF1D2240),
                                  borderRadius: BorderRadius.circular(5),
                                  border: Border.all(
                                    color: const Color(0xFF6E6BFF)
                                        .withValues(alpha: 0.45),
                                  ),
                                ),
                                child: const Icon(
                                  Icons.keyboard_outlined,
                                  size: 13,
                                  color: Colors.white,
                                ),
                              ),
                            ),
                          ),
                          ValueListenableBuilder<double>(
                            valueListenable: _zoomNotifier,
                            builder: (_, zoom, __) {
                              if (zoom <= 1.03) return const SizedBox.shrink();
                              return Padding(
                                padding: const EdgeInsets.only(left: 6),
                                child: GestureDetector(
                                  onTap: () => _zoomNotifier.value = 1.0,
                                  child: Container(
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 6,
                                      vertical: 2,
                                    ),
                                    decoration: BoxDecoration(
                                      color: const Color(0xFF1D2240),
                                      borderRadius: BorderRadius.circular(5),
                                    ),
                                    child: Text(
                                      '${zoom.toStringAsFixed(1)}×',
                                      style: const TextStyle(
                                        color: Color(0xFF8582FF),
                                        fontSize: 10,
                                        fontWeight: FontWeight.w700,
                                      ),
                                    ),
                                  ),
                                ),
                              );
                            },
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),

          if (isDisconnectedOrError && _receivedVideo)
            Positioned(
              top: 60,
              left: 0,
              right: 0,
              child: SafeArea(
                child: Center(
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 8,
                    ),
                    decoration: BoxDecoration(
                      color: const Color(0xEB2B141A),
                      borderRadius: BorderRadius.circular(12),
                      border: Border.all(color: const Color(0xFF7D2E3A)),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        const Icon(
                          Icons.link_off_rounded,
                          size: 16,
                          color: Color(0xFFFF7B7B),
                        ),
                        const SizedBox(width: 8),
                        Text(
                          _phaseText(s, t),
                          style: const TextStyle(
                            color: Colors.white,
                            fontSize: 12,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        const SizedBox(width: 10),
                        FilledButton.tonal(
                          style: FilledButton.styleFrom(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 10,
                              vertical: 4,
                            ),
                            minimumSize: Size.zero,
                          ),
                          onPressed: _reconnect,
                          child: Text(
                            s.t('reconnect'),
                            style: const TextStyle(fontSize: 11),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),

          if (_editOverlay)
            Positioned(
              top: 14,
              left: 0,
              right: 0,
              child: SafeArea(
                child: Center(
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      OutlinedButton.icon(
                        style: OutlinedButton.styleFrom(
                          backgroundColor: const Color(0xD8111622),
                        ),
                        onPressed: () =>
                            setState(() => _overlayResetVersion++),
                        icon: const Icon(Icons.restart_alt_rounded, size: 17),
                        label: Text(s.t('reset_layout')),
                      ),
                      const SizedBox(width: 8),
                      FilledButton.icon(
                        onPressed: () => setState(() => _editOverlay = false),
                        icon: const Icon(Icons.check_rounded, size: 17),
                        label: Text(s.t('done')),
                      ),
                    ],
                  ),
                ),
              ),
            ),

          FloatingSessionDock(
            expanded: _dockExpanded,
            onExpandedChanged: (v) => setState(() => _dockExpanded = v),
            scene: _scene,
            touchMode: _touchMode,
            overlayPreset: _overlayPreset,
            editOverlay: _editOverlay,
            keyboardMode: _keyboardMode,
            showHud: _showHud,
            muted: _muted,
            orientationMode: _orientationMode,
            fillScreen: _fillScreen,
            privacyMode: _privacyMode,
            lockAfterEnd: _lockAfterEnd,
            blockRemoteInput: _blockRemoteInput,
            muteRemoteSpeakers: _muteRemoteSpeakers,
            viewOnly: _viewOnly,
            onSceneChanged: _changeScene,
            onTouchModeChanged: (m) => setState(() => _touchMode = m),
            onOverlayPresetChanged: (p) => setState(() {
              _overlayPreset = p;
              if (p == ControlOverlayPreset.off) _editOverlay = false;
            }),
            onToggleEditOverlay: () {
              if (_overlayPreset == ControlOverlayPreset.off) {
                setState(() {
                  _overlayPreset = ControlOverlayPreset.fps;
                  _editOverlay = true;
                });
              } else {
                setState(() => _editOverlay = !_editOverlay);
              }
            },
            onSelectKeyboardMode: (mode) {
              if (mode != null && _viewOnly) {
                _showTransientToast(
                  AppStringsScope.of(context).t('toast_view_only_on'),
                );
                return;
              }
              setState(() => _keyboardMode = mode);
            },
            onToggleHud: () => setState(() => _showHud = !_showHud),
            onToggleMute: _toggleMute,
            onToggleOrientation: _cycleOrientationMode,
            onResetAutoOrientation: _resetAutoOrientation,
            onToggleFillScreen: () {
              _zoomNotifier.value = 1.0;
              setState(() => _fillScreen = !_fillScreen);
            },
            onTogglePrivacyMode: _togglePrivacyMode,
            onToggleLockAfterEnd: _toggleLockAfterEnd,
            onToggleBlockRemoteInput: _toggleBlockRemoteInput,
            onToggleMuteRemoteSpeakers: _toggleMuteRemoteSpeakers,
            onToggleViewOnly: _toggleViewOnly,
            onLockScreenNow: () =>
                _sendSpecialControlKey(0xF101, 'toast_lock_sent'),
            onSendCtrlAltDel: () =>
                _sendSpecialControlKey(0xF100, 'toast_cad_sent'),
            onRestartRemote: _confirmRestartRemote,
            onDisconnect: () => Navigator.of(context).pop(),
          ),

          if (_showGestureTip &&
              _receivedVideo &&
              _keyboardMode == null &&
              !_dockExpanded &&
              !_showBackToast &&
              _statusToastText == null)
            Positioned(
              left: 16,
              right: 16,
              bottom: 24,
              child: SafeArea(
                top: false,
                child: Center(
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(14),
                    child: BackdropFilter(
                      filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
                      child: Container(
                        constraints: const BoxConstraints(maxWidth: 520),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 14,
                          vertical: 9,
                        ),
                        decoration: BoxDecoration(
                          color: const Color(0xE0111622),
                          borderRadius: BorderRadius.circular(14),
                          border: Border.all(
                            color: const Color(0xFF6E6BFF)
                                .withValues(alpha: 0.55),
                          ),
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const Icon(
                              Icons.touch_app_rounded,
                              size: 16,
                              color: Color(0xFF8582FF),
                            ),
                            const SizedBox(width: 8),
                            Flexible(
                              child: Text(
                                s.t('gesture_tip'),
                                style: const TextStyle(
                                  color: Color(0xFFF3F6FC),
                                  fontSize: 12,
                                  fontWeight: FontWeight.w500,
                                ),
                              ),
                            ),
                            const SizedBox(width: 10),
                            GestureDetector(
                              onTap: _dismissGestureTip,
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 10,
                                  vertical: 4,
                                ),
                                decoration: BoxDecoration(
                                  color: const Color(0xFF6E6BFF),
                                  borderRadius: BorderRadius.circular(999),
                                ),
                                child: Text(
                                  s.t('got_it'),
                                  style: const TextStyle(
                                    color: Colors.white,
                                    fontSize: 11,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),

          if (_showBackToast || _statusToastText != null)
            Positioned(
              left: 0,
              right: 0,
              bottom: 24,
              child: IgnorePointer(
                child: SafeArea(
                  top: false,
                  child: Center(
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(999),
                      child: BackdropFilter(
                        filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
                        child: Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 16,
                            vertical: 9,
                          ),
                          decoration: BoxDecoration(
                            color: const Color(0xDC111622),
                            borderRadius: BorderRadius.circular(999),
                            border: Border.all(
                              color: const Color(0xFF6E6BFF)
                                  .withValues(alpha: 0.55),
                            ),
                          ),
                          child: Text(
                            _showBackToast
                                ? s.t('back_again_disconnect')
                                : (_statusToastText ?? ''),
                            style: const TextStyle(
                              color: Color(0xFFF3F6FC),
                              fontSize: 12,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),

          if (_keyboardMode != null)
            Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: RemoteKeyboardDeck(
                mode: _keyboardMode!,
                remotePlatform: _remotePlatform,
                onModeChanged: (mode) => setState(() => _keyboardMode = mode),
                onKeyEvent: ({
                  required int keyCode,
                  required bool pressed,
                  int modifiers = 0,
                }) {
                  MobileCoreBridge.instance.sendKey(
                    _sessionHandle,
                    keyCode: keyCode,
                    pressed: pressed,
                    modifiers: modifiers,
                  );
                },
                onSendText: (text) =>
                    MobileCoreBridge.instance.sendText(_sessionHandle, text),
                onClose: () => setState(() => _keyboardMode = null),
              ),
            ),
        ],
      ),
      ),
    );
  }
}
