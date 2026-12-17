#define _DARWIN_C_SOURCE 1
#include "patchwork.h"
#include "miniaudio.h"

#include <errno.h>
#include <math.h>
#include <poll.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>
#include <mach/mach_time.h>

#define QUEUE_CAPACITY 64u
#define HISTOGRAM_BUCKETS 1002u
#define MAX_BLOCK_FRAMES 256u

typedef enum { CMD_WAVE, CMD_FREQUENCY, CMD_PULSE_WIDTH, CMD_ENVELOPE, CMD_GATE_ON, CMD_GATE_OFF, CMD_VOICES } CommandKind;
typedef struct {
    CommandKind kind;
    float a, b, c, d;
    uint32_t value;
} Command;

typedef struct {
    _Atomic uint32_t head, tail;
    _Atomic uint64_t dropped;
    Command items[QUEUE_CAPACITY];
} CommandQueue;

typedef struct {
    _Atomic uint64_t calls, overruns, maximum_ns;
    _Atomic uint64_t minimum_frames, maximum_frames, total_frames;
    _Atomic uint64_t histogram[HISTOGRAM_BUCKETS];
} CallbackStats;

static PWEngine engine;
static CommandQueue queue;
static CallbackStats stats;
static mach_timebase_info_data_t timebase;
static uint32_t negotiated_rate = 48000;

static uint64_t now_ns(void) {
    uint64_t ticks = mach_absolute_time();
    return ticks * timebase.numer / timebase.denom;
}

static const char *format_name(ma_format format) {
    switch (format) {
    case ma_format_u8: return "u8";
    case ma_format_s16: return "s16";
    case ma_format_s24: return "s24";
    case ma_format_s32: return "s32";
    case ma_format_f32: return "f32";
    default: return "unknown";
    }
}

static void atomic_min_u64(_Atomic uint64_t *value, uint64_t candidate) {
    uint64_t old = atomic_load_explicit(value, memory_order_relaxed);
    while (candidate < old && !atomic_compare_exchange_weak_explicit(value, &old, candidate,
            memory_order_relaxed, memory_order_relaxed)) {}
}

static bool enqueue(Command command) {
    uint32_t head = atomic_load_explicit(&queue.head, memory_order_relaxed);
    uint32_t tail = atomic_load_explicit(&queue.tail, memory_order_acquire);
    if (head - tail >= QUEUE_CAPACITY) {
        atomic_fetch_add_explicit(&queue.dropped, 1, memory_order_relaxed);
        return false;
    }
    queue.items[head % QUEUE_CAPACITY] = command;
    atomic_store_explicit(&queue.head, head + 1, memory_order_release);
    return true;
}

static void drain_commands(void) {
    uint32_t tail = atomic_load_explicit(&queue.tail, memory_order_relaxed);
    uint32_t head = atomic_load_explicit(&queue.head, memory_order_acquire);
    while (tail != head) {
        Command c = queue.items[tail % QUEUE_CAPACITY];
        switch (c.kind) {
        case CMD_WAVE: (void)pw_engine_set_waveform(&engine, c.value); break;
        case CMD_FREQUENCY: (void)pw_engine_set_frequency(&engine, c.a); break;
        case CMD_PULSE_WIDTH: (void)pw_engine_set_pulse_width(&engine, c.a); break;
        case CMD_ENVELOPE: (void)pw_engine_set_envelope(&engine, c.a, c.b, c.c, c.d); break;
        case CMD_GATE_ON: pw_engine_gate_on(&engine); break;
        case CMD_GATE_OFF: pw_engine_gate_off(&engine); break;
        case CMD_VOICES: (void)pw_engine_set_voice_count(&engine, c.value); break;
        }
        ++tail;
    }
    atomic_store_explicit(&queue.tail, tail, memory_order_release);
}

static void audio_callback(ma_device *device, void *output, const void *input, ma_uint32 frames) {
    (void)input;
    uint64_t start = now_ns();
    drain_commands();
    if (device->playback.format == ma_format_f32 && device->playback.channels == 2) {
        pw_engine_render(&engine, (float *)output, frames);
    } else {
        memset(output, 0, ma_get_bytes_per_frame(device->playback.format, device->playback.channels) * frames);
    }
    uint64_t elapsed = now_ns() - start;
    uint64_t deadline = (uint64_t)frames * 1000000000ull / negotiated_rate;
    uint32_t bucket = (uint32_t)(elapsed / 1000ull);
    if (bucket >= HISTOGRAM_BUCKETS - 1) bucket = HISTOGRAM_BUCKETS - 1;
    atomic_fetch_add_explicit(&stats.histogram[bucket], 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&stats.calls, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&stats.total_frames, frames, memory_order_relaxed);
    atomic_min_u64(&stats.minimum_frames, frames);
    uint64_t old_frames = atomic_load_explicit(&stats.maximum_frames, memory_order_relaxed);
    while (frames > old_frames && !atomic_compare_exchange_weak_explicit(&stats.maximum_frames, &old_frames, frames,
            memory_order_relaxed, memory_order_relaxed)) {}
    if (elapsed > deadline) atomic_fetch_add_explicit(&stats.overruns, 1, memory_order_relaxed);
    uint64_t old = atomic_load_explicit(&stats.maximum_ns, memory_order_relaxed);
    while (elapsed > old && !atomic_compare_exchange_weak_explicit(&stats.maximum_ns, &old, elapsed,
            memory_order_relaxed, memory_order_relaxed)) {}
}

static const char *wave_name(uint32_t w) {
    static const char *names[] = {"sine", "triangle", "saw", "pulse"};
    return w < 4 ? names[w] : "unknown";
}

static double quantile_us(uint64_t total, double q) {
    if (total == 0) return 0;
    uint64_t wanted = (uint64_t)ceil((double)total * q), seen = 0;
    for (uint32_t i = 0; i < HISTOGRAM_BUCKETS; ++i) {
        seen += atomic_load_explicit(&stats.histogram[i], memory_order_relaxed);
        if (seen >= wanted) return i == HISTOGRAM_BUCKETS - 1 ? 1001.0 : (double)i;
    }
    return 0;
}

static void report_stats(void) {
    uint64_t calls = atomic_load_explicit(&stats.calls, memory_order_relaxed);
    printf("\nLive callback timing (mach_absolute_time, 1 us histogram buckets; includes queue drain):\n");
    printf("  callbacks=%llu p50=%.0f us p99=%.0f us max=%.0f us deadline_overruns=%llu dropped_commands=%llu\n",
        (unsigned long long)calls, quantile_us(calls, 0.50), quantile_us(calls, 0.99),
        atomic_load_explicit(&stats.maximum_ns, memory_order_relaxed) / 1000.0,
        (unsigned long long)atomic_load_explicit(&stats.overruns, memory_order_relaxed),
        (unsigned long long)atomic_load_explicit(&queue.dropped, memory_order_relaxed));
    printf("  callback frames: min=%llu avg=%.1f max=%llu\n",
        (unsigned long long)atomic_load_explicit(&stats.minimum_frames, memory_order_relaxed),
        calls ? (double)atomic_load_explicit(&stats.total_frames, memory_order_relaxed) / calls : 0,
        (unsigned long long)atomic_load_explicit(&stats.maximum_frames, memory_order_relaxed));
    printf("  miniaudio does not expose a CoreAudio hardware underrun counter through this interface.\n");
}

static int write_wav(const char *path, uint32_t seconds) {
    FILE *f = fopen(path, "wb");
    if (!f) { fprintf(stderr, "cannot open %s: %s\n", path, strerror(errno)); return 1; }
    const uint32_t rate = 48000, channels = 2, bits = 16;
    uint32_t frames = rate * seconds, data_bytes = frames * channels * bits / 8;
    uint8_t header[44] = {0};
    memcpy(header, "RIFF", 4); memcpy(header + 8, "WAVEfmt ", 8);
    header[4] = (uint8_t)(36 + data_bytes); header[5] = (uint8_t)((36 + data_bytes) >> 8);
    header[6] = (uint8_t)((36 + data_bytes) >> 16); header[7] = (uint8_t)((36 + data_bytes) >> 24);
    header[16] = 16; header[20] = 1; header[22] = 2;
    header[24] = (uint8_t)rate; header[25] = (uint8_t)(rate >> 8); header[26] = (uint8_t)(rate >> 16); header[27] = (uint8_t)(rate >> 24);
    uint32_t byte_rate = rate * channels * bits / 8;
    header[28] = (uint8_t)byte_rate; header[29] = (uint8_t)(byte_rate >> 8); header[30] = (uint8_t)(byte_rate >> 16); header[31] = (uint8_t)(byte_rate >> 24);
    header[32] = 4; header[34] = 16; memcpy(header + 36, "data", 4);
    header[40] = (uint8_t)data_bytes; header[41] = (uint8_t)(data_bytes >> 8); header[42] = (uint8_t)(data_bytes >> 16); header[43] = (uint8_t)(data_bytes >> 24);
    if (fwrite(header, 1, sizeof(header), f) != sizeof(header)) { fclose(f); return 1; }

    PWEngine offline;
    if (!pw_engine_init(&offline, (float)rate) || !pw_engine_set_waveform(&offline, 2) ||
        !pw_engine_set_frequency(&offline, 220) || !pw_engine_set_envelope(&offline, .01f, .15f, .7f, .25f)) { fclose(f); return 1; }
    pw_engine_gate_on(&offline);
    float samples[256 * 2];
    int16_t pcm[256 * 2];
    uint32_t done = 0;
    while (done < frames) {
        uint32_t n = frames - done > 256 ? 256 : frames - done;
        if (done >= rate * (seconds > 1 ? seconds - 1 : 0)) pw_engine_gate_off(&offline);
        pw_engine_render(&offline, samples, n);
        for (uint32_t i = 0; i < n * 2; ++i) {
            float s = fmaxf(-1, fminf(1, samples[i]));
            pcm[i] = (int16_t)lrintf(s * 32767);
        }
        if (fwrite(pcm, sizeof(int16_t), n * 2, f) != n * 2) { fclose(f); return 1; }
        done += n;
    }
    fclose(f);
    printf("Wrote %s: %u Hz, stereo PCM16, %u seconds\n", path, rate, seconds);
    return 0;
}

static int benchmark(uint32_t seconds) {
    PWEngine bench;
    if (!pw_engine_init(&bench, 48000) || !pw_engine_set_voice_count(&bench, 32) ||
        !pw_engine_set_frequency(&bench, 110) || !pw_engine_set_waveform(&bench, 0)) return 1;
    pw_engine_gate_on(&bench);
    float samples[256 * 2];
    uint64_t frames = (uint64_t)48000 * seconds, done = 0;
    uint64_t start = mach_absolute_time();
    while (done < frames) {
        uint32_t n = frames - done > 256 ? 256 : (uint32_t)(frames - done);
        pw_engine_render(&bench, samples, n);
        done += n;
    }
    uint64_t elapsed_ticks = mach_absolute_time() - start;
    double elapsed = (double)elapsed_ticks * timebase.numer / timebase.denom / 1e9;
    printf("Offline benchmark: sample_rate=48000 block_size=256 voices=32 elapsed=%.6f s real_time_factor=%.2fx build=%s\n",
        elapsed, (double)seconds / elapsed,
#ifdef NDEBUG
        "ReleaseFast"
#else
        "Debug"
#endif
    );
    return 0;
}

static void help(const char *name) {
    printf("Usage: %s [--offline FILE.wav [SECONDS] | --bench [SECONDS] | --stress SECONDS]\n", name);
    printf("Live keys: space gate, w waveform, +/- frequency, [/] pulse width, a/A attack, d/D decay, s/S sustain, r/R release, v toggle 1/32 voices, q quit.\n");
}

int main(int argc, char **argv) {
    mach_timebase_info(&timebase);
    atomic_store_explicit(&stats.minimum_frames, UINT64_MAX, memory_order_relaxed);
    if (argc > 1 && strcmp(argv[1], "--help") == 0) { help(argv[0]); return 0; }
    if (argc > 1 && strcmp(argv[1], "--offline") == 0) return write_wav(argc > 2 ? argv[2] : "patchwork-tone.wav", argc > 3 ? (uint32_t)strtoul(argv[3], NULL, 10) : 5);
    if (argc > 1 && strcmp(argv[1], "--bench") == 0) return benchmark(argc > 2 ? (uint32_t)strtoul(argv[2], NULL, 10) : 10);

    bool stress = argc > 1 && strcmp(argv[1], "--stress") == 0;
    uint32_t stress_seconds = stress && argc > 2 ? (uint32_t)strtoul(argv[2], NULL, 10) : 600;
    struct termios original, raw;
    bool is_tty = isatty(STDIN_FILENO) && tcgetattr(STDIN_FILENO, &original) == 0;
    if (is_tty) {
        raw = original; raw.c_lflag &= (tcflag_t)~(ICANON | ECHO); raw.c_cc[VMIN] = 0; raw.c_cc[VTIME] = 0;
        tcsetattr(STDIN_FILENO, TCSANOW, &raw);
    }
    (void)pw_engine_init(&engine, 48000);
    (void)pw_engine_set_gain(&engine, 0.045f);
    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_f32;
    config.playback.channels = 2;
    config.sampleRate = 48000;
    config.periodSizeInFrames = 256;
    config.performanceProfile = ma_performance_profile_low_latency;
    config.dataCallback = audio_callback;
    ma_backend backend = ma_backend_coreaudio;
    ma_context context;
    ma_result result = ma_context_init(&backend, 1, NULL, &context);
    if (result != MA_SUCCESS) {
        if (is_tty) tcsetattr(STDIN_FILENO, TCSANOW, &original);
        fprintf(stderr, "CoreAudio context init failed: %s (%d)\n", ma_result_description(result), result);
        return 2;
    }
    ma_device device;
    result = ma_device_init(&context, &config, &device);
    if (result != MA_SUCCESS) {
        if (is_tty) tcsetattr(STDIN_FILENO, TCSANOW, &original);
        fprintf(stderr, "CoreAudio device init failed: %s (%d)\n", ma_result_description(result), result);
        ma_context_uninit(&context);
        return 2;
    }
    negotiated_rate = device.sampleRate;
    if (device.sampleRate != 48000 && !pw_engine_init(&engine, (float)device.sampleRate)) {
        ma_device_uninit(&device); ma_context_uninit(&context); if (is_tty) tcsetattr(STDIN_FILENO, TCSANOW, &original); return 2;
    }
    if (device.playback.format != ma_format_f32 || device.playback.channels != 2) {
        fprintf(stderr, "unsupported callback format: format=%d channels=%u\n", device.playback.format, device.playback.channels);
        ma_device_uninit(&device); ma_context_uninit(&context); if (is_tty) tcsetattr(STDIN_FILENO, TCSANOW, &original); return 2;
    }
    (void)pw_engine_set_gain(&engine, 0.045f);
    if (stress) {
        (void)pw_engine_set_voice_count(&engine, 32);
        (void)pw_engine_set_frequency(&engine, 110);
        pw_engine_gate_on(&engine);
    }
    result = ma_device_start(&device);
    if (result != MA_SUCCESS) {
        fprintf(stderr, "CoreAudio device start failed: %s (%d)\n", ma_result_description(result), result);
        ma_device_uninit(&device); ma_context_uninit(&context); if (is_tty) tcsetattr(STDIN_FILENO, TCSANOW, &original); return 2;
    }
    printf("Patchwork M0 live lab — CoreAudio via miniaudio %s\n", ma_version_string());
    printf("Backend: %s; device: %s; callback format: %s/%u ch at %u Hz; internal format: %s/%u ch at %u Hz, %u-frame period\n",
        ma_get_backend_name(device.pContext->backend), device.playback.name,
        format_name(device.playback.format), device.playback.channels, device.sampleRate,
        format_name(device.playback.internalFormat), device.playback.internalChannels,
        device.playback.internalSampleRate, device.playback.internalPeriodSizeInFrames);
    printf("Requested period: 256 frames; live callback frame count may vary.\n");
    printf("Output gain is capped at 0.15; current target 0.045. Start with low system volume.\n");
    printf("Controls: space gate, w waveform, +/- frequency, [/] pulse width, a/A attack, d/D decay, s/S sustain, r/R release, v toggle 1/32 voices, q quit.\n");
    if (stress) printf("Stress mode: 32 voices; live editing enabled; scheduled duration %u seconds.\n", stress_seconds);
    uint32_t wave = 0, voices = stress ? 32 : 1;
    float frequency = stress ? 110 : 440, pulse_width = .5f, attack = .01f, decay = .15f, sustain = .7f, release = .25f;
    bool gated = stress;
    time_t started = time(NULL);
    printf("\r%s %6.1f Hz | PW %.2f | ADSR %.3f %.3f %.2f %.3f | voices %u | gate %s   ", wave_name(wave), frequency, pulse_width, attack, decay, sustain, release, voices, gated ? "on" : "off");
    fflush(stdout);
    bool quit = false;
    while (!quit) {
        struct pollfd pfd = {.fd = STDIN_FILENO, .events = POLLIN};
        int ready = poll(&pfd, 1, 50);
        char ch = 0;
        if (ready > 0 && (pfd.revents & POLLIN)) (void)read(STDIN_FILENO, &ch, 1);
        Command command = {0}; bool changed = false;
        if (ch == 'q' || ch == 'Q') { quit = true; continue; }
        if (ch == ' ') { command.kind = gated ? CMD_GATE_OFF : CMD_GATE_ON; gated = !gated; changed = true; }
        else if (ch == 'w' || ch == 'W') { wave = (wave + 1) % 4; command.kind = CMD_WAVE; command.value = wave; changed = true; }
        else if (ch == '+' || ch == '=') { frequency = fminf(4000, frequency * 1.0594631f); command.kind = CMD_FREQUENCY; command.a = frequency; changed = true; }
        else if (ch == '-' || ch == '_') { frequency = fmaxf(20, frequency / 1.0594631f); command.kind = CMD_FREQUENCY; command.a = frequency; changed = true; }
        else if (ch == '[') { pulse_width = fmaxf(.05f, pulse_width - .05f); command.kind = CMD_PULSE_WIDTH; command.a = pulse_width; changed = true; }
        else if (ch == ']') { pulse_width = fminf(.95f, pulse_width + .05f); command.kind = CMD_PULSE_WIDTH; command.a = pulse_width; changed = true; }
        else if (ch == 'v' || ch == 'V') { voices = voices == 1 ? 32 : 1; command.kind = CMD_VOICES; command.value = voices; changed = true; }
        else if (ch == 'a') { attack = fmaxf(0, attack - .01f); changed = true; }
        else if (ch == 'A') { attack = fminf(2, attack + .01f); changed = true; }
        else if (ch == 'd') { decay = fmaxf(0, decay - .01f); changed = true; }
        else if (ch == 'D') { decay = fminf(2, decay + .01f); changed = true; }
        else if (ch == 's') { sustain = fmaxf(0, sustain - .05f); changed = true; }
        else if (ch == 'S') { sustain = fminf(1, sustain + .05f); changed = true; }
        else if (ch == 'r') { release = fmaxf(0, release - .01f); changed = true; }
        else if (ch == 'R') { release = fminf(2, release + .01f); changed = true; }
        if (changed && (ch == 'a' || ch == 'A' || ch == 'd' || ch == 'D' || ch == 's' || ch == 'S' || ch == 'r' || ch == 'R')) {
            command.kind = CMD_ENVELOPE; command.a = attack; command.b = decay; command.c = sustain; command.d = release;
        }
        if (changed && !enqueue(command)) fprintf(stderr, "parameter queue full; newest command dropped\n");
        if (ready > 0 && ch) {
            printf("\r%s %6.1f Hz | PW %.2f | ADSR %.3f %.3f %.2f %.3f | voices %u | gate %s   ", wave_name(wave), frequency, pulse_width, attack, decay, sustain, release, voices, gated ? "on" : "off"); fflush(stdout);
        }
        if (stress && (uint32_t)(time(NULL) - started) >= stress_seconds) quit = true;
    }
    pw_engine_gate_off(&engine);
    usleep(300000);
    (void)ma_device_stop(&device);
    ma_device_uninit(&device);
    ma_context_uninit(&context);
    if (is_tty) tcsetattr(STDIN_FILENO, TCSANOW, &original);
    report_stats();
    return 0;
}
