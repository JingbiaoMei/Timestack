#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// One owner per stack. Calls on the same stack must be serial. All inputs are
// borrowed for the call. Strings are UTF-8. Release returned strings (including
// error messages) with ts_free. A null error means success.
typedef struct TSStack TSStack;
typedef struct { const uint8_t *data; size_t len; } TSBytes;
typedef struct { size_t width, height; } TSSize;
typedef struct { TSSize size; size_t frames, rows; } TSInfo;
void ts_free(char *string);
size_t ts_max_median(void);
char *ts_open(TSStack **out, const char *mode, float length, bool line_up,
              const char *directory, bool resume, size_t memory);
void ts_close(TSStack *stack);
TSInfo ts_info(const TSStack *stack);
char *ts_note(const TSStack *stack);
char *ts_blurred(const TSStack *stack);
char *ts_checkpoint(TSStack *stack, const char *note);
void ts_memory(TSStack *stack, size_t bytes);

// For HEIC, pass a small JPEG carrying the ImageIO properties as the header.
// Pixels are always in file order. Apply orientation only for display.
double ts_exposure(TSBytes header);
uint16_t ts_orientation(TSBytes header);
size_t ts_middle(const double *exposures, size_t count);

// Decoders run independently. On success the caller owns one immutable photo.
// Add in input order and release even if the add fails or the job stops.
typedef struct TSPhoto TSPhoto;
char *ts_jpeg(TSPhoto **out, TSBytes jpeg);
char *ts_rgba(TSPhoto **out, TSSize size, TSBytes rgba, TSBytes icc);
char *ts_add(TSStack *stack, const TSPhoto *photo);
void ts_release(TSPhoto *photo);
char *ts_finish_step(TSStack *stack);
char *ts_preview(TSStack *stack, const char *path, TSBytes header);
char *ts_write(TSStack *stack, const char *directory, const char *filename,
               bool tiff, TSBytes header, const char *description);

// Start just after the first successful add. The current frame can be read
// repeatedly until the next add. NV12 rows may have padding at the right.
TSSize ts_video_size(const TSStack *stack, size_t short_side);
char *ts_start_video(TSStack *stack, TSSize size, bool plain);
void ts_stop_video(TSStack *stack);
char *ts_nv12(TSStack *stack, uint8_t *y, size_t y_stride, size_t y_bytes,
              uint8_t *uv, size_t uv_stride, size_t uv_bytes);
