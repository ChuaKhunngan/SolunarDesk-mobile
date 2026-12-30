import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Hardware-backed Android Keystore (AES-256-GCM) credential store for saved peer passwords.
class SecurePasswordStore {
  SecurePasswordStore._();

  static const MethodChannel _channel =
      MethodChannel('com.solunardesk.mobile/secure_store');

  static String normalizePeerId(String raw) =>
      raw.trim().replaceAll(RegExp(r'\s+'), '');

  static Future<bool> savePassword(String peerId, String password) async {
    final key = normalizePeerId(peerId);
    if (key.isEmpty || password.isEmpty) return false;
    try {
      final ok = await _channel.invokeMethod<bool>('savePassword', {
        'peerId': key,
        'password': password,
      });
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  static Future<String?> getPassword(String peerId) async {
    final key = normalizePeerId(peerId);
    if (key.isEmpty) return null;
    try {
      final pwd = await _channel.invokeMethod<String>('getPassword', {
        'peerId': key,
      });
      return (pwd != null && pwd.isNotEmpty) ? pwd : null;
    } catch (_) {
      return null;
    }
  }

  static Future<bool> deletePassword(String peerId) async {
    final key = normalizePeerId(peerId);
    if (key.isEmpty) return false;
    try {
      final ok = await _channel.invokeMethod<bool>('deletePassword', {
        'peerId': key,
      });
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  static Future<Set<String>> listSavedPeerIds() async {
    try {
      final list = await _channel.invokeMethod<List<dynamic>>('listSavedPeerIds');
      if (list == null) return const {};
      return list.whereType<String>().map(normalizePeerId).toSet();
    } catch (_) {
      return const {};
    }
  }

  static Future<int> clearAllPasswords() async {
    try {
      final count = await _channel.invokeMethod<num>('clearAllPasswords');
      return count?.toInt() ?? 0;
    } catch (_) {
      return 0;
    }
  }
}

/// Reactive set of normalized peer IDs that currently have an encrypted password saved.
class SavedPasswordIdsNotifier extends StateNotifier<Set<String>> {
  SavedPasswordIdsNotifier() : super(const {}) {
    refresh();
  }

  Future<void> refresh() async {
    final ids = await SecurePasswordStore.listSavedPeerIds();
    if (mounted) state = ids;
  }

  Future<bool> save(String peerId, String password) async {
    final key = SecurePasswordStore.normalizePeerId(peerId);
    final ok = await SecurePasswordStore.savePassword(key, password);
    if (ok && mounted) {
      state = {...state, key};
    }
    return ok;
  }

  Future<String?> read(String peerId) {
    return SecurePasswordStore.getPassword(peerId);
  }

  Future<void> delete(String peerId) async {
    final key = SecurePasswordStore.normalizePeerId(peerId);
    await SecurePasswordStore.deletePassword(key);
    if (mounted && state.contains(key)) {
      state = {...state}..remove(key);
    }
  }

  Future<int> clearAll() async {
    final count = await SecurePasswordStore.clearAllPasswords();
    if (mounted) state = const {};
    return count;
  }
}

final savedPasswordIdsProvider =
    StateNotifierProvider<SavedPasswordIdsNotifier, Set<String>>(
  (ref) => SavedPasswordIdsNotifier(),
);
