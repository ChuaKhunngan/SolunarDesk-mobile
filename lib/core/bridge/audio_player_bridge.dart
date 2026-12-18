import 'package:flutter/services.dart';

class AudioPlayerBridge {
  static const MethodChannel _channel =
      MethodChannel('com.solunardesk.mobile/audio_player');

  static Future<bool> submitPacket({
    required Uint8List data,
    int sampleRate = 48000,
    int channels = 2,
  }) async {
    try {
      final ok = await _channel.invokeMethod<bool>('submitPacket', {
        'data': data,
        'sampleRate': sampleRate,
        'channels': channels,
      });
      return ok ?? false;
    } on MissingPluginException {
      return false;
    } on PlatformException {
      return false;
    }
  }

  static Future<void> setMuted(bool muted) async {
    try {
      await _channel.invokeMethod<bool>('setMuted', {'muted': muted});
    } on MissingPluginException {
      // Ignore in unit tests or non-Android hosts.
    } on PlatformException {
      // Ignore audio errors cleanly.
    }
  }

  static Future<void> release() async {
    try {
      await _channel.invokeMethod<bool>('release');
    } on MissingPluginException {
      // Ignore in unit tests or non-Android hosts.
    } on PlatformException {
      // Ignore audio errors cleanly.
    }
  }
}
