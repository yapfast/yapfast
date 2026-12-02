/* VideoToolbox playback of avcC/hvcC tracks demuxed by video.c. */
#include "video_hevc.h"
#include <VideoToolbox/VideoToolbox.h>
#include <libyuv/planar_functions.h>
#include <pthread.h>
#include <stdlib.h>

enum { MAX_SIDE = 8192, MAX_PACKET = 64 * 1024 * 1024, PICTURES = 16 };

struct picture {
    CVPixelBufferRef buffer;
    int64_t pts;
};

struct yapfast_file_hevc {
    CMVideoFormatDescriptionRef format;
    VTDecompressionSessionRef session;
    pthread_mutex_t lock;
    struct picture queue[PICTURES];
    unsigned first, count;
    int timescale;
    int failed;
    CVPixelBufferRef current;
    uint8_t* chroma;
    size_t capacity;
};

static void output(void* context, void* frame, OSStatus status, VTDecodeInfoFlags flags, CVImageBufferRef image,
                   CMTime pts, CMTime duration) {
    (void)frame;
    (void)flags;
    (void)duration;
    struct yapfast_file_hevc* decoder = context;
    if (status || !image)
        return;
    pthread_mutex_lock(&decoder->lock);
    if (decoder->count == PICTURES) {
        decoder->failed = 1;
    } else {
        unsigned next = (decoder->first + decoder->count++) % PICTURES;
        decoder->queue[next] = (struct picture){
            CVPixelBufferRetain(image),
            CMTIME_IS_NUMERIC(pts) ? CMTimeConvertScale(pts, decoder->timescale, kCMTimeRoundingMethod_Default).value
                                   : INT64_MIN};
    }
    pthread_mutex_unlock(&decoder->lock);
}

static void release_frame(struct yapfast_file_hevc* decoder) {
    if (!decoder->current)
        return;
    CVPixelBufferUnlockBaseAddress(decoder->current, kCVPixelBufferLock_ReadOnly);
    CVPixelBufferRelease(decoder->current);
    decoder->current = NULL;
}

void yapfast_file_hevc_flush(struct yapfast_file_hevc* decoder) {
    if (decoder->session) {
        VTDecompressionSessionWaitForAsynchronousFrames(decoder->session);
        VTDecompressionSessionInvalidate(decoder->session);
        CFRelease(decoder->session);
        decoder->session = NULL;
    }
    for (unsigned i = 0; i < decoder->count; ++i)
        CVPixelBufferRelease(decoder->queue[(decoder->first + i) % PICTURES].buffer);
    decoder->first = decoder->count = 0;
    decoder->failed = 0;
    release_frame(decoder);
}

void yapfast_file_hevc_free(struct yapfast_file_hevc* decoder) {
    if (!decoder)
        return;
    yapfast_file_hevc_flush(decoder);
    CFRelease(decoder->format);
    pthread_mutex_destroy(&decoder->lock);
    free(decoder->chroma);
    free(decoder);
}

struct yapfast_file_hevc* yapfast_file_vt_new(int hevc, int width, int height, const uint8_t* extra, int size,
                                              int timescale) {
    if (!extra || size < (hevc ? 23 : 7) || size > MAX_PACKET || extra[0] != 1 || width <= 0 || height <= 0 ||
        width > MAX_SIDE || height > MAX_SIDE || timescale <= 0)
        return NULL;
    CFDataRef config = CFDataCreate(NULL, extra, size);
    if (!config)
        return NULL;
    const void* atom = hevc ? CFSTR("hvcC") : CFSTR("avcC");
    const void* value = config;
    CFDictionaryRef atoms =
        CFDictionaryCreate(NULL, &atom, &value, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFRelease(config);
    if (!atoms)
        return NULL;
    const void* key = kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms;
    value = atoms;
    CFDictionaryRef extensions =
        CFDictionaryCreate(NULL, &key, &value, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFRelease(atoms);
    if (!extensions)
        return NULL;
    CMVideoFormatDescriptionRef format;
    OSStatus status = CMVideoFormatDescriptionCreate(NULL, hevc ? kCMVideoCodecType_HEVC : kCMVideoCodecType_H264,
                                                     width, height, extensions, &format);
    CFRelease(extensions);
    if (status)
        return NULL;
    struct yapfast_file_hevc* decoder = calloc(1, sizeof *decoder);
    if (!decoder || pthread_mutex_init(&decoder->lock, NULL)) {
        free(decoder);
        CFRelease(format);
        return NULL;
    }
    decoder->format = format;
    decoder->timescale = timescale;
    return decoder;
}

static OSStatus open_session(struct yapfast_file_hevc* decoder) {
    int32_t nv12 = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    CFNumberRef pixel = CFNumberCreate(NULL, kCFNumberSInt32Type, &nv12);
    if (!pixel)
        return -1;
    const void* key = kCVPixelBufferPixelFormatTypeKey;
    const void* value = pixel;
    CFDictionaryRef attributes =
        CFDictionaryCreate(NULL, &key, &value, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFRelease(pixel);
    if (!attributes)
        return -1;
    VTDecompressionOutputCallbackRecord callback = {output, decoder};
    OSStatus status =
        VTDecompressionSessionCreate(NULL, decoder->format, NULL, attributes, &callback, &decoder->session);
    CFRelease(attributes);
    return status;
}

static CMTime media_time(int64_t ticks, int timescale) {
    return ticks == INT64_MIN ? kCMTimeInvalid : CMTimeMake(ticks, timescale);
}

int yapfast_file_hevc_send(struct yapfast_file_hevc* decoder, const uint8_t* data, int size, int64_t pts, int64_t dts,
                           int64_t duration) {
    if (!data) {
        if (!decoder->session)
            return 0;
        return VTDecompressionSessionFinishDelayedFrames(decoder->session) ||
                       VTDecompressionSessionWaitForAsynchronousFrames(decoder->session)
                   ? -1
                   : 0;
    }
    if (size <= 0 || size > MAX_PACKET)
        return -1;
    if (!decoder->session && open_session(decoder))
        return -1;
    size_t bytes = (size_t)size;
    CMBlockBufferRef block;
    if (CMBlockBufferCreateWithMemoryBlock(NULL, NULL, bytes, NULL, NULL, 0, bytes, kCMBlockBufferAssureMemoryNowFlag,
                                           &block))
        return -1;
    OSStatus status = CMBlockBufferReplaceDataBytes(data, block, 0, bytes);
    const CMSampleTimingInfo timing = {duration > 0 ? media_time(duration, decoder->timescale) : kCMTimeInvalid,
                                       media_time(pts == INT64_MIN ? dts : pts, decoder->timescale),
                                       media_time(dts, decoder->timescale)};
    CMSampleBufferRef sample = NULL;
    if (!status)
        status = CMSampleBufferCreateReady(NULL, block, decoder->format, 1, 1, &timing, 1, &bytes, &sample);
    CFRelease(block);
    if (status)
        return -1;
    status = VTDecompressionSessionDecodeFrame(decoder->session, sample, kVTDecodeFrame_EnableTemporalProcessing, NULL,
                                               NULL);
    CFRelease(sample);
    return status && status != kVTVideoDecoderBadDataErr ? -1 : 0;
}

int yapfast_file_hevc_receive(struct yapfast_file_hevc* decoder, struct yapfast_hevc_frame* frame) {
    release_frame(decoder);
    pthread_mutex_lock(&decoder->lock);
    if (!decoder->count || decoder->failed) {
        int result = decoder->failed ? -1 : 0;
        pthread_mutex_unlock(&decoder->lock);
        return result;
    }
    struct picture picture = decoder->queue[decoder->first];
    decoder->first = (decoder->first + 1) % PICTURES;
    --decoder->count;
    pthread_mutex_unlock(&decoder->lock);
    CVPixelBufferRef pixel = picture.buffer;
    size_t w = CVPixelBufferGetWidth(pixel), h = CVPixelBufferGetHeight(pixel);
    if (!w || !h || w > MAX_SIDE || h > MAX_SIDE || CVPixelBufferGetPlaneCount(pixel) != 2 ||
        CVPixelBufferGetPixelFormatType(pixel) != kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange) {
        CVPixelBufferRelease(pixel);
        return -1;
    }
    size_t cw = (w + 1) / 2, ch = (h + 1) / 2, bytes = cw * ch * 2;
    if (bytes > decoder->capacity) {
        uint8_t* grown = realloc(decoder->chroma, bytes);
        if (!grown) {
            CVPixelBufferRelease(pixel);
            return -1;
        }
        decoder->chroma = grown;
        decoder->capacity = bytes;
    }
    if (CVPixelBufferLockBaseAddress(pixel, kCVPixelBufferLock_ReadOnly)) {
        CVPixelBufferRelease(pixel);
        return -1;
    }
    decoder->current = pixel;
    uint8_t* u = decoder->chroma;
    uint8_t* v = u + cw * ch;
    SplitUVPlane(CVPixelBufferGetBaseAddressOfPlane(pixel, 1), (int)CVPixelBufferGetBytesPerRowOfPlane(pixel, 1), u,
                 (int)cw, v, (int)cw, (int)cw, (int)ch);
    CFTypeRef matrix = CVBufferCopyAttachment(pixel, kCVImageBufferYCbCrMatrixKey, NULL);
    *frame = (struct yapfast_hevc_frame){
        .width = (int)w,
        .height = (int)h,
        .depth = 8,
        .x_shift = 1,
        .y_shift = 1,
        .bt709 = matrix ? CFEqual(matrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2) : -1,
        .data = {CVPixelBufferGetBaseAddressOfPlane(pixel, 0), u, v},
        .stride = {(int)CVPixelBufferGetBytesPerRowOfPlane(pixel, 0), (int)cw, (int)cw},
        .timestamp = picture.pts,
    };
    if (matrix)
        CFRelease(matrix);
    return 1;
}
