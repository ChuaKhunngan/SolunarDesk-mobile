package com.solunardesk.solunardesk_mobile

import android.media.MediaCodec
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Surface
import io.flutter.view.TextureRegistry
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Zero-copy hardware video decoder pipeline for modern Android (API 31+):
 * Encoded H.265 / H.264 / AV1 NAL units -> MediaCodec -> Surface -> FlutterTexture.
 *
 * All MediaCodec operations run on a dedicated single-thread worker so the
 * Android Main Thread (and Flutter UI / Back navigation) can never stall or ANR.
 */
class VideoDecoderRegistry(private val textureRegistry: TextureRegistry) {
    private val decoders = ConcurrentHashMap<Long, HardwareSurfaceDecoder>()
    private val mainHandler = Handler(Looper.getMainLooper())
    private val worker: ExecutorService = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "SolunarVideoDecoder").apply { isDaemon = true }
    }

    /**
     * Returns preferred codec wire code: 1=H264, 2=H265 (HEVC).
     * Emulators stay on H.264 for software codec stability; physical Android devices
     * automatically prefer hardware-accelerated HEVC when available (~40% lower bitrate).
     */
    fun queryPreferredCodec(): Int {
        if (HardwareSurfaceDecoder.isEmulator()) {
            return 1
        }
        return try {
            val infos = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            val hasHwHevc = infos.any { info ->
                !info.isEncoder &&
                    info.supportedTypes.any { it.equals("video/hevc", ignoreCase = true) } &&
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                        info.isHardwareAccelerated
                    } else {
                        !info.name.startsWith("OMX.google.", ignoreCase = true) &&
                            !info.name.startsWith("c2.android.", ignoreCase = true)
                    }
            }
            if (hasHwHevc) 2 else 1
        } catch (_: Throwable) {
            1
        }
    }

    fun createSurface(
        mimeType: String,
        width: Int,
        height: Int,
        onComplete: (Result<Long>) -> Unit,
    ) {
        val entry = textureRegistry.createSurfaceTexture()
        val textureId = entry.id()
        val decoder = HardwareSurfaceDecoder(entry, mimeType, width, height)
        decoders[textureId] = decoder
        worker.execute {
            try {
                decoder.initialize()
                mainHandler.post { onComplete(Result.success(textureId)) }
            } catch (e: Throwable) {
                decoders.remove(textureId)
                decoder.releaseCodecOnly()
                mainHandler.post {
                    entry.release()
                    onComplete(Result.failure(e))
                }
            }
        }
    }

    fun submitAccessUnit(
        textureId: Long,
        payload: ByteArray,
        ptsUs: Long,
        isKeyFrame: Boolean,
        onComplete: (Boolean) -> Unit,
    ) {
        val decoder = decoders[textureId]
        if (decoder == null) {
            onComplete(false)
            return
        }
        worker.execute {
            val ok = decoder.submitFrame(payload, ptsUs, isKeyFrame)
            mainHandler.post { onComplete(ok) }
        }
    }

    fun resize(textureId: Long, width: Int, height: Int): Boolean {
        val decoder = decoders[textureId] ?: return false
        worker.execute { decoder.resize(width, height) }
        return true
    }

    fun release(textureId: Long, onComplete: (() -> Unit)? = null) {
        val decoder = decoders.remove(textureId)
        if (decoder == null) {
            onComplete?.invoke()
            return
        }
        worker.execute {
            decoder.releaseCodecOnly()
            mainHandler.post {
                decoder.releaseTexture()
                onComplete?.invoke()
            }
        }
    }

    fun releaseAll() {
        val snapshot = decoders.values.toList()
        decoders.clear()
        worker.execute {
            snapshot.forEach { it.releaseCodecOnly() }
            mainHandler.post {
                snapshot.forEach { it.releaseTexture() }
            }
        }
        worker.shutdown()
    }
}

private class HardwareSurfaceDecoder(
    private val textureEntry: TextureRegistry.SurfaceTextureEntry,
    private val mimeType: String,
    width: Int,
    height: Int,
) {
    companion object {
        private const val TAG = "SolunarVideo"
        private const val MAX_INPUT_BYTES = 4 * 1024 * 1024

        fun isEmulator(): Boolean {
            val hw = Build.HARDWARE.lowercase()
            val fp = Build.FINGERPRINT.lowercase()
            val model = Build.MODEL.lowercase()
            val product = Build.PRODUCT.lowercase()
            return hw.contains("ranchu") ||
                hw.contains("goldfish") ||
                fp.contains("generic") ||
                fp.contains("emulator") ||
                model.contains("emulator") ||
                model.contains("sdk_gphone") ||
                product.contains("sdk_gphone") ||
                product.contains("emulator")
        }

        private fun createCodecForMime(mimeType: String): MediaCodec {
            if (isEmulator()) {
                try {
                    val infos = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
                    val swCodec = infos.firstOrNull { info ->
                        !info.isEncoder &&
                            info.name.startsWith("c2.android.", ignoreCase = true) &&
                            info.supportedTypes.any { it.equals(mimeType, ignoreCase = true) }
                    }
                    if (swCodec != null) {
                        Log.i(TAG, "Emulator detected; selecting software codec ${swCodec.name}")
                        return MediaCodec.createByCodecName(swCodec.name)
                    }
                } catch (e: Throwable) {
                    Log.w(TAG, "Software codec lookup failed: ${e.message}")
                }
            }
            return MediaCodec.createDecoderByType(mimeType)
        }
    }

    private var codec: MediaCodec? = null
    private var outputSurface: Surface? = null
    private var currentWidth: Int = width.coerceAtLeast(320)
    private var currentHeight: Int = height.coerceAtLeast(240)
    private var awaitingKeyFrame: Boolean = true
    private var renderedFrames: Long = 0L
    private var loggedFirstKeyFrame: Boolean = false
    private var lastKeyFramePayload: ByteArray? = null
    private var released: Boolean = false
    private val bufferInfo = MediaCodec.BufferInfo()

    fun initialize() {
        configure(currentWidth, currentHeight)
    }

    @Synchronized
    private fun configure(width: Int, height: Int) {
        if (released) return
        releaseCodecOnlyInternal()
        currentWidth = width.coerceAtLeast(320)
        currentHeight = height.coerceAtLeast(240)
        awaitingKeyFrame = true
        renderedFrames = 0L

        val surface = Surface(textureEntry.surfaceTexture())
        outputSurface = surface

        val attempts = listOf(
            Triple(currentWidth, currentHeight, true),
            Triple(1920, 1080, false),
        )
        for ((w, h, lowLatency) in attempts) {
            var candidate: MediaCodec? = null
            try {
                val format = MediaFormat.createVideoFormat(mimeType, w, h).apply {
                    setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, MAX_INPUT_BYTES)
                    if (lowLatency) {
                        setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                        setInteger(MediaFormat.KEY_PRIORITY, 0)
                    }
                }
                candidate = createCodecForMime(mimeType)
                candidate.configure(format, surface, null, 0)
                candidate.start()
                codec = candidate
                Log.i(
                    TAG,
                    "Configured $mimeType (${candidate.name}) ${w}x${h} lowLatency=$lowLatency",
                )
                return
            } catch (e: Throwable) {
                Log.w(
                    TAG,
                    "Configure attempt ${w}x${h} lowLatency=$lowLatency failed: ${e.message}",
                )
                try {
                    candidate?.release()
                } catch (_: Throwable) {
                }
            }
        }
        Log.e(TAG, "All MediaCodec configure attempts failed for $mimeType")
    }

    @Synchronized
    fun resize(width: Int, height: Int) {
        currentWidth = width.coerceAtLeast(320)
        currentHeight = height.coerceAtLeast(240)
    }

    @Synchronized
    fun submitFrame(payload: ByteArray, ptsUs: Long, isKeyFrame: Boolean): Boolean {
        if (released) return false
        if (isKeyFrame) {
            lastKeyFramePayload = payload.copyOf()
            if (!loggedFirstKeyFrame) {
                loggedFirstKeyFrame = true
                val head = payload.take(24).joinToString(" ") { "%02x".format(it) }
                Log.i(TAG, "First keyframe ($mimeType) size=${payload.size} head=[$head]")
            }
        }
        if (awaitingKeyFrame && !isKeyFrame) {
            return false
        }
        if (codec == null) {
            configure(currentWidth, currentHeight)
        }
        val mediaCodec = codec ?: return false
        return try {
            val inputIndex = mediaCodec.dequeueInputBuffer(8_000)
            if (inputIndex >= 0) {
                val inputBuffer: ByteBuffer? = mediaCodec.getInputBuffer(inputIndex)
                if (inputBuffer != null && inputBuffer.capacity() >= payload.size) {
                    inputBuffer.clear()
                    inputBuffer.put(payload)
                    val flags = if (isKeyFrame) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                    mediaCodec.queueInputBuffer(inputIndex, 0, payload.size, ptsUs, flags)
                    if (isKeyFrame) {
                        awaitingKeyFrame = false
                    }
                } else {
                    Log.w(
                        TAG,
                        "Input buffer too small (${inputBuffer?.capacity()} < ${payload.size})",
                    )
                    mediaCodec.queueInputBuffer(inputIndex, 0, 0, 0L, 0)
                }
            }

            drainOutput(mediaCodec)
            true
        } catch (e: Throwable) {
            Log.w(TAG, "Decoder error (${e.message}), reconfiguring $mimeType")
            configure(currentWidth, currentHeight)
            val cached = lastKeyFramePayload
            if (cached != null && !isKeyFrame) {
                try {
                    val idx = codec?.dequeueInputBuffer(8_000) ?: -1
                    if (idx >= 0) {
                        val buf = codec?.getInputBuffer(idx)
                        if (buf != null && buf.capacity() >= cached.size) {
                            buf.clear()
                            buf.put(cached)
                            codec?.queueInputBuffer(
                                idx,
                                0,
                                cached.size,
                                ptsUs,
                                MediaCodec.BUFFER_FLAG_KEY_FRAME,
                            )
                            awaitingKeyFrame = false
                        }
                    }
                } catch (_: Throwable) {
                }
            }
            false
        }
    }

    private fun drainOutput(mediaCodec: MediaCodec) {
        val waitUs = if (renderedFrames == 0L) 2_000L else 0L
        var latestIndex = -1
        while (true) {
            val outputIndex = mediaCodec.dequeueOutputBuffer(
                bufferInfo,
                if (latestIndex == -1) waitUs else 0L,
            )
            if (outputIndex >= 0) {
                if (latestIndex >= 0) {
                    // Drop superseded output buffer so glass-to-glass latency stays minimal.
                    mediaCodec.releaseOutputBuffer(latestIndex, false)
                }
                latestIndex = outputIndex
            } else if (outputIndex == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                Log.i(TAG, "Output format changed: ${mediaCodec.outputFormat}")
            } else {
                break
            }
        }
        if (latestIndex >= 0) {
            mediaCodec.releaseOutputBuffer(latestIndex, true)
            renderedFrames++
            if (renderedFrames == 1L) {
                Log.i(TAG, "First decoded frame rendered to SurfaceTexture ($mimeType)")
            } else if (renderedFrames % 120L == 0L) {
                Log.i(TAG, "Rendered $renderedFrames frames ($mimeType)")
            }
        }
    }

    private fun releaseCodecOnlyInternal() {
        try {
            codec?.stop()
        } catch (_: Throwable) {
        }
        try {
            codec?.release()
        } catch (_: Throwable) {
        }
        codec = null
        outputSurface?.release()
        outputSurface = null
    }

    @Synchronized
    fun releaseCodecOnly() {
        released = true
        releaseCodecOnlyInternal()
    }

    fun releaseTexture() {
        try {
            textureEntry.release()
        } catch (_: Throwable) {
        }
    }
}
