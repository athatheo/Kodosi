#include <jni.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>

#include "kodosi_runtime.h"

static JavaVM *java;
static pthread_key_t attachment;
static jmethodID on_event;
static jmethodID on_terminal_data;
static jmethodID on_terminal_control;
static jmethodID on_terminal_connect_result;
static jmethodID on_terminal_checkpoint;
static jmethodID on_video_frame;
static jmethodID on_video_message;
static jmethodID on_video_detail;
static jmethodID on_video_stale;
static jmethodID on_video_sound;
static jmethodID on_talk_sound;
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

static bool settle(JNIEnv *env) {
    if (!(*env)->ExceptionCheck(env)) {
        return true;
    }
    (*env)->ExceptionClear(env);
    return false;
}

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

static void event_callback(const uint8_t *json, uintptr_t length, void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 4) != JNI_OK) {
        return;
    }
    jbyteArray array = byte_array(env, json, length);
    if (array != NULL) {
        (*env)->CallVoidMethod(env, (jobject)userdata, on_event, array);
    }
    settle(env);
    (*env)->PopLocalFrame(env, NULL);
}

static void data_callback(const char *session, const char *subscription, uint64_t generation, uint64_t sequence,
                          const uint8_t *bytes, uintptr_t length, void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 8) != JNI_OK) {
        return;
    }
    jstring session_id = (*env)->NewStringUTF(env, session);
    jstring subscription_id = (*env)->NewStringUTF(env, subscription);
    jobject buffer = borrowed(env, bytes, length);
    if (session_id != NULL && subscription_id != NULL && buffer != NULL) {
        (*env)->CallVoidMethod(env, (jobject)userdata, on_terminal_data, session_id, subscription_id, (jlong)generation,
                               (jlong)sequence, buffer);
    }
    settle(env);
    (*env)->PopLocalFrame(env, NULL);
}

static void control_callback(const char *session, const char *subscription, uint64_t generation, const uint8_t *json,
                             uintptr_t length, void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 8) != JNI_OK) {
        return;
    }
    jstring session_id = (*env)->NewStringUTF(env, session);
    jstring subscription_id = (*env)->NewStringUTF(env, subscription);
    jbyteArray array = byte_array(env, json, length);
    if (session_id != NULL && subscription_id != NULL && array != NULL) {
        (*env)->CallVoidMethod(env, (jobject)userdata, on_terminal_control, session_id, subscription_id,
                               (jlong)generation, array);
    }
    settle(env);
    (*env)->PopLocalFrame(env, NULL);
}

static void connect_result_callback(const char *session, const char *subscription, uint64_t generation, int32_t result,
                                    void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 4) != JNI_OK) {
        return;
    }
    jstring session_id = (*env)->NewStringUTF(env, session);
    jstring subscription_id = (*env)->NewStringUTF(env, subscription);
    if (session_id != NULL && subscription_id != NULL) {
        (*env)->CallVoidMethod(env, (jobject)userdata, on_terminal_connect_result, session_id, subscription_id,
                               (jlong)generation, (jint)result);
    }
    settle(env);
    (*env)->PopLocalFrame(env, NULL);
}

static int32_t checkpoint_callback(const char *session, const char *subscription, uint64_t generation,
                                   uint64_t next_sequence, uint16_t rows, uint16_t cols, bool console,
                                   const uint8_t *snapshot, uintptr_t length, void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 8) != JNI_OK) {
        return KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED;
    }
    jint answer = KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED;
    jstring session_id = (*env)->NewStringUTF(env, session);
    jstring subscription_id = (*env)->NewStringUTF(env, subscription);
    jobject buffer = borrowed(env, snapshot, length);
    if (session_id != NULL && subscription_id != NULL && buffer != NULL) {
        answer = (*env)->CallIntMethod(env, (jobject)userdata, on_terminal_checkpoint, session_id, subscription_id,
                                       (jlong)generation, (jlong)next_sequence, (jint)rows, (jint)cols,
                                       (jboolean)console, buffer);
    }
    int32_t result = settle(env) ? answer : KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED;
    (*env)->PopLocalFrame(env, NULL);
    return result;
}

static int32_t video_frame_callback(const char *pipe, const kodosi_video_frame_t *frame, void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 4) != JNI_OK) {
        return KODOSI_VIDEO_FAILED;
    }
    jint answer = KODOSI_VIDEO_FAILED;
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    jobject buffer = borrowed(env, frame->data, frame->length);
    jfloatArray region = NULL;
    if (frame->region != NULL) {
        const jfloat part[4] = {frame->region->x, frame->region->y, frame->region->width, frame->region->height};
        region = (*env)->NewFloatArray(env, 4);
        if (region != NULL) {
            (*env)->SetFloatArrayRegion(env, region, 0, 4, part);
        }
    }
    if (pipe_id != NULL && buffer != NULL && (frame->region == NULL || region != NULL)) {
        answer = (*env)->CallIntMethod(env, (jobject)userdata, on_video_frame, pipe_id, (jint)frame->codec,
                                       (jint)frame->kind, region, buffer);
    }
    int32_t result = settle(env) && answer == KODOSI_VIDEO_TAKEN ? KODOSI_VIDEO_TAKEN : KODOSI_VIDEO_FAILED;
    (*env)->PopLocalFrame(env, NULL);
    return result;
}

static void video_bytes(jmethodID method, const char *pipe, const uint8_t *bytes, uintptr_t length, void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 4) != JNI_OK) {
        return;
    }
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    jbyteArray array = byte_array(env, bytes, length);
    if (pipe_id != NULL && array != NULL) {
        (*env)->CallVoidMethod(env, (jobject)userdata, method, pipe_id, array);
    }
    settle(env);
    (*env)->PopLocalFrame(env, NULL);
}

static void video_message_callback(const char *pipe, const uint8_t *json, uintptr_t length, void *userdata) {
    video_bytes(on_video_message, pipe, json, length, userdata);
}

static void video_detail_callback(const char *pipe, const uint8_t *update, uintptr_t length, void *userdata) {
    video_bytes(on_video_detail, pipe, update, length, userdata);
}

static void video_sound_callback(const char *pipe, uint32_t stream, const int16_t *samples, uintptr_t count,
                                 void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || count != 960 || (*env)->PushLocalFrame(env, 2) != JNI_OK) {
        return;
    }
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    if (pipe_id != NULL) {
        jshortArray pcm = (*env)->NewShortArray(env, (jsize)count);
        if (pcm != NULL) {
            (*env)->SetShortArrayRegion(env, pcm, 0, (jsize)count, samples);
            if (!(*env)->ExceptionCheck(env)) {
                (*env)->CallVoidMethod(env, (jobject)userdata, on_video_sound, pipe_id, (jint)stream, pcm);
            }
        }
    }
    settle(env);
    (*env)->PopLocalFrame(env, NULL);
}

static void video_stale_callback(const char *pipe, bool stale, void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 2) != JNI_OK) {
        return;
    }
    jstring pipe_id = (*env)->NewStringUTF(env, pipe);
    if (pipe_id != NULL) {
        (*env)->CallVoidMethod(env, (jobject)userdata, on_video_stale, pipe_id, (jboolean)stale);
    }
    settle(env);
    (*env)->PopLocalFrame(env, NULL);
}

static void talk_sound_callback(uint64_t wave, int32_t kind, uint64_t sentence, const float *samples, uintptr_t count,
                                void *userdata) {
    JNIEnv *env = attach();
    if (env == NULL || (*env)->PushLocalFrame(env, 2) != JNI_OK) {
        return;
    }
    jsize length = kind == KODOSI_TALK_SOUND ? (jsize)count : 0;
    jfloatArray sound = (*env)->NewFloatArray(env, length);
    if (sound != NULL) {
        if (length > 0) {
            (*env)->SetFloatArrayRegion(env, sound, 0, length, samples);
        }
        (*env)->CallVoidMethod(env, (jobject)userdata, on_talk_sound, (jlong)wave, (jint)kind, (jlong)sentence, sound);
    }
    settle(env);
    (*env)->PopLocalFrame(env, NULL);
}

JNIEXPORT jint JNI_OnLoad(JavaVM *vm, void *reserved) {
    (void)reserved;
    java = vm;
    JNIEnv *env = NULL;
    if ((*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK || pthread_key_create(&attachment, detach) != 0) {
        return JNI_ERR;
    }
    jclass callbacks = (*env)->FindClass(env, "com/kodosi/mobile/runtime/RuntimeCallbacks");
    if (callbacks == NULL) {
        return JNI_ERR;
    }
    on_event = (*env)->GetMethodID(env, callbacks, "onEvent", "([B)V");
    on_terminal_data = (*env)->GetMethodID(env, callbacks, "onTerminalData",
                                           "(Ljava/lang/String;Ljava/lang/String;JJLjava/nio/ByteBuffer;)V");
    on_terminal_control =
        (*env)->GetMethodID(env, callbacks, "onTerminalControl", "(Ljava/lang/String;Ljava/lang/String;J[B)V");
    on_terminal_connect_result =
        (*env)->GetMethodID(env, callbacks, "onTerminalConnectResult", "(Ljava/lang/String;Ljava/lang/String;JI)V");
    on_terminal_checkpoint = (*env)->GetMethodID(env, callbacks, "onTerminalCheckpoint",
                                                 "(Ljava/lang/String;Ljava/lang/String;JJIIZLjava/nio/ByteBuffer;)I");
    on_video_frame =
        (*env)->GetMethodID(env, callbacks, "onVideoFrame", "(Ljava/lang/String;II[FLjava/nio/ByteBuffer;)I");
    on_video_message = (*env)->GetMethodID(env, callbacks, "onVideoMessage", "(Ljava/lang/String;[B)V");
    on_video_detail = (*env)->GetMethodID(env, callbacks, "onVideoDetail", "(Ljava/lang/String;[B)V");
    on_video_sound = (*env)->GetMethodID(env, callbacks, "onVideoSound", "(Ljava/lang/String;I[S)V");
    on_video_stale = (*env)->GetMethodID(env, callbacks, "onVideoStale", "(Ljava/lang/String;Z)V");
    on_talk_sound = (*env)->GetMethodID(env, callbacks, "onTalkSound", "(JIJ[F)V");
    (*env)->DeleteLocalRef(env, callbacks);
    if (on_event == NULL || on_terminal_data == NULL || on_terminal_control == NULL ||
        on_terminal_connect_result == NULL || on_terminal_checkpoint == NULL || on_video_frame == NULL ||
        on_video_message == NULL || on_video_detail == NULL || on_video_stale == NULL || on_video_sound == NULL ||
        on_talk_sound == NULL) {
        return JNI_ERR;
    }
    return JNI_VERSION_1_6;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_abiVersion(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return (jint)kodosi_abi_version();
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_protocolVersion(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return (jint)kodosi_protocol_version();
}

// A native bridge can give the JVM and Rust separate libc environments, so native code sets the variable.
JNIEXPORT jboolean JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_setEnvironment(JNIEnv *env, jclass type,
                                                                                      jstring name, jbyteArray value) {
    (void)type;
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

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_prepare(JNIEnv *env, jclass type, jobject context) {
    (void)type;
    return kodosi_android_init(env, context);
}

JNIEXPORT void JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_setLanguage(JNIEnv *env, jclass type,
                                                                                jstring language) {
    (void)type;
    const char *tag = (*env)->GetStringUTFChars(env, language, NULL);
    if (tag == NULL) {
        return;
    }
    kodosi_set_language(tag);
    (*env)->ReleaseStringUTFChars(env, language, tag);
}

JNIEXPORT jlong JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_start(JNIEnv *env, jclass type,
                                                                           jobject callbacks) {
    (void)type;
    if (receiver != NULL) {
        return 0;
    }
    receiver = (*env)->NewGlobalRef(env, callbacks);
    if (receiver == NULL) {
        return 0;
    }
    kodosi_callbacks_t table = {
        .on_event = event_callback,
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

JNIEXPORT void JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_stop(JNIEnv *env, jclass type, jlong handle) {
    (void)type;
    kodosi_stop((void *)(intptr_t)handle);
    if (receiver != NULL) {
        (*env)->DeleteGlobalRef(env, receiver);
        receiver = NULL;
    }
}

JNIEXPORT jstring JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_lastStartFailure(JNIEnv *env, jclass type) {
    (void)type;
    kodosi_start_failure_t failure;
    memset(&failure, 0, sizeof(failure));
    if (kodosi_last_start_failure(&failure) != 1) {
        return NULL;
    }
    failure.message[KODOSI_START_FAILURE_MESSAGE_BYTES - 1] = '\0';
    return (*env)->NewStringUTF(env, failure.message);
}

JNIEXPORT jstring JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_failureWords(JNIEnv *env, jclass type,
                                                                                   jint code) {
    (void)type;
    char words[KODOSI_FAILURE_WORDS_BYTES];
    if (kodosi_failure_words(code, words, sizeof(words)) != 1) {
        return NULL;
    }
    return (*env)->NewStringUTF(env, words);
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_sendCommand(JNIEnv *env, jclass type, jlong handle,
                                                                                jbyteArray json) {
    (void)type;
    jsize length = (*env)->GetArrayLength(env, json);
    jbyte *bytes = (*env)->GetByteArrayElements(env, json, NULL);
    if (bytes == NULL) {
        return KODOSI_FFI_DESER_FAILED;
    }
    int32_t result = kodosi_send_command((void *)(intptr_t)handle, (const uint8_t *)bytes, (uintptr_t)length);
    (*env)->ReleaseByteArrayElements(env, json, bytes, JNI_ABORT);
    return result;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_log(JNIEnv *env, jclass type, jint level,
                                                                        jbyteArray line) {
    (void)type;
    jsize length = (*env)->GetArrayLength(env, line);
    jbyte *bytes = (*env)->GetByteArrayElements(env, line, NULL);
    if (bytes == NULL) {
        return KODOSI_FFI_DESER_FAILED;
    }
    int32_t result = kodosi_log((int32_t)level, (const uint8_t *)bytes, (uintptr_t)length);
    (*env)->ReleaseByteArrayElements(env, line, bytes, JNI_ABORT);
    return result;
}

#define MOST_INPUTS 4

typedef int64_t (*written_call)(const jbyte *const *inputs, const jsize *lengths, uintptr_t number, uint8_t *out,
                                uintptr_t capacity);

static jbyteArray call_written(JNIEnv *env, written_call call, const jbyteArray *arrays, int count, uintptr_t number,
                               int64_t expected) {
    jbyte *inputs[MOST_INPUTS] = {NULL};
    jsize lengths[MOST_INPUTS] = {0};
    bool held = true;
    for (int at = 0; at < count; at++) {
        lengths[at] = (*env)->GetArrayLength(env, arrays[at]);
        inputs[at] = (*env)->GetByteArrayElements(env, arrays[at], NULL);
        if (inputs[at] == NULL) {
            held = false;
            break;
        }
    }
    jbyteArray result = NULL;
    if (held) {
        uint8_t start[4096];
        uint8_t *out = start;
        int64_t capacity = (int64_t)sizeof start;
        if (expected > capacity && expected <= INT32_MAX) {
            uint8_t *larger = malloc((size_t)expected);
            if (larger != NULL) {
                out = larger;
                capacity = expected;
            }
        }
        int64_t length = call((const jbyte *const *)inputs, lengths, number, out, (uintptr_t)capacity);
        if (length > capacity && length <= INT32_MAX) {
            if (out != start) {
                free(out);
            }
            out = malloc((size_t)length);
            capacity = out == NULL ? 0 : length;
            if (out != NULL) {
                length = call((const jbyte *const *)inputs, lengths, number, out, (uintptr_t)capacity);
            }
        }
        if (out != NULL && length >= 0 && length <= capacity) {
            result = byte_array(env, out, (uintptr_t)length);
        }
        if (out != start) {
            free(out);
        }
    }
    for (int at = 0; at < count; at++) {
        if (inputs[at] != NULL) {
            (*env)->ReleaseByteArrayElements(env, arrays[at], inputs[at], JNI_ABORT);
        }
    }
    return result;
}

static int64_t link_decision(const jbyte *const *inputs, const jsize *lengths, uintptr_t number, uint8_t *out,
                             uintptr_t capacity) {
    (void)number;
    return kodosi_link_decision((const uint8_t *)inputs[0], (uintptr_t)lengths[0], (const uint8_t *)inputs[1],
                                (uintptr_t)lengths[1], out, capacity);
}

static int64_t canvas_link(const jbyte *const *inputs, const jsize *lengths, uintptr_t number, uint8_t *out,
                           uintptr_t capacity) {
    (void)number;
    return kodosi_canvas_link((const uint8_t *)inputs[0], (uintptr_t)lengths[0], (const uint8_t *)inputs[1],
                              (uintptr_t)lengths[1], (const uint8_t *)inputs[2], (uintptr_t)lengths[2],
                              (const uint8_t *)inputs[3], (uintptr_t)lengths[3], out, capacity);
}

static int64_t prose(const jbyte *const *inputs, const jsize *lengths, uintptr_t number, uint8_t *out,
                     uintptr_t capacity) {
    (void)number;
    return kodosi_prose((const uint8_t *)inputs[0], (uintptr_t)lengths[0], (const uint8_t *)inputs[1],
                        (uintptr_t)lengths[1], (const uint8_t *)inputs[2], (uintptr_t)lengths[2], out, capacity);
}

static int64_t prose_written(const jbyte *const *inputs, const jsize *lengths, uintptr_t drawn, uint8_t *out,
                             uintptr_t capacity) {
    return kodosi_prose_written((const uint8_t *)inputs[0], (uintptr_t)lengths[0], (const uint8_t *)inputs[1],
                                (uintptr_t)lengths[1], (const uint8_t *)inputs[2], (uintptr_t)lengths[2], drawn, out,
                                capacity);
}

static int64_t prose_inline(const jbyte *const *inputs, const jsize *lengths, uintptr_t number, uint8_t *out,
                            uintptr_t capacity) {
    (void)number;
    return kodosi_prose_inline((const uint8_t *)inputs[0], (uintptr_t)lengths[0], (const uint8_t *)inputs[1],
                               (uintptr_t)lengths[1], out, capacity);
}

JNIEXPORT jbyteArray JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_linkDecision(JNIEnv *env, jclass type,
                                                                                       jbyteArray link,
                                                                                       jbyteArray computer) {
    (void)type;
    const jbyteArray arrays[] = {link, computer};
    return call_written(env, link_decision, arrays, 2, 0, 0);
}

JNIEXPORT jbyteArray JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_canvasLink(JNIEnv *env, jclass type,
                                                                                     jbyteArray link, jbyteArray home,
                                                                                     jbyteArray files, jbyteArray tabs) {
    (void)type;
    const jbyteArray arrays[] = {link, home, files, tabs};
    return call_written(env, canvas_link, arrays, 4, 0, 0);
}

#define PROSE_BYTES_PER_WORD_BYTE 4

JNIEXPORT jbyteArray JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_prose(JNIEnv *env, jclass type,
                                                                                jbyteArray text, jbyteArray folder,
                                                                                jbyteArray shown) {
    (void)type;
    const jbyteArray arrays[] = {text, folder, shown};
    int64_t expected = (int64_t)(*env)->GetArrayLength(env, text) * PROSE_BYTES_PER_WORD_BYTE;
    return call_written(env, prose, arrays, 3, 0, expected);
}

JNIEXPORT jbyteArray JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_proseWritten(JNIEnv *env, jclass type,
                                                                                       jbyteArray text,
                                                                                       jbyteArray folder,
                                                                                       jbyteArray shown, jint drawn) {
    (void)type;
    const jbyteArray arrays[] = {text, folder, shown};
    int64_t expected = (int64_t)(*env)->GetArrayLength(env, text) * PROSE_BYTES_PER_WORD_BYTE;
    return call_written(env, prose_written, arrays, 3, drawn < 0 ? 0 : (uintptr_t)drawn, expected);
}

JNIEXPORT jbyteArray JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_proseInline(JNIEnv *env, jclass type,
                                                                                      jbyteArray text,
                                                                                      jbyteArray names) {
    (void)type;
    const jbyteArray arrays[] = {text, names};
    int64_t expected = (int64_t)(*env)->GetArrayLength(env, text) * PROSE_BYTES_PER_WORD_BYTE;
    return call_written(env, prose_inline, arrays, 2, 0, expected);
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_pictureSide(JNIEnv *env, jclass type,
                                                                                jbyteArray head, jint width,
                                                                                jint height, jlong length) {
    (void)type;
    jsize count = (*env)->GetArrayLength(env, head);
    jbyte *bytes = (*env)->GetByteArrayElements(env, head, NULL);
    uint32_t side = kodosi_picture_side((const uint8_t *)bytes, bytes == NULL ? 0 : (uintptr_t)count,
                                        (uint32_t)width, (uint32_t)height, (uint64_t)length);
    if (bytes != NULL) {
        (*env)->ReleaseByteArrayElements(env, head, bytes, JNI_ABORT);
    }
    return (jint)side;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_pictureQuality(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return KODOSI_PICTURE_QUALITY;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_pictureHeadBytes(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return KODOSI_PICTURE_HEAD_BYTES;
}

JNIEXPORT jlong JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_pictureMaxBytes(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return KODOSI_PICTURE_MAX_BYTES;
}

JNIEXPORT jlong JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_fileMaxBytes(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return KODOSI_FILE_MAX_BYTES;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_pasteFiles(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return KODOSI_PASTE_MAX_FILES;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_messageFiles(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return KODOSI_MESSAGE_MAX_FILES;
}

JNIEXPORT jlong JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_messageBytes(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return KODOSI_MESSAGE_MAX_BYTES;
}

typedef int32_t (*terminal_call)(void *, const char *, const char *, uint64_t);

static jint call_terminal(JNIEnv *env, terminal_call call, jlong handle, jstring session, jstring subscription,
                          jlong generation) {
    const char *session_id = (*env)->GetStringUTFChars(env, session, NULL);
    const char *subscription_id = session_id != NULL ? (*env)->GetStringUTFChars(env, subscription, NULL) : NULL;
    jint result = KODOSI_FFI_DESER_FAILED;
    if (session_id != NULL && subscription_id != NULL) {
        result = call((void *)(intptr_t)handle, session_id, subscription_id, (uint64_t)generation);
    }
    if (session_id != NULL) {
        (*env)->ReleaseStringUTFChars(env, session, session_id);
    }
    if (subscription_id != NULL) {
        (*env)->ReleaseStringUTFChars(env, subscription, subscription_id);
    }
    return result;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_terminalConnect(JNIEnv *env, jclass type,
                                                                                    jlong handle, jstring session,
                                                                                    jstring subscription,
                                                                                    jlong generation) {
    (void)type;
    return call_terminal(env, kodosi_terminal_connect, handle, session, subscription, generation);
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_terminalDisconnect(JNIEnv *env, jclass type,
                                                                                       jlong handle, jstring session,
                                                                                       jstring subscription,
                                                                                       jlong generation) {
    (void)type;
    return call_terminal(env, kodosi_terminal_disconnect, handle, session, subscription, generation);
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_terminalInput(JNIEnv *env, jclass type,
                                                                                  jlong handle, jstring session,
                                                                                  jstring incarnation,
                                                                                  jstring subscription,
                                                                                  jlong generation, jbyteArray input) {
    (void)type;
    const char *session_id = (*env)->GetStringUTFChars(env, session, NULL);
    const char *incarnation_id = session_id != NULL ? (*env)->GetStringUTFChars(env, incarnation, NULL) : NULL;
    const char *subscription_id = incarnation_id != NULL ? (*env)->GetStringUTFChars(env, subscription, NULL) : NULL;
    jsize length = subscription_id != NULL ? (*env)->GetArrayLength(env, input) : 0;
    jbyte *bytes = subscription_id != NULL ? (*env)->GetByteArrayElements(env, input, NULL) : NULL;
    jint result = KODOSI_FFI_DESER_FAILED;
    if (session_id != NULL && incarnation_id != NULL && subscription_id != NULL && bytes != NULL) {
        result = kodosi_terminal_input((void *)(intptr_t)handle, session_id, incarnation_id, subscription_id,
                                       (uint64_t)generation, (const uint8_t *)bytes, (uintptr_t)length);
    }
    if (bytes != NULL) {
        (*env)->ReleaseByteArrayElements(env, input, bytes, JNI_ABORT);
    }
    if (subscription_id != NULL) {
        (*env)->ReleaseStringUTFChars(env, subscription, subscription_id);
    }
    if (incarnation_id != NULL) {
        (*env)->ReleaseStringUTFChars(env, incarnation, incarnation_id);
    }
    if (session_id != NULL) {
        (*env)->ReleaseStringUTFChars(env, session, session_id);
    }
    return result;
}

typedef int32_t (*video_call)(void *, const char *);

static jint call_video(JNIEnv *env, video_call call, jlong handle, jstring pipe) {
    const char *pipe_id = (*env)->GetStringUTFChars(env, pipe, NULL);
    if (pipe_id == NULL) {
        return KODOSI_FFI_DESER_FAILED;
    }
    jint result = call((void *)(intptr_t)handle, pipe_id);
    (*env)->ReleaseStringUTFChars(env, pipe, pipe_id);
    return result;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_videoWatch(JNIEnv *env, jclass type, jlong handle,
                                                                               jstring pipe) {
    (void)type;
    return call_video(env, kodosi_video_watch, handle, pipe);
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_videoRestart(JNIEnv *env, jclass type,
                                                                                 jlong handle, jstring pipe) {
    (void)type;
    return call_video(env, kodosi_video_restart, handle, pipe);
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_videoUnwatch(JNIEnv *env, jclass type,
                                                                                 jlong handle, jstring pipe) {
    (void)type;
    return call_video(env, kodosi_video_unwatch, handle, pipe);
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_talkHear(JNIEnv *env, jclass type, jlong handle,
                                                                             jfloatArray samples, jint count) {
    (void)type;
    if (count < 0 || count > (*env)->GetArrayLength(env, samples)) {
        return KODOSI_FFI_DESER_FAILED;
    }
    jfloat *sound = (*env)->GetFloatArrayElements(env, samples, NULL);
    if (sound == NULL) {
        return KODOSI_FFI_DESER_FAILED;
    }
    int32_t result = kodosi_talk_hear((void *)(intptr_t)handle, sound, (uintptr_t)count);
    (*env)->ReleaseFloatArrayElements(env, samples, sound, JNI_ABORT);
    return result;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_talkWords(JNIEnv *env, jclass type, jlong handle,
                                                                              jbyteArray done, jbyteArray pending,
                                                                              jdouble from, jdouble to,
                                                                              jboolean settled) {
    (void)type;
    jsize done_length = (*env)->GetArrayLength(env, done);
    jsize pending_length = (*env)->GetArrayLength(env, pending);
    jbyte *done_bytes = (*env)->GetByteArrayElements(env, done, NULL);
    jbyte *pending_bytes = done_bytes != NULL ? (*env)->GetByteArrayElements(env, pending, NULL) : NULL;
    jint result = KODOSI_FFI_DESER_FAILED;
    if (done_bytes != NULL && pending_bytes != NULL) {
        result = kodosi_talk_words((void *)(intptr_t)handle, (const uint8_t *)done_bytes, (uintptr_t)done_length,
                                   (const uint8_t *)pending_bytes, (uintptr_t)pending_length, from, to,
                                   settled == JNI_TRUE ? 1 : 0);
    }
    if (pending_bytes != NULL) {
        (*env)->ReleaseByteArrayElements(env, pending, pending_bytes, JNI_ABORT);
    }
    if (done_bytes != NULL) {
        (*env)->ReleaseByteArrayElements(env, done, done_bytes, JNI_ABORT);
    }
    return result;
}

JNIEXPORT jint JNICALL Java_com_kodosi_mobile_runtime_NativeRuntime_talkSounded(JNIEnv *env, jclass type, jlong handle,
                                                                                jlong sentence, jboolean ended) {
    (void)env;
    (void)type;
    return kodosi_talk_sounded((void *)(intptr_t)handle, (uint64_t)sentence, ended == JNI_TRUE ? 1 : 0);
}
