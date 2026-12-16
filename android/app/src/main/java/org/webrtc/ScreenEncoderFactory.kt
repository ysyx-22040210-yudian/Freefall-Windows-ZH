package org.webrtc

import android.media.MediaCodecList

/**
 * WebRTC filters out Android's software AVC encoder. On software-only devices
 * (including emulators), fall back to its package-private MediaCodec adapter.
 */
internal class ScreenEncoderFactory : VideoEncoderFactory {
    private val native = DefaultVideoEncoderFactory(null, false, false)
    private val fallback by lazy {
        if (native.supportedCodecs.any { it.name.equals("H264", true) }) return@lazy null
        MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstNotNullOfOrNull { codec ->
            if (!codec.isEncoder || !MediaCodecUtils.codecSupportsType(codec, VideoCodecMimeType.H264)) {
                return@firstNotNullOfOrNull null
            }
            val format =
                MediaCodecUtils.selectColorFormat(
                    MediaCodecUtils.ENCODER_COLOR_FORMATS,
                    codec.getCapabilitiesForType("video/avc"),
                ) ?: return@firstNotNullOfOrNull null
            codec.name to format
        }
    }

    override fun getSupportedCodecs(): Array<VideoCodecInfo> =
        if (fallback != null) arrayOf(H264Utils.DEFAULT_H264_BASELINE_PROFILE_CODEC) else native.supportedCodecs

    override fun createEncoder(info: VideoCodecInfo): VideoEncoder? {
        val (name, format) = fallback ?: return native.createEncoder(info)
        if (!info.name.equals("H264", true)) return null
        return HardwareVideoEncoder(
            MediaCodecWrapperFactoryImpl(),
            name,
            VideoCodecMimeType.H264,
            null,
            format,
            info.params,
            10,
            0,
            BaseBitrateAdjuster(),
            null,
        )
    }
}
