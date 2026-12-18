#include <AudioToolbox/AudioToolbox.h>
#include <CoreAudio/CoreAudio.h>
#include <errno.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum { BUFFER_COUNT = 3 };

typedef struct {
    AudioQueueRef queue;
    pthread_mutex_t lock;
    pthread_cond_t ready;
    AudioQueueBufferRef buffers[BUFFER_COUNT];
    unsigned head, count;
    UInt32 offset, pending;
    UInt32 capacity;
    bool started;
} Audio;

static CFStringRef device_string(AudioObjectID device, AudioObjectPropertySelector field) {
    AudioObjectPropertyAddress property = {field, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain};
    CFStringRef value = NULL;
    UInt32 size = sizeof value;
    if (AudioObjectGetPropertyData(device, &property, 0, NULL, &size, &value))
        return NULL;
    return value;
}

static bool device_number(const char* device, AudioObjectID* number) {
    if (!device || !*device)
        return false;
    uint64_t value = 0;
    for (const char* digit = device; *digit; ++digit) {
        if (*digit < '0' || *digit > '9')
            return false;
        value = value * 10 + (uint64_t)(*digit - '0');
        if (value > UINT32_MAX)
            return false;
    }
    *number = (AudioObjectID)value;
    return true;
}

static CFStringRef device_uid(const char* device, bool output) {
    if (!device || strcmp(device, "default") == 0) {
        AudioObjectPropertyAddress property = {output ? kAudioHardwarePropertyDefaultOutputDevice
                                                      : kAudioHardwarePropertyDefaultInputDevice,
                                               kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain};
        AudioObjectID selected = kAudioObjectUnknown;
        UInt32 size = sizeof selected;
        if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &property, 0, NULL, &size, &selected))
            return NULL;
        return device_string(selected, kAudioDevicePropertyDeviceUID);
    }
    if (strncmp(device, "name:", 5)) {
        AudioObjectID number;
        if (device_number(device, &number))
            return device_string(number, kAudioDevicePropertyDeviceUID);
        return CFStringCreateWithCString(NULL, device, kCFStringEncodingUTF8);
    }
    AudioObjectPropertyAddress inventory = {kAudioHardwarePropertyDevices, kAudioObjectPropertyScopeGlobal,
                                            kAudioObjectPropertyElementMain};
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &inventory, 0, NULL, &size) || !size)
        return NULL;
    AudioObjectID* devices = malloc(size);
    if (!devices)
        return NULL;
    CFStringRef found = NULL;
    CFStringRef wanted = CFStringCreateWithCString(NULL, device + 5, kCFStringEncodingUTF8);
    if (wanted && !AudioObjectGetPropertyData(kAudioObjectSystemObject, &inventory, 0, NULL, &size, devices)) {
        AudioObjectPropertyAddress streams = {kAudioDevicePropertyStreams,
                                              output ? kAudioDevicePropertyScopeOutput : kAudioDevicePropertyScopeInput,
                                              kAudioObjectPropertyElementMain};
        for (size_t i = 0; i < size / sizeof *devices && !found; ++i) {
            UInt32 bytes = 0;
            if (AudioObjectGetPropertyDataSize(devices[i], &streams, 0, NULL, &bytes) || !bytes)
                continue;
            CFStringRef name = device_string(devices[i], kAudioObjectPropertyName);
            if (name && CFEqual(name, wanted))
                found = device_string(devices[i], kAudioDevicePropertyDeviceUID);
            if (name)
                CFRelease(name);
        }
    }
    if (wanted)
        CFRelease(wanted);
    free(devices);
    return found;
}

bool yapfast_audio_endpoint(const char* device, bool output, char* buffer, size_t length) {
    CFStringRef uid = device_uid(device, output);
    if (!uid)
        return false;
    bool result = CFStringGetCString(uid, buffer, (CFIndex)length, kCFStringEncodingUTF8);
    CFRelease(uid);
    return result;
}

bool yapfast_audio_device_uid(AudioObjectID device, char* buffer, size_t length) {
    CFStringRef uid = device_string(device, kAudioDevicePropertyDeviceUID);
    if (!uid)
        return false;
    bool result = CFStringGetCString(uid, buffer, (CFIndex)length, kCFStringEncodingUTF8);
    CFRelease(uid);
    return result;
}

static void push(Audio* audio, AudioQueueBufferRef buffer) {
    audio->buffers[(audio->head + audio->count) % BUFFER_COUNT] = buffer;
    ++audio->count;
}

static AudioQueueBufferRef pop(Audio* audio) {
    AudioQueueBufferRef buffer = audio->buffers[audio->head];
    audio->head = (audio->head + 1) % BUFFER_COUNT;
    --audio->count;
    return buffer;
}

static void played(void* user, AudioQueueRef queue, AudioQueueBufferRef buffer) {
    (void)queue;
    Audio* audio = user;
    pthread_mutex_lock(&audio->lock);
    audio->pending -= buffer->mAudioDataByteSize;
    push(audio, buffer);
    pthread_cond_signal(&audio->ready);
    pthread_mutex_unlock(&audio->lock);
}

static void recorded(void* user, AudioQueueRef queue, AudioQueueBufferRef buffer, const AudioTimeStamp* time,
                     UInt32 packets, const AudioStreamPacketDescription* descriptions) {
    (void)queue;
    (void)time;
    (void)packets;
    (void)descriptions;
    Audio* audio = user;
    pthread_mutex_lock(&audio->lock);
    push(audio, buffer);
    pthread_cond_signal(&audio->ready);
    pthread_mutex_unlock(&audio->lock);
}

void yapfast_audio_close(Audio* audio) {
    if (audio->queue)
        AudioQueueDispose(audio->queue, true);
    pthread_cond_destroy(&audio->ready);
    pthread_mutex_destroy(&audio->lock);
    free(audio);
}

Audio* yapfast_audio_open(const char* device, bool output, UInt32 rate, UInt32 channels, bool floating, UInt32 capacity,
                          OSStatus* error) {
    Audio* audio = calloc(1, sizeof *audio);
    *error = -1;
    if (!audio)
        return NULL;
    if (pthread_mutex_init(&audio->lock, NULL)) {
        free(audio);
        return NULL;
    }
    if (pthread_cond_init(&audio->ready, NULL)) {
        pthread_mutex_destroy(&audio->lock);
        free(audio);
        return NULL;
    }
    audio->capacity = capacity;
    UInt32 bytes = floating ? 4 : 2;
    AudioStreamBasicDescription format = {.mSampleRate = rate,
                                          .mFormatID = kAudioFormatLinearPCM,
                                          .mFormatFlags =
                                              kAudioFormatFlagIsPacked |
                                              (floating ? kAudioFormatFlagIsFloat : kAudioFormatFlagIsSignedInteger),
                                          .mBytesPerPacket = channels * bytes,
                                          .mFramesPerPacket = 1,
                                          .mBytesPerFrame = channels * bytes,
                                          .mChannelsPerFrame = channels,
                                          .mBitsPerChannel = bytes * 8};
    *error = output ? AudioQueueNewOutput(&format, played, audio, NULL, NULL, 0, &audio->queue)
                    : AudioQueueNewInput(&format, recorded, audio, NULL, NULL, 0, &audio->queue);
    if (*error)
        goto failure;
    if (device) {
        CFStringRef uid = device_uid(device, output);
        if (!uid) {
            *error = -1;
            goto failure;
        }
        *error = AudioQueueSetProperty(audio->queue, kAudioQueueProperty_CurrentDevice, &uid, sizeof uid);
        CFRelease(uid);
        if (*error)
            goto failure;
    }
    for (unsigned i = 0; i < BUFFER_COUNT; ++i) {
        AudioQueueBufferRef buffer;
        *error = AudioQueueAllocateBuffer(audio->queue, capacity, &buffer);
        if (*error)
            goto failure;
        if (output)
            push(audio, buffer);
        else if ((*error = AudioQueueEnqueueBuffer(audio->queue, buffer, 0, NULL)))
            goto failure;
    }
    if (!output && (*error = AudioQueueStart(audio->queue, NULL)))
        goto failure;
    return audio;
failure:
    yapfast_audio_close(audio);
    return NULL;
}

static bool wait_ready(Audio* audio) {
    const struct timespec timeout = {2, 0};
    return pthread_cond_timedwait_relative_np(&audio->ready, &audio->lock, &timeout) == 0;
}

OSStatus yapfast_audio_read(Audio* audio, unsigned char* data, size_t length) {
    while (length) {
        pthread_mutex_lock(&audio->lock);
        while (!audio->count) {
            if (!wait_ready(audio)) {
                pthread_mutex_unlock(&audio->lock);
                return -1;
            }
        }
        AudioQueueBufferRef buffer = audio->buffers[audio->head];
        size_t copied = buffer->mAudioDataByteSize - audio->offset;
        if (copied > length)
            copied = length;
        memcpy(data, (const unsigned char*)buffer->mAudioData + audio->offset, copied);
        audio->offset += copied;
        bool consumed = audio->offset == buffer->mAudioDataByteSize;
        if (consumed) {
            pop(audio);
            audio->offset = 0;
        }
        pthread_mutex_unlock(&audio->lock);
        if (consumed) {
            OSStatus error = AudioQueueEnqueueBuffer(audio->queue, buffer, 0, NULL);
            if (error)
                return error;
        }
        length -= copied;
        data += copied;
    }
    return 0;
}

OSStatus yapfast_audio_write(Audio* audio, const unsigned char* data, size_t length) {
    while (length) {
        pthread_mutex_lock(&audio->lock);
        while (!audio->count) {
            if (!wait_ready(audio)) {
                pthread_mutex_unlock(&audio->lock);
                return -1;
            }
        }
        AudioQueueBufferRef buffer = pop(audio);
        size_t copied = length < audio->capacity ? length : audio->capacity;
        audio->pending += copied;
        pthread_mutex_unlock(&audio->lock);
        memcpy(buffer->mAudioData, data, copied);
        buffer->mAudioDataByteSize = (UInt32)copied;
        OSStatus error = AudioQueueEnqueueBuffer(audio->queue, buffer, 0, NULL);
        if (error) {
            pthread_mutex_lock(&audio->lock);
            audio->pending -= copied;
            push(audio, buffer);
            pthread_mutex_unlock(&audio->lock);
            return error;
        }
        if (!audio->started) {
            error = AudioQueueStart(audio->queue, NULL);
            if (error)
                return error;
            audio->started = true;
        }
        length -= copied;
        data += copied;
    }
    return 0;
}

OSStatus yapfast_audio_drain(Audio* audio) {
    pthread_mutex_lock(&audio->lock);
    while (audio->pending) {
        if (!wait_ready(audio)) {
            pthread_mutex_unlock(&audio->lock);
            return -1;
        }
    }
    pthread_mutex_unlock(&audio->lock);
    return 0;
}

UInt32 yapfast_audio_pending(Audio* audio) {
    pthread_mutex_lock(&audio->lock);
    UInt32 pending = audio->pending;
    pthread_mutex_unlock(&audio->lock);
    return pending;
}
