package com.solunardesk.solunardesk_mobile

import android.os.Bundle
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    companion object {
        private const val VIDEO_CHANNEL = "com.solunardesk.mobile/video_surface"
    }

    private var videoRegistry: VideoDecoderRegistry? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        requestHighestRefreshRate()
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val registry = VideoDecoderRegistry(flutterEngine.renderer)
        videoRegistry = registry

        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, VIDEO_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "createSurface" -> {
                        val mime = call.argument<String>("mimeType") ?: "video/hevc"
                        val width = call.argument<Int>("width") ?: 1920
                        val height = call.argument<Int>("height") ?: 1080
                        try {
                            val id = registry.createSurface(mime, width, height)
                            result.success(id)
                        } catch (e: Throwable) {
                            result.error("CODEC_INIT_FAILED", e.message, null)
                        }
                    }
                    "submitFrame" -> {
                        val textureId = (call.argument<Number>("textureId"))?.toLong() ?: -1L
                        val data = call.argument<ByteArray>("data")
                        val ptsUs = (call.argument<Number>("ptsUs"))?.toLong() ?: 0L
                        val isKey = call.argument<Boolean>("isKey") ?: false
                        if (data == null || textureId < 0L) {
                            result.success(false)
                        } else {
                            result.success(registry.submitAccessUnit(textureId, data, ptsUs, isKey))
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
                        registry.release(textureId)
                        result.success(true)
                    }
                    else -> result.notImplemented()
                }
            }
    }

    override fun onDestroy() {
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
