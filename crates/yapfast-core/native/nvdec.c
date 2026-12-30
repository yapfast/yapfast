/* Hardware decoding for watched Go Live streams on NVIDIA cards, through the
 * driver's own NVDEC, which it loads as it opens. NVDEC owns the decode
 * surfaces. Only the displayed picture is read back, as NV12 like hwdec.c's,
 * into memory that's reused. The return codes are hwdec.c's as well. */
#include <limits.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#define FFNV_LOG_FUNC(ctx, message, ...) ((void)(ctx))
#define FFNV_DEBUG_LOG_FUNC(ctx, message, ...) ((void)(ctx))
#include "ffnvcodec/dynlink_loader.h"

enum { MAX_SIDE = 8192 };
/* hwdec.c's codecs. */
enum { YAPFAST_H264, YAPFAST_HEVC, YAPFAST_AV1 };

/* The same layout as decode.c's. NV12 has both chroma planes in `u`, and no `v`. */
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

struct shown {
    int left, top, right, bottom;
};

struct yapfast_nvdec {
    CudaFunctions* cuda;
    CuvidFunctions* video;
    CUcontext context;
    CUvideoparser parser;
    CUvideodecoder decoder;
    int codec;
    unsigned char* av1;
    size_t av1_capacity;
    unsigned char* planes;
    size_t capacity;
    /* The coded and shown sizes the decoder was made for. */
    unsigned coded_width;
    unsigned coded_height;
    struct shown shown;
    unsigned surfaces;
    int width;
    int height;
    int ready;
    /* The card can't decode the stream, until it changes to one it can. */
    int refused;
    unsigned without_output;
};

/* Makes the decoder for the stream's format. Returns the surfaces it has, or
 * 0 when the card can't decode the stream. */
static unsigned open_decoder(struct yapfast_nvdec* d, const CUVIDEOFORMAT* format) {
    unsigned cw = format->coded_width, ch = format->coded_height;
    int left = format->display_area.left, top = format->display_area.top;
    int right = format->display_area.right, bottom = format->display_area.bottom;
    if (!cw || !ch || cw > MAX_SIDE || ch > MAX_SIDE || left < 0 || top < 0 || right <= left || bottom <= top ||
        right > (int)cw || bottom > (int)ch || ((left | top | right | bottom) & 1) || !format->progressive_sequence ||
        format->bit_depth_luma_minus8 || format->bit_depth_chroma_minus8 ||
        format->chroma_format != cudaVideoChromaFormat_420)
        return 0;

    CUVIDDECODECAPS caps = {
        .eCodecType = format->codec,
        .eChromaFormat = format->chroma_format,
    };
    if (d->video->cuvidGetDecoderCaps(&caps) != CUDA_SUCCESS || !caps.bIsSupported ||
        !(caps.nOutputFormatMask & (1 << cudaVideoSurfaceFormat_NV12)) || cw > caps.nMaxWidth || ch > caps.nMaxHeight ||
        ((cw + 15) / 16) * ((ch + 15) / 16) > caps.nMaxMBCount || !format->min_num_decode_surfaces ||
        format->min_num_decode_surfaces > 32)
        return 0;

    /* A stream may repeat its format with each keyframe. */
    struct shown shown = {left, top, right, bottom};
    if (d->decoder && d->coded_width == cw && d->coded_height == ch && !memcmp(&d->shown, &shown, sizeof shown) &&
        d->surfaces == format->min_num_decode_surfaces)
        return d->surfaces;
    if (d->decoder) {
        if (d->video->cuvidDestroyDecoder(d->decoder) != CUDA_SUCCESS)
            return 0;
        d->decoder = NULL;
    }
    d->ready = 0;
    d->width = right - left;
    d->height = bottom - top;
    d->coded_width = cw;
    d->coded_height = ch;
    d->shown = shown;
    d->surfaces = format->min_num_decode_surfaces;
    CUVIDDECODECREATEINFO config = {
        .ulWidth = cw,
        .ulHeight = ch,
        .ulNumDecodeSurfaces = format->min_num_decode_surfaces,
        .CodecType = format->codec,
        .ChromaFormat = format->chroma_format,
        .display_area = {(short)left, (short)top, (short)right, (short)bottom},
        .OutputFormat = cudaVideoSurfaceFormat_NV12,
        .DeinterlaceMode = cudaVideoDeinterlaceMode_Weave,
        .ulTargetWidth = (unsigned)d->width,
        .ulTargetHeight = (unsigned)d->height,
        .ulNumOutputSurfaces = 1,
    };
    if (d->video->cuvidCreateDecoder(&d->decoder, &config) != CUDA_SUCCESS)
        return 0;
    return d->surfaces;
}

static int CUDAAPI sequence(void* opaque, CUVIDEOFORMAT* format) {
    struct yapfast_nvdec* d = opaque;
    unsigned surfaces = open_decoder(d, format);
    d->refused = !surfaces;
    return (int)surfaces;
}

static int CUDAAPI decode_picture(void* opaque, CUVIDPICPARAMS* picture) {
    struct yapfast_nvdec* d = opaque;
    return d->decoder && d->video->cuvidDecodePicture(d->decoder, picture) == CUDA_SUCCESS;
}

static int reserve(unsigned char** buffer, size_t* capacity, size_t size) {
    if (*capacity >= size)
        return 1;
    unsigned char* grown = realloc(*buffer, size);
    if (!grown)
        return 0;
    *buffer = grown;
    *capacity = size;
    return 1;
}

static int CUDAAPI display(void* opaque, CUVIDPARSERDISPINFO* picture) {
    struct yapfast_nvdec* d = opaque;
    if (!d->decoder)
        return 0;
    size_t width = (size_t)d->width, height = (size_t)d->height;
    if (!reserve(&d->planes, &d->capacity, width * height * 3 / 2))
        return 0;
    CUVIDPROCPARAMS processing = {
        .progressive_frame = picture->progressive_frame,
        .top_field_first = picture->top_field_first,
    };
    CUdeviceptr surface;
    unsigned pitch;
    if (d->video->cuvidMapVideoFrame(d->decoder, picture->picture_index, &surface, &pitch, &processing) != CUDA_SUCCESS)
        return 0;
    CUDA_MEMCPY2D copy = {
        .srcMemoryType = CU_MEMORYTYPE_DEVICE,
        .srcDevice = surface,
        .srcPitch = pitch,
        .dstMemoryType = CU_MEMORYTYPE_HOST,
        .dstHost = d->planes,
        .dstPitch = width,
        .WidthInBytes = width,
        /* The chroma follows the luma, at the same pitch. */
        .Height = height * 3 / 2,
    };
    int copied = d->cuda->cuMemcpy2D(&copy) == CUDA_SUCCESS;
    if (d->video->cuvidUnmapVideoFrame(d->decoder, surface) != CUDA_SUCCESS || !copied)
        return 0;
    d->ready = 1;
    return 1;
}

void yapfast_nvdec_free(struct yapfast_nvdec* d) {
    if (!d)
        return;
    if (d->context) {
        CUcontext popped;
        if (d->cuda->cuCtxPushCurrent(d->context) == CUDA_SUCCESS) {
            if (d->parser)
                d->video->cuvidDestroyVideoParser(d->parser);
            if (d->decoder)
                d->video->cuvidDestroyDecoder(d->decoder);
            d->cuda->cuCtxPopCurrent(&popped);
        }
        d->cuda->cuCtxDestroy(d->context);
    }
    cuvid_free_functions(&d->video);
    cuda_free_functions(&d->cuda);
    free(d->planes);
    free(d->av1);
    free(d);
}

struct yapfast_nvdec* yapfast_nvdec_new(int codec) {
    static const cudaVideoCodec codecs[] = {
        [YAPFAST_H264] = cudaVideoCodec_H264,
        [YAPFAST_HEVC] = cudaVideoCodec_HEVC,
        [YAPFAST_AV1] = cudaVideoCodec_AV1,
    };
    if (codec < 0 || (size_t)codec >= sizeof codecs / sizeof *codecs)
        return NULL;
    struct yapfast_nvdec* d = calloc(1, sizeof *d);
    if (!d)
        return NULL;
    d->codec = codec;
    CUdevice device;
    if (cuda_load_functions(&d->cuda, NULL) < 0 || cuvid_load_functions(&d->video, NULL) < 0 ||
        !d->video->cuvidGetDecoderCaps || d->cuda->cuInit(0) != CUDA_SUCCESS ||
        d->cuda->cuDeviceGet(&device, 0) != CUDA_SUCCESS ||
        d->cuda->cuCtxCreate(&d->context, CU_CTX_SCHED_BLOCKING_SYNC, device) != CUDA_SUCCESS) {
        yapfast_nvdec_free(d);
        return NULL;
    }

    CUVIDDECODECAPS caps = {.eCodecType = codecs[codec], .eChromaFormat = cudaVideoChromaFormat_420};
    CUVIDPARSERPARAMS parser = {
        .CodecType = codecs[codec],
        .ulMaxNumDecodeSurfaces = 1,
        .ulMaxDisplayDelay = 0,
        .pUserData = d,
        .pfnSequenceCallback = sequence,
        .pfnDecodePicture = decode_picture,
        .pfnDisplayPicture = display,
    };
    int opened = d->video->cuvidGetDecoderCaps(&caps) == CUDA_SUCCESS && caps.bIsSupported &&
                 d->video->cuvidCreateVideoParser(&d->parser, &parser) == CUDA_SUCCESS;
    CUcontext popped;
    if (d->cuda->cuCtxPopCurrent(&popped) != CUDA_SUCCESS || !opened) {
        yapfast_nvdec_free(d);
        return NULL;
    }
    return d;
}

/* Go Live leaves the final AV1 OBU unsized for DAVE. NVIDIA's parser
 * requires a size on every OBU. Copy only when inserting the missing size. */
static int av1_sizes(struct yapfast_nvdec* d, const unsigned char** data, size_t* size) {
    size_t at = 0;
    while (at < *size) {
        size_t start = at;
        unsigned char header = (*data)[at++];
        if (header & 4) {
            if (at == *size)
                return 0;
            ++at;
        }
        if (!(header & 2)) {
            size_t payload = *size - at;
            unsigned char leb[8];
            size_t n = 0;
            do {
                leb[n++] = (unsigned char)((payload & 127) | (payload >= 128 ? 128 : 0));
                payload >>= 7;
            } while (payload);
            if (!reserve(&d->av1, &d->av1_capacity, *size + n))
                return 0;
            memcpy(d->av1, *data, at);
            d->av1[start] |= 2;
            memcpy(d->av1 + at, leb, n);
            memcpy(d->av1 + at + n, *data + at, *size - at);
            *data = d->av1;
            *size += n;
            return 1;
        }
        uint64_t payload = 0;
        unsigned shift = 0;
        unsigned char byte;
        do {
            if (at == *size || shift == 56)
                return 0;
            byte = (*data)[at++];
            payload |= (uint64_t)(byte & 127) << shift;
            shift += 7;
        } while (byte & 128);
        if (payload > *size - at)
            return 0;
        at += (size_t)payload;
    }
    return 1;
}

int yapfast_nvdec_decode(struct yapfast_nvdec* d, const unsigned char* data, size_t size,
                         struct yapfast_picture* picture) {
    if (!size || size > INT_MAX)
        return -1;
    if (d->codec == YAPFAST_AV1 && !av1_sizes(d, &data, &size))
        return -1;
    if (d->cuda->cuCtxPushCurrent(d->context) != CUDA_SUCCESS)
        return -1;
    d->ready = 0;
    CUVIDSOURCEDATAPACKET packet = {
        .flags = CUVID_PKT_ENDOFPICTURE,
        .payload_size = (unsigned)size,
        .payload = data,
    };
    CUresult result = d->video->cuvidParseVideoData(d->parser, &packet);
    CUcontext popped;
    if (d->cuda->cuCtxPopCurrent(&popped) != CUDA_SUCCESS)
        return -1;
    if (d->refused)
        return -2;
    if (result != CUDA_SUCCESS)
        return -1;
    /* A parser that never displays pictures must also yield to software. */
    if (!d->ready)
        return ++d->without_output >= 32 ? -1 : 0;
    d->without_output = 0;
    *picture = (struct yapfast_picture){
        .width = d->width,
        .height = d->height,
        .y = d->planes,
        .u = d->planes + (size_t)d->width * (size_t)d->height,
        .y_stride = d->width,
        .u_stride = d->width,
    };
    return 1;
}
