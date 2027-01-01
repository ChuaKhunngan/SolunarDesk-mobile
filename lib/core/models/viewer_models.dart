import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../l10n/app_strings.dart';

enum ScenePolicy {
  officeEco(1, 'scene_office', 'VFR · 60fps · 4M'),
  balanced(2, 'scene_balanced', 'CFR · 60fps · 25M'),
  editing444(3, 'scene_editing', 'VFR · 60fps · 40M'),
  gamingLowLatency(4, 'scene_gaming', 'CFR · 120fps · 50M');

  const ScenePolicy(this.wireCode, this.l10nKey, this.spec);

  final int wireCode;
  final String l10nKey;
  final String spec;

  static ScenePolicy fromWire(int code) {
    return ScenePolicy.values.firstWhere(
      (e) => e.wireCode == code,
      orElse: () => ScenePolicy.balanced,
    );
  }
}

enum TouchInputMode {
  trackpad('touch_trackpad'),
  directTouch('touch_direct'),
  fpsLook('touch_fps');

  const TouchInputMode(this.l10nKey);
  final String l10nKey;
}

enum ControlOverlayPreset {
  off('overlay_off'),
  office('overlay_office'),
  fps('overlay_fps'),
  actionRpg('overlay_rpg');

  const ControlOverlayPreset(this.l10nKey);
  final String l10nKey;
}

enum SessionOrientationMode {
  auto('orient_auto', 'toast_orient_auto'),
  landscape('orient_landscape', 'toast_orient_landscape'),
  portrait('orient_portrait', 'toast_orient_portrait');

  const SessionOrientationMode(this.l10nKey, this.toastKey);

  final String l10nKey;
  final String toastKey;

  /// Advances orientation mode in a 3-step cycle:
  /// auto -> opposite locked -> other locked -> auto.
  static (SessionOrientationMode nextMode, Orientation? nextOrigin) cycleNext({
    required SessionOrientationMode currentMode,
    required Orientation currentOrientation,
    required Orientation? cycleOrigin,
  }) {
    switch (currentMode) {
      case SessionOrientationMode.auto:
        final next = currentOrientation == Orientation.landscape
            ? SessionOrientationMode.portrait
            : SessionOrientationMode.landscape;
        return (next, currentOrientation);
      case SessionOrientationMode.landscape:
        if (cycleOrigin == null || cycleOrigin == Orientation.landscape) {
          return (SessionOrientationMode.auto, null);
        }
        return (SessionOrientationMode.portrait, cycleOrigin);
      case SessionOrientationMode.portrait:
        if (cycleOrigin == null || cycleOrigin == Orientation.portrait) {
          return (SessionOrientationMode.auto, null);
        }
        return (SessionOrientationMode.landscape, cycleOrigin);
    }
  }
}

class HostEndpoint {
  const HostEndpoint({
    required this.id,
    required this.alias,
    required this.platform,
    this.isFavorite = false,
    this.directIpOnly = false,
  });

  final String id;
  final String alias;
  final String platform;
  final bool isFavorite;
  final bool directIpOnly;

  String get displayId {
    final compact = id.replaceAll(RegExp(r'\s+'), '');
    if (RegExp(r'^\d{9}$').hasMatch(compact)) {
      return '${compact.substring(0, 3)} ${compact.substring(3, 6)} ${compact.substring(6, 9)}';
    }
    return id;
  }

  HostEndpoint copyWith({
    String? alias,
    String? platform,
    bool? isFavorite,
    bool? directIpOnly,
  }) {
    return HostEndpoint(
      id: id,
      alias: alias ?? this.alias,
      platform: platform ?? this.platform,
      isFavorite: isFavorite ?? this.isFavorite,
      directIpOnly: directIpOnly ?? this.directIpOnly,
    );
  }

  Map<String, dynamic> toJson() => {
        'id': id,
        'alias': alias,
        'platform': platform,
        'isFavorite': isFavorite,
        'directIpOnly': directIpOnly,
      };

  static HostEndpoint? fromJson(Map<String, dynamic> map) {
    final id = (map['id'] as String?)?.trim() ?? '';
    if (id.isEmpty) return null;
    return HostEndpoint(
      id: id,
      alias: (map['alias'] as String?)?.trim().isNotEmpty == true
          ? (map['alias'] as String).trim()
          : id,
      platform: (map['platform'] as String?)?.trim().isNotEmpty == true
          ? (map['platform'] as String).trim()
          : 'SolunarDesk',
      isFavorite: map['isFavorite'] == true,
      directIpOnly: map['directIpOnly'] == true,
    );
  }
}

class SessionTelemetry {
  const SessionTelemetry({
    required this.phase,
    required this.transportLabel,
    required this.scene,
    required this.secured,
    required this.rttMs,
    required this.fps,
    required this.bitrateMbps,
    required this.packetLossPct,
    this.displayWidth = 0,
    this.displayHeight = 0,
    this.displayCount = 0,
    this.currentDisplay = 0,
    this.lastError = '',
  });

  /// 0=Idle, 1=Signaling, 2=Negotiating, 3=Connected, 4=Reconnecting, 5=Disconnected
  final int phase;
  final String transportLabel;
  final ScenePolicy scene;
  final bool secured;
  final double rttMs;
  final double fps;
  final double bitrateMbps;
  final double packetLossPct;
  final int displayWidth;
  final int displayHeight;
  final int displayCount;
  final int currentDisplay;
  final String lastError;
}

class ViewerSettings {
  const ViewerSettings({
    this.themeMode = ThemeMode.dark,
    this.language = AppLanguage.zhCn,
    this.defaultScene = ScenePolicy.balanced,
    this.touchMode = TouchInputMode.directTouch,
    this.signalServer = '',
    this.preferHardwareDecode = true,
    this.keepScreenOn = true,
    this.muteAudioByDefault = false,
    this.showHudByDefault = true,
    this.overlayOpacity = 0.72,
    this.autoPrivacyMode = false,
    this.lockAfterSessionEnd = false,
    this.muteRemoteSpeakers = false,
  });

  final ThemeMode themeMode;
  final AppLanguage language;
  final ScenePolicy defaultScene;
  final TouchInputMode touchMode;
  final String signalServer;
  final bool preferHardwareDecode;
  final bool keepScreenOn;
  final bool muteAudioByDefault;
  final bool showHudByDefault;
  final double overlayOpacity;
  final bool autoPrivacyMode;
  final bool lockAfterSessionEnd;
  final bool muteRemoteSpeakers;

  ViewerSettings copyWith({
    ThemeMode? themeMode,
    AppLanguage? language,
    ScenePolicy? defaultScene,
    TouchInputMode? touchMode,
    String? signalServer,
    bool? preferHardwareDecode,
    bool? keepScreenOn,
    bool? muteAudioByDefault,
    bool? showHudByDefault,
    double? overlayOpacity,
    bool? autoPrivacyMode,
    bool? lockAfterSessionEnd,
    bool? muteRemoteSpeakers,
  }) {
    return ViewerSettings(
      themeMode: themeMode ?? this.themeMode,
      language: language ?? this.language,
      defaultScene: defaultScene ?? this.defaultScene,
      touchMode: touchMode ?? this.touchMode,
      signalServer: signalServer ?? this.signalServer,
      preferHardwareDecode: preferHardwareDecode ?? this.preferHardwareDecode,
      keepScreenOn: keepScreenOn ?? this.keepScreenOn,
      muteAudioByDefault: muteAudioByDefault ?? this.muteAudioByDefault,
      showHudByDefault: showHudByDefault ?? this.showHudByDefault,
      overlayOpacity: overlayOpacity ?? this.overlayOpacity,
      autoPrivacyMode: autoPrivacyMode ?? this.autoPrivacyMode,
      lockAfterSessionEnd: lockAfterSessionEnd ?? this.lockAfterSessionEnd,
      muteRemoteSpeakers: muteRemoteSpeakers ?? this.muteRemoteSpeakers,
    );
  }
}

class ViewerSettingsNotifier extends StateNotifier<ViewerSettings> {
  ViewerSettingsNotifier() : super(const ViewerSettings()) {
    _hydrate();
  }

  static const _kSettingsKey = 'solunardesk.viewer_settings.v1';
  static const _kLegacySignalUrl = 'wss://solunardesk.chuakhunngan.uk';
  static const _kCurrentSignalUrl = 'wss://solunardesk.chuakhunngan.uk/v2';

  static String _migrateSignalServer(String raw) {
    final trimmed = raw.trim();
    final lower = trimmed.toLowerCase();
    if (lower == _kLegacySignalUrl || lower == '$_kLegacySignalUrl/') {
      return _kCurrentSignalUrl;
    }
    return trimmed;
  }

  Future<void> _hydrate() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      final raw = prefs.getString(_kSettingsKey);
      if (raw == null || raw.isEmpty) return;
      final map = jsonDecode(raw) as Map<String, dynamic>;
      final savedSignal = (map['signalServer'] as String?) ?? '';
      final migratedSignal = _migrateSignalServer(savedSignal);
      state = ViewerSettings(
        themeMode: ThemeMode.values[(map['themeMode'] as int? ?? 2)
            .clamp(0, ThemeMode.values.length - 1)],
        language: AppLanguage.values[(map['language'] as int? ?? 1)
            .clamp(0, AppLanguage.values.length - 1)],
        defaultScene: ScenePolicy.fromWire(map['defaultScene'] as int? ?? 2),
        touchMode: TouchInputMode.values[
            (map['touchMode'] as int? ?? TouchInputMode.directTouch.index)
            .clamp(0, TouchInputMode.values.length - 1)],
        signalServer: migratedSignal,
        preferHardwareDecode: map['preferHardwareDecode'] as bool? ?? true,
        keepScreenOn: map['keepScreenOn'] as bool? ?? true,
        muteAudioByDefault: map['muteAudioByDefault'] as bool? ?? false,
        showHudByDefault: map['showHudByDefault'] as bool? ?? true,
        overlayOpacity:
            ((map['overlayOpacity'] as num?)?.toDouble() ?? 0.72).clamp(0.25, 1.0),
        autoPrivacyMode: map['autoPrivacyMode'] as bool? ?? false,
        lockAfterSessionEnd: map['lockAfterSessionEnd'] as bool? ?? false,
        muteRemoteSpeakers: map['muteRemoteSpeakers'] as bool? ?? false,
      );
      if (migratedSignal != savedSignal) {
        _persist();
      }
    } catch (_) {
      // Safe fallback in headless tests.
    }
  }

  Future<void> _persist() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setString(
        _kSettingsKey,
        jsonEncode({
          'themeMode': state.themeMode.index,
          'language': state.language.index,
          'defaultScene': state.defaultScene.wireCode,
          'touchMode': state.touchMode.index,
          'signalServer': state.signalServer,
          'preferHardwareDecode': state.preferHardwareDecode,
          'keepScreenOn': state.keepScreenOn,
          'muteAudioByDefault': state.muteAudioByDefault,
          'showHudByDefault': state.showHudByDefault,
          'overlayOpacity': state.overlayOpacity,
          'autoPrivacyMode': state.autoPrivacyMode,
          'lockAfterSessionEnd': state.lockAfterSessionEnd,
          'muteRemoteSpeakers': state.muteRemoteSpeakers,
        }),
      );
    } catch (_) {}
  }

  void setThemeMode(ThemeMode mode) {
    state = state.copyWith(themeMode: mode);
    _persist();
  }

  void setLanguage(AppLanguage lang) {
    state = state.copyWith(language: lang);
    _persist();
  }

  void setDefaultScene(ScenePolicy policy) {
    state = state.copyWith(defaultScene: policy);
    _persist();
  }

  void setTouchMode(TouchInputMode mode) {
    state = state.copyWith(touchMode: mode);
    _persist();
  }

  void setSignalServer(String server) {
    state = state.copyWith(signalServer: _migrateSignalServer(server));
    _persist();
  }

  void setPreferHardwareDecode(bool enabled) {
    state = state.copyWith(preferHardwareDecode: enabled);
    _persist();
  }

  void setKeepScreenOn(bool enabled) {
    state = state.copyWith(keepScreenOn: enabled);
    _persist();
  }

  void setMuteAudioByDefault(bool enabled) {
    state = state.copyWith(muteAudioByDefault: enabled);
    _persist();
  }

  void setShowHudByDefault(bool enabled) {
    state = state.copyWith(showHudByDefault: enabled);
    _persist();
  }

  void setOverlayOpacity(double opacity) {
    state = state.copyWith(overlayOpacity: opacity.clamp(0.25, 1.0));
    _persist();
  }

  void setAutoPrivacyMode(bool enabled) {
    state = state.copyWith(autoPrivacyMode: enabled);
    _persist();
  }

  void setLockAfterSessionEnd(bool enabled) {
    state = state.copyWith(lockAfterSessionEnd: enabled);
    _persist();
  }

  void setMuteRemoteSpeakers(bool enabled) {
    state = state.copyWith(muteRemoteSpeakers: enabled);
    _persist();
  }
}

class HostListNotifier extends StateNotifier<List<HostEndpoint>> {
  HostListNotifier() : super(const []) {
    _hydrate();
  }

  static const _kHostsKey = 'solunardesk.recent_hosts.v1';

  static String _normalizeId(String raw) {
    final trimmed = raw.trim();
    final digits = trimmed.replaceAll(RegExp(r'\s+'), '');
    if (RegExp(r'^\d{6,12}$').hasMatch(digits)) return digits;
    return trimmed;
  }

  Future<void> _hydrate() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      final raw = prefs.getString(_kHostsKey);
      if (raw == null || raw.isEmpty) return;
      final list = jsonDecode(raw) as List<dynamic>;
      final parsed = <HostEndpoint>[];
      for (final item in list) {
        if (item is Map<String, dynamic>) {
          final host = HostEndpoint.fromJson(item);
          if (host != null) parsed.add(host);
        }
      }
      if (parsed.isNotEmpty) {
        state = parsed;
      }
    } catch (_) {
      // Safe fallback in headless tests.
    }
  }

  Future<void> _persist() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setString(
        _kHostsKey,
        jsonEncode([for (final h in state) h.toJson()]),
      );
    } catch (_) {}
  }

  void recordConnection(String target, {bool directIpOnly = false}) {
    final id = _normalizeId(target);
    if (id.isEmpty) return;
    final idx = state.indexWhere((e) => e.id == id);
    if (idx >= 0) {
      final existing = state[idx].copyWith(directIpOnly: directIpOnly);
      state = [existing, ...state.where((e) => e.id != id)];
      _persist();
      return;
    }
    final newHost = HostEndpoint(
      id: id,
      alias: id,
      platform: 'SolunarDesk',
      directIpOnly: directIpOnly,
    );
    state = [newHost, ...state].take(20).toList();
    _persist();
  }

  void updatePeerMeta(String target, {String? hostname, String? platform}) {
    final id = _normalizeId(target);
    if (id.isEmpty) return;
    final cleanHost = hostname?.trim() ?? '';
    final cleanPlat = platform?.trim() ?? '';
    if (cleanHost.isEmpty && cleanPlat.isEmpty) return;

    var changed = false;
    state = [
      for (final item in state)
        if (item.id == id)
          () {
            changed = true;
            return item.copyWith(
              alias: cleanHost.isNotEmpty ? cleanHost : item.alias,
              platform: cleanPlat.isNotEmpty ? cleanPlat : item.platform,
            );
          }()
        else
          item,
    ];
    if (changed) _persist();
  }

  void toggleFavorite(String id) {
    state = [
      for (final item in state)
        if (item.id == id)
          item.copyWith(isFavorite: !item.isFavorite)
        else
          item,
    ];
    _persist();
  }

  void renameHost(String id, String alias) {
    final clean = alias.trim();
    if (clean.isEmpty) return;
    state = [
      for (final item in state)
        if (item.id == id) item.copyWith(alias: clean) else item,
    ];
    _persist();
  }

  void removeHost(String id) {
    state = state.where((item) => item.id != id).toList();
    _persist();
  }
}

final viewerSettingsProvider =
    StateNotifierProvider<ViewerSettingsNotifier, ViewerSettings>(
  (ref) => ViewerSettingsNotifier(),
);

final hostListProvider =
    StateNotifierProvider<HostListNotifier, List<HostEndpoint>>(
  (ref) => HostListNotifier(),
);
