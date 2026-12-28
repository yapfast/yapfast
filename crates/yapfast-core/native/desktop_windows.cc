/* Windows Graphics Capture and video processing for Go Live. */
#include <d3d11.h>
#include <dxgi1_6.h>
#include <roapi.h>
#include <windows.graphics.capture.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <windows.h>
#include <wrl/client.h>
#include <wrl/wrappers/corewrappers.h>

#include <cstdint>
#include <memory>
#include <new>

using Microsoft::WRL::ComPtr;
using Microsoft::WRL::Wrappers::HStringReference;
using namespace ABI::Windows::Graphics::Capture;
namespace DirectX = ABI::Windows::Graphics::DirectX;
namespace D3D = DirectX::Direct3D11;

namespace {
constexpr auto format = DirectX::DirectXPixelFormat_B8G8R8A8UIntNormalized;

struct Apartment {
    HRESULT status = RoInitialize(RO_INIT_MULTITHREADED);
    ~Apartment() {
        if (SUCCEEDED(status))
            RoUninitialize();
    }
};

template <typename T> void close(const ComPtr<T>& object) {
    ComPtr<ABI::Windows::Foundation::IClosable> closable;
    if (object && SUCCEEDED(object.As(&closable)))
        closable->Close();
}

struct Desktop {
    HWND window = nullptr;
    HMONITOR monitor = nullptr;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    ComPtr<D3D::IDirect3DDevice> runtime_device;
    ComPtr<IDirect3D11CaptureFramePool> pool;
    ComPtr<IGraphicsCaptureSession> session;
    ABI::Windows::Graphics::SizeInt32 size{};
    ComPtr<ID3D11VideoDevice> video;
    ComPtr<ID3D11VideoContext> processor_context;
    ComPtr<ID3D11VideoProcessorEnumerator> formats;
    ComPtr<ID3D11VideoProcessor> processor;
    ~Desktop() {
        close(session);
        close(pool);
    }
};

HMONITOR source_monitor(uintptr_t id) {
    if (id > UINT_MAX)
        return nullptr;
    DISPLAY_DEVICEW display{};
    display.cb = sizeof(display);
    if (!EnumDisplayDevicesW(nullptr, static_cast<DWORD>(id), &display, 0) ||
        !(display.StateFlags & DISPLAY_DEVICE_ACTIVE))
        return nullptr;
    struct Search {
        const wchar_t* device;
        HMONITOR found;
    } search{display.DeviceName, nullptr};
    EnumDisplayMonitors(
        nullptr, nullptr,
        [](HMONITOR monitor, HDC, LPRECT, LPARAM data) -> BOOL {
            auto& search = *reinterpret_cast<Search*>(data);
            MONITORINFOEXW info{};
            info.cbSize = sizeof(info);
            if (GetMonitorInfoW(monitor, reinterpret_cast<MONITORINFO*>(&info)) &&
                lstrcmpiW(info.szDevice, search.device) == 0) {
                search.found = monitor;
                return FALSE;
            }
            return TRUE;
        },
        reinterpret_cast<LPARAM>(&search));
    return search.found;
}

} // namespace

extern "C" HRESULT yapfast_capture_open(ID3D11Device* device, uintptr_t id, bool window,
                                        unsigned width, unsigned height, unsigned fps,
                                        Desktop** out) noexcept {
    *out = nullptr;
    // Capture sessions can be replaced while their free-threaded pool is still
    // finishing shutdown. Keep the worker's WinRT apartment alive across switches.
    static thread_local Apartment apartment;
    std::unique_ptr<Desktop> capture(new (std::nothrow) Desktop);
    if (!capture)
        return E_OUTOFMEMORY;
    HRESULT hr = apartment.status;
    // An existing STA can use the free-threaded capture pool too.
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE)
        return hr;
    capture->window = window ? reinterpret_cast<HWND>(id) : nullptr;
    capture->monitor = window ? MonitorFromWindow(capture->window, MONITOR_DEFAULTTONULL) : source_monitor(id);
    if (!capture->monitor)
        return DXGI_ERROR_NOT_FOUND;

    capture->device = device;
    device->GetImmediateContext(&capture->context);
    ComPtr<IDXGIDevice> dxgi;
    ComPtr<IInspectable> runtime;
    if (FAILED(hr = capture->device.As(&capture->video)) ||
        FAILED(hr = capture->context.As(&capture->processor_context)) ||
        FAILED(hr = capture->device.As(&dxgi)) ||
        FAILED(hr = CreateDirect3D11DeviceFromDXGIDevice(dxgi.Get(), &runtime)) ||
        FAILED(hr = runtime.As(&capture->runtime_device)))
        return hr;

    ComPtr<IGraphicsCaptureItemInterop> factory;
    ComPtr<IGraphicsCaptureItem> item;
    ComPtr<IDirect3D11CaptureFramePoolStatics2> pools;
    if (FAILED(hr = RoGetActivationFactory(
                   HStringReference(RuntimeClass_Windows_Graphics_Capture_GraphicsCaptureItem).Get(),
                   IID_PPV_ARGS(&factory))))
        return hr;
    hr = window ? factory->CreateForWindow(capture->window, IID_PPV_ARGS(&item))
                : factory->CreateForMonitor(capture->monitor, IID_PPV_ARGS(&item));
    if (FAILED(hr) || FAILED(hr = item->get_Size(&capture->size)) ||
        FAILED(hr = RoGetActivationFactory(
                   HStringReference(RuntimeClass_Windows_Graphics_Capture_Direct3D11CaptureFramePool).Get(),
                   IID_PPV_ARGS(&pools))) ||
        FAILED(hr = pools->CreateFreeThreaded(capture->runtime_device.Get(), format, 2, capture->size, &capture->pool)) ||
        FAILED(hr = capture->pool->CreateCaptureSession(item.Get(), &capture->session)) ||
        FAILED(hr = capture->session->StartCapture()))
        return hr;

    D3D11_VIDEO_PROCESSOR_CONTENT_DESC desc{};
    desc.InputFrameFormat = D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
    desc.InputWidth = capture->size.Width;
    desc.InputHeight = capture->size.Height;
    desc.OutputWidth = width;
    desc.OutputHeight = height;
    desc.InputFrameRate = desc.OutputFrameRate = {fps, 1};
    desc.Usage = D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
    if (FAILED(hr = capture->video->CreateVideoProcessorEnumerator(&desc, &capture->formats)) ||
        FAILED(hr = capture->video->CreateVideoProcessor(capture->formats.Get(), 0, &capture->processor)))
        return hr;
    auto* processor = capture->processor.Get();
    auto* context = capture->processor_context.Get();
    context->VideoProcessorSetStreamAutoProcessingMode(processor, 0, FALSE);
    context->VideoProcessorSetStreamFrameFormat(processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
    D3D11_VIDEO_PROCESSOR_COLOR_SPACE rgb{};
    rgb.Nominal_Range = D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_0_255;
    context->VideoProcessorSetStreamColorSpace(processor, 0, &rgb);
    D3D11_VIDEO_PROCESSOR_COLOR_SPACE yuv{};
    yuv.Nominal_Range = D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_16_235;
    context->VideoProcessorSetOutputColorSpace(processor, &yuv);
    *out = capture.release();
    return S_OK;
}

extern "C" void yapfast_capture_close(Desktop* capture) noexcept {
    delete capture;
}

extern "C" HRESULT yapfast_capture_blit(Desktop* capture, ID3D11Texture2D* target) noexcept {
    if (capture->window && !IsWindow(capture->window))
        return DXGI_ERROR_ACCESS_LOST;
    ComPtr<IDirect3D11CaptureFrame> frame;
    HRESULT hr = capture->pool->TryGetNextFrame(&frame);
    if (FAILED(hr))
        return hr;
    if (!frame)
        return S_FALSE;
    // At most two frames fit in the pool. Take the newer frame if both have arrived.
    ComPtr<IDirect3D11CaptureFrame> newer;
    if (SUCCEEDED(capture->pool->TryGetNextFrame(&newer)) && newer)
        frame = std::move(newer);
    ABI::Windows::Graphics::SizeInt32 size{};
    if (FAILED(hr = frame->get_ContentSize(&size)))
        return hr;
    if (size.Width <= 0 || size.Height <= 0)
        return S_FALSE;

    if (size.Width != capture->size.Width || size.Height != capture->size.Height)
        return DXGI_ERROR_ACCESS_LOST;
    ComPtr<D3D::IDirect3DSurface> surface;
    ComPtr<::Windows::Graphics::DirectX::Direct3D11::IDirect3DDxgiInterfaceAccess> access;
    ComPtr<ID3D11Texture2D> texture;
    if (FAILED(hr = frame->get_Surface(&surface)) || FAILED(hr = surface.As(&access)) ||
        FAILED(hr = access->GetInterface(IID_PPV_ARGS(&texture))))
        return hr;

    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC in{};
    in.ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D;
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC out{};
    out.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
    ComPtr<ID3D11VideoProcessorInputView> input;
    ComPtr<ID3D11VideoProcessorOutputView> output;
    if (FAILED(hr = capture->video->CreateVideoProcessorInputView(texture.Get(), capture->formats.Get(), &in, &input)) ||
        FAILED(hr = capture->video->CreateVideoProcessorOutputView(target, capture->formats.Get(), &out, &output)))
        return hr;
    D3D11_VIDEO_PROCESSOR_STREAM stream{};
    stream.Enable = TRUE;
    stream.pInputSurface = input.Get();
    return capture->processor_context->VideoProcessorBlt(capture->processor.Get(), output.Get(), 0, 1, &stream);
}
