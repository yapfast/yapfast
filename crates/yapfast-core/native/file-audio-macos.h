#include <stddef.h>
#include <stdint.h>

struct yapfast_file_audio;

struct yapfast_file_audio* yapfast_file_audio_new(int opus, int rate, int channels, const uint8_t* extra, int size);
void yapfast_file_audio_free(struct yapfast_file_audio* decoder);
void yapfast_file_audio_reset(struct yapfast_file_audio* decoder);
int yapfast_file_audio_decode(struct yapfast_file_audio* decoder, const uint8_t* data, int size, float** samples,
                              size_t* capacity);
