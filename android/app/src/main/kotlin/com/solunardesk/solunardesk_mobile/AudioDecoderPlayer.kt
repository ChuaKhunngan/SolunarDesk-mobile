package com.solunardesk.solunardesk_mobile

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.media.MediaCodec
import android.media.MediaFormat
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Low-latency Opus audio decoder & playback engine using Android 12+ built-in
 * MediaCodec (`audio/opus`) -> `AudioTrack`.
 */
class AudioDecoderPlayer {
    private var codec: MediaCodec? = null
    private var track: AudioTrack? = null
    private var sampleRate: Int = 48_000
    private var channels: Int = 2
    private var muted: Boolean = false
    private var running: Boolean = false
    private val bufferInfo = MediaCodec.BufferInfo()

    @Synchronized
    fun start(sampleRate: Int, channels: Int): Boolean {
        val sr = if (sampleRate in 8_000..48_000) sampleRate else 48_000
        val ch = if (channels in 1..2) channels else 2
        if (running && this.sampleRate == sr && this.channels == ch) {
            return true
        }
        release()
        return try {
            val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_OPUS, sr, ch)
            format.setByteBuffer("csd-0", buildOpusHead(sr, ch))
            format.setByteBuffer("csd-1", buildLongLe(0L)) // pre-skip ns
            format.setByteBuffer("csd-2", buildLongLe(80_000_000L)) // seek pre-roll 80ms ns

            val dec = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_AUDIO_OPUS)
            dec.configure(format, null, null, 0)
            dec.start()

            val channelMask = if (ch == 1) {
                AudioFormat.CHANNEL_OUT_MONO
            } else {
                AudioFormat.CHANNEL_OUT_STEREO
            }
            val minBuf = AudioTrack.getMinBufferSize(
                sr,
                channelMask,
                AudioFormat.ENCODING_PCM_16BIT,
            ).coerceAtLeast(3840)

            val audioTrack = AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                        .build(),
                )
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setSampleRate(sr)
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setChannelMask(channelMask)
                        .build(),
                )
                .setTransferMode(AudioTrack.MODE_STREAM)
                .setBufferSizeInBytes(minBuf * 2)
                .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                .build()

            audioTrack.setVolume(if (muted) 0f else 1f)
            audioTrack.play()

            this.codec = dec
            this.track = audioTrack
            this.sampleRate = sr
            this.channels = ch
            this.running = true
            true
        } catch (_: Throwable) {
            release()
            false
        }
    }

    @Synchronized
    fun setMuted(muted: Boolean) {
        this.muted = muted
        try {
            track?.setVolume(if (muted) 0f else 1f)
        } catch (_: Throwable) {
        }
    }

    @Synchronized
    fun submitPacket(data: ByteArray, sampleRate: Int, channels: Int): Boolean {
        if (data.isEmpty()) return false
        if (!running || this.sampleRate != sampleRate || this.channels != channels) {
            if (!start(sampleRate, channels)) return false
        }
        val dec = codec ?: return false
        val audioTrack = track ?: return false

        return try {
            val inIdx = dec.dequeueInputBuffer(0L)
            if (inIdx >= 0) {
                val inBuf = dec.getInputBuffer(inIdx)
                if (inBuf != null && inBuf.capacity() >= data.size) {
                    inBuf.clear()
                    inBuf.put(data)
                    dec.queueInputBuffer(inIdx, 0, data.size, 0L, 0)
                }
            }
            while (true) {
                val outIdx = dec.dequeueOutputBuffer(bufferInfo, 0L)
                if (outIdx >= 0) {
                    val outBuf = dec.getOutputBuffer(outIdx)
                    if (outBuf != null && bufferInfo.size > 0 && !muted) {
                        outBuf.position(bufferInfo.offset)
                        outBuf.limit(bufferInfo.offset + bufferInfo.size)
                        val pcm = ByteArray(bufferInfo.size)
                        outBuf.get(pcm)
                        audioTrack.write(pcm, 0, pcm.size, AudioTrack.WRITE_NON_BLOCKING)
                    }
                    dec.releaseOutputBuffer(outIdx, false)
                } else {
                    break
                }
            }
            true
        } catch (_: Throwable) {
            release()
            false
        }
    }

    @Synchronized
    fun release() {
        running = false
        try {
            track?.pause()
            track?.flush()
            track?.release()
        } catch (_: Throwable) {
        }
        track = null
        try {
            codec?.stop()
            codec?.release()
        } catch (_: Throwable) {
        }
        codec = null
    }

    private fun buildOpusHead(sampleRate: Int, channels: Int): ByteBuffer {
        val buf = ByteBuffer.allocate(19).order(ByteOrder.LITTLE_ENDIAN)
        buf.put("OpusHead".toByteArray(Charsets.US_ASCII))
        buf.put(1.toByte()) // version
        buf.put(channels.toByte())
        buf.putShort(0) // pre-skip
        buf.putInt(sampleRate)
        buf.putShort(0) // output gain
        buf.put(0.toByte()) // mapping family
        buf.flip()
        return buf
    }

    private fun buildLongLe(value: Long): ByteBuffer {
        return ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putLong(value).apply {
            flip()
        }
    }
}
