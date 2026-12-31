/* One VA processor output per video slot. Transfer the DMA-BUF fd once
 * over a local datagram socket. The high token bit acknowledges EGL import. */
#include <dlfcn.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <va/va_drmcommon.h>
#include <va/va_vpp.h>
#include "libavutil/hwcontext_vaapi.h"

struct va_output {
    uint64_t token;
    VADisplay display;
    VAConfigID config;
    VAContextID context;
    VASurfaceID surface;
    int width, height, exported;
};

static void close_va_output(struct va_output* o) {
    if (!o->display)
        return;
    if (o->context != VA_INVALID_ID)
        vaDestroyContext(o->display, o->context);
    if (o->surface != VA_INVALID_ID)
        vaDestroySurfaces(o->display, &o->surface, 1);
    if (o->config != VA_INVALID_ID)
        vaDestroyConfig(o->display, o->config);
    o->display = NULL;
}

static int export_va_output(struct va_output* o) {
    void* lib = dlopen("libva.so.2", RTLD_NOW | RTLD_LOCAL);
    if (!lib)
        return 0;
    VAStatus (*export_surface)(VADisplay, VASurfaceID, uint32_t, uint32_t, void*) =
        dlsym(lib, "vaExportSurfaceHandle");
    VADRMPRIMESurfaceDescriptor desc = {0};
    int ok = export_surface && export_surface(o->display, o->surface, VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2,
             VA_EXPORT_SURFACE_READ_ONLY | VA_EXPORT_SURFACE_COMPOSED_LAYERS, &desc) == VA_STATUS_SUCCESS;
    dlclose(lib);
    if (!ok)
        return 0;
    int sock = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0);
    ok = 0;
    if (sock >= 0 && desc.num_objects == 1 && desc.num_layers == 1 && desc.layers[0].num_planes == 1) {
        struct sockaddr_un addr = {.sun_family = AF_UNIX};
        int len = snprintf(addr.sun_path + 1, sizeof addr.sun_path - 1, "yapfast-%016llx",
                           (unsigned long long)o->token);
        uint64_t modifier = desc.objects[0].drm_format_modifier;
        uint32_t metadata[] = {desc.layers[0].drm_format, desc.layers[0].offset[0],
                               desc.layers[0].pitch[0], (uint32_t)modifier, (uint32_t)(modifier >> 32)};
        struct iovec data = {metadata, sizeof metadata};
        union { struct cmsghdr align; char bytes[CMSG_SPACE(sizeof(int))]; } control = {0};
        struct msghdr msg = {.msg_name = &addr, .msg_namelen = offsetof(struct sockaddr_un, sun_path) + 1 + len,
            .msg_iov = &data, .msg_iovlen = 1, .msg_control = control.bytes, .msg_controllen = sizeof control};
        struct cmsghdr* c = CMSG_FIRSTHDR(&msg);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(c), &desc.objects[0].fd, sizeof(int));
        ok = sendmsg(sock, &msg, MSG_DONTWAIT) == sizeof metadata;
    }
    if (sock >= 0)
        close(sock);
    for (unsigned i = 0; i < desc.num_objects; i++)
        close(desc.objects[i].fd);
    return ok;
}

static int present_va(struct va_output* o, AVFrame* frame, uint64_t token,
                      int width, int height, int hd, int full) {
    AVHWFramesContext* frames = (AVHWFramesContext*)frame->hw_frames_ctx->data;
    AVVAAPIDeviceContext* device = frames->device_ctx->hwctx;
    VADisplay d = device->display;
    uint64_t key = token & (UINT64_MAX >> 1);
    if (full || !key)
        return 0;
    if (o->token != key) {
        close_va_output(o);
        *o = (struct va_output){key, d, VA_INVALID_ID, VA_INVALID_ID, VA_INVALID_ID, width, height, 0};
        VASurfaceAttrib attr = {.type = VASurfaceAttribPixelFormat, .flags = VA_SURFACE_ATTRIB_SETTABLE,
            .value = {.type = VAGenericValueTypeInteger, .value.i = VA_FOURCC_BGRA}};
        if (vaCreateConfig(d, VAProfileNone, VAEntrypointVideoProc, NULL, 0, &o->config) ||
            vaCreateSurfaces(d, VA_RT_FORMAT_RGB32, width, height, &o->surface, 1, &attr, 1) ||
            vaCreateContext(d, o->config, width, height, VA_PROGRESSIVE, &o->surface, 1, &o->context) ||
            !export_va_output(o)) {
            close_va_output(o);
            return 0;
        }
        o->exported = 1;
    }
    if (!o->exported || token == key || width != o->width || height != o->height)
        return 0;
    VARectangle source = {0, 0, frame->width, frame->height};
    VAProcPipelineParameterBuffer params = {
        .surface = (VASurfaceID)(uintptr_t)frame->data[3], .surface_region = &source,
        .surface_color_standard = hd ? VAProcColorStandardBT709 : VAProcColorStandardBT601,
        .output_color_standard = VAProcColorStandardSRGB,
    };
    VABufferID buffer;
    if (vaCreateBuffer(d, o->context, VAProcPipelineParameterBufferType, sizeof params, 1, &params, &buffer))
        return 0;
    int ok = !vaBeginPicture(d, o->context, o->surface);
    if (ok) {
        ok = !vaRenderPicture(d, o->context, &buffer, 1);
        if (vaEndPicture(d, o->context))
            ok = 0;
    }
    vaDestroyBuffer(d, buffer);
    return ok && !vaSyncSurface(d, o->surface);
}
