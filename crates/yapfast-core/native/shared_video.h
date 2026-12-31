/* DX12 owns the output textures. Only the worker's D3D11 decoder writes
 * them, and only while it owns the corresponding triple-buffer slot. */
struct shared_target {
    uint64_t token;
    unsigned slot, width, height, input_width, input_height;
};

struct video_output {
    uint64_t token;
    ID3D11VideoProcessorOutputView* view;
};

struct video_processor {
    ID3D11VideoProcessorEnumerator* formats;
    ID3D11VideoProcessor* processor;
    /* FFmpeg rotates through slices of a decoder texture array. A view
     * keeps that array alive, so its address cannot be recycled under us. */
    ID3D11Resource* source;
    ID3D11VideoProcessorInputView* inputs[64];
    struct video_output outputs[3];
    unsigned width, height, input_width, input_height;
    int bt709, full_range;
};

static void clear_inputs(struct video_processor* p) {
    for (unsigned i = 0; i < sizeof p->inputs / sizeof p->inputs[0]; ++i) {
        if (p->inputs[i])
            ID3D11VideoProcessorInputView_Release(p->inputs[i]);
        p->inputs[i] = NULL;
    }
    p->source = NULL;
}

static void close_processor(struct video_processor* p) {
    clear_inputs(p);
    for (unsigned i = 0; i < 3; ++i)
        if (p->outputs[i].view)
            ID3D11VideoProcessorOutputView_Release(p->outputs[i].view);
    if (p->processor)
        ID3D11VideoProcessor_Release(p->processor);
    if (p->formats)
        ID3D11VideoProcessorEnumerator_Release(p->formats);
    *p = (struct video_processor){0};
}

static int configure_processor(struct video_processor* p, AVD3D11VADeviceContext* device,
                               const struct shared_target* t, int bt709, int full_range) {
    if (p->bt709 == bt709 && p->full_range == full_range && p->width == t->width && p->height == t->height &&
        p->input_width == t->input_width && p->input_height == t->input_height)
        return p->processor != NULL;

    close_processor(p);
    p->bt709 = bt709;
    p->full_range = full_range;
    p->width = t->width;
    p->height = t->height;
    p->input_width = t->input_width;
    p->input_height = t->input_height;
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC desc = {
        .InputFrameFormat = D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        .InputFrameRate = {60, 1},
        .InputWidth = p->input_width,
        .InputHeight = p->input_height,
        .OutputFrameRate = {60, 1},
        .OutputWidth = p->width,
        .OutputHeight = p->height,
        .Usage = D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
    };
    if (FAILED(ID3D11VideoDevice_CreateVideoProcessorEnumerator(device->video_device, &desc, &p->formats)) ||
        FAILED(ID3D11VideoDevice_CreateVideoProcessor(device->video_device, p->formats, 0, &p->processor)))
        return 0;

    ID3D11VideoContext* context = device->video_context;
    /* The window's packed YUV shader uses limited-range BT.601. */
    D3D11_VIDEO_PROCESSOR_COLOR_SPACE input = {
        .YCbCr_Matrix = bt709,
        .Nominal_Range = full_range ? D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_0_255
                                    : D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_16_235,
    };
    D3D11_VIDEO_PROCESSOR_COLOR_SPACE output = {.Nominal_Range = D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_0_255};
    ID3D11VideoContext_VideoProcessorSetStreamColorSpace(context, p->processor, 0, &input);
    ID3D11VideoContext_VideoProcessorSetOutputColorSpace(context, p->processor, &output);
    RECT src = {0, 0, (LONG)p->input_width, (LONG)p->input_height};
    RECT dst = {0, 0, (LONG)p->width, (LONG)p->height};
    ID3D11VideoContext_VideoProcessorSetStreamSourceRect(context, p->processor, 0, TRUE, &src);
    ID3D11VideoContext_VideoProcessorSetStreamDestRect(context, p->processor, 0, TRUE, &dst);
    ID3D11VideoContext_VideoProcessorSetStreamAutoProcessingMode(context, p->processor, 0, FALSE);
    ID3D11VideoContext_VideoProcessorSetStreamFrameFormat(context, p->processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
    ID3D11VideoContext_VideoProcessorSetOutputAlphaFillMode(context, p->processor, D3D11_VIDEO_PROCESSOR_ALPHA_FILL_MODE_OPAQUE, 0);
    return 1;
}

static ID3D11VideoProcessorOutputView* open_output(struct video_processor* p,
                                                   AVD3D11VADeviceContext* device,
                                                   const struct shared_target* t) {
    struct video_output* out = &p->outputs[t->slot];
    if (out->token == t->token)
        return out->view;
    if (out->view)
        ID3D11VideoProcessorOutputView_Release(out->view);
    *out = (struct video_output){.token = t->token};

    ID3D11Device1* d1 = NULL;
    if (FAILED(ID3D11Device_QueryInterface(device->device, &IID_ID3D11Device1, (void**)&d1)))
        return NULL;
    WCHAR name[48];
    swprintf(name, 48, L"Local\\Yapfast-%016llx", (unsigned long long)t->token);
    ID3D11Texture2D* texture = NULL;
    HRESULT hr = ID3D11Device1_OpenSharedResourceByName(d1, name,
        DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE, &IID_ID3D11Texture2D, (void**)&texture);
    ID3D11Device1_Release(d1);
    if (FAILED(hr))
        return NULL;
    D3D11_TEXTURE2D_DESC desc;
    ID3D11Texture2D_GetDesc(texture, &desc);
    if (desc.Width == p->width && desc.Height == p->height && desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM) {
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC view = {.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D};
        ID3D11VideoDevice_CreateVideoProcessorOutputView(device->video_device, (ID3D11Resource*)texture,
                                                         p->formats, &view, &out->view);
    }
    ID3D11Texture2D_Release(texture);
    return out->view;
}

static int present_video(struct video_processor* p, AVD3D11VADeviceContext* device,
                         AVFrame* frame, const struct shared_target* t, int bt709, int full_range) {
    if (!t || !t->token || t->slot >= 3 || t->input_width != (unsigned)frame->width ||
        t->input_height != (unsigned)frame->height || !configure_processor(p, device, t, bt709, full_range))
        return 0;
    ID3D11VideoProcessorOutputView* out = open_output(p, device, t);
    if (!out)
        return 0;

    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC desc = {
        .ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D,
        .Texture2D.ArraySlice = (UINT)(uintptr_t)frame->data[1],
    };
    ID3D11Resource* source = (ID3D11Resource*)frame->data[0];
    UINT slice = desc.Texture2D.ArraySlice;
    if (p->source != source)
        clear_inputs(p);
    int cache = slice < sizeof p->inputs / sizeof p->inputs[0];
    ID3D11VideoProcessorInputView* input = cache ? p->inputs[slice] : NULL;
    if (!input) {
        if (FAILED(ID3D11VideoDevice_CreateVideoProcessorInputView(device->video_device,
                source, p->formats, &desc, &input)))
            return 0;
        if (cache) {
            p->source = source;
            p->inputs[slice] = input;
        }
    }
    D3D11_VIDEO_PROCESSOR_STREAM stream = {.Enable = TRUE, .pInputSurface = input};
    HRESULT hr = ID3D11VideoContext_VideoProcessorBlt(device->video_context, p->processor, out, 0, 1, &stream);
    if (!cache)
        ID3D11VideoProcessorInputView_Release(input);
    return SUCCEEDED(hr);
}
