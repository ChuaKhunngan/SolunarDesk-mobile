package com.solunardesk.solunardesk_mobile

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import java.nio.ByteBuffer
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Hardware-backed Android Keystore (AES-256-GCM) credential vault for saved peer passwords.
 * Zero external plugin dependencies; stores only Base64(ivLen || iv || ciphertext+tag) in
 * private SharedPreferences.
 */
class SecureCredentialStore(context: Context) {
    companion object {
        private const val TAG = "SolunarVault"
        private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
        private const val KEY_ALIAS = "solunardesk_peer_pwd_v1"
        private const val PREFS_NAME = "solunardesk_secure_vault"
        private const val CIPHER_TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_TAG_BITS = 128
    }

    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    private fun normalizeKey(peerId: String): String =
        peerId.trim().replace(" ", "")

    private fun getOrCreateKey(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
        val existing = ks.getKey(KEY_ALIAS, null) as? SecretKey
        if (existing != null) return existing

        val keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        keyGen.init(spec)
        return keyGen.generateKey()
    }

    fun savePassword(peerId: String, password: String): Boolean {
        val key = normalizeKey(peerId)
        if (key.isEmpty() || password.isEmpty()) return false
        return try {
            val cipher = Cipher.getInstance(CIPHER_TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
            val iv = cipher.iv
            val ciphertext = cipher.doFinal(password.toByteArray(Charsets.UTF_8))
            val packed = ByteBuffer.allocate(4 + iv.size + ciphertext.size)
                .putInt(iv.size)
                .put(iv)
                .put(ciphertext)
                .array()
            val encoded = Base64.encodeToString(packed, Base64.NO_WRAP)
            prefs.edit().putString(key, encoded).apply()
            true
        } catch (e: Throwable) {
            Log.e(TAG, "Failed to save encrypted password for $key: ${e.message}")
            false
        }
    }

    fun getPassword(peerId: String): String? {
        val key = normalizeKey(peerId)
        if (key.isEmpty()) return null
        val encoded = prefs.getString(key, null) ?: return null
        return try {
            val packed = Base64.decode(encoded, Base64.NO_WRAP)
            val buf = ByteBuffer.wrap(packed)
            val ivLen = buf.int
            if (ivLen <= 0 || ivLen > 32 || buf.remaining() <= ivLen) {
                prefs.edit().remove(key).apply()
                return null
            }
            val iv = ByteArray(ivLen)
            buf.get(iv)
            val ciphertext = ByteArray(buf.remaining())
            buf.get(ciphertext)

            val cipher = Cipher.getInstance(CIPHER_TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
            String(cipher.doFinal(ciphertext), Charsets.UTF_8)
        } catch (e: Throwable) {
            Log.w(TAG, "Failed to decrypt password for $key (${e.message}); removing stale entry")
            prefs.edit().remove(key).apply()
            null
        }
    }

    fun deletePassword(peerId: String): Boolean {
        val key = normalizeKey(peerId)
        if (key.isEmpty()) return false
        prefs.edit().remove(key).apply()
        return true
    }

    fun listSavedPeerIds(): List<String> = prefs.all.keys.toList()

    fun clearAll(): Int {
        val count = prefs.all.size
        prefs.edit().clear().apply()
        return count
    }
}
