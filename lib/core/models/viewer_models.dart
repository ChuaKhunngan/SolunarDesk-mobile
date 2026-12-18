import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../l10n/app_strings.dart';

enum ScenePolicy {
  officeEco(1, 'scene_office', 'VFR · 60Hz · 15M'),
  balanced(2, 'scene_balanced', 'VFR · 60Hz · 30M'),
  editing444(3, 'scene_editing', 'VFR · 60Hz · 60M'),
  gamingLowLatency(4, 'scene_gaming', 'CFR · 120Hz · 60M');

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

  HostEndpoint copyWith({
    String? alias,
    bool? isFavorite,
    bool? directIpOnly,
  }) {
    return HostEndpoint(
      id: id,
      alias: alias ?? this.alias,
      platform: platform,
      isFavorite: isFavorite ?? this.isFavorite,
      directIpOnly: directIpOnly ?? this.directIpOnly,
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
    this.touchMode = TouchInputMode.trackpad,
    this.signalServer = '',
    this.preferPort443Probe = true,
    this.showHudByDefault = true,
    this.overlayOpacity = 0.72,
  });

  final ThemeMode themeMode;
  final AppLanguage language;
  final ScenePolicy defaultScene;
  final TouchInputMode touchMode;
  final String signalServer;
  final bool preferPort443Probe;
  final bool showHudByDefault;
  final double overlayOpacity;

  ViewerSettings copyWith({
    ThemeMode? themeMode,
    AppLanguage? language,
    ScenePolicy? defaultScene,
    TouchInputMode? touchMode,
    String? signalServer,
    bool? preferPort443Probe,
    bool? showHudByDefault,
    double? overlayOpacity,
  }) {
    return ViewerSettings(
      themeMode: themeMode ?? this.themeMode,
      language: language ?? this.language,
      defaultScene: defaultScene ?? this.defaultScene,
      touchMode: touchMode ?? this.touchMode,
      signalServer: signalServer ?? this.signalServer,
      preferPort443Probe: preferPort443Probe ?? this.preferPort443Probe,
      showHudByDefault: showHudByDefault ?? this.showHudByDefault,
      overlayOpacity: overlayOpacity ?? this.overlayOpacity,
    );
  }
}

class ViewerSettingsNotifier extends StateNotifier<ViewerSettings> {
  ViewerSettingsNotifier() : super(const ViewerSettings());

  void setThemeMode(ThemeMode mode) => state = state.copyWith(themeMode: mode);
  void setLanguage(AppLanguage lang) => state = state.copyWith(language: lang);
  void setDefaultScene(ScenePolicy policy) =>
      state = state.copyWith(defaultScene: policy);
  void setTouchMode(TouchInputMode mode) =>
      state = state.copyWith(touchMode: mode);
  void setSignalServer(String server) =>
      state = state.copyWith(signalServer: server.trim());
  void setPreferPort443Probe(bool enabled) =>
      state = state.copyWith(preferPort443Probe: enabled);
  void setShowHudByDefault(bool enabled) =>
      state = state.copyWith(showHudByDefault: enabled);
  void setOverlayOpacity(double opacity) =>
      state = state.copyWith(overlayOpacity: opacity.clamp(0.25, 1.0));
}

class HostListNotifier extends StateNotifier<List<HostEndpoint>> {
  HostListNotifier()
      : super(const [
          HostEndpoint(
            id: '192.168.1.100',
            alias: 'Studio PC',
            platform: 'Windows x64',
            isFavorite: true,
            directIpOnly: true,
          ),
          HostEndpoint(
            id: '882 419 305',
            alias: 'MacBook Pro',
            platform: 'macOS arm64',
            isFavorite: false,
            directIpOnly: false,
          ),
        ]);

  void recordConnection(String target, {bool directIpOnly = false}) {
    final cleaned = target.trim();
    if (cleaned.isEmpty) return;
    final idx = state.indexWhere((e) => e.id == cleaned);
    if (idx >= 0) {
      final existing = state[idx];
      state = [existing, ...state.where((e) => e.id != cleaned)];
      return;
    }
    state = [
      HostEndpoint(
        id: cleaned,
        alias: cleaned,
        platform: 'SolunarDesk',
        directIpOnly: directIpOnly,
      ),
      ...state,
    ];
  }

  void toggleFavorite(String id) {
    state = [
      for (final item in state)
        if (item.id == id)
          item.copyWith(isFavorite: !item.isFavorite)
        else
          item,
    ];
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
