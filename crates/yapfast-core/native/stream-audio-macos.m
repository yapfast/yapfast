#import <AudioToolbox/AudioToolbox.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdlib.h>

typedef void (*Samples)(void*, const float*, size_t);
typedef bool (*Skip)(void*, const char*);

@interface YapfastStreamAudio : NSObject <SCStreamOutput> {
  @public
    SCStream* stream;
    dispatch_queue_t queue;
    void* context;
    Samples samples;
    float* interleaved;
    size_t capacity;
}
@end

@implementation YapfastStreamAudio
- (void)dealloc {
    free(interleaved);
}

- (void)stream:(SCStream*)sender didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    (void)sender;
    if (type != SCStreamOutputTypeAudio || !samples || !CMSampleBufferDataIsReady(sample))
        return;
    const AudioStreamBasicDescription* format =
        CMAudioFormatDescriptionGetStreamBasicDescription(CMSampleBufferGetFormatDescription(sample));
    if (!format || format->mFormatID != kAudioFormatLinearPCM || format->mSampleRate != 48000 ||
        format->mChannelsPerFrame != 2 || format->mBitsPerChannel != 32 ||
        !(format->mFormatFlags & kAudioFormatFlagIsFloat))
        return;
    struct StereoAudioBufferList {
        UInt32 count;
        AudioBuffer buffers[2];
    } storage = {0};
    _Static_assert(offsetof(struct StereoAudioBufferList, buffers) == offsetof(AudioBufferList, mBuffers),
                   "AudioBufferList buffer layout");
    CMBlockBufferRef block = NULL;
    if (CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sample, NULL, (AudioBufferList*)&storage, sizeof storage, NULL, NULL,
            kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment, &block))
        return;
    size_t frames = CMSampleBufferGetNumSamples(sample);
    if (frames && frames <= 48000 && storage.count == 1 && storage.buffers[0].mData &&
        storage.buffers[0].mDataByteSize >= frames * 2 * sizeof(float)) {
        samples(context, storage.buffers[0].mData, frames * 2);
    } else if (frames && frames <= 48000 && storage.count == 2 && storage.buffers[0].mData &&
               storage.buffers[1].mData && storage.buffers[0].mDataByteSize >= frames * sizeof(float) &&
               storage.buffers[1].mDataByteSize >= frames * sizeof(float)) {
        if (capacity < frames) {
            float* grown = realloc(interleaved, frames * 2 * sizeof(float));
            if (grown) {
                interleaved = grown;
                capacity = frames;
            }
        }
        if (capacity >= frames) {
            const float *left = storage.buffers[0].mData, *right = storage.buffers[1].mData;
            for (size_t i = 0; i < frames; ++i) {
                interleaved[i * 2] = left[i];
                interleaved[i * 2 + 1] = right[i];
            }
            samples(context, interleaved, frames * 2);
        }
    }
    if (block)
        CFRelease(block);
}
@end

void* yapfast_stream_audio_open(uint64_t window, Samples samples, Skip skip, void* context) {
    @autoreleasepool {
        dispatch_semaphore_t ready = dispatch_semaphore_create(0);
        __block SCShareableContent* content;
        [SCShareableContent getShareableContentWithCompletionHandler:^(SCShareableContent* value, NSError* error) {
          if (!error)
              content = value;
          dispatch_semaphore_signal(ready);
        }];
        if (dispatch_semaphore_wait(ready, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC)))
            return NULL;
        SCDisplay* display = content.displays.firstObject;
        if (!display)
            return NULL;
        SCContentFilter* filter;
        if (window) {
            SCRunningApplication* application = nil;
            for (SCWindow* candidate in content.windows) {
                if (candidate.windowID == window) {
                    application = candidate.owningApplication;
                    break;
                }
            }
            if (!application)
                return NULL;
            filter = [[SCContentFilter alloc] initWithDisplay:display
                                        includingApplications:@[ application ]
                                             exceptingWindows:@[]];
        } else {
            NSMutableArray<SCRunningApplication*>* excluded = [NSMutableArray array];
            for (SCRunningApplication* app in content.applications) {
                if ((app.bundleIdentifier.UTF8String && skip(context, app.bundleIdentifier.UTF8String)) ||
                    (app.applicationName.UTF8String && skip(context, app.applicationName.UTF8String)))
                    [excluded addObject:app];
            }
            filter = [[SCContentFilter alloc] initWithDisplay:display
                                        excludingApplications:excluded
                                             exceptingWindows:@[]];
        }
        YapfastStreamAudio* capture = [YapfastStreamAudio new];
        capture->context = context;
        capture->queue = dispatch_queue_create("io.github.yapfast.stream-audio", DISPATCH_QUEUE_SERIAL);
        SCStreamConfiguration* config = [SCStreamConfiguration new];
        config.capturesAudio = YES;
        config.excludesCurrentProcessAudio = YES;
        config.sampleRate = 48000;
        config.channelCount = 2;
        capture->stream = [[SCStream alloc] initWithFilter:filter configuration:config delegate:nil];
        if (![capture->stream addStreamOutput:capture
                                         type:SCStreamOutputTypeAudio
                           sampleHandlerQueue:capture->queue
                                        error:NULL])
            return NULL;
        __block BOOL started = NO;
        [capture->stream startCaptureWithCompletionHandler:^(NSError* error) {
          started = error == nil;
          dispatch_semaphore_signal(ready);
        }];
        if (dispatch_semaphore_wait(ready, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC)) || !started) {
            [capture->stream removeStreamOutput:capture type:SCStreamOutputTypeAudio error:NULL];
            [capture->stream stopCaptureWithCompletionHandler:nil];
            return NULL;
        }
        dispatch_sync(capture->queue, ^{
          capture->samples = samples;
        });
        return (__bridge_retained void*)capture;
    }
}

void yapfast_stream_audio_close(void* handle) {
    @autoreleasepool {
        YapfastStreamAudio* capture = (__bridge_transfer YapfastStreamAudio*)handle;
        dispatch_sync(capture->queue, ^{
          capture->samples = NULL;
        });
        [capture->stream removeStreamOutput:capture type:SCStreamOutputTypeAudio error:NULL];
        [capture->stream stopCaptureWithCompletionHandler:nil];
        capture->stream = nil;
    }
}
