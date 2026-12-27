#include <jni.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>

#include "kodosi_runtime.h"

// A function of NativeRuntime.
#define NATIVE(result, name, ...) \
    JNIEXPORT result JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_##name( \
        __attribute__((unused)) JNIEnv *env, __attribute__((unused)) jclass type, ##__VA_ARGS__)
#define RUNTIME(handle) ((void *)(intptr_t)(handle))

typedef enum {
    ON_EVENTS,
    ON_TERMINAL_DATA,
    ON_TERMINAL_CONTROL,
    ON_TERMINAL_CONNECT_RESULT,
    ON_TERMINAL_CHECKPOINT,
    ON_VIDEO_FRAME,
    ON_VIDEO_MESSAGE,
    ON_VIDEO_DETAIL,
    ON_VIDEO_STALE,
    ON_VIDEO_SOUND,
    ON_TALK_SOUND,
    CALLBACKS
} callback_t;

static const struct {
    const char *name;
    const char *signature;
} callbacks[CALLBACKS] = {
    [ON_EVENTS] = {"onEvents", "()V"},
    [ON_TERMINAL_DATA] = {"onTerminalData", "(JLjava/nio/ByteBuffer;)V"},
    [ON_TERMINAL_CONTROL] = {"onTerminalControl", "(J[B)V"},
    [ON_TERMINAL_CONNECT_RESULT] = {"onTerminalConnectResult", "(JI)V"},
    [ON_TERMINAL_CHECKPOINT] = {"onTerminalCheckpoint", "(JIIZLjava/nio/ByteBuffer;)I"},
    [ON_VIDEO_FRAME] = {"onVideoFrame", "(Ljava/lang/String;IIII[FLjava/nio/ByteBuffer;)I"},
    [ON_VIDEO_MESSAGE] = {"onVideoMessage", "(Ljava/lang/String;[B)V"},
    [ON_VIDEO_DETAIL] = {"onVideoDetail", "(Ljava/lang/String;III[S[S[B)V"},
    [ON_VIDEO_STALE] = {"onVideoStale", "(Ljava/lang/String;Z)V"},
    [ON_VIDEO_SOUND] = {"onVideoSound", "(Ljava/lang/String;I[S)V"},
    [ON_TALK_SOUND] = {"onTalkSound", "(JIJ[F)V"},
};

static JavaVM *java;
static pthread_key_t attachment;
static jmethodID methods[CALLBACKS];
static jobject receiver;
static uint8_t empty_payload;

static void detach(void *attached) {
    (void)attached;
    (*java)->DetachCurrentThread(java);
}

static JNIEnv *attach(void) {
    JNIEnv *env = NULL;
    if ((*java)->GetEnv(java, (void **)&env, JNI_VERSION_1_6) == JNI_OK) {
        return env;
    }
    char name[16] = {0};
    prctl(PR_GET_NAME, name);
    JavaVMAttachArgs arguments = {.version = JNI_VERSION_1_6, .name = name[0] == '\0' ? NULL : name, .group = NULL};
    if ((*java)->AttachCurrentThreadAsDaemon(java, &env, &arguments) != JNI_OK) {
        return NULL;
    }
    pthread_setspecific(attachment, env);
    return env;
}

// Runtime threads do not return to Java to release local references. Give each callback its own frame.
static JNIEnv *enter(void) {
    JNIEnv *env = attach();
    return env != NULL && (*env)->PushLocalFrame(env, 8) == JNI_OK ? env : NULL;
}

// False when the callback or one of its arguments failed.
static bool leave(JNIEnv *env) {
    bool settled = !(*env)->ExceptionCheck(env);
    if (!settled) {
        (*env)->ExceptionClear(env);
    }
    (*env)->PopLocalFrame(env, NULL);
    return settled;
}

// An argument that could not be made leaves an exception, and then nobody is called.
#define READY(env) (!(*(env))->ExceptionCheck(env))

static jbyteArray byte_array(JNIEnv *env, const uint8_t *bytes, uintptr_t length) {
    jbyteArray array = (*env)->NewByteArray(env, (jsize)length);
    if (array != NULL && length > 0) {
        (*env)->SetByteArrayRegion(env, array, 0, (jsize)length, (const jbyte *)bytes);
    }
    return array;
}

static jobject borrowed(JNIEnv *env, const uint8_t *bytes, uintptr_t length) {
    void *address = length == 0 ? &empty_payload : (void *)bytes;
    return (*env)->NewDirectByteBuffer(env, address, (jlong)length);
}

static void events_callback(void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_EVENTS]);
    leave(env);
}

static void data_callback(uint64_t view, const uint8_t *bytes, uintptr_t length, void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    jobject buffer = borrowed(env, bytes, length);
    if (READY(env)) (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_TERMINAL_DATA], (jlong)view, buffer);
    leave(env);
}

static void control_callback(uint64_t view, const uint8_t *json, uintptr_t length, void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    jbyteArray array = byte_array(env, json, length);
    if (READY(env)) (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_TERMINAL_CONTROL], (jlong)view, array);
    leave(env);
}

static void connect_result_callback(uint64_t view, int32_t result, void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_TERMINAL_CONNECT_RESULT], (jlong)view, (jint)result);
    leave(env);
}

static int32_t checkpoint_callback(uint64_t view, uint16_t rows, uint16_t cols, bool console, const uint8_t *snapshot,
                                   uintptr_t length, void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED;
    jint answer = KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED;
    jobject buffer = borrowed(env, snapshot, length);
    if (READY(env)) {
        answer = (*env)->CallIntMethod(env, (jobject)userdata, methods[ON_TERMINAL_CHECKPOINT], (jlong)view,
                                       (jint)rows, (jint)cols, (jboolean)console, buffer);
    }
    return leave(env) ? answer : KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED;
}

static int32_t video_frame_callback(const char *pipe, const kodosi_video_frame_t *frame, void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return KODOSI_VIDEO_FAILED;
    jint answer = KODOSI_VIDEO_FAILED;
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    jobject buffer = borrowed(env, frame->data, frame->length);
    jfloatArray region = NULL;
    if (READY(env) && frame->region != NULL) {
        const jfloat part[4] = {frame->region->x, frame->region->y, frame->region->width, frame->region->height};
        region = (*env)->NewFloatArray(env, 4);
        if (region != NULL) (*env)->SetFloatArrayRegion(env, region, 0, 4, part);
    }
    if (READY(env)) {
        answer = (*env)->CallIntMethod(env, (jobject)userdata, methods[ON_VIDEO_FRAME], pipe_id, (jint)frame->codec,
                                       (jint)frame->kind, (jint)frame->width, (jint)frame->height, region, buffer);
    }
    return leave(env) && answer == KODOSI_VIDEO_TAKEN ? KODOSI_VIDEO_TAKEN : KODOSI_VIDEO_FAILED;
}

static void video_message_callback(const char *pipe, const uint8_t *json, uintptr_t length, void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    jbyteArray array = byte_array(env, json, length);
    if (READY(env)) (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_VIDEO_MESSAGE], pipe_id, array);
    leave(env);
}

/// Left, top, width and height of each place.
static jshortArray place_array(JNIEnv *env, const kodosi_video_place_t *places, uintptr_t count) {
    _Static_assert(sizeof(kodosi_video_place_t) == 4 * sizeof(jshort), "a place is four numbers");
    jsize length = (jsize)(4 * count);
    jshortArray array = READY(env) ? (*env)->NewShortArray(env, length) : NULL;
    if (array != NULL && length > 0) (*env)->SetShortArrayRegion(env, array, 0, length, (const jshort *)places);
    return array;
}

static void video_detail_callback(const char *pipe, const kodosi_video_detail_t *detail, void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    jshortArray area = place_array(env, &detail->area, 1);
    jshortArray places = place_array(env, detail->places, detail->place_count);
    jbyteArray png = byte_array(env, detail->png, detail->length);
    if (READY(env)) {
        (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_VIDEO_DETAIL], pipe_id, (jint)detail->kind,
                               (jint)detail->width, (jint)detail->height, area, places, png);
    }
    leave(env);
}

static void video_sound_callback(const char *pipe, uint32_t stream, const int16_t *samples, uintptr_t count,
                                 void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    jshortArray pcm = READY(env) ? (*env)->NewShortArray(env, (jsize)count) : NULL;
    if (pcm != NULL) (*env)->SetShortArrayRegion(env, pcm, 0, (jsize)count, samples);
    if (READY(env)) {
        (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_VIDEO_SOUND], pipe_id, (jint)stream, pcm);
    }
    leave(env);
}

static void video_stale_callback(const char *pipe, bool stale, void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    if (READY(env)) {
        (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_VIDEO_STALE], pipe_id, (jboolean)stale);
    }
    leave(env);
}

static void talk_sound_callback(uint64_t wave, int32_t kind, uint64_t sentence, const float *samples, uintptr_t count,
                                void *userdata) {
    JNIEnv *env = enter();
    if (env == NULL) return;
    jsize length = kind == KODOSI_TALK_SOUND ? (jsize)count : 0;
    jfloatArray sound = (*env)->NewFloatArray(env, length);
    if (sound != NULL && length > 0) (*env)->SetFloatArrayRegion(env, sound, 0, length, samples);
    if (READY(env)) {
        (*env)->CallVoidMethod(env, (jobject)userdata, methods[ON_TALK_SOUND], (jlong)wave, (jint)kind,
                               (jlong)sentence, sound);
    }
    leave(env);
}

JNIEXPORT jint JNI_OnLoad(JavaVM *vm, void *reserved) {
    (void)reserved;
    java = vm;
    JNIEnv *env = NULL;
    if ((*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK || pthread_key_create(&attachment, detach) != 0) {
        return JNI_ERR;
    }
    jclass handle = (*env)->FindClass(env, "com/kodosi/mobile/runtime/RuntimeHandle");
    if (handle == NULL) return JNI_ERR;
    for (int at = 0; at < CALLBACKS; at++) {
        methods[at] = (*env)->GetMethodID(env, handle, callbacks[at].name, callbacks[at].signature);
        if (methods[at] == NULL) return JNI_ERR;
    }
    (*env)->DeleteLocalRef(env, handle);
    return JNI_VERSION_1_6;
}

typedef struct {
    const uint8_t *bytes;
    uintptr_t length;
} span_t;

static bool hold(JNIEnv *env, jbyteArray array, span_t *span) {
    span->length = (uintptr_t)(*env)->GetArrayLength(env, array);
    span->bytes = (const uint8_t *)(*env)->GetByteArrayElements(env, array, NULL);
    return span->bytes != NULL;
}

static void release(JNIEnv *env, jbyteArray array, span_t span) {
    if (span.bytes != NULL) (*env)->ReleaseByteArrayElements(env, array, (jbyte *)span.bytes, JNI_ABORT);
}

static bool hold_strings(JNIEnv *env, const jstring *strings, const char **held, int count) {
    for (int at = 0; at < count; at++) {
        held[at] = (*env)->GetStringUTFChars(env, strings[at], NULL);
        if (held[at] == NULL) return false;
    }
    return true;
}

static void release_strings(JNIEnv *env, const jstring *strings, const char **held, int count) {
    for (int at = 0; at < count; at++) {
        if (held[at] != NULL) (*env)->ReleaseStringUTFChars(env, strings[at], held[at]);
    }
}

// Whether the app was built with the runtime that it carries.
NATIVE(jboolean, matches) {
    return kodosi_abi_version() == KODOSI_FFI_ABI_VERSION && kodosi_protocol_version() == KODOSI_PROTOCOL_VERSION;
}

// A native bridge can give the JVM and Rust separate libc environments, so native code sets the variable.
NATIVE(jboolean, setEnvironment, jstring name, jbyteArray value) {
    const char *key = (*env)->GetStringUTFChars(env, name, NULL);
    if (key == NULL) {
        return JNI_FALSE;
    }
    jsize length = (*env)->GetArrayLength(env, value);
    char *bytes = malloc((size_t)length + 1);
    if (bytes == NULL) {
        (*env)->ReleaseStringUTFChars(env, name, key);
        return JNI_FALSE;
    }
    (*env)->GetByteArrayRegion(env, value, 0, length, (jbyte *)bytes);
    bool installed = false;
    if (!(*env)->ExceptionCheck(env) && memchr(bytes, '\0', (size_t)length) == NULL) {
        bytes[length] = '\0';
        installed = setenv(key, bytes, 1) == 0;
    }
    free(bytes);
    (*env)->ReleaseStringUTFChars(env, name, key);
    return installed ? JNI_TRUE : JNI_FALSE;
}

NATIVE(jint, prepare, jobject context) {
    return kodosi_android_init(env, context);
}

NATIVE(void, setLanguage, jstring language) {
    const char *tag = NULL;
    if (hold_strings(env, &language, &tag, 1)) kodosi_set_language(tag);
    release_strings(env, &language, &tag, 1);
}

NATIVE(jlong, start, jobject callback_receiver) {
    if (receiver != NULL) {
        return 0;
    }
    receiver = (*env)->NewGlobalRef(env, callback_receiver);
    if (receiver == NULL) {
        return 0;
    }
    kodosi_callbacks_t table = {
        .on_events = events_callback,
        .on_terminal_data = data_callback,
        .on_terminal_control = control_callback,
        .on_terminal_connect_result = connect_result_callback,
        .on_terminal_checkpoint = checkpoint_callback,
        .on_video_frame = video_frame_callback,
        .on_video_message = video_message_callback,
        .on_video_detail = video_detail_callback,
        .on_video_stale = video_stale_callback,
        .on_video_sound = video_sound_callback,
    };
    void *handle = kodosi_start(&table, sizeof(table), receiver);
    if (handle == NULL) {
        (*env)->DeleteGlobalRef(env, receiver);
        receiver = NULL;
    } else {
        kodosi_talk_play(handle, talk_sound_callback, receiver);
    }
    return (jlong)(intptr_t)handle;
}

NATIVE(void, stop, jlong handle) {
    kodosi_stop(RUNTIME(handle));
    if (receiver != NULL) {
        (*env)->DeleteGlobalRef(env, receiver);
        receiver = NULL;
    }
}

NATIVE(jstring, lastStartFailure) {
    kodosi_start_failure_t failure;
    memset(&failure, 0, sizeof(failure));
    if (kodosi_last_start_failure(&failure) != 1) {
        return NULL;
    }
    failure.message[KODOSI_START_FAILURE_MESSAGE_BYTES - 1] = '\0';
    return (*env)->NewStringUTF(env, failure.message);
}

NATIVE(jstring, failureWords, jint code) {
    char words[KODOSI_FAILURE_WORDS_BYTES] = "";
    (void)kodosi_failure_words(code, words, sizeof(words));
    return (*env)->NewStringUTF(env, words);
}

// Null when nothing waits. `pipe` takes the ID of the pipe that a frame came through, and begins with a zero for an event.
// Only one thread reads, so the two calls are about the same thing.
NATIVE(jbyteArray, nextNews, jlong handle, jbyteArray pipe) {
    char name[KODOSI_PIPE_NAME_BYTES] = "";
    const int64_t length = kodosi_next_event(RUNTIME(handle), name, NULL, 0);
    uint8_t *bytes = length > 0 ? malloc((size_t)length) : NULL;
    jbyteArray news = NULL;
    if (bytes != NULL && kodosi_next_event(RUNTIME(handle), name, bytes, (uintptr_t)length) == length) {
        (*env)->SetByteArrayRegion(env, pipe, 0, KODOSI_PIPE_NAME_BYTES - 1, (const jbyte *)name);
        news = byte_array(env, bytes, (uintptr_t)length);
    }
    free(bytes);
    return news;
}

NATIVE(jint, sendCommand, jlong handle, jbyteArray json) {
    span_t command;
    if (!hold(env, json, &command)) return KODOSI_FFI_DESER_FAILED;
    int32_t result = kodosi_send_command(RUNTIME(handle), command.bytes, command.length);
    release(env, json, command);
    return result;
}

NATIVE(jint, pipeSend, jlong handle, jstring pipe, jbyteArray frame) {
    const char *id = NULL;
    span_t bytes = {0};
    jint result = KODOSI_FFI_DESER_FAILED;
    if (hold_strings(env, &pipe, &id, 1) && hold(env, frame, &bytes)) {
        result = kodosi_pipe_send(RUNTIME(handle), id, bytes.bytes, bytes.length);
    }
    release(env, frame, bytes);
    release_strings(env, &pipe, &id, 1);
    return result;
}

NATIVE(jint, scanned, jbyteArray text) {
    span_t words;
    if (!hold(env, text, &words)) return KODOSI_SCANNED_NOTHING;
    int32_t what = kodosi_scanned(words.bytes, words.length);
    release(env, text, words);
    return what;
}

NATIVE(jint, log, jint level, jbyteArray line) {
    span_t words;
    if (!hold(env, line, &words)) return KODOSI_FFI_DESER_FAILED;
    int32_t result = kodosi_log((int32_t)level, words.bytes, words.length);
    release(env, line, words);
    return result;
}

#define MOST_INPUTS 4

// A function of the runtime that writes its answer into a buffer and says how long the answer is.
typedef int64_t (*written_call)(const span_t *in, uintptr_t number, uint8_t *out, uintptr_t capacity);

#define IN(at) in[at].bytes, in[at].length
#define WRITTEN(name, call) \
    static int64_t name(const span_t *in, __attribute__((unused)) uintptr_t number, uint8_t *out, \
                        uintptr_t capacity) { \
        return call; \
    }

WRITTEN(link_decision, kodosi_link_decision(IN(0), IN(1), out, capacity))
WRITTEN(canvas_link, kodosi_canvas_link(IN(0), IN(1), IN(2), IN(3), out, capacity))
WRITTEN(canvas_step, kodosi_canvas_step(IN(0), IN(1), out, capacity))
WRITTEN(canvas_question, kodosi_canvas_question(IN(0), IN(1), IN(2), IN(3), out, capacity))
WRITTEN(draft_step, kodosi_draft_step(IN(0), IN(1), out, capacity))
WRITTEN(joined_words, kodosi_joined_words(IN(0), IN(1), out, capacity))
WRITTEN(prose, kodosi_prose(IN(0), IN(1), IN(2), out, capacity))
WRITTEN(prose_written, kodosi_prose_written(IN(0), IN(1), IN(2), number, out, capacity))
WRITTEN(prose_inline, kodosi_prose_inline(IN(0), IN(1), out, capacity))

static jbyteArray call_written(JNIEnv *env, written_call call, uintptr_t number, const jbyteArray *arrays,
                               int count) {
    span_t in[MOST_INPUTS] = {{0}};
    bool held = true;
    for (int at = 0; held && at < count; at++) {
        held = hold(env, arrays[at], &in[at]);
    }
    jbyteArray result = NULL;
    if (held) {
        // Most answers are at most a few times as long as the first input. Only a longer one needs a second call.
        int64_t capacity = (int64_t)in[0].length * 4;
        if (capacity < 4096) capacity = 4096;
        uint8_t *out = malloc((size_t)capacity);
        int64_t length = out != NULL ? call(in, number, out, (uintptr_t)capacity) : -1;
        if (length > capacity && length <= INT32_MAX) {
            free(out);
            capacity = length;
            out = malloc((size_t)capacity);
            length = out != NULL ? call(in, number, out, (uintptr_t)capacity) : -1;
        }
        if (length >= 0 && length <= capacity) result = byte_array(env, out, (uintptr_t)length);
        free(out);
    }
    for (int at = 0; at < count; at++) {
        release(env, arrays[at], in[at]);
    }
    return result;
}

#define ARRAYS(...) \
    (const jbyteArray[]){__VA_ARGS__}, (int)(sizeof((const jbyteArray[]){__VA_ARGS__}) / sizeof(jbyteArray))

NATIVE(jbyteArray, linkDecision, jbyteArray link, jbyteArray computer) {
    return call_written(env, link_decision, 0, ARRAYS(link, computer));
}

NATIVE(jbyteArray, canvasLink, jbyteArray link, jbyteArray home, jbyteArray files, jbyteArray tabs) {
    return call_written(env, canvas_link, 0, ARRAYS(link, home, files, tabs));
}

NATIVE(jbyteArray, canvasStep, jbyteArray view, jbyteArray action) {
    return call_written(env, canvas_step, 0, ARRAYS(view, action));
}

NATIVE(jbyteArray, canvasQuestion, jbyteArray folder, jbyteArray key, jbyteArray address, jbyteArray words) {
    return call_written(env, canvas_question, 0, ARRAYS(folder, key, address, words));
}

NATIVE(jbyteArray, draftStep, jbyteArray draft, jbyteArray action) {
    return call_written(env, draft_step, 0, ARRAYS(draft, action));
}

NATIVE(jbyteArray, joinedWords, jbyteArray before, jbyteArray after) {
    return call_written(env, joined_words, 0, ARRAYS(before, after));
}

NATIVE(jbyteArray, prose, jbyteArray text, jbyteArray folder, jbyteArray shown) {
    return call_written(env, prose, 0, ARRAYS(text, folder, shown));
}

NATIVE(jbyteArray, proseWritten, jbyteArray text, jbyteArray folder, jbyteArray shown, jint drawn) {
    return call_written(env, prose_written, drawn < 0 ? 0 : (uintptr_t)drawn, ARRAYS(text, folder, shown));
}

NATIVE(jbyteArray, proseInline, jbyteArray text, jbyteArray names) {
    return call_written(env, prose_inline, 0, ARRAYS(text, names));
}

NATIVE(jint, pictureSide, jbyteArray head, jint width, jint height, jlong length) {
    span_t start;
    if (!hold(env, head, &start)) start.length = 0;
    uint32_t side = kodosi_picture_side(start.bytes, start.length, (uint32_t)width, (uint32_t)height,
                                        (uint64_t)length);
    release(env, head, start);
    return (jint)side;
}

NATIVE(jint, terminalConnect, jlong handle, jstring session, jlong view) {
    const char *id = NULL;
    jint result = KODOSI_FFI_DESER_FAILED;
    if (hold_strings(env, &session, &id, 1)) result = kodosi_terminal_connect(RUNTIME(handle), id, (uint64_t)view);
    release_strings(env, &session, &id, 1);
    return result;
}

NATIVE(jint, terminalDisconnect, jlong handle, jlong view) {
    return kodosi_terminal_disconnect(RUNTIME(handle), (uint64_t)view);
}

NATIVE(jint, terminalInput, jlong handle, jlong view, jbyteArray input) {
    span_t typed = {0};
    jint result = KODOSI_FFI_DESER_FAILED;
    if (hold(env, input, &typed)) {
        result = kodosi_terminal_input(RUNTIME(handle), (uint64_t)view, typed.bytes, typed.length);
    }
    release(env, input, typed);
    return result;
}

typedef int32_t (*video_call)(void *, const char *);

static jint call_video(JNIEnv *env, video_call call, jlong handle, jstring pipe) {
    const char *pipe_id = NULL;
    jint result = hold_strings(env, &pipe, &pipe_id, 1) ? call(RUNTIME(handle), pipe_id) : KODOSI_FFI_DESER_FAILED;
    release_strings(env, &pipe, &pipe_id, 1);
    return result;
}

NATIVE(jint, videoWatch, jlong handle, jstring pipe) {
    return call_video(env, kodosi_video_watch, handle, pipe);
}

NATIVE(jint, videoRestart, jlong handle, jstring pipe) {
    return call_video(env, kodosi_video_restart, handle, pipe);
}

NATIVE(jint, videoUnwatch, jlong handle, jstring pipe) {
    return call_video(env, kodosi_video_unwatch, handle, pipe);
}

NATIVE(jint, talkHear, jlong handle, jfloatArray samples, jint count) {
    if (count < 0 || count > (*env)->GetArrayLength(env, samples)) {
        return KODOSI_FFI_DESER_FAILED;
    }
    jfloat *sound = (*env)->GetFloatArrayElements(env, samples, NULL);
    if (sound == NULL) {
        return KODOSI_FFI_DESER_FAILED;
    }
    int32_t result = kodosi_talk_hear(RUNTIME(handle), sound, (uintptr_t)count);
    (*env)->ReleaseFloatArrayElements(env, samples, sound, JNI_ABORT);
    return result;
}

NATIVE(jint, talkWords, jlong handle, jbyteArray done, jbyteArray pending, jdouble from, jdouble to,
       jboolean settled) {
    span_t said = {0};
    span_t open = {0};
    jint result = KODOSI_FFI_DESER_FAILED;
    if (hold(env, done, &said) && hold(env, pending, &open)) {
        result = kodosi_talk_words(RUNTIME(handle), said.bytes, said.length, open.bytes, open.length, from, to,
                                   settled == JNI_TRUE ? 1 : 0);
    }
    release(env, pending, open);
    release(env, done, said);
    return result;
}

NATIVE(jint, talkSounded, jlong handle, jlong sentence, jboolean ended) {
    return kodosi_talk_sounded(RUNTIME(handle), (uint64_t)sentence, ended == JNI_TRUE ? 1 : 0);
}
