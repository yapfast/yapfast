/* The file demuxer and hardware decoder use different FFmpeg ABIs.
 * Never pass an FFmpeg struct between them. */
struct yapfast_hwdec;
struct yapfast_hwdec* yapfast_file_gpu_new(int codec, const uint8_t* extra, int size);
void yapfast_hwdec_free(struct yapfast_hwdec* decoder);
int yapfast_file_gpu_send(struct yapfast_hwdec* decoder, const uint8_t* data, int size,
                          int64_t pts, int64_t dts, int64_t duration);
int yapfast_file_gpu_receive(struct yapfast_hwdec* decoder, int64_t* timestamp);
void* yapfast_file_gpu_retain(struct yapfast_hwdec* decoder);
void yapfast_file_gpu_flush(struct yapfast_hwdec* decoder);
