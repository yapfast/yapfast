/* Decoded planar 4:2:0. Strides are in bytes, including for 10-bit samples. */
struct yapfast_picture {
    int width;
    int height;
    const unsigned char* y;
    const unsigned char* u;
    const unsigned char* v;
    int y_stride;
    int u_stride;
    int v_stride;
    int depth;
    int transfer;
    int full_range;
};

enum { YAPFAST_SDR, YAPFAST_PQ, YAPFAST_HLG };
