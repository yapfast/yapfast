/* Showing a picture at the size it's shown: an I420 picture scaled and
 * converted to RGBA through the libyuv inside Yapfast's libwebrtc archive, into
 * buffers the caller keeps, so no frame needs a buffer of its own. */
#include "libyuv/convert_argb.h"
#include "libyuv/planar_functions.h"
#include "libyuv/scale.h"
#include "libyuv/scale_uv.h"

/* The same layout as decode.c's. */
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

/* Scales `picture` into `scratch`, an I420 buffer of `width` by `height`,
 * unless it's that size already, and converts it to RGBA in `rgba`, whose
 * rows are `stride` bytes apart. */
void yapfast_i420_to_rgba(const struct yapfast_picture* picture, unsigned char* scratch, unsigned char* rgba,
                          int stride, int width, int height) {
    const unsigned char *y = picture->y, *u = picture->u, *v = picture->v;
    int y_stride = picture->y_stride, u_stride = picture->u_stride, v_stride = picture->v_stride;
    if (picture->width != width || picture->height != height) {
        int chroma = (width + 1) / 2;
        unsigned char* sy = scratch;
        unsigned char* su = sy + (size_t)width * height;
        unsigned char* sv = su + (size_t)chroma * ((height + 1) / 2);
        I420Scale(y, y_stride, u, u_stride, v, v_stride, picture->width, picture->height, sy, width, su, chroma, sv,
                  chroma, width, height, kFilterBilinear);
        y = sy;
        u = su;
        v = sv;
        y_stride = width;
        u_stride = chroma;
        v_stride = chroma;
    }
    /* libyuv's ABGR is R, G, B, A in memory. */
    I420ToABGR(y, y_stride, u, u_stride, v, v_stride, rgba, stride, width, height);
}

/* Y fills the upper rows. U and V share each row below it. */
void yapfast_pack_yuv(const struct yapfast_picture* p, unsigned char* out, int width, int height) {
    unsigned char* u = out + (size_t)width * height;
    I420Scale(p->y, p->y_stride, p->u, p->u_stride, p->v, p->v_stride, p->width, p->height, out, width, u, width,
              u + width / 2, width, width, height, kFilterBilinear);
}

/* Scales an NV12 picture (Y in `y`, interleaved UV in `u`) into `scratch`
 * unless it's already `width` by `height`, and converts it to RGBA in `rgba`. */
void yapfast_nv12_to_rgba(const struct yapfast_picture* picture, unsigned char* scratch, unsigned char* rgba,
                          int stride, int width, int height) {
    const unsigned char *y = picture->y, *uv = picture->u;
    int y_stride = picture->y_stride, uv_stride = picture->u_stride;
    if (picture->width != width || picture->height != height) {
        int uv_stride_out = ((width + 1) / 2) * 2;
        unsigned char* sy = scratch;
        unsigned char* suv = sy + (size_t)width * height;
        NV12Scale(y, y_stride, uv, uv_stride, picture->width, picture->height, sy, width, suv, uv_stride_out, width,
                  height, kFilterBilinear);
        y = sy;
        uv = suv;
        y_stride = width;
        uv_stride = uv_stride_out;
    }
    /* libyuv's ABGR is R, G, B, A in memory. */
    NV12ToABGR(y, y_stride, uv, uv_stride, rgba, stride, width, height);
}

/* The same from an NV12 picture, whose chroma is scaled through `scratch`,
 * half of `width` times `height` bytes, unless it's that size already. */
void yapfast_pack_nv12(const struct yapfast_picture* p, unsigned char* scratch, unsigned char* out, int width,
                       int height) {
    const unsigned char* uv = p->u;
    int uv_stride = p->u_stride;
    if (p->width != width || p->height != height) {
        UVScale(uv, uv_stride, (p->width + 1) / 2, (p->height + 1) / 2, scratch, width, width / 2, height / 2,
                kFilterBilinear);
        uv = scratch;
        uv_stride = width;
    }
    ScalePlane(p->y, p->y_stride, p->width, p->height, out, width, width, height, kFilterBilinear);
    unsigned char* u = out + (size_t)width * height;
    SplitUVPlane(uv, uv_stride, u, width, u + width / 2, width, width / 2, height / 2);
}
