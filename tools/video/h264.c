/* A small door to FFmpeg's H.264 decoder: pictures out of a stream, and nothing else. Built by build.sh into a library of its own
   (h264.dll, libh264port.so, libh264port.dylib), which holds FFmpeg's code under the LGPL and can be replaced by the user. */
#include <stdint.h>
#include <string.h>
#include "libavcodec/avcodec.h"

#ifdef _WIN32
#define DOOR __declspec(dllexport)
#else
#define DOOR __attribute__((visibility("default")))
#endif

typedef struct {
    AVCodecContext *c;
    AVPacket *p;
    AVFrame *f;
} decoder;

/* Three planes, half as wide and high for the colours, until the next call. */
typedef struct {
    const uint8_t *plane[3];
    int32_t stride[3];
    int32_t width, height;
    int64_t time;
    int32_t full_range, interlaced;
} picture;

DOOR void h264_close(decoder *d) {
    if (!d) return;
    av_frame_free(&d->f);
    av_packet_free(&d->p);
    avcodec_free_context(&d->c);
    av_free(d);
}
DOOR decoder *h264_open(int threads) {
    const AVCodec *k = avcodec_find_decoder(AV_CODEC_ID_H264);
    decoder *d = av_mallocz(sizeof *d);
    if (!k || !d) return NULL;
    d->c = avcodec_alloc_context3(k);
    d->p = av_packet_alloc();
    d->f = av_frame_alloc();
    if (d->c && d->p && d->f) {
        /* (Slices at the same time, not pictures: those would come later.) */
        d->c->thread_count = threads;
        d->c->thread_type = FF_THREAD_SLICE;
        if (avcodec_open2(d->c, k, NULL) >= 0) return d;
    }
    h264_close(d);
    return NULL;
}
/* One coded picture, or the end (size 0). 0: taken, 1: pictures have to be fetched first, below 0: damaged. */
DOOR int h264_feed(decoder *d, const uint8_t *data, int size, int64_t time) {
    int r;
    if (size > 0) {
        if ((r = av_new_packet(d->p, size)) < 0) return r;
        memcpy(d->p->data, data, size);
        d->p->pts = time;
    }
    r = avcodec_send_packet(d->c, size > 0 ? d->p : NULL);
    av_packet_unref(d->p);
    return r == AVERROR(EAGAIN) ? 1 : r == AVERROR_EOF ? 0 : r;
}
/* 1: a picture, 0: it needs more, 2: there are no more, below 0: damaged or of a kind that isn't known here. */
DOOR int h264_take(decoder *d, picture *p) {
    int r = avcodec_receive_frame(d->c, d->f);
    if (r == AVERROR(EAGAIN)) return 0;
    if (r == AVERROR_EOF) return 2;
    if (r < 0) return r;
    if (d->f->format != AV_PIX_FMT_YUV420P && d->f->format != AV_PIX_FMT_YUVJ420P) return -1;
    for (int i = 0; i < 3; i++) {
        p->plane[i] = d->f->data[i];
        p->stride[i] = d->f->linesize[i];
    }
    p->width = d->f->width;
    p->height = d->f->height;
    p->time = d->f->pts;
    p->full_range = d->f->color_range == AVCOL_RANGE_JPEG;
    p->interlaced = (d->f->flags & AV_FRAME_FLAG_INTERLACED) != 0;
    return 1;
}
/* Forgets everything: another stream, or another place in this one. */
DOOR void h264_reset(decoder *d) {
    avcodec_flush_buffers(d->c);
}
DOOR const char *h264_about(void) {
    return avcodec_configuration();
}
