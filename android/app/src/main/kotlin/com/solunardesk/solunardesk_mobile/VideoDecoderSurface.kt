package com.solunardesk.solunardesk_mobile

import android.media.MediaCodec
import android.media.MediaCodecInfo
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

data class SurfaceInitResult(
    val textureId: Long,
    val isHardware: Boolean,
    val codecName: String,
)

/**
 * Zero-copy hardware-first video decoder pipeline for modern Android:
 * Encoded H.265 / H.264 / AV1 NAL units -> MediaCodec -> Surface -> FlutterTexture.
 *
 * On physical devices, hardware-accelerated codecs are strictly prioritized for
 * power efficiency and thermal headroom, falling back to software only if all
 * hardware candidates fail initialization. On emulators (or when hardware decode
 * is explicitly disabled in Settings), software codecs are preferred for stability.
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
     * Emulators or software-decode mode stay on H.264 for lower CPU cost and stability;
     * physical Android devices with hardware decode enabled prefer HW HEVC (~40% lower bitrate).
     */
    fun queryPreferredCodec(preferHardware: Boolean = true): Int {
        if (!preferHardware || HardwareSurfaceDecoder.isEmulator()) {
            return 1
        }
        return try {
            val infos = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            val hasHwHevc = infos.any { info ->
                !info.isEncoder &&
                    info.supportedTypes.any { it.equals("video/hevc", ignoreCase = true) } &&
                    HardwareSurfaceDecoder.isHardwareCodec(info)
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
        preferHardware: Boolean = true,
        onComplete: (Result<SurfaceInitResult>) -> Unit,
    ) {
        val entry = textureRegistry.createSurfaceTexture()
        val textureId = entry.id()
        val decoder = HardwareSurfaceDecoder(entry, mimeType, width, height, preferHardware)
        decoders[textureId] = decoder
        worker.execute {
            try {
                val (isHw, codecName) = decoder.initialize()
                mainHandler.post {
                    onComplete(Result.success(SurfaceInitResult(textureId, isHw, codecName)))
                }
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

private data class CodecCandidate(
    val name: String,
    val isHardware: Boolean,
)

private class HardwareSurfaceDecoder(
    private val textureEntry: TextureRegistry.SurfaceTextureEntry,
    private val mimeType: String,
    width: Int,
    height: Int,
    private val preferHardware: Boolean,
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

        fun isHardwareCodec(info: MediaCodecInfo): Boolean {
            val lower = info.name.lowercase()
            if (lower.startsWith("c2.android.") ||
                lower.startsWith("omx.google.") ||
                lower.startsWith("omx.ffmpeg.") ||
                lower.contains(".sw.") ||
                lower.contains("software")
            ) {
                return false
            }
            return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                info.isHardwareAccelerated && !info.isSoftwareOnly
            } else {
                true
            }
        }

        private fun orderedCandidates(
            mimeType: String,
            preferHardware: Boolean,
        ): List<CodecCandidate> {
            val infos = try {
                MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            } catch (e: Throwable) {
                Log.w(TAG, "Failed to enumerate MediaCodecList: ${e.message}")
                return emptyList()
            }

            val hwList = mutableListOf<CodecCandidate>()
            val swC2List = mutableListOf<CodecCandidate>()
            val swOtherList = mutableListOf<CodecCandidate>()

            for (info in infos) {
                if (info.isEncoder) continue
                if (!info.supportedTypes.any { it.equals(mimeType, ignoreCase = true) }) continue
                val lower = info.name.lowercase()
                // Skip secure DRM-only decoders (.secure) which cannot render to SurfaceTexture.
                if (lower.endsWith(".secure")) continue

                if (isHardwareCodec(info)) {
                    hwList.add(CodecCandidate(info.name, true))
                } else if (lower.startsWith("c2.android.")) {
                    swC2List.add(CodecCandidate(info.name, false))
                } else {
                    swOtherList.add(CodecCandidate(info.name, false))
                }
            }

            // Sort HW codecs to prefer modern Codec2 vendor decoders (c2.qti/c2.mtk/c2.exynos/c2.rk)
            // over legacy OMX decoders when both exist.
            hwList.sortBy { if (it.name.lowercase().startsWith("c2.")) 0 else 1 }

            val useHwFirst = preferHardware && !isEmulator()
            return if (useHwFirst) {
                hwList + swC2List + swOtherList
            } else {
                swC2List + swOtherList + hwList
            }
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
    private var activeIsHardware: Boolean = false
    private var activeCodecName: String = ""
    private val bufferInfo = MediaCodec.BufferInfo()

    fun initialize(): Pair<Boolean, String> {
        configure(currentWidth, currentHeight)
        return Pair(activeIsHardware, activeCodecName)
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

        val candidates = orderedCandidates(mimeType, preferHardware)
        val dimAttempts = listOf(
            Triple(currentWidth, currentHeight, true),
            Triple(currentWidth, currentHeight, false),
            Triple(1920, 1080, false),
        )

        for (cand in candidates) {
            for ((w, h, lowLatency) in dimAttempts) {
                var instance: MediaCodec? = null
                try {
                    val format = MediaFormat.createVideoFormat(mimeType, w, h).apply {
                        setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, MAX_INPUT_BYTES)
                        if (lowLatency) {
                            setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                            setInteger(MediaFormat.KEY_PRIORITY, 0)
                        }
                    }
                    instance = MediaCodec.createByCodecName(cand.name)
                    instance.configure(format, surface, null, 0)
                    instance.start()
                    codec = instance
                    activeIsHardware = cand.isHardware
                    activeCodecName = cand.name
                    Log.i(
                        TAG,
                        "Configured $mimeType (${cand.name}, hw=${cand.isHardware}) ${w}x${h} lowLatency=$lowLatency",
                    )
                    return
                } catch (e: Throwable) {
                    Log.w(
                        TAG,
                        "Codec ${cand.name} ${w}x${h} lowLatency=$lowLatency failed: ${e.message}",
                    )
                    try {
                        instance?.release()
                    } catch (_: Throwable) {
                    }
                }
            }
        }

        // Final fallback: platform default decoder by MIME type
        try {
            val format = MediaFormat.createVideoFormat(mimeType, 1920, 1080).apply {
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, MAX_INPUT_BYTES)
            }
            val fallback = MediaCodec.createDecoderByType(mimeType)
            fallback.configure(format, surface, null, 0)
            fallback.start()
            codec = fallback
            activeCodecName = fallback.name
            activeIsHardware = !fallback.name.lowercase().startsWith("c2.android.") &&
                !fallback.name.lowercase().startsWith("omx.google.")
            Log.i(TAG, "Configured fallback $mimeType (${fallback.name}, hw=$activeIsHardware)")
        } catch (e: Throwable) {
            Log.e(TAG, "All MediaCodec configure attempts failed for $mimeType: ${e.message}")
        }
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
                Log.i(
                    TAG,
                    "First keyframe ($mimeType, hw=$activeIsHardware, codec=$activeCodecName) size=${payload.size} head=[$head]",
                )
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
                Log.i(
                    TAG,
                    "First decoded frame rendered ($mimeType, hw=$activeIsHardware, codec=$activeCodecName)",
                )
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
