import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io';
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

typedef _CloseNative = ffi.Bool Function(ffi.Uint64);
typedef _CloseDart = bool Function(int);

typedef _SetSceneNative = ffi.Bool Function(ffi.Uint64, ffi.Uint8);
typedef _SetSceneDart = bool Function(int, int);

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

typedef _LastErrorNative = ffi.Size Function(
  ffi.Uint64,
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
);
typedef _LastErrorDart = int Function(int, ffi.Pointer<ffi.Uint8>, int);

typedef _TelemetryNative = ffi.Bool Function(
  ffi.Uint64,
  ffi.Pointer<_NativeTelemetry>,
);
typedef _TelemetryDart = bool Function(int, ffi.Pointer<_NativeTelemetry>);

class MobileCoreBridge {
  MobileCoreBridge._() {
    _tryLoadLibrary();
  }

  static final MobileCoreBridge instance = MobileCoreBridge._();

  bool _nativeReady = false;
  _OpenDart? _open;
  _CloseDart? _close;
  _SetSceneDart? _setScene;
  _SwitchDisplayDart? _switchDisplay;
  _RefreshVideoDart? _refreshVideo;
  _SendPointerDart? _sendPointer;
  _SendKeyDart? _sendKey;
  _SendGamepadDart? _sendGamepad;
  _PollVideoDart? _pollVideo;
  _FreeVideoDart? _freeVideo;
  _LastErrorDart? _lastError;
  _TelemetryDart? _telemetry;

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
      _close = lib.lookupFunction<_CloseNative, _CloseDart>('sm_session_close');
      _setScene = lib.lookupFunction<_SetSceneNative, _SetSceneDart>(
        'sm_session_set_scene',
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
      _sendGamepad = lib.lookupFunction<_SendGamepadNative, _SendGamepadDart>(
        'sm_session_send_gamepad',
      );
      _pollVideo = lib.lookupFunction<_PollVideoNative, _PollVideoDart>(
        'sm_session_poll_video',
      );
      _freeVideo = lib.lookupFunction<_FreeVideoNative, _FreeVideoDart>(
        'sm_video_frame_free',
      );
      _lastError = lib.lookupFunction<_LastErrorNative, _LastErrorDart>(
        'sm_session_last_error',
      );
      _telemetry = lib.lookupFunction<_TelemetryNative, _TelemetryDart>(
        'sm_session_telemetry',
      );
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
  }) {
    if (_nativeReady && _open != null) {
      final targetPtr = target.toNativeUtf8();
      final passwordPtr = password.toNativeUtf8();
      final signalPtr = signalServer.toNativeUtf8();
      try {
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
          2 => 'DIRECT',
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
}

class _MockState {
  _MockState({required this.scene, required this.directIpOnly});
  ScenePolicy scene;
  final bool directIpOnly;
}
