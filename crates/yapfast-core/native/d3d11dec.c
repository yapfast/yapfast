/* Go Live hardware decoding through FFmpeg's D3D11VA backend. */
#include "libavcodec/avcodec.h"
#include "libavutil/hwcontext.h"

#include <limits.h>
#include <stdlib.h>
#include <string.h>

enum { MAX_SIDE = 8192 };

struct yapfast_picture {
    int width;
    int height;
    const unsigned char* y;
    const unsigned char* u;
    const unsigned char* v;
    int y_stride;
    int u_stride;
    int v_stride;
};

struct yapfast_d3d11dec {
    AVCodecContext* context;
    AVFrame* surface;
    AVFrame* host;
    AVPacket* packet;
    unsigned char* chroma;
    size_t chroma_capacity;
    unsigned without_output;
};

static enum AVPixelFormat gpu_format(AVCodecContext* context, const enum AVPixelFormat* formats) {
    (void)context;
    for (; *formats != AV_PIX_FMT_NONE; ++formats)
        if (*formats == AV_PIX_FMT_D3D11)
            return *formats;
    return AV_PIX_FMT_NONE;
}

void yapfast_d3d11dec_free(struct yapfast_d3d11dec* decoder) {
    if (!decoder)
        return;
    av_frame_free(&decoder->surface);
    av_frame_free(&decoder->host);
    av_packet_free(&decoder->packet);
    avcodec_free_context(&decoder->context);
    free(decoder->chroma);
    free(decoder);
}

struct yapfast_d3d11dec* yapfast_d3d11dec_new(int codec) {
    const enum AVCodecID codecs[] = {AV_CODEC_ID_NONE, AV_CODEC_ID_H264, AV_CODEC_ID_HEVC, AV_CODEC_ID_AV1};
    if (codec < 1 || codec > 3)
        return NULL;
    const AVCodec* implementation = avcodec_find_decoder(codecs[codec]);
    if (!implementation)
        return NULL;
    struct yapfast_d3d11dec* decoder = calloc(1, sizeof *decoder);
    if (!decoder)
        return NULL;
    decoder->context = avcodec_alloc_context3(implementation);
    decoder->surface = av_frame_alloc();
    decoder->host = av_frame_alloc();
    decoder->packet = av_packet_alloc();
    AVCodecContext* context = decoder->context;
    if (!context || !decoder->surface || !decoder->host || !decoder->packet ||
        av_hwdevice_ctx_create(&context->hw_device_ctx, AV_HWDEVICE_TYPE_D3D11VA, NULL, NULL, 0) < 0) {
        yapfast_d3d11dec_free(decoder);
        return NULL;
    }
    context->get_format = gpu_format;
    context->thread_count = 1;
    context->max_pixels = (int64_t)MAX_SIDE * MAX_SIDE;
    context->flags |= AV_CODEC_FLAG_LOW_DELAY;
    context->apply_cropping = 0;
    if (avcodec_open2(context, implementation, NULL) < 0) {
        yapfast_d3d11dec_free(decoder);
        return NULL;
    }
    return decoder;
}

static int reserve(unsigned char** buffer, size_t* capacity, size_t size) {
    if (size <= *capacity)
        return 1;
    unsigned char* grown = realloc(*buffer, size);
    if (!grown)
        return 0;
    *buffer = grown;
    *capacity = size;
    return 1;
}

int yapfast_d3d11dec_decode(struct yapfast_d3d11dec* decoder, const unsigned char* data, size_t size,
                            struct yapfast_picture* picture) {
    if (!size || size > INT_MAX - AV_INPUT_BUFFER_PADDING_SIZE || av_new_packet(decoder->packet, (int)size) < 0)
        return -1;
    memcpy(decoder->packet->data, data, size);
    int sent = avcodec_send_packet(decoder->context, decoder->packet);
    av_packet_unref(decoder->packet);
    if (sent < 0)
        return -1;
    AVFrame* surface = decoder->surface;
    int received = avcodec_receive_frame(decoder->context, surface);
    if (received == AVERROR(EAGAIN))
        return ++decoder->without_output >= 32 ? -1 : 0;
    if (received < 0)
        return -1;

    int result = -1;
    int width = surface->width, height = surface->height;
    if (surface->format != AV_PIX_FMT_D3D11 || !surface->hw_frames_ctx || width <= 0 || height <= 0 ||
        width > MAX_SIDE || height > MAX_SIDE || surface->crop_left || surface->crop_top ||
        surface->crop_right >= (size_t)width || surface->crop_bottom >= (size_t)height)
        goto finish;
    const AVHWFramesContext* frames = (const AVHWFramesContext*)surface->hw_frames_ctx->data;
    if (frames->sw_format != AV_PIX_FMT_NV12)
        goto finish;
    AVFrame* host = decoder->host;
    if (!host->buf[0] || host->width != width || host->height != height) {
        av_frame_unref(host);
        host->format = AV_PIX_FMT_NV12;
        host->width = width;
        host->height = height;
        if (av_frame_get_buffer(host, 0) < 0)
            goto finish;
    }
    if (av_hwframe_transfer_data(host, surface, 0) < 0)
        goto finish;

    width -= (int)surface->crop_right;
    height -= (int)surface->crop_bottom;
    int chroma_width = (width + 1) / 2, chroma_height = (height + 1) / 2;
    size_t plane_size = (size_t)chroma_width * chroma_height;
    if (!reserve(&decoder->chroma, &decoder->chroma_capacity, 2 * plane_size))
        goto finish;
    unsigned char *u = decoder->chroma, *v = u + plane_size;
    for (int row = 0; row < chroma_height; ++row) {
        const unsigned char* uv = host->data[1] + (size_t)row * host->linesize[1];
        for (int col = 0; col < chroma_width; ++col) {
            u[(size_t)row * chroma_width + col] = uv[2 * col];
            v[(size_t)row * chroma_width + col] = uv[2 * col + 1];
        }
    }
    *picture =
        (struct yapfast_picture){width, height, host->data[0], u, v, host->linesize[0], chroma_width, chroma_width};
    decoder->without_output = 0;
    result = 1;

finish:
    av_frame_unref(surface);
    return result;
}
