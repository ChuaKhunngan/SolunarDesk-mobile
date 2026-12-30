package com.solunardesk.solunardesk_mobile

import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    companion object {
        private const val VIDEO_CHANNEL = "com.solunardesk.mobile/video_surface"
        private const val AUDIO_CHANNEL = "com.solunardesk.mobile/audio_player"
        private const val SECURE_CHANNEL = "com.solunardesk.mobile/secure_store"
    }

    private var videoRegistry: VideoDecoderRegistry? = null
    private var audioPlayer: AudioDecoderPlayer? = null
    private var secureStore: SecureCredentialStore? = null
    private val hardwareInput = HardwareInputBridge()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        requestHighestRefreshRate()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (hardwareInput.handleKeyEvent(event)) {
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        if (hardwareInput.handleGenericMotionEvent(event)) {
            return true
        }
        return super.dispatchGenericMotionEvent(event)
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val registry = VideoDecoderRegistry(flutterEngine.renderer)
        val audio = AudioDecoderPlayer()
        val vault = SecureCredentialStore(applicationContext)
        videoRegistry = registry
        audioPlayer = audio
        secureStore = vault

        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, VIDEO_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "createSurface" -> {
                        val mime = call.argument<String>("mimeType") ?: "video/hevc"
                        val width = call.argument<Int>("width") ?: 1920
                        val height = call.argument<Int>("height") ?: 1080
                        val preferHardware = call.argument<Boolean>("preferHardware") ?: true
                        registry.createSurface(mime, width, height, preferHardware) { outcome ->
                            outcome.fold(
                                onSuccess = { info ->
                                    result.success(
                                        mapOf(
                                            "textureId" to info.textureId,
                                            "isHardware" to info.isHardware,
                                            "codecName" to info.codecName,
                                        ),
                                    )
                                },
                                onFailure = { e ->
                                    result.error("CODEC_INIT_FAILED", e.message, null)
                                },
                            )
                        }
                    }
                    "attachSession" -> {
                        val textureId = (call.argument<Number>("textureId"))?.toLong() ?: -1L
                        val sessionHandle = (call.argument<Number>("sessionHandle"))?.toLong() ?: 0L
                        result.success(registry.attachSession(textureId, sessionHandle))
                    }
                    "getSurfaceStats" -> {
                        val textureId = (call.argument<Number>("textureId"))?.toLong() ?: -1L
                        result.success(registry.getSurfaceStats(textureId))
                    }
                    "setActiveSessionHandle" -> {
                        val handle = (call.argument<Number>("sessionHandle"))?.toLong() ?: 0L
                        hardwareInput.activeSessionHandle = handle
                        if (handle <= 0L) {
                            hardwareInput.reset()
                        }
                        result.success(true)
                    }
                    "submitFrame" -> {
                        val textureId = (call.argument<Number>("textureId"))?.toLong() ?: -1L
                        val data = call.argument<ByteArray>("data")
                        val ptsUs = (call.argument<Number>("ptsUs"))?.toLong() ?: 0L
                        val isKey = call.argument<Boolean>("isKey") ?: false
                        if (data == null || textureId < 0L) {
                            result.success(false)
                        } else {
                            registry.submitAccessUnit(textureId, data, ptsUs, isKey) { ok ->
                                result.success(ok)
                            }
                        }
                    }
                    "resizeSurface" -> {
                        val textureId = (call.argument<Number>("textureId"))?.toLong() ?: -1L
                        val width = call.argument<Int>("width") ?: 1920
                        val height = call.argument<Int>("height") ?: 1080
                        result.success(registry.resize(textureId, width, height))
                    }
                    "releaseSurface" -> {
                        val textureId = (call.argument<Number>("textureId"))?.toLong() ?: -1L
                        registry.release(textureId) {
                            result.success(true)
                        }
                    }
                    "queryPreferredCodec" -> {
                        val preferHardware = call.argument<Boolean>("preferHardware") ?: true
                        result.success(registry.queryPreferredCodec(preferHardware))
                    }
                    "setKeepScreenOn" -> {
                        val enable = call.argument<Boolean>("enable") ?: false
                        if (enable) {
                            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                        } else {
                            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                        }
                        result.success(true)
                    }
                    else -> result.notImplemented()
                }
            }

        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, AUDIO_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "submitPacket" -> {
                        val data = call.argument<ByteArray>("data")
                        val sampleRate = call.argument<Int>("sampleRate") ?: 48_000
                        val channels = call.argument<Int>("channels") ?: 2
                        if (data == null) {
                            result.success(false)
                        } else {
                            result.success(audio.submitPacket(data, sampleRate, channels))
                        }
                    }
                    "setMuted" -> {
                        val muted = call.argument<Boolean>("muted") ?: false
                        audio.setMuted(muted)
                        result.success(true)
                    }
                    "release" -> {
                        audio.release()
                        result.success(true)
                    }
                    else -> result.notImplemented()
                }
            }

        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, SECURE_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "savePassword" -> {
                        val peerId = call.argument<String>("peerId") ?: ""
                        val password = call.argument<String>("password") ?: ""
                        result.success(vault.savePassword(peerId, password))
                    }
                    "getPassword" -> {
                        val peerId = call.argument<String>("peerId") ?: ""
                        result.success(vault.getPassword(peerId))
                    }
                    "deletePassword" -> {
                        val peerId = call.argument<String>("peerId") ?: ""
                        result.success(vault.deletePassword(peerId))
                    }
                    "listSavedPeerIds" -> {
                        result.success(vault.listSavedPeerIds())
                    }
                    "clearAllPasswords" -> {
                        result.success(vault.clearAll())
                    }
                    else -> result.notImplemented()
                }
            }
    }

    override fun onDestroy() {
        hardwareInput.activeSessionHandle = 0L
        hardwareInput.reset()
        audioPlayer?.release()
        audioPlayer = null
        videoRegistry?.releaseAll()
        videoRegistry = null
        super.onDestroy()
    }

    private fun requestHighestRefreshRate() {
        val currentDisplay = display ?: return
        val bestMode = currentDisplay.supportedModes.maxByOrNull { it.refreshRate } ?: return
        val params = window.attributes
        params.preferredDisplayModeId = bestMode.modeId
        params.layoutInDisplayCutoutMode =
            WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        window.attributes = params
    }
}
