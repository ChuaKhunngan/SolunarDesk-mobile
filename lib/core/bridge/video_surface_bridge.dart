import 'package:flutter/services.dart';

class SurfaceCreateResult {
  const SurfaceCreateResult({
    required this.textureId,
    required this.isHardware,
    required this.codecName,
  });

  final int textureId;
  final bool isHardware;
  final String codecName;
}

/// Dart bridge to Android's zero-copy hardware-first MediaCodec -> SurfaceTexture renderer.
class VideoSurfaceBridge {
  VideoSurfaceBridge._();

  static const MethodChannel _channel =
      MethodChannel('com.solunardesk.mobile/video_surface');

  static Future<SurfaceCreateResult?> createSurface({
    String mimeType = 'video/hevc',
    int width = 1920,
    int height = 1080,
    bool preferHardware = true,
  }) async {
    try {
      final result = await _channel.invokeMethod<dynamic>('createSurface', {
        'mimeType': mimeType,
        'width': width,
        'height': height,
        'preferHardware': preferHardware,
      });
      if (result is Map) {
        final tid = (result['textureId'] as num?)?.toInt();
        if (tid == null) return null;
        return SurfaceCreateResult(
          textureId: tid,
          isHardware: result['isHardware'] == true,
          codecName: (result['codecName'] as String?) ?? '',
        );
      }
      if (result is num) {
        return SurfaceCreateResult(
          textureId: result.toInt(),
          isHardware: false,
          codecName: '',
        );
      }
      return null;
    } catch (_) {
      return null;
    }
  }

  static Future<void> submitFrame({
    required int textureId,
    required Uint8List data,
    required int ptsUs,
    required bool isKey,
  }) async {
    try {
      await _channel.invokeMethod<bool>('submitFrame', {
        'textureId': textureId,
        'data': data,
        'ptsUs': ptsUs,
        'isKey': isKey,
      });
    } catch (_) {}
  }

  static Future<void> resizeSurface({
    required int textureId,
    required int width,
    required int height,
  }) async {
    try {
      await _channel.invokeMethod<bool>('resizeSurface', {
        'textureId': textureId,
        'width': width,
        'height': height,
      });
    } catch (_) {}
  }

  static Future<void> releaseSurface(int textureId) async {
    try {
      await _channel.invokeMethod<bool>('releaseSurface', {
        'textureId': textureId,
      });
    } catch (_) {}
  }

  /// Queries Android hardware decoder capabilities: 1=H.264, 2=H.265 (HEVC).
  static Future<int> queryPreferredCodec({bool preferHardware = true}) async {
    try {
      final result = await _channel.invokeMethod<num>('queryPreferredCodec', {
        'preferHardware': preferHardware,
      });
      return result?.toInt() ?? 1;
    } catch (_) {
      return 1;
    }
  }

  /// Toggles Android FLAG_KEEP_SCREEN_ON while a remote desktop session is active.
  static Future<void> setKeepScreenOn(bool enable) async {
    try {
      await _channel.invokeMethod<bool>('setKeepScreenOn', {
        'enable': enable,
      });
    } catch (_) {}
  }
}
