/* File playback uses the same device selection as watch, but preserves
 * packet timestamps, reordering and delayed frames on drain. */
#include "file_gpu.h"

struct yapfast_hwdec* yapfast_file_gpu_new(int codec, const uint8_t* extra, int size) {
    if (size < 0 || (size && !extra))
        return NULL;
    return open_hwdec(codec, extra, size, 1);
}

int yapfast_file_gpu_send(struct yapfast_hwdec* d, const uint8_t* data, int size,
                          int64_t pts, int64_t dts, int64_t duration) {
    if (!data)
        return avcodec_send_packet(d->context, NULL) < 0 ? -1 : 0;
    AVPacket* p = d->packet;
    if (size < 0 || av_new_packet(p, size) < 0)
        return -1;
    memcpy(p->data, data, size);
    p->pts = pts;
    p->dts = dts;
    p->duration = duration;
    int result = avcodec_send_packet(d->context, p);
    av_packet_unref(p);
    return result < 0 || d->rejected ? -1 : 0;
}

int yapfast_file_gpu_receive(struct yapfast_hwdec* d, int64_t* timestamp) {
    AVFrame* f = d->hw_frame;
    av_frame_unref(f);
    int got = avcodec_receive_frame(d->context, f);
    if (got == AVERROR(EAGAIN) || got == AVERROR_EOF)
        return 0;
    if (got < 0 || f->format != HW_FORMAT || !f->hw_frames_ctx ||
        ((AVHWFramesContext*)f->hw_frames_ctx->data)->sw_format != AV_PIX_FMT_NV12 ||
        f->width <= 0 || f->height <= 0 || f->width > MAX_SIDE || f->height > MAX_SIDE)
        return -1;
    *timestamp = f->best_effort_timestamp;
    return 1;
}

void yapfast_file_gpu_flush(struct yapfast_hwdec* d) {
    avcodec_flush_buffers(d->context);
    av_frame_unref(d->hw_frame);
}

void* yapfast_file_gpu_retain(struct yapfast_hwdec* d) {
    return av_frame_clone(d->hw_frame);
}

void yapfast_surface_free(AVFrame* frame) {
    av_frame_free(&frame);
}

#ifdef __linux__
#include "file_vaapi.h"
#endif

struct presenter {
    AVBufferRef* device;
    AVFrame* readback;
#ifdef _WIN32
    struct video_processor processor;
    struct readback sync;
#else
    struct va_output outputs[3];
#endif
};

void yapfast_presenter_free(struct presenter* p) {
    if (!p)
        return;
#ifdef _WIN32
    close_processor(&p->processor);
    close_readback(&p->sync);
#else
    for (int i = 0; i < 3; i++)
        close_va_output(&p->outputs[i]);
#endif
    av_frame_free(&p->readback);
    av_buffer_unref(&p->device);
    free(p);
}

int yapfast_file_rgba(const uint8_t*, int, const uint8_t*, int, int, int, int, int, uint8_t*, int, int);

int yapfast_surface_show(struct presenter** state, AVFrame* frame, unsigned slot, uint64_t token,
                         int width, int height, uint8_t* rgba) {
    AVHWFramesContext* frames = (AVHWFramesContext*)frame->hw_frames_ctx->data;
    int hd = frame->colorspace == AVCOL_SPC_UNSPECIFIED ? frame->height >= 720 :
             frame->colorspace == AVCOL_SPC_BT709;
    int full = frame->color_range == AVCOL_RANGE_JPEG;
    if (slot >= 3 || (!token && !rgba))
        return 0;
    struct presenter* p = *state;
    if (!p || p->device->data != frames->device_ref->data) {
        yapfast_presenter_free(p);
        *state = p = calloc(1, sizeof *p);
        if (!p || !(p->device = av_buffer_ref(frames->device_ref))) {
            free(p);
            *state = NULL;
            return 0;
        }
    }
    if (rgba) {
        if (!p->readback)
            p->readback = av_frame_alloc();
        AVFrame* sw = p->readback;
        if (!sw)
            return 0;
        if (sw->width != frames->width || sw->height != frames->height)
            av_frame_unref(sw);
        return av_hwframe_transfer_data(sw, frame, 0) == 0 && sw->format == AV_PIX_FMT_NV12 &&
               yapfast_file_rgba(sw->data[0], sw->linesize[0], sw->data[1], sw->linesize[1],
                                 frame->width, frame->height, hd, full, rgba, width, height);
    }
#ifdef _WIN32
    AVD3D11VADeviceContext* device = frames->device_ctx->hwctx;
    struct readback* sync = &p->sync;
    if (!sync->context && FAILED(ID3D11DeviceContext_QueryInterface(device->device_context,
            &IID_ID3D11DeviceContext3, (void**)&sync->context)))
        return 0;
    if (!sync->ready)
        sync->ready = CreateEventW(NULL, FALSE, FALSE, NULL);
    if (!sync->ready)
        return 0;
    struct shared_target target = {token, slot, width, height, frame->width, frame->height};
    /* The decoder runs ahead on another thread. Serialize immediate
     * context calls with FFmpeg, never hold its lock during the wait. */
    device->lock(device->lock_ctx);
    int sent = present_video(&p->processor, device, frame, &target, hd, full);
    /* The video processor writes this slot. Wait only for video commands. */
    if (sent)
        ID3D11DeviceContext3_Flush1(sync->context, D3D11_CONTEXT_TYPE_VIDEO, sync->ready);
    device->unlock(device->lock_ctx);
    if (sent && WaitForSingleObject(sync->ready, 100) != WAIT_OBJECT_0) {
        CloseHandle(sync->ready);
        sync->ready = NULL;
        return 0;
    }
    return sent;
#else
    return present_va(&p->outputs[slot], frame, token, width, height, hd, full);
#endif
}
