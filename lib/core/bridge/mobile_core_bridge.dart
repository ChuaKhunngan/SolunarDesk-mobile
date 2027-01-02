import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:ffi/ffi.dart';

import '../models/viewer_models.dart';

final class _NativeTelemetry extends ffi.Struct {
  @ffi.Uint8()
  external int phase;

  @ffi.Uint8()
  external int transport;

  @ffi.Uint8()
  external int scene;

  @ffi.Uint8()
  external int secured;

  @ffi.Float()
  external double rttMs;

  @ffi.Float()
  external double fps;

  @ffi.Float()
  external double bitrateMbps;

  @ffi.Float()
  external double packetLossPct;

  @ffi.Uint32()
  external int displayWidth;

  @ffi.Uint32()
  external int displayHeight;

  @ffi.Uint8()
  external int displayCount;

  @ffi.Int8()
  external int currentDisplay;
}

final class _NativeVideoFrame extends ffi.Struct {
  @ffi.Uint8()
  external int codec;

  @ffi.Uint8()
  external int keyframe;

  @ffi.Int16()
  external int display;

  @ffi.Int64()
  external int pts;

  external ffi.Pointer<ffi.Uint8> dataPtr;

  @ffi.Size()
  external int dataLen;
}

final class _NativeAudioFrame extends ffi.Struct {
  @ffi.Uint32()
  external int sampleRate;

  @ffi.Uint32()
  external int channels;

  external ffi.Pointer<ffi.Uint8> dataPtr;

  @ffi.Size()
  external int dataLen;
}

class EncodedVideoPacket {
  const EncodedVideoPacket({
    required this.mimeType,
    required this.keyframe,
    required this.display,
    required this.ptsUs,
    required this.bytes,
  });

  final String mimeType;
  final bool keyframe;
  final int display;
  final int ptsUs;
  final Uint8List bytes;
}

class EncodedAudioPacket {
  const EncodedAudioPacket({
    required this.sampleRate,
    required this.channels,
    required this.bytes,
  });

  final int sampleRate;
  final int channels;
  final Uint8List bytes;
}

typedef _OpenNative = ffi.Uint64 Function(
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  ffi.Uint8,
  ffi.Bool,
);
typedef _OpenDart = int Function(
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  int,
  bool,
);

typedef _OpenExNative = ffi.Uint64 Function(
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  ffi.Uint8,
  ffi.Bool,
  ffi.Uint8,
);
typedef _OpenExDart = int Function(
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  int,
  bool,
  int,
);

typedef _CloseNative = ffi.Bool Function(ffi.Uint64);
typedef _CloseDart = bool Function(int);

typedef _SetSceneNative = ffi.Bool Function(ffi.Uint64, ffi.Uint8);
typedef _SetSceneDart = bool Function(int, int);

typedef _SetMutedNative = ffi.Bool Function(ffi.Uint64, ffi.Bool);
typedef _SetMutedDart = bool Function(int, bool);

typedef _SwitchDisplayNative = ffi.Bool Function(ffi.Uint64, ffi.Int32);
typedef _SwitchDisplayDart = bool Function(int, int);

typedef _RefreshVideoNative = ffi.Bool Function(ffi.Uint64);
typedef _RefreshVideoDart = bool Function(int);

typedef _SendPointerNative = ffi.Bool Function(
  ffi.Uint64,
  ffi.Float,
  ffi.Float,
  ffi.Uint8,
  ffi.Int16,
);
typedef _SendPointerDart = bool Function(int, double, double, int, int);

typedef _SendKeyNative = ffi.Bool Function(
  ffi.Uint64,
  ffi.Uint32,
  ffi.Bool,
  ffi.Uint8,
);
typedef _SendKeyDart = bool Function(int, int, bool, int);

typedef _SendTextNative = ffi.Bool Function(ffi.Uint64, ffi.Pointer<Utf8>);
typedef _SendTextDart = bool Function(int, ffi.Pointer<Utf8>);

typedef _SendGamepadNative = ffi.Bool Function(
  ffi.Uint64,
  ffi.Uint8,
  ffi.Uint8,
  ffi.Uint16,
  ffi.Uint8,
  ffi.Uint8,
  ffi.Int16,
  ffi.Int16,
  ffi.Int16,
  ffi.Int16,
);
typedef _SendGamepadDart = bool Function(
  int,
  int,
  int,
  int,
  int,
  int,
  int,
  int,
  int,
  int,
);

typedef _PollVideoNative = ffi.Bool Function(
  ffi.Uint64,
  ffi.Pointer<_NativeVideoFrame>,
);
typedef _PollVideoDart = bool Function(int, ffi.Pointer<_NativeVideoFrame>);

typedef _FreeVideoNative = ffi.Void Function(
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
);
typedef _FreeVideoDart = void Function(ffi.Pointer<ffi.Uint8>, int);

typedef _PollAudioNative = ffi.Bool Function(
  ffi.Uint64,
  ffi.Pointer<_NativeAudioFrame>,
);
typedef _PollAudioDart = bool Function(int, ffi.Pointer<_NativeAudioFrame>);

typedef _FreeAudioNative = ffi.Void Function(
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
);
typedef _FreeAudioDart = void Function(ffi.Pointer<ffi.Uint8>, int);

typedef _ReadStringBufNative = ffi.Size Function(
  ffi.Uint64,
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
);
typedef _ReadStringBufDart = int Function(int, ffi.Pointer<ffi.Uint8>, int);

typedef _TelemetryNative = ffi.Bool Function(
  ffi.Uint64,
  ffi.Pointer<_NativeTelemetry>,
);
typedef _TelemetryDart = bool Function(int, ffi.Pointer<_NativeTelemetry>);

typedef _QueryOnlineNative = ffi.Size Function(
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
);
typedef _QueryOnlineDart = int Function(
  ffi.Pointer<Utf8>,
  ffi.Pointer<Utf8>,
  ffi.Pointer<ffi.Uint8>,
  int,
);

typedef _ResetPinnedHostKeyNative = ffi.Void Function(ffi.Pointer<Utf8>);
typedef _ResetPinnedHostKeyDart = void Function(ffi.Pointer<Utf8>);

Set<String> _queryOnlinePeersSync((String signalServer, String idsCsv) args) {
  if (!Platform.isAndroid) return const {};
  try {
    final lib = ffi.DynamicLibrary.open('libmobile_core.so');
    final queryFn = lib.lookupFunction<_QueryOnlineNative, _QueryOnlineDart>(
      'sm_query_online_peers',
    );
    final signalPtr = args.$1.toNativeUtf8();
    final idsPtr = args.$2.toNativeUtf8();
    const cap = 8192;
    final buf = calloc<ffi.Uint8>(cap);
    try {
      final len = queryFn(signalPtr, idsPtr, buf, cap);
      if (len == 0) return const {};
      final csv = utf8.decode(buf.asTypedList(len), allowMalformed: true);
      return csv
          .split(',')
          .map((e) => e.trim())
          .where((e) => e.isNotEmpty)
          .toSet();
    } finally {
      malloc.free(signalPtr);
      malloc.free(idsPtr);
      calloc.free(buf);
    }
  } catch (_) {
    return const {};
  }
}

class MobileCoreBridge {
  MobileCoreBridge._() {
    _tryLoadLibrary();
  }

  static final MobileCoreBridge instance = MobileCoreBridge._();

  bool _nativeReady = false;
  _OpenDart? _open;
  _OpenExDart? _openEx;
  _CloseDart? _close;
  _SetSceneDart? _setScene;
  _SetMutedDart? _setAudioMuted;
  _SetMutedDart? _setPrivacyMode;
  _SetMutedDart? _setLockAfterEnd;
  _SetMutedDart? _setBlockInput;
  _SetMutedDart? _setMuteRemoteSpeakers;
  _CloseDart? _restartRemote;
  _SwitchDisplayDart? _switchDisplay;
  _RefreshVideoDart? _refreshVideo;
  _SendPointerDart? _sendPointer;
  _SendKeyDart? _sendKey;
  _SendTextDart? _sendText;
  _SendTextDart? _sendClipboard;
  _SendGamepadDart? _sendGamepad;
  _PollVideoDart? _pollVideo;
  _FreeVideoDart? _freeVideo;
  _PollAudioDart? _pollAudio;
  _FreeAudioDart? _freeAudio;
  _ReadStringBufDart? _pollClipboard;
  _ReadStringBufDart? _pollNotice;
  _ReadStringBufDart? _peerMeta;
  _ReadStringBufDart? _lastError;
  _TelemetryDart? _telemetry;
  _ResetPinnedHostKeyDart? _resetPinnedHostKey;

  final Map<int, _MockState> _mockSessions = {};
  int _nextMockHandle = 1;

  bool get isNativeLoaded => _nativeReady;

  void _tryLoadLibrary() {
    try {
      final ffi.DynamicLibrary lib;
      if (Platform.isAndroid) {
        lib = ffi.DynamicLibrary.open('libmobile_core.so');
      } else {
        return;
      }
      _open = lib.lookupFunction<_OpenNative, _OpenDart>('sm_session_open');
      _openEx = lib.lookupFunction<_OpenExNative, _OpenExDart>(
        'sm_session_open_ex',
      );
      _close = lib.lookupFunction<_CloseNative, _CloseDart>('sm_session_close');
      _setScene = lib.lookupFunction<_SetSceneNative, _SetSceneDart>(
        'sm_session_set_scene',
      );
      _setAudioMuted = lib.lookupFunction<_SetMutedNative, _SetMutedDart>(
        'sm_session_set_audio_muted',
      );
      _setPrivacyMode = lib.lookupFunction<_SetMutedNative, _SetMutedDart>(
        'sm_session_set_privacy_mode',
      );
      _setLockAfterEnd = lib.lookupFunction<_SetMutedNative, _SetMutedDart>(
        'sm_session_set_lock_after_end',
      );
      _setBlockInput = lib.lookupFunction<_SetMutedNative, _SetMutedDart>(
        'sm_session_set_block_input',
      );
      _setMuteRemoteSpeakers =
          lib.lookupFunction<_SetMutedNative, _SetMutedDart>(
        'sm_session_set_mute_remote_speakers',
      );
      _restartRemote = lib.lookupFunction<_CloseNative, _CloseDart>(
        'sm_session_restart_remote',
      );
      _switchDisplay =
          lib.lookupFunction<_SwitchDisplayNative, _SwitchDisplayDart>(
        'sm_session_switch_display',
      );
      _refreshVideo =
          lib.lookupFunction<_RefreshVideoNative, _RefreshVideoDart>(
        'sm_session_refresh_video',
      );
      _sendPointer = lib.lookupFunction<_SendPointerNative, _SendPointerDart>(
        'sm_session_send_pointer',
      );
      _sendKey = lib.lookupFunction<_SendKeyNative, _SendKeyDart>(
        'sm_session_send_key',
      );
      _sendText = lib.lookupFunction<_SendTextNative, _SendTextDart>(
        'sm_session_send_text',
      );
      _sendClipboard = lib.lookupFunction<_SendTextNative, _SendTextDart>(
        'sm_session_send_clipboard',
      );
      _sendGamepad = lib.lookupFunction<_SendGamepadNative, _SendGamepadDart>(
        'sm_session_send_gamepad',
      );
      _pollVideo = lib.lookupFunction<_PollVideoNative, _PollVideoDart>(
        'sm_session_poll_video',
      );
      _freeVideo = lib.lookupFunction<_FreeVideoNative, _FreeVideoDart>(
        'sm_video_frame_free',
      );
      _pollAudio = lib.lookupFunction<_PollAudioNative, _PollAudioDart>(
        'sm_session_poll_audio',
      );
      _freeAudio = lib.lookupFunction<_FreeAudioNative, _FreeAudioDart>(
        'sm_audio_frame_free',
      );
      _pollClipboard =
          lib.lookupFunction<_ReadStringBufNative, _ReadStringBufDart>(
        'sm_session_poll_clipboard',
      );
      _pollNotice = lib.lookupFunction<_ReadStringBufNative, _ReadStringBufDart>(
        'sm_session_poll_notice',
      );
      _peerMeta = lib.lookupFunction<_ReadStringBufNative, _ReadStringBufDart>(
        'sm_session_peer_meta',
      );
      _lastError = lib.lookupFunction<_ReadStringBufNative, _ReadStringBufDart>(
        'sm_session_last_error',
      );
      _telemetry = lib.lookupFunction<_TelemetryNative, _TelemetryDart>(
        'sm_session_telemetry',
      );
      _resetPinnedHostKey = lib.lookupFunction<_ResetPinnedHostKeyNative,
          _ResetPinnedHostKeyDart>('sm_reset_pinned_host_key');
      _nativeReady = true;
    } catch (_) {
      _nativeReady = false;
    }
  }

  int openSession({
    required String target,
    required String password,
    required String signalServer,
    required ScenePolicy scene,
    required bool directIpOnly,
    int preferredCodec = 1,
  }) {
    if (_nativeReady && (_openEx != null || _open != null)) {
      final targetPtr = target.toNativeUtf8();
      final passwordPtr = password.toNativeUtf8();
      final signalPtr = signalServer.toNativeUtf8();
      try {
        if (_openEx != null) {
          return _openEx!(
            targetPtr,
            passwordPtr,
            signalPtr,
            scene.wireCode,
            directIpOnly,
            preferredCodec,
          );
        }
        return _open!(
          targetPtr,
          passwordPtr,
          signalPtr,
          scene.wireCode,
          directIpOnly,
        );
      } finally {
        malloc.free(targetPtr);
        malloc.free(passwordPtr);
        malloc.free(signalPtr);
      }
    }
    final handle = _nextMockHandle++;
    _mockSessions[handle] = _MockState(
      scene: scene,
      directIpOnly: directIpOnly,
    );
    return handle;
  }

  void closeSession(int handle) {
    if (_nativeReady && _close != null) {
      _close!(handle);
      return;
    }
    _mockSessions.remove(handle);
  }

  void setScene(int handle, ScenePolicy scene) {
    if (_nativeReady && _setScene != null) {
      _setScene!(handle, scene.wireCode);
      return;
    }
    _mockSessions[handle]?.scene = scene;
  }

  void setAudioMuted(int handle, bool muted) {
    if (_nativeReady && _setAudioMuted != null) {
      _setAudioMuted!(handle, muted);
    }
  }

  void setPrivacyMode(int handle, bool on) {
    if (_nativeReady && _setPrivacyMode != null) {
      _setPrivacyMode!(handle, on);
    }
  }

  void setLockAfterEnd(int handle, bool enabled) {
    if (_nativeReady && _setLockAfterEnd != null) {
      _setLockAfterEnd!(handle, enabled);
    }
  }

  void setBlockInput(int handle, bool enabled) {
    if (_nativeReady && _setBlockInput != null) {
      _setBlockInput!(handle, enabled);
    }
  }

  void setMuteRemoteSpeakers(int handle, bool muted) {
    if (_nativeReady && _setMuteRemoteSpeakers != null) {
      _setMuteRemoteSpeakers!(handle, muted);
    }
  }

  void restartRemoteDevice(int handle) {
    if (_nativeReady && _restartRemote != null) {
      _restartRemote!(handle);
    }
  }

  String? pollNotice(int handle) {
    if (!_nativeReady || _pollNotice == null) return null;
    const cap = 128;
    final buf = calloc<ffi.Uint8>(cap);
    try {
      final len = _pollNotice!(handle, buf, cap);
      if (len == 0) return null;
      return utf8.decode(buf.asTypedList(len), allowMalformed: true);
    } finally {
      calloc.free(buf);
    }
  }

  void sendClipboard(int handle, String text) {
    if (text.isEmpty || !_nativeReady || _sendClipboard == null) return;
    final ptr = text.toNativeUtf8();
    try {
      _sendClipboard!(handle, ptr);
    } finally {
      malloc.free(ptr);
    }
  }

  String? pollClipboard(int handle) {
    if (!_nativeReady || _pollClipboard == null) return null;
    const cap = 65536;
    final buf = calloc<ffi.Uint8>(cap);
    try {
      final len = _pollClipboard!(handle, buf, cap);
      if (len == 0) return null;
      return utf8.decode(buf.asTypedList(len), allowMalformed: true);
    } finally {
      calloc.free(buf);
    }
  }

  void switchDisplay(int handle, int displayIdx) {
    if (_nativeReady && _switchDisplay != null) {
      _switchDisplay!(handle, displayIdx);
    }
  }

  void refreshVideo(int handle) {
    if (_nativeReady && _refreshVideo != null) {
      _refreshVideo!(handle);
    }
  }

  void sendPointer(
    int handle, {
    required double normX,
    required double normY,
    int buttons = 0,
    int wheelY = 0,
  }) {
    if (_nativeReady && _sendPointer != null) {
      _sendPointer!(handle, normX, normY, buttons, wheelY);
    }
  }

  void sendKey(
    int handle, {
    required int keyCode,
    required bool pressed,
    int modifiers = 0,
  }) {
    if (_nativeReady && _sendKey != null) {
      _sendKey!(handle, keyCode, pressed, modifiers);
    }
  }

  void sendText(int handle, String text) {
    if (text.isEmpty || !_nativeReady || _sendText == null) return;
    final ptr = text.toNativeUtf8();
    try {
      _sendText!(handle, ptr);
    } finally {
      malloc.free(ptr);
    }
  }

  void sendGamepad(
    int handle, {
    int slot = 0,
    int flags = 1,
    int buttons = 0,
    int leftTrigger = 0,
    int rightTrigger = 0,
    int lx = 0,
    int ly = 0,
    int rx = 0,
    int ry = 0,
  }) {
    if (_nativeReady && _sendGamepad != null) {
      _sendGamepad!(
        handle,
        slot,
        flags,
        buttons,
        leftTrigger,
        rightTrigger,
        lx,
        ly,
        rx,
        ry,
      );
    }
  }

  EncodedVideoPacket? pollVideoFrame(int handle) {
    if (!_nativeReady || _pollVideo == null || _freeVideo == null) {
      return null;
    }
    final framePtr = calloc<_NativeVideoFrame>();
    try {
      if (!_pollVideo!(handle, framePtr)) return null;
      final raw = framePtr.ref;
      if (raw.dataPtr == ffi.nullptr || raw.dataLen == 0) {
        return null;
      }
      final bytes = Uint8List.fromList(raw.dataPtr.asTypedList(raw.dataLen));
      _freeVideo!(raw.dataPtr, raw.dataLen);
      final mimeType = switch (raw.codec) {
        1 => 'video/avc',
        2 => 'video/hevc',
        3 => 'video/av01',
        4 => 'video/x-vnd.on2.vp9',
        5 => 'video/x-vnd.on2.vp8',
        _ => 'video/hevc',
      };
      return EncodedVideoPacket(
        mimeType: mimeType,
        keyframe: raw.keyframe != 0,
        display: raw.display,
        ptsUs: raw.pts * 1000,
        bytes: bytes,
      );
    } finally {
      calloc.free(framePtr);
    }
  }

  EncodedAudioPacket? pollAudioFrame(int handle) {
    if (!_nativeReady || _pollAudio == null || _freeAudio == null) {
      return null;
    }
    final framePtr = calloc<_NativeAudioFrame>();
    try {
      if (!_pollAudio!(handle, framePtr)) return null;
      final raw = framePtr.ref;
      if (raw.dataPtr == ffi.nullptr || raw.dataLen == 0) {
        return null;
      }
      final bytes = Uint8List.fromList(raw.dataPtr.asTypedList(raw.dataLen));
      _freeAudio!(raw.dataPtr, raw.dataLen);
      return EncodedAudioPacket(
        sampleRate: raw.sampleRate,
        channels: raw.channels,
        bytes: bytes,
      );
    } finally {
      calloc.free(framePtr);
    }
  }

  (String hostname, String platform)? readPeerMeta(int handle) {
    if (!_nativeReady || _peerMeta == null) return null;
    const cap = 256;
    final buf = calloc<ffi.Uint8>(cap);
    try {
      final len = _peerMeta!(handle, buf, cap);
      if (len <= 0) return null;
      final raw = utf8.decode(buf.asTypedList(len), allowMalformed: true);
      final sep = raw.indexOf('|');
      if (sep < 0) return (raw, '');
      return (raw.substring(0, sep), raw.substring(sep + 1));
    } finally {
      calloc.free(buf);
    }
  }

  String _readLastError(int handle) {
    if (!_nativeReady || _lastError == null) return '';
    const cap = 512;
    final buf = calloc<ffi.Uint8>(cap);
    try {
      final len = _lastError!(handle, buf, cap);
      if (len <= 0) return '';
      return utf8.decode(buf.asTypedList(len), allowMalformed: true);
    } finally {
      calloc.free(buf);
    }
  }

  SessionTelemetry? pollTelemetry(int handle) {
    if (_nativeReady && _telemetry != null) {
      final ptr = calloc<_NativeTelemetry>();
      try {
        if (!_telemetry!(handle, ptr)) return null;
        final raw = ptr.ref;
        final transportLabel = switch (raw.transport) {
          1 => 'SLNP',
          2 => 'TCP',
          _ => 'RELAY',
        };
        return SessionTelemetry(
          phase: raw.phase,
          transportLabel: transportLabel,
          scene: ScenePolicy.fromWire(raw.scene),
          secured: raw.secured != 0,
          rttMs: raw.rttMs,
          fps: raw.fps,
          bitrateMbps: raw.bitrateMbps,
          packetLossPct: raw.packetLossPct,
          displayWidth: raw.displayWidth,
          displayHeight: raw.displayHeight,
          displayCount: raw.displayCount,
          currentDisplay: raw.currentDisplay,
          lastError: _readLastError(handle),
        );
      } finally {
        calloc.free(ptr);
      }
    }

    final mock = _mockSessions[handle];
    if (mock == null) return null;
    final (fps, mbps) = switch (mock.scene) {
      ScenePolicy.officeEco => (60.0, 4.2),
      ScenePolicy.balanced => (60.0, 14.5),
      ScenePolicy.editing444 => (60.0, 38.0),
      ScenePolicy.gamingLowLatency => (120.0, 46.0),
    };
    return SessionTelemetry(
      phase: 3,
      transportLabel: mock.directIpOnly ? 'DIRECT' : 'RELAY',
      scene: mock.scene,
      secured: !mock.directIpOnly,
      rttMs: mock.directIpOnly ? 6.4 : 24.5,
      fps: fps,
      bitrateMbps: mbps,
      packetLossPct: 0.0,
    );
  }

  Future<Set<String>> queryOnlinePeers(
    List<String> ids, {
    String signalServer = '',
  }) async {
    if (!_nativeReady || ids.isEmpty) return const {};
    final cleaned = ids
        .map((id) => id.replaceAll(RegExp(r'\s+'), '').trim())
        .where((id) => id.isNotEmpty)
        .toSet();
    if (cleaned.isEmpty) return const {};
    final csv = cleaned.join(',');
    return Isolate.run(() => _queryOnlinePeersSync((signalServer, csv)));
  }

  void resetPinnedHostKey(String peerId) {
    if (!_nativeReady || _resetPinnedHostKey == null) return;
    final cleaned = peerId.replaceAll(RegExp(r'\s+'), '').trim();
    if (cleaned.isEmpty) return;
    final ptr = cleaned.toNativeUtf8();
    try {
      _resetPinnedHostKey!(ptr);
    } finally {
      malloc.free(ptr);
    }
  }
}

class _MockState {
  _MockState({required this.scene, required this.directIpOnly});
  ScenePolicy scene;
  final bool directIpOnly;
}
