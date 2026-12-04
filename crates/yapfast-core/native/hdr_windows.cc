/* Windows Graphics Capture and native HDR10 presentation for Go Live. */
#include <d3d11.h>
#include <dxgi1_6.h>
#include <roapi.h>
#include <windows.graphics.capture.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <windows.h>
#include <wrl/client.h>
#include <wrl/wrappers/corewrappers.h>

#include <algorithm>
#include <cstdint>
#include <memory>
#include <new>

using Microsoft::WRL::ComPtr;
using Microsoft::WRL::Wrappers::HStringReference;
using namespace ABI::Windows::Graphics::Capture;
namespace DirectX = ABI::Windows::Graphics::DirectX;
namespace D3D = DirectX::Direct3D11;

namespace {
constexpr DXGI_COLOR_SPACE_TYPE pq2020 = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
constexpr auto fp16 = DirectX::DirectXPixelFormat_R16G16B16A16Float;

LRESULT CALLBACK window_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
    return DefWindowProcW(window, message, wparam, lparam);
}

struct HdrWindow {
    HWND window = nullptr;
    ComPtr<ID3D11DeviceContext> context;
    ComPtr<IDXGISwapChain3> swapchain;
    ComPtr<ID3D11Texture2D> buffer;
    unsigned width = 0, height = 0;
    ULONGLONG next_output_check = 0;
    ~HdrWindow() {
        if (window && IsWindow(window))
            DestroyWindow(window);
    }

    bool hdr_output() {
        ComPtr<IDXGIOutput> output;
        ComPtr<IDXGIOutput6> advanced;
        DXGI_OUTPUT_DESC1 desc{};
        return SUCCEEDED(swapchain->GetContainingOutput(&output)) && SUCCEEDED(output.As(&advanced)) &&
               SUCCEEDED(advanced->GetDesc1(&desc)) && desc.ColorSpace == pq2020;
    }

    HRESULT resize(unsigned w, unsigned h) {
        buffer.Reset();
        HRESULT hr = swapchain->ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, 0);
        if (FAILED(hr))
            return hr;
        hr = swapchain->GetBuffer(0, IID_PPV_ARGS(&buffer));
        if (FAILED(hr))
            return hr;
        hr = swapchain->SetColorSpace1(pq2020);
        if (SUCCEEDED(hr)) {
            width = w;
            height = h;
        }
        return hr;
    }
};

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

struct HdrCapture {
    HWND window = nullptr;
    HMONITOR monitor = nullptr;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    ComPtr<ID3D11Texture2D> staging;
    ComPtr<D3D::IDirect3DDevice> runtime_device;
    ComPtr<IDirect3D11CaptureFramePool> pool;
    ComPtr<IGraphicsCaptureSession> session;
    ABI::Windows::Graphics::SizeInt32 size{};
    bool mapped = false;

    void unmap() {
        if (mapped)
            context->Unmap(staging.Get(), 0);
        mapped = false;
    }

    ~HdrCapture() {
        unmap();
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

ComPtr<IDXGIAdapter1> hdr_adapter(HMONITOR monitor, DXGI_OUTPUT_DESC1* located = nullptr) {
    ComPtr<IDXGIFactory1> factory;
    if (FAILED(CreateDXGIFactory1(IID_PPV_ARGS(&factory))))
        return nullptr;
    for (UINT a = 0;; ++a) {
        ComPtr<IDXGIAdapter1> adapter;
        HRESULT hr = factory->EnumAdapters1(a, &adapter);
        if (FAILED(hr))
            break;
        for (UINT o = 0;; ++o) {
            ComPtr<IDXGIOutput> output;
            hr = adapter->EnumOutputs(o, &output);
            if (FAILED(hr))
                break;
            ComPtr<IDXGIOutput6> advanced;
            DXGI_OUTPUT_DESC1 desc{};
            if (SUCCEEDED(output.As(&advanced)) && SUCCEEDED(advanced->GetDesc1(&desc)) &&
                (!monitor || desc.Monitor == monitor) && desc.ColorSpace == pq2020) {
                if (located)
                    *located = desc;
                return adapter;
            }
        }
    }
    return nullptr;
}
} // namespace

extern "C" HRESULT yapfast_hdr_capture_open(uintptr_t id, bool window, HdrCapture** out) noexcept {
    *out = nullptr;
    // Capture sessions can be replaced while their free-threaded pool is still
    // finishing shutdown. Keep the worker's WinRT apartment alive across switches.
    static thread_local Apartment apartment;
    std::unique_ptr<HdrCapture> capture(new (std::nothrow) HdrCapture);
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
    auto adapter = hdr_adapter(capture->monitor);
    if (!adapter)
        return DXGI_ERROR_UNSUPPORTED;
    ComPtr<IDXGIDevice> dxgi;
    ComPtr<IInspectable> runtime;
    if (FAILED(hr = D3D11CreateDevice(adapter.Get(), D3D_DRIVER_TYPE_UNKNOWN, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                                      nullptr, 0, D3D11_SDK_VERSION, &capture->device, nullptr, &capture->context)) ||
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
        FAILED(hr = pools->CreateFreeThreaded(capture->runtime_device.Get(), fp16, 2, capture->size, &capture->pool)) ||
        FAILED(hr = capture->pool->CreateCaptureSession(item.Get(), &capture->session)) ||
        FAILED(hr = capture->session->StartCapture()))
        return hr;
    *out = capture.release();
    return S_OK;
}

struct CapturedHdrFrame {
    const uint16_t* pixels;
    unsigned width, height, stride;
};

extern "C" HRESULT yapfast_hdr_capture_frame(HdrCapture* capture, CapturedHdrFrame* out) noexcept {
    capture->unmap();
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
    if (size.Width != capture->size.Width || size.Height != capture->size.Height) {
        close(frame);
        frame.Reset();
        if (FAILED(hr = capture->pool->Recreate(capture->runtime_device.Get(), fp16, 2, size)))
            return hr;
        capture->size = size;
        capture->staging.Reset();
        return S_FALSE;
    }
    ComPtr<D3D::IDirect3DSurface> surface;
    ComPtr<::Windows::Graphics::DirectX::Direct3D11::IDirect3DDxgiInterfaceAccess> access;
    ComPtr<ID3D11Texture2D> texture;
    if (FAILED(hr = frame->get_Surface(&surface)) || FAILED(hr = surface.As(&access)) ||
        FAILED(hr = access->GetInterface(IID_PPV_ARGS(&texture))))
        return hr;
    if (!capture->staging) {
        D3D11_TEXTURE2D_DESC desc{};
        texture->GetDesc(&desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        desc.MiscFlags = 0;
        if (FAILED(hr = capture->device->CreateTexture2D(&desc, nullptr, &capture->staging)))
            return hr;
    }
    capture->context->CopyResource(capture->staging.Get(), texture.Get());
    D3D11_MAPPED_SUBRESOURCE mapped{};
    if (FAILED(hr = capture->context->Map(capture->staging.Get(), 0, D3D11_MAP_READ, 0, &mapped)))
        return hr;
    capture->mapped = true;
    *out = {static_cast<const uint16_t*>(mapped.pData), static_cast<unsigned>(size.Width),
            static_cast<unsigned>(size.Height), mapped.RowPitch / 2};
    return S_OK;
}

extern "C" void yapfast_hdr_capture_free(HdrCapture* capture) {
    delete capture;
}
extern "C" void yapfast_hdr_capture_unmap(HdrCapture* capture) {
    capture->unmap();
}

extern "C" HRESULT yapfast_hdr_window_open(unsigned width, unsigned height, HdrWindow** out) noexcept {
    *out = nullptr;
    DXGI_OUTPUT_DESC1 output{};
    auto adapter = hdr_adapter(MonitorFromPoint(POINT{}, MONITOR_DEFAULTTOPRIMARY), &output);
    if (!adapter)
        adapter = hdr_adapter(nullptr, &output);
    if (!adapter)
        return DXGI_ERROR_UNSUPPORTED;
    std::unique_ptr<HdrWindow> viewer(new (std::nothrow) HdrWindow);
    if (!viewer)
        return E_OUTOFMEMORY;
    HINSTANCE instance = GetModuleHandleW(nullptr);
    WNDCLASSW cls{};
    cls.lpfnWndProc = window_proc;
    cls.hInstance = instance;
    cls.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    cls.lpszClassName = L"YapfastGoLiveHdr";
    if (!RegisterClassW(&cls) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS)
        return HRESULT_FROM_WIN32(GetLastError());
    const DWORD style = WS_OVERLAPPEDWINDOW;
    MONITORINFO monitor{};
    monitor.cbSize = sizeof(monitor);
    if (!GetMonitorInfoW(output.Monitor, &monitor))
        return DXGI_ERROR_NOT_FOUND;
    const auto work = monitor.rcWork;
    const double scale =
        (std::min)(1.0, (std::min)(0.85 * (work.right - work.left) / width, 0.85 * (work.bottom - work.top) / height));
    RECT rect{0, 0, static_cast<LONG>(width * scale), static_cast<LONG>(height * scale)};
    AdjustWindowRect(&rect, style, FALSE);
    viewer->window =
        CreateWindowExW(0, cls.lpszClassName, L"Yapfast Go Live (HDR10)", style,
                        work.left + ((work.right - work.left) - (rect.right - rect.left)) / 2,
                        work.top + ((work.bottom - work.top) - (rect.bottom - rect.top)) / 2, rect.right - rect.left,
                        rect.bottom - rect.top, nullptr, nullptr, instance, nullptr);
    if (!viewer->window)
        return HRESULT_FROM_WIN32(GetLastError());

    ComPtr<ID3D11Device> device;
    HRESULT hr = D3D11CreateDevice(adapter.Get(), D3D_DRIVER_TYPE_UNKNOWN, nullptr, 0, nullptr, 0, D3D11_SDK_VERSION,
                                   &device, nullptr, &viewer->context);
    if (FAILED(hr))
        return hr;
    ComPtr<IDXGIFactory2> factory;
    if (FAILED(hr = adapter->GetParent(IID_PPV_ARGS(&factory))))
        return hr;

    DXGI_SWAP_CHAIN_DESC1 desc{};
    desc.Width = width;
    desc.Height = height;
    desc.Format = DXGI_FORMAT_R10G10B10A2_UNORM;
    desc.SampleDesc.Count = 1;
    desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    desc.BufferCount = 2;
    desc.Scaling = DXGI_SCALING_STRETCH;
    desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    desc.AlphaMode = DXGI_ALPHA_MODE_IGNORE;
    ComPtr<IDXGISwapChain1> swapchain;
    if (FAILED(
            hr = factory->CreateSwapChainForHwnd(device.Get(), viewer->window, &desc, nullptr, nullptr, &swapchain)) ||
        FAILED(hr = swapchain.As(&viewer->swapchain)))
        return hr;
    factory->MakeWindowAssociation(viewer->window, DXGI_MWA_NO_ALT_ENTER);
    if (!viewer->hdr_output())
        return DXGI_ERROR_UNSUPPORTED;
    if (FAILED(hr = viewer->resize(width, height)))
        return hr;
    ShowWindow(viewer->window, SW_SHOWNOACTIVATE);
    *out = viewer.release();
    return S_OK;
}

/* Pump the viewer on its owning worker thread. False means it was closed. */
extern "C" bool yapfast_hdr_window_poll(HdrWindow* viewer) {
    MSG msg{};
    while (PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    return IsWindow(viewer->window);
}

extern "C" HRESULT yapfast_hdr_window_show(HdrWindow* viewer, const uint32_t* pixels, unsigned width, unsigned height) {
    if (IsIconic(viewer->window))
        return S_FALSE;
    const auto now = GetTickCount64();
    if (now >= viewer->next_output_check) {
        if (!viewer->hdr_output())
            return DXGI_ERROR_UNSUPPORTED;
        viewer->next_output_check = now + 1000;
    }
    if (width != viewer->width || height != viewer->height) {
        HRESULT hr = viewer->resize(width, height);
        if (FAILED(hr))
            return hr;
    }
    viewer->context->UpdateSubresource(viewer->buffer.Get(), 0, nullptr, pixels, width * 4, 0);
    const HRESULT hr = viewer->swapchain->Present(0, DXGI_PRESENT_DO_NOT_WAIT);
    return hr == DXGI_ERROR_WAS_STILL_DRAWING ? S_FALSE : hr;
}

extern "C" void yapfast_hdr_window_free(HdrWindow* viewer) {
    delete viewer;
}
