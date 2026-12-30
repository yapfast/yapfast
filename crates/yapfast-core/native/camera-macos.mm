#include "libyuv/convert.h"
#include "libyuv/scale.h"
#import <AVFoundation/AVFoundation.h>
#include <algorithm>
#include <vector>

struct yapfast_picture {
    int width, height;
    const unsigned char *y, *u, *v;
    int y_stride, u_stride, v_stride;
};
using Frame = void (*)(void*, const yapfast_picture*);
using Device = void (*)(void*, const char*, const char*);

@interface YapfastCameraSink : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate> {
  @public
    int max_width, max_height, fps;
    CMTime last;
    Frame frame;
    void* user;
    std::vector<uint8_t> planes, converted;
}
@end

@implementation YapfastCameraSink
- (void)captureOutput:(AVCaptureOutput*)output
    didOutputSampleBuffer:(CMSampleBufferRef)sample
           fromConnection:(AVCaptureConnection*)connection {
    (void)output;
    (void)connection;
    CMTime time = CMSampleBufferGetPresentationTimeStamp(sample);
    // A camera filming at `fps` gives some frames a little early. Three
    // quarters of a frame's time keeps those, and still drops every other
    // frame of a camera at twice the rate.
    if (CMTIME_IS_NUMERIC(last) && CMTimeCompare(CMTimeSubtract(time, last), CMTimeMake(3, 4 * fps)) < 0)
        return;
    CVPixelBufferRef pixel = CMSampleBufferGetImageBuffer(sample);
    if (!pixel || CVPixelBufferGetPlaneCount(pixel) != 2 ||
        CVPixelBufferLockBaseAddress(pixel, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess)
        return;
    int width = (int)CVPixelBufferGetWidth(pixel), height = (int)CVPixelBufferGetHeight(pixel);
    double scale = std::min({1.0, (double)max_width / width, (double)max_height / height});
    int w = std::max(2, (int)(width * scale) & ~1), h = std::max(2, (int)(height * scale) & ~1);
    planes.resize((size_t)w * h * 3 / 2);
    auto *y = planes.data(), *u = y + (size_t)w * h, *v = u + (size_t)w * h / 4;
    auto* src_y = static_cast<const uint8_t*>(CVPixelBufferGetBaseAddressOfPlane(pixel, 0));
    auto* src_uv = static_cast<const uint8_t*>(CVPixelBufferGetBaseAddressOfPlane(pixel, 1));
    int ys = (int)CVPixelBufferGetBytesPerRowOfPlane(pixel, 0);
    int uvs = (int)CVPixelBufferGetBytesPerRowOfPlane(pixel, 1);
    int result;
    if (width == w && height == h) {
        result = libyuv::NV12ToI420(src_y, ys, src_uv, uvs, y, w, u, w / 2, v, w / 2, w, h);
    } else {
        int chroma = (width + 1) / 2;
        size_t luma_size = (size_t)width * height, chroma_size = (size_t)chroma * ((height + 1) / 2);
        converted.resize(luma_size + 2 * chroma_size);
        auto *cy = converted.data(), *cu = cy + luma_size, *cv = cu + chroma_size;
        result = libyuv::NV12ToI420(src_y, ys, src_uv, uvs, cy, width, cu, chroma, cv, chroma, width, height);
        if (!result)
            result = libyuv::I420Scale(cy, width, cu, chroma, cv, chroma, width, height, y, w, u, w / 2, v, w / 2, w, h,
                                       libyuv::kFilterBox);
    }
    CVPixelBufferUnlockBaseAddress(pixel, kCVPixelBufferLock_ReadOnly);
    if (result)
        return;
    last = time;
    yapfast_picture picture{w, h, y, u, v, w, w / 2, w / 2};
    frame(user, &picture);
}
@end

struct Camera {
    AVCaptureSession* session;
    AVCaptureVideoDataOutput* output;
    YapfastCameraSink* sink;
    dispatch_queue_t queue;
};

extern "C" void yapfast_camera_list(Device each, void* user) {
    @autoreleasepool {
        AVCaptureDeviceDiscoverySession* devices =
            [AVCaptureDeviceDiscoverySession discoverySessionWithDeviceTypes:@[
                AVCaptureDeviceTypeBuiltInWideAngleCamera, AVCaptureDeviceTypeExternal,
                AVCaptureDeviceTypeContinuityCamera
            ]
                                                                   mediaType:AVMediaTypeVideo
                                                                    position:AVCaptureDevicePositionUnspecified];
        for (AVCaptureDevice* device in devices.devices)
            each(user, device.localizedName.UTF8String, device.uniqueID.UTF8String);
    }
}

extern "C" Camera* yapfast_camera_open(const char* uid, int width, int height, int fps, Frame frame, void* user) {
    @autoreleasepool {
        AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
        if (status == AVAuthorizationStatusNotDetermined) {
            dispatch_semaphore_t answered = dispatch_semaphore_create(0);
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo
                                     completionHandler:^(BOOL granted) {
                                       (void)granted;
                                       dispatch_semaphore_signal(answered);
                                     }];
            if (dispatch_semaphore_wait(answered, dispatch_time(DISPATCH_TIME_NOW, 300 * NSEC_PER_SEC)))
                return nullptr;
            status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
        }
        if (status != AVAuthorizationStatusAuthorized)
            return nullptr;
        AVCaptureDevice* device = [AVCaptureDevice deviceWithUniqueID:[NSString stringWithUTF8String:uid]];
        if (!device)
            return nullptr;
        AVCaptureDeviceInput* input = [AVCaptureDeviceInput deviceInputWithDevice:device error:nullptr];
        AVCaptureSession* session = [AVCaptureSession new];
        AVCaptureVideoDataOutput* output = [AVCaptureVideoDataOutput new];
        if (!input || ![session canAddInput:input] || ![session canAddOutput:output])
            return nullptr;
        [session addInput:input];
        [session addOutput:output];
        AVCaptureSessionPreset preset = height <= 480   ? AVCaptureSessionPreset640x480
                                        : height <= 720 ? AVCaptureSessionPreset1280x720
                                                        : AVCaptureSessionPreset1920x1080;
        if ([session canSetSessionPreset:preset])
            session.sessionPreset = preset;
        output.videoSettings = @{
            (__bridge NSString*)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
        };
        output.alwaysDiscardsLateVideoFrames = YES;
        YapfastCameraSink* sink = [YapfastCameraSink new];
        sink->max_width = width;
        sink->max_height = height;
        sink->fps = std::max(1, fps);
        sink->last = kCMTimeInvalid;
        sink->frame = frame;
        sink->user = user;
        dispatch_queue_t queue = dispatch_queue_create("io.github.yapfast.camera", DISPATCH_QUEUE_SERIAL);
        [output setSampleBufferDelegate:sink queue:queue];
        [session startRunning];
        if (!session.isRunning) {
            [output setSampleBufferDelegate:nil queue:nil];
            dispatch_sync(queue, ^{
                          });
            return nullptr;
        }
        return new Camera{session, output, sink, queue};
    }
}

extern "C" void yapfast_camera_close(Camera* camera) {
    @autoreleasepool {
        [camera->output setSampleBufferDelegate:nil queue:nil];
        [camera->session stopRunning];
        dispatch_sync(camera->queue, ^{
                      });
        delete camera;
    }
}
