/* Real-time AV1 through the libaom in WebRTC's static archive. */
#include "aom/aom_encoder.h"
#include "aom/aomcx.h"
#include <limits.h>
#include <stdlib.h>
#include <string.h>

struct yapfast_aom {
    aom_codec_ctx_t codec;
    aom_codec_enc_cfg_t config;
    const void* packet;
    size_t size;
};

void yapfast_aom_free(struct yapfast_aom* encoder) {
    aom_codec_destroy(&encoder->codec);
    free(encoder);
}

struct yapfast_aom* yapfast_aom_new(unsigned width, unsigned height, unsigned fps, unsigned kbps, unsigned threads) {
    aom_codec_iface_t* av1 = aom_codec_av1_cx();
    aom_codec_enc_cfg_t config;
    if (!fps || !kbps || aom_codec_enc_config_default(av1, &config, AOM_USAGE_REALTIME))
        return NULL;
    config.g_w = width;
    config.g_h = height;
    config.g_threads = threads;
    config.g_timebase = (aom_rational_t){1, 90000};
    config.g_lag_in_frames = 0;
    config.g_error_resilient = AOM_ERROR_RESILIENT_DEFAULT;
    config.rc_end_usage = AOM_CBR;
    config.rc_target_bitrate = kbps;
    config.rc_dropframe_thresh = 0;
    config.kf_mode = AOM_KF_DISABLED;
    struct yapfast_aom* encoder = calloc(1, sizeof *encoder);
    if (!encoder)
        return NULL;
    if (aom_codec_enc_init(&encoder->codec, av1, &config, 0)) {
        free(encoder);
        return NULL;
    }
    if (aom_codec_control(&encoder->codec, AOME_SET_CPUUSED, 10) ||
        aom_codec_control(&encoder->codec, AV1E_SET_TUNE_CONTENT, AOM_CONTENT_SCREEN) ||
        aom_codec_control(&encoder->codec, AV1E_SET_ROW_MT, 1)) {
        yapfast_aom_free(encoder);
        return NULL;
    }
    encoder->config = config;
    return encoder;
}

long yapfast_aom_encode(struct yapfast_aom* encoder, const unsigned char* y, int ys, const unsigned char* u, int us,
                        const unsigned char* v, int vs, long long pts, unsigned long duration, int key, int* is_key) {
    unsigned w = encoder->config.g_w, h = encoder->config.g_h;
    aom_image_t image = {
        .fmt = AOM_IMG_FMT_I420,
        .w = w,
        .h = h,
        .bit_depth = 8,
        .d_w = w,
        .d_h = h,
        .r_w = w,
        .r_h = h,
        .bps = 12,
        .x_chroma_shift = 1,
        .y_chroma_shift = 1,
        .planes = {(unsigned char*)y, (unsigned char*)u, (unsigned char*)v},
        .stride = {ys, us, vs},
    };
    encoder->packet = NULL;
    encoder->size = 0;
    if (aom_codec_encode(&encoder->codec, &image, pts, duration, key ? AOM_EFLAG_FORCE_KF : 0))
        return -1;
    aom_codec_iter_t iterator = NULL;
    const aom_codec_cx_pkt_t* packet;
    while ((packet = aom_codec_get_cx_data(&encoder->codec, &iterator))) {
        if (packet->kind != AOM_CODEC_CX_FRAME_PKT)
            continue;
        if (packet->data.frame.sz > LONG_MAX)
            return -1;
        // With zero lag there is one frame per encode. Keep its bytes
        // borrowed until drain, before making any further libaom calls.
        encoder->packet = packet->data.frame.buf;
        encoder->size = packet->data.frame.sz;
        *is_key = (packet->data.frame.flags & AOM_FRAME_IS_KEY) != 0;
        return (long)encoder->size;
    }
    return 0;
}

long yapfast_aom_drain(struct yapfast_aom* encoder, unsigned char* out, size_t capacity) {
    if (!encoder->packet || capacity < encoder->size)
        return -1;
    memcpy(out, encoder->packet, encoder->size);
    encoder->packet = NULL;
    return (long)encoder->size;
}

int yapfast_aom_set_bitrate(struct yapfast_aom* encoder, unsigned kbps) {
    aom_codec_enc_cfg_t config = encoder->config;
    config.rc_target_bitrate = kbps;
    int result = aom_codec_enc_config_set(&encoder->codec, &config);
    if (!result)
        encoder->config = config;
    return result;
}
