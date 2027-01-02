/* Hardware encoding for Go Live, through FFmpeg's encoders in
 * vendor/ffmpeg-src: NVIDIA's NVENC, then AMD's AMF on Windows and VA-API
 * (AMD and Intel) on Linux.
 * The same interface as h264.c, so Rust drives both alike: I420 frames in,
 * Annex B access units out, each NAL unit after a start code. Opening tries
 * each encoder in turn and says which one opened, or why none did.
 *
 * Settings, as measured on screen recordings and games
 * (docs/discord/go-live.md):
 * low-latency tuning, no B-frames, a frame out for each frame in, the
 * bitrate capped over half a second without padding a calm screen, H264's
 * Main profile, and parameter sets before each IDR. */
#define _POSIX_C_SOURCE 200809L
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef __linux__
#include <unistd.h>
#endif

#ifdef _WIN32
#define COBJMACROS
#include "libavutil/hwcontext_d3d11va.h"
struct desktop;
long yapfast_capture_open(ID3D11Device* device, uintptr_t id, _Bool window, unsigned width, unsigned height,
                          unsigned fps, struct desktop** out);
void yapfast_capture_close(struct desktop* capture);
long yapfast_capture_blit(struct desktop* capture, ID3D11Texture2D* target);
#endif

#include "libavcodec/avcodec.h"
#include "libavutil/hwcontext.h"
#include "libavutil/opt.h"
#include "libavutil/time.h"
#include "libyuv/convert.h"
#include "libyuv/convert_from_argb.h"
#include "libyuv/scale.h"

/* The codecs, as Rust numbers them. */
enum { CODEC_H264, CODEC_HEVC, CODEC_AV1 };

struct yapfast_hwenc {
    AVCodecContext* codec;
#ifdef _WIN32
    struct desktop* capture;
#endif
    /* VA-API's device, and the frame its encoder reads, on the GPU. */
    AVBufferRef* device;
    AVFrame* surface;
    /* The frame handed over, in memory: I420 for NVENC, NV12 for VA-API. */
    AVFrame* frame;
    AVPacket* packet;
    int64_t index;
    /* AMF hands a frame back a little after taking it, and is polled for it. */
    int poll;
    /* The access unit the last frame produced, kept until Rust copies it into
     * the buffer it holds: encoding the picture again to get it into a larger
     * buffer would send a frame referencing one the receiver never got. A frame
     * is one packet, which is held by its own reference, so the unit is copied
     * once, straight into what is sent; only a frame that came out as several
     * packets is gathered into `staged`, which then holds one frame's worth. */
    AVPacket* held;
    int holding;
    unsigned char* staged;
    size_t staged_capacity;
    size_t staged_size;
};

/* Keeps `size` bytes of `bytes`, at `at` into the staged access unit, for Rust
 * to copy out. The buffer grows to the largest frame seen and no further, so a
 * stream asks for memory only until its frames settle. Returns 0 when memory
 * ran out. */
static int stage(struct yapfast_hwenc* h, size_t at, const unsigned char* bytes, size_t size) {
    if (at + size > h->staged_capacity) {
        unsigned char* larger = realloc(h->staged, at + size);
        if (!larger)
            return 0;
        h->staged = larger;
        h->staged_capacity = at + size;
    }
    memcpy(h->staged + at, bytes, size);
    return 1;
}

/* FFmpeg's first error on this thread during an open or encode operation. */
static _Thread_local char first_error[160];
static _Thread_local const char* encode_stage;

static void keep_error(void* context, int level, const char* format, va_list args) {
    (void)context;
    if (level > AV_LOG_ERROR || first_error[0])
        return;
    vsnprintf(first_error, sizeof first_error, format, args);
    size_t length = strlen(first_error);
    if (length && first_error[length - 1] == '\n')
        first_error[length - 1] = 0;
}

/* Read immediately after a failed encode on the same thread. */
void yapfast_hwenc_error(int code, char* report, size_t size) {
    if (!first_error[0])
        av_strerror(code, first_error, sizeof first_error);
    snprintf(report, size, "%s: %s", encode_stage, first_error);
}

static void set_rate(AVCodecContext* codec, unsigned kbps) {
    codec->bit_rate = (int64_t)kbps * 1000;
    codec->rc_max_rate = (int64_t)kbps * 1000;
    codec->rc_buffer_size = (int)(kbps * 500);
}

static void close_encoder(struct yapfast_hwenc* h) {
#ifdef _WIN32
    yapfast_capture_close(h->capture);
    h->capture = NULL;
#endif
    avcodec_free_context(&h->codec);
    av_frame_free(&h->surface);
    av_frame_free(&h->frame);
    av_packet_free(&h->packet);
    av_packet_free(&h->held);
    h->holding = 0;
    av_buffer_unref(&h->device);
    free(h->staged);
    h->staged = NULL;
    h->staged_capacity = h->staged_size = 0;
}

/* A render node for VA-API, and the libva driver for it. */
struct va_device {
    const char *path, *driver;
};

/* VA-API's device and a pool of NV12 surfaces for the encoder to read. */
static int open_vaapi(struct yapfast_hwenc* h, AVCodecContext* codec, struct va_device device) {
    AVDictionary* options = NULL;
    av_dict_set(&options, "driver", device.driver, 0);
    int ret = av_hwdevice_ctx_create(&h->device, AV_HWDEVICE_TYPE_VAAPI, device.path, options, 0);
    av_dict_free(&options);
    if (ret < 0)
        return ret;
    AVBufferRef* frames = av_hwframe_ctx_alloc(h->device);
    if (!frames)
        return AVERROR(ENOMEM);
    AVHWFramesContext* pool = (AVHWFramesContext*)frames->data;
    pool->format = AV_PIX_FMT_VAAPI;
    pool->sw_format = AV_PIX_FMT_NV12;
    pool->width = codec->width;
    pool->height = codec->height;
    pool->initial_pool_size = 2;
    ret = av_hwframe_ctx_init(frames);
    if (ret >= 0)
        codec->hw_frames_ctx = av_buffer_ref(frames);
    av_buffer_unref(&frames);
    if (ret < 0)
        return ret;
    h->surface = av_frame_alloc();
    return h->surface ? 0 : AVERROR(ENOMEM);
}

static int open_encoder(struct yapfast_hwenc* h, const AVCodec* found, struct va_device device, unsigned codec_id,
                        unsigned width, unsigned height, unsigned fps, unsigned kbps, unsigned high_quality) {
    int vaapi = device.path != NULL, amf = strstr(found->name, "_amf") != NULL;
    AVCodecContext* codec = h->codec = avcodec_alloc_context3(found);
    if (!codec)
        return AVERROR(ENOMEM);
    codec->width = (int)width;
    codec->height = (int)height;
    codec->time_base = (AVRational){1, (int)fps};
    codec->framerate = (AVRational){(int)fps, 1};
    /* A new viewer waits at most this long for a picture. */
    codec->gop_size = (int)fps * 3;
    codec->max_b_frames = 0;
    codec->pix_fmt = vaapi ? AV_PIX_FMT_VAAPI : amf ? AV_PIX_FMT_NV12 : AV_PIX_FMT_YUV420P;
#ifdef _WIN32
    if (h->capture) {
        codec->pix_fmt = AV_PIX_FMT_D3D11;
        codec->hw_frames_ctx = av_hwframe_ctx_alloc(h->device);
        if (!codec->hw_frames_ctx)
            return AVERROR(ENOMEM);
        AVHWFramesContext* frames = (AVHWFramesContext*)codec->hw_frames_ctx->data;
        frames->format = AV_PIX_FMT_D3D11;
        frames->sw_format = AV_PIX_FMT_NV12;
        frames->width = codec->width;
        frames->height = codec->height;
        AVD3D11VAFramesContext* d3d = frames->hwctx;
        d3d->BindFlags = D3D11_BIND_RENDER_TARGET;
        int init = av_hwframe_ctx_init(codec->hw_frames_ctx);
        if (init < 0)
            return init;
    }
#endif
    /* libyuv converts captured pixels with BT.601's limited range. */
    codec->color_primaries = AVCOL_PRI_SMPTE170M;
    codec->color_trc = AVCOL_TRC_SMPTE170M;
    codec->colorspace = AVCOL_SPC_SMPTE170M;
    codec->color_range = AVCOL_RANGE_MPEG;
    set_rate(codec, kbps);
    if (codec_id == CODEC_H264)
        codec->profile = AV_PROFILE_H264_MAIN;
    void* options = codec->priv_data;
    int ret = 0;
    if (vaapi) {
        if (high_quality)
            codec->compression_level = 1;
        av_opt_set(options, "rc_mode", "VBR", 0);
        av_opt_set_int(options, "async_depth", 1, 0);
        ret = open_vaapi(h, codec, device);
        if (ret < 0)
            return ret;
    } else if (amf) {
        /* Or FFmpeg holds each frame's packet back until the next frame. */
        codec->flags |= AV_CODEC_FLAG_LOW_DELAY;
        av_opt_set(options, "usage", "lowlatency", 0);
        av_opt_set(options, "quality", high_quality ? "quality" : "balanced", 0);
        av_opt_set(options, "rc", "vbr_peak", 0);
        av_opt_set_int(options, "enforce_hrd", 1, 0);
        av_opt_set_int(options, "filler_data", 0, 0);
        av_opt_set_int(options, "async_depth", 1, 0);
        av_opt_set_int(options, "forced_idr", 1, 0);
        av_opt_set_int(options, "aud", 0, 0);
        if (codec_id == CODEC_AV1) {
            av_opt_set(options, "latency", "real_time", 0);
            av_opt_set(options, "header_insertion_mode", "frame", 0);
            av_opt_set_int(options, "bf", 0, 0);
        } else {
            av_opt_set_int(options, "latency", 1, 0);
        }
        if (codec_id == CODEC_HEVC)
            av_opt_set(options, "header_insertion_mode", "idr", 0);
        if (codec_id == CODEC_H264) {
            av_opt_set(options, "profile", "main", 0);
            av_opt_set_int(options, "bf", 0, 0);
            av_opt_set_int(options, "header_spacing", codec->gop_size, 0);
        }
        h->poll = 1;
    } else {
        av_opt_set(options, "preset", high_quality ? "p5" : "p4", 0);
        av_opt_set(options, "tune", "ll", 0);
        av_opt_set(options, "rc", "vbr", 0);
        av_opt_set_int(options, "zerolatency", 1, 0);
        av_opt_set_int(options, "delay", 0, 0);
        av_opt_set_int(options, "forced-idr", 1, 0);
        if (codec_id == CODEC_H264)
            av_opt_set(options, "profile", "main", 0);
    }
    ret = avcodec_open2(codec, found, NULL);
    if (ret < 0)
        return ret;
    h->frame = av_frame_alloc();
    h->packet = av_packet_alloc();
    h->held = av_packet_alloc();
    if (!h->frame || !h->packet || !h->held)
        return AVERROR(ENOMEM);
#ifdef _WIN32
    if (h->capture)
        return 0;
#endif
    h->frame->format = vaapi || amf ? AV_PIX_FMT_NV12 : AV_PIX_FMT_YUV420P;
    h->frame->width = (int)width;
    h->frame->height = (int)height;
    return av_frame_get_buffer(h->frame, 0);
}

/* The encoders to try for each codec, best first; each system builds in
 * those it has. */
static const char* const ENCODERS[][4] = {
    [CODEC_H264] = {"h264_nvenc", "h264_amf", "h264_vaapi", NULL},
    [CODEC_HEVC] = {"hevc_nvenc", "hevc_amf", "hevc_vaapi", NULL},
    [CODEC_AV1] = {"av1_nvenc", "av1_amf", "av1_vaapi", NULL},
};

/* The libva drivers for each kernel driver whose GPUs encode, best first.
 * Naming the driver overrides LIBVA_DRIVER_NAME, which NixOS and others
 * set to nvidia for browsers, and which would fail every other GPU. NVIDIA's
 * own VA-API driver only decodes; NVENC encodes there. */
static const char* const VA_DRIVERS[][4] = {
    {"amdgpu", "radeonsi", NULL},
    {"radeon", "r600", NULL},
    {"i915", "iHD", "i965"},
    {"xe", "iHD", NULL},
    {"virtio_gpu", "virtio_gpu", NULL},
    /* Apple silicon: the GPU doesn't encode, but its video encoder is a
     * V4L2 device beside it, which libva-v4l2-request's driver reaches
     * through the GPU's render node. Without that encoder the driver fails
     * to open and x264 takes over. */
    {"asahi", "v4l2_request", NULL},
    {"aurora", "v4l2_request", NULL},
};

/* The kernel driver of /dev/dri/renderD<128 + n>, or an empty string. */
static void kernel_driver(int n, char* name, size_t size) {
    name[0] = 0;
#ifdef __linux__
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
#else
    (void)n;
    (void)size;
#endif
}

struct opening {
    unsigned codec_id, width, height, fps, kbps, high_quality;
    char* report;
    size_t report_size, used;
};

/* Opens `found` on `device`, or adds why it didn't open to the report. */
static struct yapfast_hwenc* try_open(struct opening* o, const AVCodec* found, struct va_device device) {
    const char* name = found->name;
    char label[96];
    if (device.path)
        snprintf(label, sizeof label, "%s (%s, %s)", name, device.path + strlen("/dev/dri/"), device.driver);
    else
        snprintf(label, sizeof label, "%s", name);
    struct yapfast_hwenc* h = av_mallocz(sizeof *h);
    if (!h)
        return NULL;
    first_error[0] = 0;
    int ret = open_encoder(h, found, device, o->codec_id, o->width, o->height, o->fps, o->kbps, o->high_quality);
    if (ret < 0 && o->high_quality) {
        close_encoder(h);
        first_error[0] = 0;
        ret = open_encoder(h, found, device, o->codec_id, o->width, o->height, o->fps, o->kbps, 0);
    }
    if (ret >= 0) {
        snprintf(o->report, o->report_size, "%s", label);
        return h;
    }
    if (!first_error[0])
        av_strerror(ret, first_error, sizeof first_error);
    if (o->used < o->report_size)
        o->used += (size_t)snprintf(o->report + o->used, o->report_size - o->used, "%s%s: %s", o->used ? "; " : "",
                                    label, first_error);
    close_encoder(h);
    av_free(h);
    return NULL;
}

/* Opens the first encoder of `codec_id` that works, VA-API's on each GPU
 * that has a driver for it, and writes its name to `report`, or each one's
 * failure when none does. */
struct yapfast_hwenc* yapfast_hwenc_new(unsigned codec_id, unsigned width, unsigned height, unsigned fps, unsigned kbps,
                                        unsigned high_quality, char* report, size_t report_size) {
    if (report_size)
        report[0] = 0;
    if (codec_id > CODEC_AV1)
        return NULL;
    av_log_set_level(AV_LOG_ERROR);
    av_log_set_callback(keep_error);
    struct opening o = {codec_id, width, height, fps, kbps, high_quality, report, report_size, 0};
    for (const char* const* name = ENCODERS[codec_id]; *name; name++) {
        const AVCodec* found = avcodec_find_encoder_by_name(*name);
        if (!found)
            continue;
        struct yapfast_hwenc* h = NULL;
        if (!strstr(*name, "_vaapi")) {
            h = try_open(&o, found, (struct va_device){NULL, NULL});
            if (h)
                return h;
            continue;
        }
        for (int n = 0; n < 8; n++) {
            char kernel[32], path[32];
            kernel_driver(n, kernel, sizeof kernel);
            snprintf(path, sizeof path, "/dev/dri/renderD%d", 128 + n);
            for (size_t i = 0; i < sizeof VA_DRIVERS / sizeof *VA_DRIVERS; i++) {
                if (strcmp(kernel, VA_DRIVERS[i][0]))
                    continue;
                for (const char* const* driver = VA_DRIVERS[i] + 1; *driver; driver++) {
                    h = try_open(&o, found, (struct va_device){path, *driver});
                    if (h)
                        return h;
                }
            }
        }
    }
    return NULL;
}

/* Copies an I420 picture into the frame the encoder reads: as it is for
 * NVENC, with its chroma planes interleaved for VA-API's and AMF's NV12. */
static int fill(struct yapfast_hwenc* h, const uint8_t* y, int y_stride, const uint8_t* u, int u_stride,
                const uint8_t* v, int v_stride) {
    AVFrame* frame = h->frame;
    int ret = av_frame_make_writable(frame);
    if (ret < 0)
        return ret;
    int width = frame->width, height = frame->height;
    for (int row = 0; row < height; row++)
        memcpy(frame->data[0] + row * frame->linesize[0], y + row * y_stride, (size_t)width);
    for (int row = 0; row < height / 2; row++) {
        const uint8_t *u_row = u + row * u_stride, *v_row = v + row * v_stride;
        if (frame->format == AV_PIX_FMT_NV12) {
            uint8_t* uv = frame->data[1] + row * frame->linesize[1];
            for (int x = 0; x < width / 2; x++) {
                uv[2 * x] = u_row[x];
                uv[2 * x + 1] = v_row[x];
            }
        } else {
            memcpy(frame->data[1] + row * frame->linesize[1], u_row, (size_t)width / 2);
            memcpy(frame->data[2] + row * frame->linesize[2], v_row, (size_t)width / 2);
        }
    }
    return 0;
}

static long submit(struct yapfast_hwenc* h, int keyframe, int* is_key);

#ifdef _WIN32
/* The caller discards the encoder after any failed transition. The old
 * NVENC session must close before the D3D11 one opens. */
int yapfast_hwenc_capture(struct yapfast_hwenc* h, uintptr_t id, int window, unsigned quality) {
    if (!h->codec)
        return AVERROR(EINVAL);
    const AVCodec* found = h->codec->codec;
    unsigned width = h->codec->width, height = h->codec->height;
    unsigned fps = h->codec->framerate.num, kbps = h->codec->bit_rate / 1000;
    unsigned codec_id = found->id == AV_CODEC_ID_H264   ? CODEC_H264
                        : found->id == AV_CODEC_ID_HEVC ? CODEC_HEVC
                                                        : CODEC_AV1;
    close_encoder(h);
    int ret = av_hwdevice_ctx_create(&h->device, AV_HWDEVICE_TYPE_D3D11VA, NULL, NULL, 0);
    if (ret < 0)
        return ret;
    AVHWDeviceContext* device = (AVHWDeviceContext*)h->device->data;
    AVD3D11VADeviceContext* d3d = device->hwctx;
    long hr = yapfast_capture_open(d3d->device, id, window != 0, width, height, fps, &h->capture);
    if (hr < 0)
        return (int)hr;
    struct va_device none = {0};
    return open_encoder(h, found, none, codec_id, width, height, fps, kbps, quality);
}

long yapfast_hwenc_texture(struct yapfast_hwenc* h, int keyframe, int* is_key) {
    if (!h->capture || !h->frame || !h->codec || !h->held)
        return AVERROR(EINVAL);
    av_frame_unref(h->frame);
    int ret = av_hwframe_get_buffer(h->codec->hw_frames_ctx, h->frame, 0);
    if (ret < 0)
        return ret;
    long hr = yapfast_capture_blit(h->capture, (ID3D11Texture2D*)h->frame->data[0]);
    if (hr != 0)
        return hr < 0 ? hr : 0;
    return submit(h, keyframe, is_key);
}
#endif

/* The same layout as picture.c. A scaled source stays I420 until the
 * final scale into NVENC's input. Native-size desktops come in as BGRA. */
struct yapfast_picture {
    int width, height;
    const uint8_t *y, *u, *v;
    int y_stride, u_stride, v_stride;
};

long yapfast_hwenc_desktop(struct yapfast_hwenc* h, const struct yapfast_picture* src, const uint8_t* bgra, int stride,
                           int keyframe, int* is_key) {
    first_error[0] = 0;
    encode_stage = "convert desktop into encoder input";
    AVFrame* f = h->frame;
    int ret = av_frame_make_writable(f);
    if (ret < 0)
        return ret;
    if (src) {
        if (f->format != AV_PIX_FMT_YUV420P)
            return AVERROR(EINVAL);
        ret = I420Scale(src->y, src->y_stride, src->u, src->u_stride, src->v, src->v_stride, src->width, src->height,
                        f->data[0], f->linesize[0], f->data[1], f->linesize[1], f->data[2], f->linesize[2], f->width,
                        f->height, kFilterBox);
    } else if (f->format == AV_PIX_FMT_NV12) {
        ret = ARGBToNV12(bgra, stride, f->data[0], f->linesize[0], f->data[1], f->linesize[1], f->width, f->height);
    } else {
        ret = ARGBToI420(bgra, stride, f->data[0], f->linesize[0], f->data[1], f->linesize[1], f->data[2],
                         f->linesize[2], f->width, f->height);
    }
    return ret < 0 ? ret : submit(h, keyframe, is_key);
}

/* Encodes one I420 frame, and keeps the access unit it produced for
 * `yapfast_hwenc_drain` to copy into the caller's buffer: the size it reports
 * may be larger than that buffer, which grows to hold it without the frame
 * being encoded a second time. Returns the size produced, 0 when the encoder
 * gave no frame, or a negative number on failure. `pts` and `duration` are
 * unused: frames are timed by the frame rate. */
long yapfast_hwenc_encode(struct yapfast_hwenc* h, const unsigned char* y, int y_stride, const unsigned char* u,
                          int u_stride, const unsigned char* v, int v_stride, long long pts, unsigned long duration,
                          int keyframe, int* is_key) {
    (void)pts;
    (void)duration;
    first_error[0] = 0;
    encode_stage = "prepare software frame";
#ifdef _WIN32
    if (h->capture || !h->frame)
        return AVERROR(EINVAL);
#endif
    int ret = fill(h, y, y_stride, u, u_stride, v, v_stride);
    if (ret < 0)
        return ret;
    return submit(h, keyframe, is_key);
}

static long submit(struct yapfast_hwenc* h, int keyframe, int* is_key) {
    int ret;
    AVFrame* frame = h->frame;
    if (h->surface) {
        av_frame_unref(h->surface);
        encode_stage = "allocate VA-API input surface";
        ret = av_hwframe_get_buffer(h->codec->hw_frames_ctx, h->surface, 0);
        if (ret < 0)
            return ret;
        encode_stage = "upload frame to VA-API";
        ret = av_hwframe_transfer_data(h->surface, h->frame, 0);
        if (ret < 0)
            return ret;
        frame = h->surface;
    }
    frame->pts = h->index++;
    frame->pict_type = keyframe ? AV_PICTURE_TYPE_I : AV_PICTURE_TYPE_NONE;
    encode_stage = "submit frame to FFmpeg";
    ret = avcodec_send_frame(h->codec, frame);
    if (ret < 0)
        return ret;
    size_t size = 0;
    /* Whatever the last call left is this frame's to replace, copied out or
     * not: one frame is held at a time. */
    h->staged_size = 0;
    if (h->holding)
        av_packet_unref(h->held);
    h->holding = 0;
    *is_key = 0;
    /* AMF waits a millisecond at most for each receive: polled for the
     * frame's packet for up to 100 ms, after which it comes with the next. */
    int64_t deadline = h->poll ? av_gettime_relative() + 100000 : 0;
    encode_stage = "receive encoded packet from FFmpeg";
    for (;;) {
        ret = avcodec_receive_packet(h->codec, h->packet);
        if (ret == AVERROR(EAGAIN) && !size && av_gettime_relative() < deadline) {
            /* Older drivers don't wait in AMF's receive at all. */
            av_usleep(250);
            continue;
        }
        if (ret < 0)
            break;
        const size_t length = (size_t)h->packet->size;
        *is_key |= (h->packet->flags & AV_PKT_FLAG_KEY) != 0;
        if (!size) {
            /* The frame's packet, held where FFmpeg made it. */
            av_packet_move_ref(h->held, h->packet);
            h->holding = 1;
        } else {
            /* A second packet for one frame: the first joins it in `staged`. */
            if (h->holding) {
                if (!stage(h, 0, h->held->data, (size_t)h->held->size)) {
                    av_packet_unref(h->packet);
                    encode_stage = "assemble encoded frame";
                    return AVERROR(ENOMEM);
                }
                av_packet_unref(h->held);
                h->holding = 0;
            }
            if (!stage(h, size, h->packet->data, length)) {
                av_packet_unref(h->packet);
                encode_stage = "assemble encoded frame";
                return AVERROR(ENOMEM);
            }
            av_packet_unref(h->packet);
        }
        size += length;
    }
    if (ret != AVERROR(EAGAIN))
        return ret;
    h->staged_size = h->holding ? 0 : size;
    return (long)size;
}

/* Copies the access unit the last encode produced into `out`, which holds it,
 * and gives up the copy: the buffer stays for the next frame. Rust grows its
 * buffer to the size the encode reported before calling this once, so a frame
 * is never encoded twice to fit one. Returns the size copied, or -1 when there
 * is nothing to copy or `out` is too small. */
long yapfast_hwenc_drain(struct yapfast_hwenc* h, unsigned char* out, size_t capacity) {
    if (h->holding) {
        const size_t size = (size_t)h->held->size;
        if (!size || size > capacity)
            return -1;
        memcpy(out, h->held->data, size);
        av_packet_unref(h->held);
        h->holding = 0;
        return (long)size;
    }
    size_t size = h->staged_size;
    if (!size || size > capacity)
        return -1;
    memcpy(out, h->staged, size);
    h->staged_size = 0;
    return (long)size;
}

/* Changes the bitrate aimed for, from the next frame on, without a
 * keyframe: patches/ in vendor/ffmpeg-src make NVENC and VA-API follow it.
 * Returns 0. */
int yapfast_hwenc_set_bitrate(struct yapfast_hwenc* h, unsigned kbps) {
    if (!h->codec)
        return AVERROR(EINVAL);
    set_rate(h->codec, kbps);
    return 0;
}

void yapfast_hwenc_free(struct yapfast_hwenc* h) {
    close_encoder(h);
    av_free(h);
}
