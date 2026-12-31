/* Hardware decoding for watched Go Live streams, through
 * FFmpeg's D3D11VA and VA-API hwaccels in vendor/ffmpeg-src (H264, HEVC, AV1).
 *
 * On Linux uses the same render-node / libva-driver table as hwenc.c so AMD, Intel,
 * virtio-gpu and Apple silicon (asahi/aurora -> v4l2_request) work out of
 * the box.
 *
 * Pictures come out as NV12 (v == NULL, v_stride == 0) or I420 planes that
 * stay valid until the next call on the decoder. Return codes match decode.c:
 *   2  : shared target ready (yapfast_hwdec_output only)
 *   1  : picture ready
 *   0  : decoder needs more input (EAGAIN)
 *  -1  : transient frame error (e.g. missing keyframe / packet loss)
 *  -2  : hardware decode unsupported for this stream -> caller falls back
 *        to software decoding
 *  -3  : out of memory
 */
#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef __linux__
#include <unistd.h>
#endif

#ifdef _WIN32
#define COBJMACROS
#include <d3d11_3.h>
#include "libavutil/hwcontext_d3d11va.h"
#endif
#include "libavcodec/avcodec.h"
#include "libavutil/hwcontext.h"

enum {
    YAPFAST_HWDEC_H264 = 0,
    YAPFAST_HWDEC_HEVC = 1,
    YAPFAST_HWDEC_AV1 = 2,
};

enum { MAX_SIDE = 8192 };

struct shared_target;
#ifdef _WIN32
#include "shared_video.h"
/* The watch worker owns a private, single-threaded FFmpeg device. The Rust
 * picture borrows this mapping until the next decode or decoder teardown. */
struct readback {
    ID3D11DeviceContext3* context;
    ID3D11Texture2D* texture;
    HANDLE ready;
    UINT width;
    UINT height;
    int mapped;
};

static void unmap(struct readback* r) {
    if (r->mapped) {
        ID3D11DeviceContext3_Unmap(r->context, (ID3D11Resource*)r->texture, 0);
        r->mapped = 0;
    }
}

static void close_readback(struct readback* r) {
    unmap(r);
    if (r->texture)
        ID3D11Texture2D_Release(r->texture);
    if (r->context)
        ID3D11DeviceContext3_Release(r->context);
    if (r->ready)
        CloseHandle(r->ready);
}
#endif

struct yapfast_hwdec {
    AVCodecContext* context;
    AVBufferRef* device;
    AVPacket* packet;
    AVFrame* hw_frame;
#ifdef _WIN32
    struct readback readback;
    struct video_processor video;
#else
    AVFrame* sw_frame;
#endif
    unsigned char* padded;
    size_t padded_size;
    int rejected;
};

/* Same layout as decode.c / picture.c. For NV12, v is NULL and v_stride is 0,
 * with interleaved UV in u / u_stride. */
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

#ifdef _WIN32
static int output_frame(struct yapfast_hwdec* decoder, AVFrame* frame, struct yapfast_picture* picture,
                        const struct shared_target* target) {
    struct readback* r = &decoder->readback;
    if (!frame->hw_frames_ctx || !frame->data[0])
        return -2;
    AVHWFramesContext* frames = (AVHWFramesContext*)frame->hw_frames_ctx->data;
    AVD3D11VADeviceContext* device = frames->device_ctx->hwctx;
    ID3D11Texture2D* source = (ID3D11Texture2D*)frame->data[0];
    D3D11_TEXTURE2D_DESC desc;
    ID3D11Texture2D_GetDesc(source, &desc);
    if (desc.Format != DXGI_FORMAT_NV12 || desc.Width < (UINT)frame->width ||
        desc.Height < (UINT)frame->height || (uintptr_t)frame->data[1] >= desc.ArraySize)
        return -2;

    if (!r->context) {
        if (FAILED(ID3D11DeviceContext_QueryInterface(device->device_context, &IID_ID3D11DeviceContext3,
                                                     (void**)&r->context)))
            return -2;
        r->ready = CreateEventW(NULL, FALSE, FALSE, NULL);
        if (!r->ready)
            return -2;
    }

    if (present_video(&decoder->video, device, frame, target, 0, 0)) {
        /* Publish only after the processor has finished writing. */
        ID3D11DeviceContext3_Flush1(r->context, D3D11_CONTEXT_TYPE_ALL, r->ready);
        if (WaitForSingleObject(r->ready, 100) != WAIT_OBJECT_0)
            return -2;
        return 2;
    }

    if (r->width != desc.Width || r->height != desc.Height) {
        if (r->texture)
            ID3D11Texture2D_Release(r->texture);
        r->texture = NULL;
        desc.ArraySize = 1;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (FAILED(ID3D11Device_CreateTexture2D(device->device, &desc, NULL, &r->texture)))
            return -2;
        r->width = desc.Width;
        r->height = desc.Height;
    }

    ID3D11Resource* staging = (ID3D11Resource*)r->texture;
    ID3D11DeviceContext3_CopySubresourceRegion(r->context, staging, 0, 0, 0, 0,
                                               (ID3D11Resource*)source, (UINT)(uintptr_t)frame->data[1], NULL);
    /* Sleep while the GPU finishes instead of letting Map spin in the driver. */
    ID3D11DeviceContext3_Flush1(r->context, D3D11_CONTEXT_TYPE_ALL, r->ready);
    /* Bound a stalled device and switch to software on failure. */
    if (WaitForSingleObject(r->ready, 100) != WAIT_OBJECT_0)
        return -2;
    D3D11_MAPPED_SUBRESOURCE map;
    if (FAILED(ID3D11DeviceContext3_Map(r->context, staging, 0, D3D11_MAP_READ, 0, &map)))
        return -2;
    r->mapped = 1;
    *picture = (struct yapfast_picture){
        .width = frame->width,
        .height = frame->height,
        .y = map.pData,
        /* UV follows the allocated luma rows, including codec padding. */
        .u = (const unsigned char*)map.pData + (size_t)map.RowPitch * desc.Height,
        .y_stride = (int)map.RowPitch,
        .u_stride = (int)map.RowPitch,
    };
    return 1;
}
#endif

#ifdef __linux__
static const char* const VA_DRIVERS[][4] = {
    {"amdgpu", "radeonsi", NULL},
    {"radeon", "r600", NULL},
    {"i915", "iHD", "i965"},
    {"xe", "iHD", NULL},
    {"virtio_gpu", "virtio_gpu", NULL},
    {"asahi", "v4l2_request", NULL},
    {"aurora", "v4l2_request", NULL},
};

static void kernel_driver(int n, char* name, size_t size) {
    name[0] = 0;
    char link[64], target[256];
    snprintf(link, sizeof link, "/sys/class/drm/renderD%d/device/driver", 128 + n);
    ssize_t length = readlink(link, target, sizeof target - 1);
    if (length <= 0)
        return;
    target[length] = 0;
    const char* base = strrchr(target, '/');
    base = base ? base + 1 : target;
    if (strlen(base) < size)
        memcpy(name, base, strlen(base) + 1);
}

#define HW_DEVICE AV_HWDEVICE_TYPE_VAAPI
#define HW_FORMAT AV_PIX_FMT_VAAPI
#elif defined(_WIN32)
#define HW_DEVICE AV_HWDEVICE_TYPE_D3D11VA
#define HW_FORMAT AV_PIX_FMT_D3D11
#endif

static enum AVPixelFormat choose_hw_format(AVCodecContext* ctx, const enum AVPixelFormat* pix_fmts) {
    struct yapfast_hwdec* dec = (struct yapfast_hwdec*)ctx->opaque;
    for (const enum AVPixelFormat* p = pix_fmts; *p != AV_PIX_FMT_NONE; p++) {
        if (*p == HW_FORMAT)
            return HW_FORMAT;
    }
    /* Do not silently drop to un-accelerated software decoding inside
     * vendor/ffmpeg-src: signal the caller to switch to the fast software
     * decoder (libwebrtc / dav1d) instead. */
    if (dec)
        dec->rejected = 1;
    return AV_PIX_FMT_NONE;
}

static int codec_supports_hw(const AVCodec* codec) {
    for (int i = 0;; i++) {
        const AVCodecHWConfig* cfg = avcodec_get_hw_config(codec, i);
        if (!cfg)
            return 0;
        if ((cfg->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX) && cfg->device_type == HW_DEVICE) {
            return 1;
        }
    }
}

static enum AVCodecID to_av_codec(int codec_id) {
    switch (codec_id) {
        case YAPFAST_HWDEC_H264:
            return AV_CODEC_ID_H264;
        case YAPFAST_HWDEC_HEVC:
            return AV_CODEC_ID_HEVC;
        case YAPFAST_HWDEC_AV1:
            return AV_CODEC_ID_AV1;
        default:
            return AV_CODEC_ID_NONE;
    }
}

void yapfast_hwdec_free(struct yapfast_hwdec* decoder) {
    if (!decoder)
        return;
#ifdef _WIN32
    close_processor(&decoder->video);
    close_readback(&decoder->readback);
#else
    av_frame_free(&decoder->sw_frame);
#endif
    avcodec_free_context(&decoder->context);
    av_packet_free(&decoder->packet);
    av_frame_free(&decoder->hw_frame);
    av_buffer_unref(&decoder->device);
    free(decoder->padded);
    free(decoder);
}

static struct yapfast_hwdec* open_hwdec(int codec_id, const uint8_t* extra, int size, int file) {
    /* The caller reports decode errors through Yapfast's logger. */
    av_log_set_level(AV_LOG_QUIET);
    enum AVCodecID av_id = to_av_codec(codec_id);
    if (av_id == AV_CODEC_ID_NONE)
        return NULL;
    const AVCodec* codec = avcodec_find_decoder(av_id);
    if (!codec || !codec_supports_hw(codec))
        return NULL;

    AVBufferRef* device = NULL;
#ifdef _WIN32
    if (av_hwdevice_ctx_create(&device, HW_DEVICE, NULL, NULL, 0) < 0)
        return NULL;
#else
    for (int n = 0; n < 8 && !device; n++) {
        char kernel[32], path[32];
        kernel_driver(n, kernel, sizeof kernel);
        if (!kernel[0])
            continue;
        snprintf(path, sizeof path, "/dev/dri/renderD%d", 128 + n);
        for (size_t i = 0; i < sizeof VA_DRIVERS / sizeof *VA_DRIVERS && !device; i++) {
            if (strcmp(kernel, VA_DRIVERS[i][0]))
                continue;
            for (const char* const* driver = VA_DRIVERS[i] + 1; *driver && !device; driver++) {
                AVDictionary* options = NULL;
                av_dict_set(&options, "driver", *driver, 0);
                int ret = av_hwdevice_ctx_create(&device, HW_DEVICE, path, options, 0);
                av_dict_free(&options);
                if (ret < 0)
                    device = NULL;
            }
        }
    }
    if (!device)
        return NULL;
#endif

    struct yapfast_hwdec* decoder = calloc(1, sizeof *decoder);
    if (!decoder) {
        av_buffer_unref(&device);
        return NULL;
    }
    decoder->device = device;
    decoder->context = avcodec_alloc_context3(codec);
    decoder->packet = av_packet_alloc();
    decoder->hw_frame = av_frame_alloc();
#ifndef _WIN32
    decoder->sw_frame = av_frame_alloc();
    if (!decoder->sw_frame) {
        yapfast_hwdec_free(decoder);
        return NULL;
    }
#endif
    if (!decoder->context || !decoder->packet || !decoder->hw_frame) {
        yapfast_hwdec_free(decoder);
        return NULL;
    }

    decoder->context->opaque = decoder;
    decoder->context->get_format = choose_hw_format;
    decoder->context->hw_device_ctx = av_buffer_ref(device);
    if (!decoder->context->hw_device_ctx) {
        yapfast_hwdec_free(decoder);
        return NULL;
    }
    /* Hardware decode runs on the media engine; single-threaded FFmpeg front-end
     * keeps latency minimal and avoids frame-threading issues with VA-API drivers. */
    decoder->context->thread_count = 1;
    decoder->context->max_pixels = (int64_t)MAX_SIDE * MAX_SIDE;
    if (file) {
        /* The player may keep eight reordered pictures and the caller
         * may still be presenting one when the decoder resumes. */
        decoder->context->extra_hw_frames = 9;
        if (size > 0) {
            uint8_t* padded = av_mallocz((size_t)size + AV_INPUT_BUFFER_PADDING_SIZE);
            if (!padded) {
                yapfast_hwdec_free(decoder);
                return NULL;
            }
            memcpy(padded, extra, size);
            decoder->context->extradata = padded;
            decoder->context->extradata_size = size;
        }
    } else {
        decoder->context->flags |= AV_CODEC_FLAG_LOW_DELAY;
    }

    if (avcodec_open2(decoder->context, codec, NULL) < 0) {
        yapfast_hwdec_free(decoder);
        return NULL;
    }
    return decoder;
}

struct yapfast_hwdec* yapfast_hwdec_new(int codec_id) {
    return open_hwdec(codec_id, NULL, 0, 0);
}

#include "file_output.h"

static int is_fatal_hw_err(int err) {
    return err == AVERROR(ENOSYS) || err == AVERROR(ENODEV)
#ifdef EOPNOTSUPP
           || err == AVERROR(EOPNOTSUPP)
#endif
        ;
}

int yapfast_hwdec_output(struct yapfast_hwdec* decoder, const unsigned char* data, size_t size,
                         struct yapfast_picture* picture, const struct shared_target* target) {
#ifndef _WIN32
    (void)target;
#endif
    if (!decoder || size > INT_MAX - AV_INPUT_BUFFER_PADDING_SIZE)
        return -1;
    if (decoder->rejected)
        return -2;

#ifdef _WIN32
    unmap(&decoder->readback);
#endif
    size_t needed = size + AV_INPUT_BUFFER_PADDING_SIZE;
    if (decoder->padded_size < needed) {
        unsigned char* grown = realloc(decoder->padded, needed);
        if (!grown)
            return -3;
        decoder->padded = grown;
        decoder->padded_size = needed;
    }
    memcpy(decoder->padded, data, size);
    memset(decoder->padded + size, 0, AV_INPUT_BUFFER_PADDING_SIZE);
    decoder->packet->data = decoder->padded;
    decoder->packet->size = (int)size;

    int have_drained = 0;
    int sent = avcodec_send_packet(decoder->context, decoder->packet);
    if (sent == AVERROR(EAGAIN)) {
        /* Drain one queued frame so send_packet can accept this packet; keep it
         * in hw_frame in case the second receive_frame returns EAGAIN. */
        av_frame_unref(decoder->hw_frame);
        if (avcodec_receive_frame(decoder->context, decoder->hw_frame) == 0) {
            have_drained = 1;
        }
        sent = avcodec_send_packet(decoder->context, decoder->packet);
    }
    if (decoder->rejected || is_fatal_hw_err(sent)) {
        decoder->rejected = 1;
        return -2;
    }
    if (sent < 0 && !have_drained)
        return -1;

    int received = 0;
    if (!have_drained) {
        av_frame_unref(decoder->hw_frame);
        received = avcodec_receive_frame(decoder->context, decoder->hw_frame);
        if (decoder->rejected || is_fatal_hw_err(received)) {
            decoder->rejected = 1;
            return -2;
        }
        if (received == AVERROR(EAGAIN))
            return 0;
        if (received < 0)
            return -1;
    }

    AVFrame* frame = decoder->hw_frame;
    if (frame->format != HW_FORMAT || frame->width <= 0 || frame->height <= 0 ||
        frame->width > MAX_SIDE || frame->height > MAX_SIDE) {
        decoder->rejected = 1;
        return -2;
    }
#ifdef _WIN32
    int result = output_frame(decoder, frame, picture, target);
    decoder->rejected = result < 0;
    return result;
#else
    av_frame_unref(decoder->sw_frame);
    if (av_hwframe_transfer_data(decoder->sw_frame, frame, 0) < 0) {
        decoder->rejected = 1;
        return -2;
    }
    frame = decoder->sw_frame;
    if (frame->format == AV_PIX_FMT_NV12) {
        picture->width = frame->width;
        picture->height = frame->height;
        picture->y = frame->data[0];
        picture->u = frame->data[1];
        picture->v = NULL;
        picture->y_stride = frame->linesize[0];
        picture->u_stride = frame->linesize[1];
        picture->v_stride = 0;
        return 1;
    }

    if (frame->format == AV_PIX_FMT_YUV420P || frame->format == AV_PIX_FMT_YUVJ420P) {
        picture->width = frame->width;
        picture->height = frame->height;
        picture->y = frame->data[0];
        picture->u = frame->data[1];
        picture->v = frame->data[2];
        picture->y_stride = frame->linesize[0];
        picture->u_stride = frame->linesize[1];
        picture->v_stride = frame->linesize[2];
        return 1;
    }

    /* Unsupported transferred format (e.g. P010 10-bit); let software decoder handle it. */
    decoder->rejected = 1;
    return -2;
#endif
}

int yapfast_hwdec_decode(struct yapfast_hwdec* decoder, const unsigned char* data, size_t size,
                         struct yapfast_picture* picture) {
    return yapfast_hwdec_output(decoder, data, size, picture, NULL);
}
