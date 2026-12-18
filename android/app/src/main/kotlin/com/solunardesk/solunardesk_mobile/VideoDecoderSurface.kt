package com.solunardesk.solunardesk_mobile

import android.media.MediaCodec
import android.media.MediaFormat
import android.view.Surface
import io.flutter.view.TextureRegistry
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap

/**
 * Zero-copy hardware video decoder pipeline for modern Android (API 31+):
 * Encoded H.265 / H.264 / AV1 NAL units -> MediaCodec (KEY_LOW_LATENCY=1) ->
 * Surface -> FlutterTexture (SurfaceTexture).
 */
class VideoDecoderRegistry(private val textureRegistry: TextureRegistry) {
    private val decoders = ConcurrentHashMap<Long, HardwareSurfaceDecoder>()

    fun createSurface(mimeType: String, width: Int, height: Int): Long {
        val entry = textureRegistry.createSurfaceTexture()
        val textureId = entry.id()
        val decoder = HardwareSurfaceDecoder(entry, mimeType, width, height)
        decoders[textureId] = decoder
        return textureId
    }

    fun submitAccessUnit(textureId: Long, payload: ByteArray, ptsUs: Long, isKeyFrame: Boolean): Boolean {
        val decoder = decoders[textureId] ?: return false
        return decoder.submitFrame(payload, ptsUs, isKeyFrame)
    }

    fun resize(textureId: Long, width: Int, height: Int): Boolean {
        val decoder = decoders[textureId] ?: return false
        decoder.resize(width, height)
        return true
    }

    fun release(textureId: Long) {
        decoders.remove(textureId)?.release()
    }

    fun releaseAll() {
        decoders.values.forEach { it.release() }
        decoders.clear()
    }
}

private class HardwareSurfaceDecoder(
    private val textureEntry: TextureRegistry.SurfaceTextureEntry,
    private val mimeType: String,
    width: Int,
    height: Int
) {
    private var codec: MediaCodec? = null
    private var outputSurface: Surface? = null
    private var currentWidth: Int = width.coerceAtLeast(320)
    private var currentHeight: Int = height.coerceAtLeast(240)
    private var awaitingKeyFrame: Boolean = true
    private val bufferInfo = MediaCodec.BufferInfo()

    init {
        configure(currentWidth, currentHeight)
    }

    @Synchronized
    private fun configure(width: Int, height: Int) {
        releaseCodecOnly()
        currentWidth = width.coerceAtLeast(320)
        currentHeight = height.coerceAtLeast(240)
        awaitingKeyFrame = true

        val surfaceTexture = textureEntry.surfaceTexture()
        surfaceTexture.setDefaultBufferSize(currentWidth, currentHeight)
        val surface = Surface(surfaceTexture)
        outputSurface = surface

        val format = MediaFormat.createVideoFormat(mimeType, currentWidth, currentHeight).apply {
            setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            setInteger(MediaFormat.KEY_PRIORITY, 0)
            setInteger(MediaFormat.KEY_OPERATING_RATE, Short.MAX_VALUE.toInt())
        }

        val mediaCodec = MediaCodec.createDecoderByType(mimeType)
        mediaCodec.configure(format, surface, null, 0)
        mediaCodec.start()
        codec = mediaCodec
    }

    @Synchronized
    fun resize(width: Int, height: Int) {
        configure(width, height)
    }

    @Synchronized
    fun submitFrame(payload: ByteArray, ptsUs: Long, isKeyFrame: Boolean): Boolean {
        if (awaitingKeyFrame && !isKeyFrame) {
            return false
        }
        val mediaCodec = codec ?: return false
        return try {
            val inputIndex = mediaCodec.dequeueInputBuffer(4_000)
            if (inputIndex >= 0) {
                val inputBuffer: ByteBuffer? = mediaCodec.getInputBuffer(inputIndex)
                inputBuffer?.clear()
                inputBuffer?.put(payload)
                val flags = if (isKeyFrame) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                mediaCodec.queueInputBuffer(inputIndex, 0, payload.size, ptsUs, flags)
                if (isKeyFrame) {
                    awaitingKeyFrame = false
                }
            }

            while (true) {
                val outputIndex = mediaCodec.dequeueOutputBuffer(bufferInfo, 0)
                if (outputIndex >= 0) {
                    mediaCodec.releaseOutputBuffer(outputIndex, true)
                } else {
                    break
                }
            }
            true
        } catch (_: Throwable) {
            configure(currentWidth, currentHeight)
            false
        }
    }

    @Synchronized
    private fun releaseCodecOnly() {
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
    fun release() {
        releaseCodecOnly()
        textureEntry.release()
    }
}
