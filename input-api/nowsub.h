#ifndef NOWSUB_MODULE_H
#define NOWSUB_MODULE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* 所有借用内存只在约定的调用期间有效，释放句柄必须回到原模块。 */
typedef struct { const uint8_t *data; size_t len; } NowSubBytes;
typedef struct { const float *samples; size_t frames; int32_t sample_rate; uint32_t discontinuity; } NowSubBlock;
typedef void (*NowSubEmit)(void *, NowSubBytes);
typedef void (*NowSubDevice)(void *, NowSubBytes, NowSubBytes);

typedef struct {
    size_t size;
    uint32_t abi;
    int32_t (*list)(NowSubDevice, void *);
    void *(*open)(NowSubBytes);
    void (*close)(void *);
    void (*name)(void *, NowSubEmit, void *);
    int32_t (*read)(void *, uint32_t timeout_ms, NowSubBlock *);
} NowSubInputV1;

/* 可选音源发现接口。关闭后，回调不再访问 context。 */
typedef struct {
    size_t size;
    uint32_t abi;
    void *(*open)(void (*changed)(void *), void *context);
    void (*close)(void *);
} NowSubInputWatchV1;

typedef struct {
    size_t size;
    uint32_t abi;
    void *(*open)(NowSubBytes config);
    void (*close)(void *);
    int32_t (*decode)(void *, const float *, size_t frames, uint32_t sample_rate, NowSubEmit, void *);
} NowSubAsrV1;

typedef struct {
    size_t size;
    uint32_t abi;
    void *(*open)(NowSubBytes config);
    void (*close)(void *);
    int32_t (*translate)(void *, NowSubBytes, NowSubEmit, void *);
} NowSubTranslateV1;

const NowSubInputV1 *nowsub_input_v1(void);
/* Optional. Age of the first sample of the last block in ns, or UINT64_MAX if unknown. */
uint64_t nowsub_input_block_age_ns_v1(void *stream);
const NowSubInputWatchV1 *nowsub_input_watch_v1(void);
const NowSubAsrV1 *nowsub_asr_v1(void);
const NowSubTranslateV1 *nowsub_translate_v1(void);

#ifdef __cplusplus
}
#endif
#endif
