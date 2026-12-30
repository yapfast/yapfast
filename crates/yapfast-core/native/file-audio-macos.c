#include "file-audio-macos.h"
#include "opus_multistream.h"
#include <AudioToolbox/AudioToolbox.h>
#include <stdlib.h>
#include <string.h>

enum { MAX_CHANNELS = 8, MAX_FRAMES = 5760 };

struct yapfast_file_audio {
    OpusMSDecoder* opus;
    AudioConverterRef aac;
    UInt32 channels;
};

void yapfast_file_audio_free(struct yapfast_file_audio* decoder) {
    if (!decoder)
        return;
    if (decoder->opus)
        opus_multistream_decoder_destroy(decoder->opus);
    if (decoder->aac)
        AudioConverterDispose(decoder->aac);
    free(decoder);
}

static OpusMSDecoder* open_opus(int channels, const uint8_t* extra, int size) {
    unsigned char mapping[MAX_CHANNELS] = {0, 1};
    int streams = 1, coupled = channels == 2;
    if (extra && size >= 19 && !memcmp(extra, "OpusHead", 8) && extra[9] == channels) {
        if (extra[18]) {
            if (size < 21 + channels)
                return NULL;
            streams = extra[19];
            coupled = extra[20];
            memcpy(mapping, extra + 21, (size_t)channels);
        } else if (channels > 2) {
            return NULL;
        }
    } else if (channels > 2) {
        return NULL;
    }
    return opus_multistream_decoder_create(48000, channels, streams, coupled, mapping, NULL);
}

static OSStatus open_aac(struct yapfast_file_audio* decoder, int rate, const uint8_t* extra, int size) {
    if (!extra || size < 2 || size > 104)
        return -1;
    UInt32 channels = decoder->channels;
    AudioStreamBasicDescription input = {
        .mSampleRate = rate,
        .mFormatID = kAudioFormatMPEG4AAC,
        .mFramesPerPacket = 1024,
        .mChannelsPerFrame = channels,
    };
    AudioStreamBasicDescription output = {
        .mSampleRate = rate,
        .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        .mBytesPerPacket = channels * sizeof(float),
        .mFramesPerPacket = 1,
        .mBytesPerFrame = channels * sizeof(float),
        .mChannelsPerFrame = channels,
        .mBitsPerChannel = 32,
    };
    OSStatus status = AudioConverterNew(&input, &output, &decoder->aac);
    if (status)
        return status;
    // ES_Descriptor, DecoderConfigDescriptor, then DecoderSpecificInfo.
    // The size limit keeps all three descriptor lengths in a single byte.
    uint8_t cookie[128] = {3, 20 + size, 0, 0, 0, 4, 15 + size, 0x40, 0x15};
    cookie[20] = 5;
    cookie[21] = (uint8_t)size;
    memcpy(cookie + 22, extra, (size_t)size);
    return AudioConverterSetProperty(decoder->aac, kAudioConverterDecompressionMagicCookie, (UInt32)(22 + size),
                                     cookie);
}

struct yapfast_file_audio* yapfast_file_audio_new(int opus, int rate, int channels, const uint8_t* extra, int size) {
    if (channels < 1 || channels > MAX_CHANNELS || rate <= 0)
        return NULL;
    struct yapfast_file_audio* decoder = calloc(1, sizeof *decoder);
    if (!decoder)
        return NULL;
    decoder->channels = (UInt32)channels;
    if (opus) {
        decoder->opus = open_opus(channels, extra, size);
        if (decoder->opus)
            return decoder;
    } else if (!open_aac(decoder, rate, extra, size)) {
        return decoder;
    }
    yapfast_file_audio_free(decoder);
    return NULL;
}

void yapfast_file_audio_reset(struct yapfast_file_audio* decoder) {
    if (decoder->opus)
        opus_multistream_decoder_ctl(decoder->opus, OPUS_RESET_STATE);
    else
        AudioConverterReset(decoder->aac);
}

struct aac_packet {
    const uint8_t* bytes;
    UInt32 channels;
    AudioStreamPacketDescription description;
};

static OSStatus supply(AudioConverterRef converter, UInt32* packets, AudioBufferList* data,
                       AudioStreamPacketDescription** description, void* user) {
    (void)converter;
    struct aac_packet* packet = user;
    *packets = packet->bytes != NULL;
    if (!*packets)
        return 1; // This packet is exhausted. The next call supplies new input.
    data->mNumberBuffers = 1;
    data->mBuffers[0] = (AudioBuffer){packet->channels, packet->description.mDataByteSize, (void*)packet->bytes};
    if (description)
        *description = &packet->description;
    packet->bytes = NULL;
    return noErr;
}

int yapfast_file_audio_decode(struct yapfast_file_audio* decoder, const uint8_t* data, int size, float** samples,
                              size_t* capacity) {
    if (size <= 0)
        return 0;
    size_t bytes = MAX_FRAMES * decoder->channels * sizeof(float);
    if (*capacity < bytes) {
        float* grown = realloc(*samples, bytes);
        if (!grown)
            return 0;
        *samples = grown;
        *capacity = bytes;
    }
    if (decoder->opus) {
        int frames = opus_multistream_decode_float(decoder->opus, data, size, *samples, MAX_FRAMES, 0);
        return frames > 0 ? frames : 0;
    }
    struct aac_packet packet = {data, decoder->channels, {0, 0, (UInt32)size}};
    AudioBufferList output = {1, {{decoder->channels, (UInt32)bytes, *samples}}};
    UInt32 frames = 1024;
    OSStatus status = AudioConverterFillComplexBuffer(decoder->aac, supply, &packet, &frames, &output, NULL);
    return status == noErr || status == 1 ? (int)frames : 0;
}
