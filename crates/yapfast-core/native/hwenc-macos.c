#include <VideoToolbox/VideoToolbox.h>
#include <libyuv/convert_from.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct Encoder {
    VTCompressionSessionRef session;
    _Atomic(CMSampleBufferRef) finished;
    CMSampleBufferRef packet;
    int width, height;
    bool key;
    bool hevc;
};

static OSStatus parameter_set(const struct Encoder* encoder, size_t index, const uint8_t** bytes, size_t* size,
                              size_t* count, int* header) {
    CMFormatDescriptionRef format = CMSampleBufferGetFormatDescription(encoder->packet);
    if (encoder->hevc)
        return CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(format, index, bytes, size, count, header);
    return CMVideoFormatDescriptionGetH264ParameterSetAtIndex(format, index, bytes, size, count, header);
}

static OSStatus number(VTCompressionSessionRef session, CFStringRef property, int64_t value) {
    CFNumberRef number = CFNumberCreate(NULL, kCFNumberSInt64Type, &value);
    if (!number)
        return -1;
    OSStatus result = VTSessionSetProperty(session, property, number);
    CFRelease(number);
    return result;
}

static void encoded(void* context, void* frame, OSStatus status, VTEncodeInfoFlags flags, CMSampleBufferRef packet) {
    (void)frame;
    (void)flags;
    struct Encoder* encoder = context;
    if (status || !packet || !CMSampleBufferDataIsReady(packet))
        return;
    CMSampleBufferRef previous = atomic_exchange(&encoder->finished, (CMSampleBufferRef)CFRetain(packet));
    if (previous)
        CFRelease(previous);
}

int yapfast_hwenc_set_bitrate(struct Encoder* encoder, unsigned kbps) {
    return number(encoder->session, kVTCompressionPropertyKey_AverageBitRate, (int64_t)kbps * 1000);
}

void yapfast_hwenc_error(int code, char* report, size_t size) {
    snprintf(report, size, "VideoToolbox (%d)", code);
}

void yapfast_hwenc_free(struct Encoder* encoder) {
    if (encoder->session) {
        VTCompressionSessionInvalidate(encoder->session);
        CFRelease(encoder->session);
    }
    if (encoder->packet)
        CFRelease(encoder->packet);
    CMSampleBufferRef finished = atomic_load(&encoder->finished);
    if (finished)
        CFRelease(finished);
    free(encoder);
}

struct Encoder* yapfast_hwenc_new(unsigned codec, unsigned width, unsigned height, unsigned fps, unsigned kbps,
                                  unsigned high_quality, char* report, size_t report_size) {
    (void)high_quality;
    if (codec > 1) {
        snprintf(report, report_size, "VideoToolbox supports H.264 and HEVC encoding in Yapfast");
        return NULL;
    }
    struct Encoder* encoder = calloc(1, sizeof *encoder);
    if (!encoder)
        return NULL;
    atomic_init(&encoder->finished, NULL);
    encoder->hevc = codec == 1;
    encoder->width = width;
    encoder->height = height;
    const void* spec_key = kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder;
    const void* enabled = kCFBooleanTrue;
    CFDictionaryRef spec = CFDictionaryCreate(NULL, &spec_key, &enabled, 1, &kCFTypeDictionaryKeyCallBacks,
                                              &kCFTypeDictionaryValueCallBacks);
    int32_t nv12 = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    CFNumberRef pixel = CFNumberCreate(NULL, kCFNumberSInt32Type, &nv12);
    const void* format_key = kCVPixelBufferPixelFormatTypeKey;
    const void* format_value = pixel;
    CFDictionaryRef attributes =
        pixel ? CFDictionaryCreate(NULL, &format_key, &format_value, 1, &kCFTypeDictionaryKeyCallBacks,
                                   &kCFTypeDictionaryValueCallBacks)
              : NULL;
    OSStatus status = -1;
    if (spec && attributes) {
        CMVideoCodecType type = encoder->hevc ? kCMVideoCodecType_HEVC : kCMVideoCodecType_H264;
        status = VTCompressionSessionCreate(NULL, width, height, type, spec, attributes, NULL, encoded, encoder,
                                            &encoder->session);
    }
    if (attributes)
        CFRelease(attributes);
    if (pixel)
        CFRelease(pixel);
    if (spec)
        CFRelease(spec);
    if (!status)
        status = VTSessionSetProperty(encoder->session, kVTCompressionPropertyKey_RealTime, kCFBooleanTrue);
    if (!status)
        status =
            VTSessionSetProperty(encoder->session, kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse);
    if (!status)
        status = VTSessionSetProperty(encoder->session, kVTCompressionPropertyKey_ProfileLevel,
                                      encoder->hevc ? kVTProfileLevel_HEVC_Main_AutoLevel
                                                    : kVTProfileLevel_H264_Main_AutoLevel);
    if (!status)
        status = number(encoder->session, kVTCompressionPropertyKey_ExpectedFrameRate, fps);
    if (!status)
        status = yapfast_hwenc_set_bitrate(encoder, kbps);
    if (!status)
        status = VTCompressionSessionPrepareToEncodeFrames(encoder->session);
    if (status) {
        yapfast_hwenc_error((int)status, report, report_size);
        yapfast_hwenc_free(encoder);
        return NULL;
    }
    snprintf(report, report_size, "VideoToolbox");
    return encoder;
}

long yapfast_hwenc_encode(struct Encoder* encoder, const uint8_t* y, int ys, const uint8_t* u, int us, const uint8_t* v,
                          int vs, long long pts, unsigned long duration, int force_key, int* is_key) {
    if (encoder->packet) {
        CFRelease(encoder->packet);
        encoder->packet = NULL;
    }
    CVPixelBufferPoolRef pool = VTCompressionSessionGetPixelBufferPool(encoder->session);
    CVPixelBufferRef pixel = NULL;
    if (!pool || CVPixelBufferPoolCreatePixelBuffer(NULL, pool, &pixel))
        return -1;
    if (CVPixelBufferLockBaseAddress(pixel, 0)) {
        CFRelease(pixel);
        return -1;
    }
    int converted =
        I420ToNV12(y, ys, u, us, v, vs, CVPixelBufferGetBaseAddressOfPlane(pixel, 0),
                   (int)CVPixelBufferGetBytesPerRowOfPlane(pixel, 0), CVPixelBufferGetBaseAddressOfPlane(pixel, 1),
                   (int)CVPixelBufferGetBytesPerRowOfPlane(pixel, 1), encoder->width, encoder->height);
    CVPixelBufferUnlockBaseAddress(pixel, 0);
    const void *key = kVTEncodeFrameOptionKey_ForceKeyFrame, *value = kCFBooleanTrue;
    CFDictionaryRef options = force_key ? CFDictionaryCreate(NULL, &key, &value, 1, &kCFTypeDictionaryKeyCallBacks,
                                                             &kCFTypeDictionaryValueCallBacks)
                                        : NULL;
    CMTime timestamp = CMTimeMake(pts, 90000);
    OSStatus status = converted ? -1
                                : VTCompressionSessionEncodeFrame(encoder->session, pixel, timestamp,
                                                                  CMTimeMake(duration, 90000), options, NULL, NULL);
    if (options)
        CFRelease(options);
    CFRelease(pixel);
    if (!status)
        status = VTCompressionSessionCompleteFrames(encoder->session, timestamp);
    if (status)
        return -1;
    encoder->packet = atomic_exchange(&encoder->finished, NULL);
    if (!encoder->packet)
        return 0;
    CFArrayRef attachments = CMSampleBufferGetSampleAttachmentsArray(encoder->packet, false);
    CFDictionaryRef first = attachments && CFArrayGetCount(attachments) ? CFArrayGetValueAtIndex(attachments, 0) : NULL;
    encoder->key = !first || !CFDictionaryContainsKey(first, kCMSampleAttachmentKey_NotSync);
    *is_key = encoder->key;
    size_t size = CMBlockBufferGetDataLength(CMSampleBufferGetDataBuffer(encoder->packet));
    if (encoder->key) {
        size_t count = 0;
        int header = 0;
        if (parameter_set(encoder, 0, NULL, NULL, &count, &header) || header != 4)
            return -1;
        for (size_t i = 0; i < count; ++i) {
            size_t length = 0;
            if (parameter_set(encoder, i, NULL, &length, NULL, NULL))
                return -1;
            size += 4 + length;
        }
    }
    return (long)size;
}

long yapfast_hwenc_drain(struct Encoder* encoder, uint8_t* out, size_t capacity) {
    if (!encoder->packet)
        return 0;
    static const uint8_t start[] = {0, 0, 0, 1};
    size_t offset = 0;
    if (encoder->key) {
        size_t count = 0;
        if (parameter_set(encoder, 0, NULL, NULL, &count, NULL))
            return -1;
        for (size_t i = 0; i < count; ++i) {
            const uint8_t* bytes;
            size_t length;
            if (parameter_set(encoder, i, &bytes, &length, NULL, NULL) || capacity - offset < 4 ||
                length > capacity - offset - 4)
                return -1;
            memcpy(out + offset, start, 4);
            offset += 4;
            memcpy(out + offset, bytes, length);
            offset += length;
        }
    }
    CMBlockBufferRef data = CMSampleBufferGetDataBuffer(encoder->packet);
    size_t length = CMBlockBufferGetDataLength(data);
    if (length > capacity - offset || CMBlockBufferCopyDataBytes(data, 0, length, out + offset))
        return -1;
    size_t end = offset + length;
    while (offset < end) {
        if (end - offset < 4)
            return -1;
        const uint8_t* header = out + offset;
        size_t nal = (size_t)header[0] << 24 | (size_t)header[1] << 16 | (size_t)header[2] << 8 | header[3];
        if (nal > end - offset - 4)
            return -1;
        memcpy(out + offset, start, 4);
        offset += 4 + nal;
    }
    CFRelease(encoder->packet);
    encoder->packet = NULL;
    return (long)end;
}
