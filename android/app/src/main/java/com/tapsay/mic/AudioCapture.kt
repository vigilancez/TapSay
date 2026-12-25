package com.tapsay.mic

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Process
import android.util.Log
import kotlin.math.sqrt

/**
 * Captures mono 16-bit PCM at 16 kHz on a dedicated thread and hands each
 * ~40 ms block to [onFrame] as little-endian bytes (plus its RMS level).
 * Nothing is ever written to disk.
 */
class AudioCapture(
    private val onFrame: (pcm: ByteArray, rms: Float) -> Unit,
    private val onError: (String) -> Unit,
) {
    @Volatile
    private var recording = false

    private var audioRecord: AudioRecord? = null
    private var worker: Thread? = null
    private val lock = Any()

    @SuppressLint("MissingPermission")
    fun start(): Boolean {
        synchronized(lock) {
            if (recording) return true

            val minBuffer = AudioRecord.getMinBufferSize(SAMPLE_RATE, CHANNEL_CONFIG, ENCODING)
            if (minBuffer <= 0) {
                onError("无法初始化麦克风")
                return false
            }
            val bufferSize = maxOf(minBuffer, FRAME_SAMPLES * 2 * 4)

            val record = try {
                AudioRecord(
                    MediaRecorder.AudioSource.MIC,
                    SAMPLE_RATE,
                    CHANNEL_CONFIG,
                    ENCODING,
                    bufferSize,
                )
            } catch (e: SecurityException) {
                Log.w(TAG, "No permission to record", e)
                onError("没有录音权限")
                return false
            } catch (e: IllegalArgumentException) {
                Log.w(TAG, "Unsupported AudioRecord parameters", e)
                onError("麦克风参数不受支持")
                return false
            }

            if (record.state != AudioRecord.STATE_INITIALIZED) {
                record.release()
                onError("麦克风不可用")
                return false
            }

            try {
                record.startRecording()
            } catch (e: IllegalStateException) {
                Log.w(TAG, "startRecording failed", e)
                record.release()
                onError("无法启动录音")
                return false
            }

            audioRecord = record
            recording = true
            val thread = Thread({ readLoop(record) }, "tapsay-audio")
            worker = thread
            thread.isDaemon = true
            thread.start()
            return true
        }
    }

    fun stop() {
        val record: AudioRecord?
        val thread: Thread?
        synchronized(lock) {
            if (!recording && audioRecord == null) return
            recording = false
            record = audioRecord
            audioRecord = null
            thread = worker
            worker = null
        }

        if (record != null) {
            try {
                record.stop()
            } catch (e: IllegalStateException) {
                Log.w(TAG, "AudioRecord.stop failed", e)
            }
        }

        if (thread != null && thread !== Thread.currentThread()) {
            try {
                thread.join(STOP_JOIN_TIMEOUT_MS)
            } catch (e: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }

        if (record != null) {
            try {
                record.release()
            } catch (e: RuntimeException) {
                Log.w(TAG, "AudioRecord.release failed", e)
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun readLoop(record: AudioRecord) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_AUDIO)
        val buffer = ShortArray(FRAME_SAMPLES)
        while (recording) {
            val count = try {
                record.read(buffer, 0, buffer.size, AudioRecord.READ_BLOCKING)
            } catch (e: IllegalStateException) {
                if (recording) {
                    recording = false
                    onError("录音读取失败")
                }
                break
            }

            if (count <= 0) {
                if (!recording) break
                if (count == AudioRecord.ERROR_INVALID_OPERATION ||
                    count == AudioRecord.ERROR_BAD_VALUE ||
                    count == AudioRecord.ERROR_DEAD_OBJECT
                ) {
                    recording = false
                    onError("麦克风读取中断")
                    break
                }
                continue
            }

            var sumOfSquares = 0.0
            val pcm = ByteArray(count * 2)
            for (i in 0 until count) {
                val sample = buffer[i].toInt()
                sumOfSquares += sample.toDouble() * sample.toDouble()
                pcm[i * 2] = (sample and 0xFF).toByte()
                pcm[i * 2 + 1] = ((sample shr 8) and 0xFF).toByte()
            }
            val rms = (sqrt(sumOfSquares / count) / 32768.0).toFloat().coerceIn(0f, 1f)
            onFrame(pcm, rms)
        }
    }

    companion object {
        private const val TAG = "AudioCapture"
        private const val SAMPLE_RATE = 16_000
        private const val CHANNEL_CONFIG = AudioFormat.CHANNEL_IN_MONO
        private const val ENCODING = AudioFormat.ENCODING_PCM_16BIT
        private const val FRAME_SAMPLES = 640 // 40 ms at 16 kHz
        private const val STOP_JOIN_TIMEOUT_MS = 500L
    }
}
