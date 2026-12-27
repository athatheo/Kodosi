#ifndef KODOSI_RUNTIME_H
#define KODOSI_RUNTIME_H

#pragma once

#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#if defined(__ANDROID__) || defined(__ENVIRONMENT_IPHONE_OS_VERSION_MIN_REQUIRED__)
#define KODOSI_PHONE
#endif


#define KODOSI_FFI_ABI_VERSION 22

#define KODOSI_PROTOCOL_VERSION 176

#define KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES 67108864

#define KODOSI_FFI_OK 0

#define KODOSI_FFI_NULL_HANDLE 2

#define KODOSI_FFI_DESER_FAILED 3

#define KODOSI_FFI_PAYLOAD_TOO_LARGE 4

#define KODOSI_FFI_RUNTIME_STOPPED 5

#define KODOSI_FFI_BUSY 6

#define KODOSI_FFI_SESSION_NOT_FOUND 7

#define KODOSI_FFI_STALE 8

#define KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED 9

#define KODOSI_FFI_PLATFORM_FAILED 10

#define KODOSI_FFI_PANIC -1

#define KODOSI_START_INVALID_CALLBACKS 1

#define KODOSI_START_ALREADY_ACTIVE 2

#define KODOSI_START_HOST_OUTDATED 3

#define KODOSI_START_REJECTED 4

#define KODOSI_START_FAILED 5

#define KODOSI_START_FAILURE_MESSAGE_BYTES 512

#define KODOSI_FAILURE_WORDS_BYTES 256

#define KODOSI_HOST_KIND_UNKNOWN 0

#define KODOSI_HOST_KIND_FOREGROUND 1

#define KODOSI_HOST_KIND_BACKGROUND 2

#define KODOSI_HOST_STOP_ACCEPTED 0

#define KODOSI_HOST_STOP_REFUSED 1

#define KODOSI_HOST_STOP_UNREACHABLE 2

#define KODOSI_HOST_STOP_FAILED 3

#define KODOSI_CLI_NOT_INVOKED -1

#define KODOSI_APP_OWNER 0

#define KODOSI_APP_SECONDARY 1

#define KODOSI_APP_FORWARDED 2

#define KODOSI_APP_FAILED 3

#define KODOSI_LOG_INFO 0

#define KODOSI_LOG_WARNING 1

#define KODOSI_LOG_ERROR 2

#define KODOSI_SCANNED_NOTHING 0

#define KODOSI_SCANNED_INVITE 1

#define KODOSI_SCANNED_JOIN 2

#define KODOSI_SCANNED_APPROVE 3

#define KODOSI_VIDEO_TAKEN 0

#define KODOSI_VIDEO_FAILED 1

#define KODOSI_VIDEO_H264 0

#define KODOSI_VIDEO_HEVC 1

#define KODOSI_VIDEO_DELTA 0

#define KODOSI_VIDEO_KEY 1

#define KODOSI_VIDEO_ANCHOR 2

#define KODOSI_DETAIL_EXACT 0

#define KODOSI_DETAIL_CLEAR 1

#define KODOSI_DETAIL_RESET 2

#define KODOSI_VIDEO_SOUND_RATE 48000

#define KODOSI_PIPE_NAME_BYTES 37

#define KODOSI_MICROPHONE_RATE 16000

#define KODOSI_VOICE_RATE 24000

#define KODOSI_PICTURE_QUALITY 80

#define KODOSI_PICTURE_HEAD_BYTES 65536

#define KODOSI_PICTURE_MAX_BYTES 3145728

#define KODOSI_FILE_MAX_BYTES 33554432

#define KODOSI_PASTE_MAX_FILES 8

#define KODOSI_MESSAGE_MAX_FILES 8

#define KODOSI_MESSAGE_MAX_BYTES 33554432

#if defined(KODOSI_PHONE)
#define KODOSI_TALK_SOUND 0
#endif

#if defined(KODOSI_PHONE)
#define KODOSI_TALK_SENTENCE_END 1
#endif

#if defined(KODOSI_PHONE)
#define KODOSI_TALK_HUSH 2
#endif

typedef struct kodosi_memory_usage_t {
  uintptr_t lines;
  uintptr_t max_lines;
  uintptr_t max_bytes;
  bool valid;
} kodosi_memory_usage_t;

typedef struct kodosi_start_failure_t {
  int32_t code;
  int32_t host_kind;
  uint32_t host_pid;
  uint32_t host_terminals;
  char message[KODOSI_START_FAILURE_MESSAGE_BYTES];
} kodosi_start_failure_t;

typedef void (*kodosi_activation_cb_t)(const uint8_t*, uintptr_t, void*);

typedef void (*kodosi_events_cb_t)(void*);

typedef void (*kodosi_terminal_data_cb_t)(uint64_t, const uint8_t*, uintptr_t, void*);

typedef void (*kodosi_terminal_control_cb_t)(uint64_t, const uint8_t*, uintptr_t, void*);

typedef void (*kodosi_terminal_connect_result_cb_t)(uint64_t, int32_t, void*);

typedef int32_t (*kodosi_terminal_checkpoint_cb_t)(uint64_t,
                                                   uint16_t,
                                                   uint16_t,
                                                   bool,
                                                   const uint8_t*,
                                                   uintptr_t,
                                                   void*);

typedef struct kodosi_video_region_t {
  float x;
  float y;
  float width;
  float height;
} kodosi_video_region_t;

typedef struct kodosi_video_frame_t {
  uint8_t codec;
  uint8_t kind;
  uint16_t width;
  uint16_t height;
  const struct kodosi_video_region_t *region;
  const uint8_t *data;
  uintptr_t length;
} kodosi_video_frame_t;

typedef int32_t (*kodosi_video_frame_cb_t)(const char*, const struct kodosi_video_frame_t*, void*);

typedef void (*kodosi_video_message_cb_t)(const char*, const uint8_t*, uintptr_t, void*);

typedef void (*kodosi_video_stale_cb_t)(const char*, bool, void*);

typedef void (*kodosi_video_sound_cb_t)(const char*, uint32_t, const int16_t*, uintptr_t, void*);

typedef struct kodosi_video_place_t {
  uint16_t x;
  uint16_t y;
  uint16_t width;
  uint16_t height;
} kodosi_video_place_t;

typedef struct kodosi_video_detail_t {
  uint8_t kind;
  uint16_t width;
  uint16_t height;
  struct kodosi_video_place_t area;
  const struct kodosi_video_place_t *places;
  uintptr_t place_count;
  const uint8_t *png;
  uintptr_t length;
} kodosi_video_detail_t;

typedef void (*kodosi_video_detail_cb_t)(const char*, const struct kodosi_video_detail_t*, void*);

typedef struct kodosi_callbacks_t {
  kodosi_events_cb_t on_events;
  kodosi_terminal_data_cb_t on_terminal_data;
  kodosi_terminal_control_cb_t on_terminal_control;
  kodosi_terminal_connect_result_cb_t on_terminal_connect_result;
  kodosi_terminal_checkpoint_cb_t on_terminal_checkpoint;
  kodosi_video_frame_cb_t on_video_frame;
  kodosi_video_message_cb_t on_video_message;
  kodosi_video_stale_cb_t on_video_stale;
  kodosi_video_sound_cb_t on_video_sound;
  kodosi_video_detail_cb_t on_video_detail;
} kodosi_callbacks_t;

#if defined(KODOSI_PHONE)
typedef void (*kodosi_talk_sound_cb_t)(uint64_t, int32_t, uint64_t, const float*, uintptr_t, void*);
#endif

typedef struct kodosi_terminal_colors_t {
  uint32_t foreground;
  uint32_t background;
  uint32_t cursor;
  uint32_t selection_background;
  uint32_t selection_foreground;
  uint32_t ansi[16];
  double minimum_contrast;
} kodosi_terminal_colors_t;

#ifdef __cplusplus
extern "C" {
#endif

 void kodosi_stop(void *handle) ;

 uint32_t kodosi_abi_version(void) ;

 uint32_t kodosi_protocol_version(void) ;

 struct kodosi_memory_usage_t kodosi_dosi_memory_usage(const uint8_t *bytes, uintptr_t len) ;

 int32_t kodosi_set_language(const char *tag) ;

 int32_t kodosi_failure_words(int32_t code, char *out, uintptr_t capacity) ;

 int32_t kodosi_last_start_failure(struct kodosi_start_failure_t *out) ;

 int32_t kodosi_host_stop(int32_t force, int32_t update) ;

 int32_t kodosi_cli_main(int32_t length, const char *const *values) ;

 int32_t kodosi_send_command(void *handle, const uint8_t *bytes, uintptr_t len) ;

 int32_t kodosi_pipe_send(void *handle, const char *pipe, const uint8_t *bytes, uintptr_t len) ;

#if defined(__ANDROID__)
 int32_t kodosi_android_init(void *env, void *context) ;
#endif


int32_t kodosi_prepare(kodosi_activation_cb_t on_activation,
                       void *userdata,
                       const char **preferences)
;

 int32_t kodosi_forward_activation(const uint8_t *json, uintptr_t length) ;

 int32_t kodosi_log(int32_t level, const uint8_t *utf8, uintptr_t length) ;

 void kodosi_close_app(void) ;


int64_t kodosi_canvas_step(const uint8_t *view,
                           uintptr_t view_length,
                           const uint8_t *action,
                           uintptr_t action_length,
                           uint8_t *out,
                           uintptr_t capacity)
;


int64_t kodosi_canvas_question(const uint8_t *folder,
                               uintptr_t folder_length,
                               const uint8_t *key,
                               uintptr_t key_length,
                               const uint8_t *address,
                               uintptr_t address_length,
                               const uint8_t *words,
                               uintptr_t words_length,
                               uint8_t *out,
                               uintptr_t capacity)
;


int64_t kodosi_draft_step(const uint8_t *draft,
                          uintptr_t draft_length,
                          const uint8_t *action,
                          uintptr_t action_length,
                          uint8_t *out,
                          uintptr_t capacity)
;


int64_t kodosi_joined_words(const uint8_t *before,
                            uintptr_t before_length,
                            const uint8_t *after,
                            uintptr_t after_length,
                            uint8_t *out,
                            uintptr_t capacity)
;

 int64_t kodosi_next_event(void *handle, char *pipe, uint8_t *out, uintptr_t capacity) ;


void *kodosi_start(const struct kodosi_callbacks_t *callbacks,
                   uintptr_t callbacks_size,
                   void *userdata)
;


int64_t kodosi_link_decision(const uint8_t *link,
                             uintptr_t link_length,
                             const uint8_t *computer,
                             uintptr_t computer_length,
                             uint8_t *out,
                             uintptr_t capacity)
;


int64_t kodosi_canvas_link(const uint8_t *link,
                           uintptr_t link_length,
                           const uint8_t *home,
                           uintptr_t home_length,
                           const uint8_t *files,
                           uintptr_t files_length,
                           const uint8_t *tabs,
                           uintptr_t tabs_length,
                           uint8_t *out,
                           uintptr_t capacity)
;

 int32_t kodosi_scanned(const uint8_t *text, uintptr_t length) ;


uint32_t kodosi_picture_side(const uint8_t *head,
                             uintptr_t head_length,
                             uint32_t width,
                             uint32_t height,
                             uint64_t length)
;


int64_t kodosi_prose(const uint8_t *text,
                     uintptr_t text_length,
                     const uint8_t *folder,
                     uintptr_t folder_length,
                     const uint8_t *shown,
                     uintptr_t shown_length,
                     uint8_t *out,
                     uintptr_t capacity)
;


int64_t kodosi_prose_written(const uint8_t *text,
                             uintptr_t text_length,
                             const uint8_t *folder,
                             uintptr_t folder_length,
                             const uint8_t *shown,
                             uintptr_t shown_length,
                             uintptr_t drawn,
                             uint8_t *out,
                             uintptr_t capacity)
;


int64_t kodosi_prose_inline(const uint8_t *text,
                            uintptr_t text_length,
                            const uint8_t *names,
                            uintptr_t names_length,
                            uint8_t *out,
                            uintptr_t capacity)
;


int64_t kodosi_stage_step(const uint8_t *stage,
                          uintptr_t stage_length,
                          const uint8_t *action,
                          uintptr_t action_length,
                          uint8_t *out,
                          uintptr_t capacity)
;

#if defined(KODOSI_PHONE)
 int32_t kodosi_talk_play(void *handle, kodosi_talk_sound_cb_t callback, void *userdata) ;
#endif

#if defined(KODOSI_PHONE)
 int32_t kodosi_talk_hear(void *handle, const float *samples, uintptr_t count) ;
#endif

#if defined(KODOSI_PHONE)

int32_t kodosi_talk_words(void *handle,
                          const uint8_t *done,
                          uintptr_t done_length,
                          const uint8_t *pending,
                          uintptr_t pending_length,
                          double from,
                          double to,
                          int32_t settled)
;
#endif

#if defined(KODOSI_PHONE)
 int32_t kodosi_talk_sounded(void *handle, uint64_t sentence, int32_t ended) ;
#endif

 int32_t kodosi_terminal_connect(void *handle, const char *session_id, uint64_t view) ;

 int32_t kodosi_terminal_input(void *handle, uint64_t view, const uint8_t *bytes, uintptr_t len) ;

 int32_t kodosi_terminal_refresh(void *handle, uint64_t view) ;

 int32_t kodosi_terminal_disconnect(void *handle, uint64_t view) ;

 struct kodosi_terminal_colors_t kodosi_terminal_colors(bool light) ;

 uintptr_t kodosi_terminal_scrollback_bytes(uintptr_t lines) ;

 int32_t kodosi_video_watch(void *handle, const char *pipe) ;

 int32_t kodosi_video_restart(void *handle, const char *pipe) ;

 int32_t kodosi_video_unwatch(void *handle, const char *pipe) ;

#ifdef __cplusplus
}
#endif

#endif
