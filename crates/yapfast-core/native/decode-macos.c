/* VideoToolbox's H.264 and HEVC decoder for live Annex B access units. */
#include <VideoToolbox/VideoToolbox.h>
#include <libyuv/planar_functions.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum { MAX_SIDE = 8192, MAX_UNIT = 64 * 1024 * 1024 };

struct yapfast_picture {
    int width, height;
    const unsigned char *y, *u, *v;
    int y_stride, u_stride, v_stride;
};

struct yapfast_vt_decoder {
    VTDecompressionSessionRef session;
    CMVideoFormatDescriptionRef format;
    CVPixelBufferRef luma;
    uint8_t* chroma;
    size_t chroma_capacity;
    bool hevc;
};

struct output {
    CVPixelBufferRef pixel;
    OSStatus status;
};

static void decoded(void* context, void* frame, OSStatus status, VTDecodeInfoFlags flags, CVImageBufferRef pixel,
                    CMTime pts, CMTime duration) {
    (void)context;
    (void)flags;
    (void)pts;
    (void)duration;
    struct output* out = frame;
    out->status = status;
    if (!status && pixel)
        out->pixel = CVPixelBufferRetain(pixel);
}

static void release_picture(struct yapfast_vt_decoder* decoder) {
    if (!decoder->luma)
        return;
    CVPixelBufferUnlockBaseAddress(decoder->luma, kCVPixelBufferLock_ReadOnly);
    CVPixelBufferRelease(decoder->luma);
    decoder->luma = NULL;
}

void yapfast_vt_decoder_free(struct yapfast_vt_decoder* decoder) {
    if (!decoder)
        return;
    release_picture(decoder);
    if (decoder->session) {
        VTDecompressionSessionInvalidate(decoder->session);
        CFRelease(decoder->session);
    }
    if (decoder->format)
        CFRelease(decoder->format);
    free(decoder->chroma);
    free(decoder);
}

struct yapfast_vt_decoder* yapfast_vt_decoder_new(bool hevc) {
    struct yapfast_vt_decoder* decoder = calloc(1, sizeof *decoder);
    if (decoder)
        decoder->hevc = hevc;
    return decoder;
}

static const uint8_t* start_code(const uint8_t* p, const uint8_t* end) {
    while (end - p >= 3) {
        if (!p[0] && !p[1] && p[2] == 1)
            return p;
        ++p;
    }
    return end;
}

static OSStatus configure(struct yapfast_vt_decoder* decoder, const uint8_t* const sets[3], const size_t sizes[3]) {
    CMVideoFormatDescriptionRef format;
    OSStatus result = decoder->hevc
                          ? CMVideoFormatDescriptionCreateFromHEVCParameterSets(NULL, 3, sets, sizes, 4, NULL, &format)
                          : CMVideoFormatDescriptionCreateFromH264ParameterSets(NULL, 2, sets, sizes, 4, &format);
    if (result)
        return result;
    CMVideoDimensions dimensions = CMVideoFormatDescriptionGetDimensions(format);
    if (dimensions.width <= 0 || dimensions.height <= 0 || dimensions.width > MAX_SIDE ||
        dimensions.height > MAX_SIDE) {
        CFRelease(format);
        return -1;
    }
    if (decoder->format && CFEqual(format, decoder->format)) {
        CFRelease(format);
        return 0;
    }
    int32_t nv12 = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    CFNumberRef pixel = CFNumberCreate(NULL, kCFNumberSInt32Type, &nv12);
    const void* key = kCVPixelBufferPixelFormatTypeKey;
    const void* value = pixel;
    CFDictionaryRef attributes = pixel ? CFDictionaryCreate(NULL, &key, &value, 1, &kCFTypeDictionaryKeyCallBacks,
                                                            &kCFTypeDictionaryValueCallBacks)
                                       : NULL;
    VTDecompressionSessionRef session;
    VTDecompressionOutputCallbackRecord callback = {decoded, NULL};
    result = attributes ? VTDecompressionSessionCreate(NULL, format, NULL, attributes, &callback, &session) : -1;
    if (attributes)
        CFRelease(attributes);
    if (pixel)
        CFRelease(pixel);
    if (result) {
        CFRelease(format);
        return result;
    }
    if (decoder->session) {
        VTDecompressionSessionInvalidate(decoder->session);
        CFRelease(decoder->session);
        CFRelease(decoder->format);
    }
    decoder->session = session;
    decoder->format = format;
    return 0;
}

int yapfast_vt_decode(struct yapfast_vt_decoder* decoder, const uint8_t* data, size_t size,
                      struct yapfast_picture* picture) {
    release_picture(decoder);
    if (size < 5 || size > MAX_UNIT)
        return -1;
    const uint8_t* end = data + size;
    const uint8_t* first = start_code(data, end);
    if (first == end)
        return -1;
    const uint8_t* sets[3] = {0};
    size_t sizes[3] = {0}, length = 0;
    bool video = false;
    const unsigned first_set = decoder->hevc ? 32 : 7;
    const unsigned set_count = decoder->hevc ? 3 : 2;
    for (const uint8_t* code = first; code != end;) {
        const uint8_t* nal = code + 3;
        code = start_code(nal, end);
        const uint8_t* tail = code;
        while (tail > nal && !tail[-1])
            --tail;
        if (tail - nal < (decoder->hevc ? 2 : 1))
            return -1;
        unsigned type = decoder->hevc ? (nal[0] >> 1) & 63 : nal[0] & 31;
        size_t bytes = (size_t)(tail - nal);
        if (type >= first_set && type < first_set + set_count) {
            sets[type - first_set] = nal;
            sizes[type - first_set] = bytes;
        } else {
            length += 4 + bytes;
            video |= decoder->hevc ? type < 32 : type >= 1 && type <= 5;
        }
    }
    if (sets[0] && sets[1] && (!decoder->hevc || sets[2]) && configure(decoder, sets, sizes))
        return -1;
    if (!video || !decoder->session)
        return 0;

    // Write length-prefixed NALs straight into CoreMedia-owned storage.
    CMBlockBufferRef block;
    OSStatus status = CMBlockBufferCreateWithMemoryBlock(NULL, NULL, length, NULL, NULL, 0, length,
                                                         kCMBlockBufferAssureMemoryNowFlag, &block);
    if (status)
        return -1;
    size_t offset = 0;
    for (const uint8_t* code = first; code != end && !status;) {
        const uint8_t* nal = code + 3;
        code = start_code(nal, end);
        const uint8_t* tail = code;
        while (tail > nal && !tail[-1])
            --tail;
        unsigned type = decoder->hevc ? (nal[0] >> 1) & 63 : nal[0] & 31;
        if (type >= first_set && type < first_set + set_count)
            continue;
        size_t bytes = (size_t)(tail - nal);
        uint8_t prefix[4] = {bytes >> 24, bytes >> 16, bytes >> 8, bytes};
        status = CMBlockBufferReplaceDataBytes(prefix, block, offset, 4);
        if (!status)
            status = CMBlockBufferReplaceDataBytes(nal, block, offset + 4, bytes);
        offset += 4 + bytes;
    }
    CMSampleBufferRef sample = NULL;
    if (!status)
        status = CMSampleBufferCreateReady(NULL, block, decoder->format, 1, 0, NULL, 1, &length, &sample);
    CFRelease(block);
    struct output output = {0};
    // With no asynchronous or temporal flags, the callback completes before
    // DecodeFrame returns and can use the caller's output storage.
    if (!status)
        status = VTDecompressionSessionDecodeFrame(decoder->session, sample, 0, &output, NULL);
    if (sample)
        CFRelease(sample);
    CVPixelBufferRef pixel = output.pixel;
    if (status || output.status || !pixel) {
        if (pixel)
            CVPixelBufferRelease(pixel);
        return status || output.status ? -1 : 0;
    }
    size_t w = CVPixelBufferGetWidth(pixel), h = CVPixelBufferGetHeight(pixel);
    if (!w || !h || w > MAX_SIDE || h > MAX_SIDE || CVPixelBufferGetPlaneCount(pixel) != 2 ||
        CVPixelBufferGetPixelFormatType(pixel) != kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange) {
        CVPixelBufferRelease(pixel);
        return -1;
    }
    size_t cw = (w + 1) / 2, ch = (h + 1) / 2;
    size_t bytes = cw * ch * 2;
    if (bytes > decoder->chroma_capacity) {
        void* grown = realloc(decoder->chroma, bytes);
        if (!grown) {
            CVPixelBufferRelease(pixel);
            return -1;
        }
        decoder->chroma = grown;
        decoder->chroma_capacity = bytes;
    }
    if (CVPixelBufferLockBaseAddress(pixel, kCVPixelBufferLock_ReadOnly)) {
        CVPixelBufferRelease(pixel);
        return -1;
    }
    decoder->luma = pixel;
    uint8_t* u = decoder->chroma;
    uint8_t* v = u + cw * ch;
    SplitUVPlane(CVPixelBufferGetBaseAddressOfPlane(pixel, 1), (int)CVPixelBufferGetBytesPerRowOfPlane(pixel, 1), u,
                 (int)cw, v, (int)cw, (int)cw, (int)ch);
    *picture = (struct yapfast_picture){(int)w,  (int)h, CVPixelBufferGetBaseAddressOfPlane(pixel, 0),
                                        u,       v,      (int)CVPixelBufferGetBytesPerRowOfPlane(pixel, 0),
                                        (int)cw, (int)cw};
    return 1;
}
