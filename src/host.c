#define _DARWIN_C_SOURCE 1
#include "patchwork.h"
#include "miniaudio.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>
#include <mach/mach_time.h>

#define COMMAND_CAPACITY 64u
#define SNAPSHOT_CAPACITY 4u
#define HISTOGRAM_BUCKETS 1002u
#define MAX_PRESETS 32u
#define MAX_PRESET_NAME 40u
#define LIVE_FIXED_GATE_MS 250u
#define PW_DEFAULT_GAIN 0.16f

typedef enum { CMD_NOTE, CMD_PATCH } CommandKind;
typedef struct {
    CommandKind kind;
    int32_t note;
    uint64_t gate_frames;
    bool latch;
    PWSettings settings;
} Command;
typedef struct {
    _Atomic uint32_t head, tail;
    _Atomic uint64_t dropped;
    Command items[COMMAND_CAPACITY];
} CommandQueue;
typedef struct {
    _Atomic uint32_t head, tail;
    _Atomic uint64_t dropped;
    float data[SNAPSHOT_CAPACITY][PW_FFT_SIZE];
    float pending[PW_FFT_SIZE];
    uint32_t pending_count;
} SnapshotQueue;
typedef struct {
    _Atomic uint64_t calls, overruns, maximum_ns;
    _Atomic uint64_t minimum_frames, maximum_frames, total_frames;
    _Atomic uint64_t histogram[HISTOGRAM_BUCKETS];
    _Atomic uint32_t active_voices;
    _Atomic float peak;
} CallbackStats;
typedef enum { FOCUS_NOTE, FOCUS_EDIT, FOCUS_PRESETS } Focus;
typedef enum { INPUT_NORMAL, INPUT_PRESET_NAME, INPUT_OVERWRITE } InputMode;
typedef struct {
    char name[MAX_PRESET_NAME + 1];
    char path[1024];
    bool builtin;
} PresetEntry;

static PWEngine engine;
static CommandQueue command_queue;
static SnapshotQueue snapshots;
static CallbackStats stats;
static _Atomic bool panic_requested;
static mach_timebase_info_data_t timebase;
static uint32_t negotiated_rate = 48000;
static uint64_t session_start_ns;
static volatile sig_atomic_t interrupted;
static volatile sig_atomic_t resized;
static const char *wave_names[] = {"Sine", "Triangle", "Saw", "Pulse"};
static const char *mode_names[] = {"Naive", "PolyBLEP"};

static void on_signal(int sig) { (void)sig; interrupted = 1; }
static void on_resize(int sig) { (void)sig; resized = 1; }
static uint64_t now_ns(void) { return mach_absolute_time() * timebase.numer / timebase.denom; }

static bool enqueue(Command c) {
    uint32_t h = atomic_load_explicit(&command_queue.head, memory_order_relaxed);
    uint32_t t = atomic_load_explicit(&command_queue.tail, memory_order_acquire);
    if (h - t >= COMMAND_CAPACITY) {
        atomic_fetch_add_explicit(&command_queue.dropped, 1, memory_order_relaxed);
        return false;
    }
    command_queue.items[h % COMMAND_CAPACITY] = c;
    atomic_store_explicit(&command_queue.head, h + 1, memory_order_release);
    return true;
}

static void drain_commands(void) {
    uint32_t t = atomic_load_explicit(&command_queue.tail, memory_order_relaxed);
    uint32_t h = atomic_load_explicit(&command_queue.head, memory_order_acquire);
    while (t != h) {
        Command c = command_queue.items[t % COMMAND_CAPACITY];
        if (c.kind == CMD_PATCH) (void)pw_engine_apply_settings(&engine, &c.settings);
        else (void)pw_engine_note_on(&engine, c.note, c.gate_frames, c.latch);
        ++t;
    }
    atomic_store_explicit(&command_queue.tail, t, memory_order_release);
}

static void atomic_min_u64(_Atomic uint64_t *value, uint64_t candidate) {
    uint64_t old = atomic_load_explicit(value, memory_order_relaxed);
    while (candidate < old && !atomic_compare_exchange_weak_explicit(value, &old, candidate,
            memory_order_relaxed, memory_order_relaxed)) {}
}

static void publish_snapshot_sample(float sample) {
    snapshots.pending[snapshots.pending_count++] = sample;
    if (snapshots.pending_count != PW_FFT_SIZE) return;
    uint32_t h = atomic_load_explicit(&snapshots.head, memory_order_relaxed);
    uint32_t t = atomic_load_explicit(&snapshots.tail, memory_order_acquire);
    if (h - t >= SNAPSHOT_CAPACITY) {
        atomic_fetch_add_explicit(&snapshots.dropped, 1, memory_order_relaxed);
    } else {
        memcpy(snapshots.data[h % SNAPSHOT_CAPACITY], snapshots.pending, sizeof(snapshots.pending));
        atomic_store_explicit(&snapshots.head, h + 1, memory_order_release);
    }
    snapshots.pending_count = 0;
}

static void audio_callback(ma_device *device, void *output, const void *input, ma_uint32 frames) {
    (void)input;
    uint64_t start = now_ns();
    drain_commands();
    if (atomic_exchange_explicit(&panic_requested, false, memory_order_acq_rel)) pw_engine_all_notes_off(&engine);
    if (device->playback.format == ma_format_f32 && device->playback.channels == 2) {
        pw_engine_render(&engine, output, frames);
        float *samples = output;
        for (ma_uint32 i = 0; i < frames; ++i) publish_snapshot_sample(samples[i * 2]);
    } else {
        memset(output, 0, ma_get_bytes_per_frame(device->playback.format, device->playback.channels) * frames);
    }
    const uint64_t elapsed = now_ns() - start;
    const uint64_t deadline = (uint64_t)frames * 1000000000ull / negotiated_rate;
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
    uint64_t old_ns = atomic_load_explicit(&stats.maximum_ns, memory_order_relaxed);
    while (elapsed > old_ns && !atomic_compare_exchange_weak_explicit(&stats.maximum_ns, &old_ns, elapsed,
            memory_order_relaxed, memory_order_relaxed)) {}
    atomic_store_explicit(&stats.active_voices, pw_engine_active_count(&engine), memory_order_relaxed);
    atomic_store_explicit(&stats.peak, pw_engine_peak(&engine), memory_order_relaxed);
}

static bool pop_snapshot(float *dst) {
    uint32_t t = atomic_load_explicit(&snapshots.tail, memory_order_relaxed);
    uint32_t h = atomic_load_explicit(&snapshots.head, memory_order_acquire);
    if (t == h) return false;
    memcpy(dst, snapshots.data[t % SNAPSHOT_CAPACITY], sizeof(snapshots.data[0]));
    atomic_store_explicit(&snapshots.tail, t + 1, memory_order_release);
    return true;
}

static const char *format_name(ma_format f) {
    switch (f) {
    case ma_format_u8: return "u8";
    case ma_format_s16: return "s16";
    case ma_format_s24: return "s24";
    case ma_format_s32: return "s32";
    case ma_format_f32: return "f32";
    default: return "unknown";
    }
}

static double quantile_us(uint64_t total, double q) {
    if (!total) return 0;
    const uint64_t target = (uint64_t)ceil((double)total * q);
    uint64_t count = 0;
    for (uint32_t i = 0; i < HISTOGRAM_BUCKETS; ++i) {
        count += atomic_load_explicit(&stats.histogram[i], memory_order_relaxed);
        if (count >= target) return i == HISTOGRAM_BUCKETS - 1 ? 1001.0 : (double)i;
    }
    return 0;
}

static void report_stats(void) {
    const uint64_t calls = atomic_load_explicit(&stats.calls, memory_order_relaxed);
    printf("\nLive callback report: elapsed=%.1f s callbacks=%llu frames[min/avg/max]=%llu/%.1f/%llu p50/p99/max=%.0f/%.0f/%.0f us overruns=%llu command_drops=%llu visualization_drops=%llu\n",
        session_start_ns ? (now_ns() - session_start_ns) / 1e9 : 0,
        (unsigned long long)calls,
        (unsigned long long)atomic_load_explicit(&stats.minimum_frames, memory_order_relaxed),
        calls ? (double)atomic_load_explicit(&stats.total_frames, memory_order_relaxed) / calls : 0,
        (unsigned long long)atomic_load_explicit(&stats.maximum_frames, memory_order_relaxed),
        quantile_us(calls, .50), quantile_us(calls, .99),
        atomic_load_explicit(&stats.maximum_ns, memory_order_relaxed) / 1000.0,
        (unsigned long long)atomic_load_explicit(&stats.overruns, memory_order_relaxed),
        (unsigned long long)atomic_load_explicit(&command_queue.dropped, memory_order_relaxed),
        (unsigned long long)atomic_load_explicit(&snapshots.dropped, memory_order_relaxed));
    puts("Hardware underrun counts are unavailable through the miniaudio CoreAudio adapter.");
}

static int write_wav(const char *path, uint32_t seconds) {
    FILE *f = fopen(path, "wb");
    if (!f) { fprintf(stderr, "cannot open %s: %s\n", path, strerror(errno)); return 1; }
    const uint32_t rate = 48000, channels = 2, bits = 16;
    const uint32_t frames = rate * seconds, data_bytes = frames * channels * bits / 8;
    uint8_t h[44] = {0};
    memcpy(h, "RIFF", 4); memcpy(h + 8, "WAVEfmt ", 8); memcpy(h + 36, "data", 4);
    h[4] = (uint8_t)(36 + data_bytes); h[5] = (uint8_t)((36 + data_bytes) >> 8); h[6] = (uint8_t)((36 + data_bytes) >> 16); h[7] = (uint8_t)((36 + data_bytes) >> 24);
    h[16] = 16; h[20] = 1; h[22] = 2;
    h[24] = (uint8_t)rate; h[25] = (uint8_t)(rate >> 8); h[26] = (uint8_t)(rate >> 16); h[27] = (uint8_t)(rate >> 24);
    const uint32_t byte_rate = rate * channels * bits / 8;
    h[28] = (uint8_t)byte_rate; h[29] = (uint8_t)(byte_rate >> 8); h[30] = (uint8_t)(byte_rate >> 16); h[31] = (uint8_t)(byte_rate >> 24);
    h[32] = 4; h[34] = 16; h[40] = (uint8_t)data_bytes; h[41] = (uint8_t)(data_bytes >> 8); h[42] = (uint8_t)(data_bytes >> 16); h[43] = (uint8_t)(data_bytes >> 24);
    if (fwrite(h, 1, sizeof(h), f) != sizeof(h)) { fclose(f); return 1; }
    PWEngine offline;
    if (!pw_engine_init(&offline, (float)rate)) { fclose(f); return 1; }
    PWSettings p = { .waveform = 2, .oscillator_mode = 0, .pulse_width = .5f, .tuning_semitones = 0, .fine_cents = 0,
        .attack = .01f, .decay = .15f, .sustain = .7f, .release = .25f, .gain = .16f };
    (void)pw_engine_apply_settings(&offline, &p);
    const uint64_t gate = (uint64_t)rate * (seconds > 1 ? seconds - 1 : 0);
    (void)pw_engine_note_on(&offline, 57, gate, false);
    float samples[256 * 2]; int16_t pcm[256 * 2]; uint32_t done = 0;
    while (done < frames) {
        uint32_t n = frames - done > 256 ? 256 : frames - done;
        pw_engine_render(&offline, samples, n);
        for (uint32_t i = 0; i < n * 2; ++i) pcm[i] = (int16_t)lrintf(fmaxf(-1, fminf(1, samples[i])) * 32767);
        if (fwrite(pcm, sizeof(int16_t), n * 2, f) != n * 2) { fclose(f); return 1; }
        done += n;
    }
    fclose(f);
    printf("Wrote %s: %u Hz, stereo PCM16, %u seconds\n", path, rate, seconds);
    return 0;
}

static int benchmark(uint32_t seconds) {
    PWEngine e; if (!pw_engine_init(&e, 48000)) return 1;
    PWSettings p = { .waveform = 0, .oscillator_mode = 0, .pulse_width = .5f, .attack = .01f, .decay = .1f, .sustain = .8f, .release = .2f, .gain = .16f };
    (void)pw_engine_apply_settings(&e, &p);
    for (int32_t i = 0; i < PW_MAX_VOICES; ++i) (void)pw_engine_note_on(&e, 36 + i, 0, true);
    float samples[256 * 2]; uint64_t done = 0, frames = (uint64_t)48000 * seconds, start = mach_absolute_time();
    while (done < frames) { uint32_t n = frames - done > 256 ? 256 : (uint32_t)(frames - done); pw_engine_render(&e, samples, n); done += n; }
    const double elapsed = (double)(mach_absolute_time() - start) * timebase.numer / timebase.denom / 1e9;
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

static int spectral_report(void) {
    const uint32_t bins[] = {37, 137, 341};
    puts("PolyBLEP spectral check: 2048 samples, 48 kHz, Hann, non-harmonic energy excludes ±2 bins around harmonics below Nyquist; pulse width=0.23");
    puts("wave  bin  frequency_Hz  naive_energy  polyblep_energy  reduction_percent");
    for (uint32_t wave = 2; wave <= 3; ++wave) {
        for (size_t i = 0; i < sizeof(bins) / sizeof(bins[0]); ++i) {
            const double naive = pw_measure_nonharmonic_energy(wave, 0, bins[i], .23f);
            const double corrected = pw_measure_nonharmonic_energy(wave, 1, bins[i], .23f);
            const double reduction = naive > 0 ? (1.0 - corrected / naive) * 100.0 : 0;
            printf("%-5s %3u  %12.3f  %.9f  %.9f  %8.3f%%\n", wave == 2 ? "saw" : "pulse", bins[i],
                (double)bins[i] * 48000.0 / PW_FFT_SIZE, naive, corrected, reduction);
        }
    }
    return 0;
}

static float scope_data[PW_FFT_SIZE];
static float spectrum_data[PW_SPECTRUM_BINS];
static bool have_snapshot;

static void draw_scope(uint32_t width, uint32_t rows, float sample_rate) {
    const uint32_t cols = width > 74 ? 68 : (width > 38 ? width - 8 : (width > 18 ? width - 12 : 6));
    uint32_t trigger = 0;
    for (uint32_t i = 1; i < PW_FFT_SIZE; ++i) if (scope_data[i - 1] < 0 && scope_data[i] >= 0) { trigger = i; break; }
    printf("SCOPE  ±1.0 full scale   %zu samples / %.1f ms\n", (size_t)PW_FFT_SIZE, 1000.0 * PW_FFT_SIZE / sample_rate);
    for (uint32_t y = 0; y < rows; ++y) {
        const uint32_t target = rows > 1 ? (uint32_t)round((double)y * (PW_FFT_SIZE - 1) / (rows - 1)) : 0;
        (void)target;
        const float y_value = rows > 1 ? 1.0f - 2.0f * (float)y / (float)(rows - 1) : 0;
        printf("%4.1f ", y == 0 ? 1.0 : y + 1 == rows ? -1.0 : y == rows / 2 ? 0.0 : y_value);
        for (uint32_t x = 0; x < cols; ++x) {
            const uint32_t idx = cols > 1 ? (trigger + (uint32_t)((uint64_t)x * (PW_FFT_SIZE - 1) / (cols - 1))) % PW_FFT_SIZE : trigger;
            const float s = have_snapshot ? scope_data[idx] : 0;
            const int py = (int)round((1.0 - fmax(-1, fmin(1, s))) * 0.5 * (rows - 1));
            const bool hit = py == (int)y;
            putchar(hit ? '*' : (y == rows / 2 ? '-' : ' '));
        }
        putchar('\n');
    }
    printf("     0 ms%*s%.1f ms\n", (int)(cols > 9 ? cols - 9 : 1), "", 1000.0 * PW_FFT_SIZE / sample_rate);
}

static void draw_spectrum(uint32_t width, uint32_t rows, float sample_rate) {
    const uint32_t cols = width > 74 ? 68 : (width > 38 ? width - 8 : (width > 18 ? width - 12 : 6));
    const float floor_db = -72;
    printf("SPECTRUM  Hann 2048 / %.2f Hz per bin  (dBFS peak)\n", sample_rate / PW_FFT_SIZE);
    for (uint32_t y = 0; y < rows; ++y) {
        const float db = -72.0f * (float)y / (float)(rows > 1 ? rows - 1 : 1);
        printf("%4.0f ", y == 0 ? 0.0 : y + 1 == rows ? floor_db : db);
        for (uint32_t x = 0; x < cols; ++x) {
            const double lo_hz = 20.0 * pow((sample_rate * 0.5 / 20.0), (double)x / cols);
            const double hi_hz = 20.0 * pow((sample_rate * 0.5 / 20.0), (double)(x + 1) / cols);
            uint32_t lo = (uint32_t)fmax(1, floor(lo_hz * PW_FFT_SIZE / sample_rate));
            uint32_t hi = (uint32_t)fmin(PW_FFT_SIZE / 2, ceil(hi_hz * PW_FFT_SIZE / sample_rate));
            if (hi < lo) hi = lo;
            float peak = 0;
            for (uint32_t k = lo; k <= hi; ++k) if (spectrum_data[k] > peak) peak = spectrum_data[k];
            const float level = peak > 0 ? 20 * log10f(peak) : floor_db;
            const uint32_t py = (uint32_t)fmin(rows - 1, fmax(0, round((-level / 72.0f) * (rows - 1))));
            putchar(py == y ? '*' : ' ');
        }
        putchar('\n');
    }
    printf("     20Hz%*s%.0fHz\n", (int)(cols > 12 ? cols - 12 : 1), "", sample_rate * 0.5);
}

static const char *wave_name(uint32_t value) { return value < 4 ? wave_names[value] : "?"; }
static const char *mode_name(uint32_t value) { return value < 2 ? mode_names[value] : "?"; }

static const char *focus_name(Focus focus) {
    return focus == FOCUS_NOTE ? "NOTE" : focus == FOCUS_EDIT ? "EDIT" : "PRESETS";
}

static const char *note_name(uint32_t n) {
    static const char *names[] = {"C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"};
    static char buf[8];
    snprintf(buf, sizeof(buf), "%s%u", names[n % 12], n / 12 - 1);
    return buf;
}

static void draw_settings_line(PWSettings p, int octave, bool latch, uint32_t gate_ms, uint32_t active, float peak, Focus focus) {
    printf("OSC %-8s %-15s PW %3.0f%% Tune %+d st %+5.1f ct | ADSR %4.0f/%4.0f/%3.0f%%/%4.0f ms | Gain %.2f\n",
        wave_name(p.waveform), p.waveform == 1 && p.oscillator_mode ? "Naive (triangle)" : mode_name(p.oscillator_mode), p.pulse_width * 100,
        p.tuning_semitones, p.fine_cents, p.attack * 1000, p.decay * 1000, p.sustain * 100, p.release * 1000, p.gain);
    const float db = peak > 0 ? 20 * log10f(peak) : -120;
    printf("FOCUS %-7s  Octave %d  Gate %s %ums  Voices %u/%d  Peak %5.1f dBFS  Drops %llu/%llu\n",
        focus_name(focus), octave, latch ? "Latch" : "Fixed", gate_ms, active, PW_MAX_VOICES, db,
        (unsigned long long)atomic_load_explicit(&command_queue.dropped, memory_order_relaxed),
        (unsigned long long)atomic_load_explicit(&snapshots.dropped, memory_order_relaxed));
}

static char preset_directory[1024];
static PresetEntry preset_entries[MAX_PRESETS];
static uint32_t preset_count, preset_selected;
static char preset_status[128] = "";
static char name_buffer[MAX_PRESET_NAME + 1];
static size_t name_length;

static bool safe_name(const char *name) {
    size_t n = strlen(name);
    if (!n || n > MAX_PRESET_NAME) return false;
    for (size_t i = 0; i < n; ++i) if (!(('a' <= name[i] && name[i] <= 'z') || ('A' <= name[i] && name[i] <= 'Z') ||
        ('0' <= name[i] && name[i] <= '9') || name[i] == '-' || name[i] == '_')) return false;
    return true;
}

static bool mkdir_tree(const char *path) {
    char copy[1024];
    if (strlen(path) >= sizeof(copy)) return false;
    strcpy(copy, path);
    for (char *p = copy + 1; *p; ++p) if (*p == '/') {
        *p = 0; if (mkdir(copy, 0700) && errno != EEXIST) return false; *p = '/';
    }
    return mkdir(copy, 0700) == 0 || errno == EEXIST;
}

static void init_preset_directory(void) {
    const char *override = getenv("PATCHWORK_PRESET_DIR");
    const char *home = getenv("HOME");
    if (override && *override) snprintf(preset_directory, sizeof(preset_directory), "%s", override);
    else snprintf(preset_directory, sizeof(preset_directory), "%s/Library/Application Support/patchwork/presets", home ? home : ".");
    (void)mkdir_tree(preset_directory);
}

static void add_preset(const char *name, const char *path, bool builtin) {
    if (preset_count >= MAX_PRESETS) return;
    PresetEntry *entry = &preset_entries[preset_count++];
    snprintf(entry->name, sizeof(entry->name), "%s", name);
    snprintf(entry->path, sizeof(entry->path), "%s", path);
    entry->builtin = builtin;
}

static int compare_preset(const void *a, const void *b) { return strcmp(((const PresetEntry *)a)->name, ((const PresetEntry *)b)->name); }

static void scan_presets(void) {
    preset_count = 0;
    add_preset("pulse-lead", "presets/pulse-lead.json", true);
    add_preset("saw-pad", "presets/saw-pad.json", true);
    add_preset("soft-sine", "presets/soft-sine.json", true);
    DIR *dir = opendir(preset_directory);
    if (dir) {
        struct dirent *entry;
        while ((entry = readdir(dir)) != NULL && preset_count < MAX_PRESETS) {
            const size_t n = strlen(entry->d_name);
            if (n <= 5 || strcmp(entry->d_name + n - 5, ".json") != 0) continue;
            char name[MAX_PRESET_NAME + 1];
            if (n - 5 > MAX_PRESET_NAME) continue;
            memcpy(name, entry->d_name, n - 5); name[n - 5] = 0;
            if (!safe_name(name)) continue;
            char path[1024]; snprintf(path, sizeof(path), "%s/%s", preset_directory, entry->d_name);
            bool replaced = false;
            for (uint32_t i = 0; i < preset_count; ++i) if (!strcmp(preset_entries[i].name, name)) {
                snprintf(preset_entries[i].path, sizeof(preset_entries[i].path), "%s", path);
                preset_entries[i].builtin = false;
                replaced = true;
                break;
            }
            if (!replaced) add_preset(name, path, false);
        }
        closedir(dir);
    }
    qsort(preset_entries, preset_count, sizeof(preset_entries[0]), compare_preset);
    if (preset_selected >= preset_count) preset_selected = preset_count ? preset_count - 1 : 0;
}

static bool load_preset(const PresetEntry *entry, PWSettings *current) {
    FILE *f = fopen(entry->path, "rb");
    if (!f) { snprintf(preset_status, sizeof(preset_status), "Could not open %s", entry->name); return false; }
    uint8_t json[PW_PRESET_JSON_CAPACITY]; size_t n = fread(json, 1, sizeof(json), f);
    const bool too_long = !feof(f); fclose(f);
    PWSettings next;
    if (too_long || !pw_preset_parse(json, n, &next) || !pw_settings_valid(&next)) {
        snprintf(preset_status, sizeof(preset_status), "Invalid preset; current patch unchanged"); return false;
    }
    Command c = {.kind = CMD_PATCH, .settings = next};
    if (!enqueue(c)) { snprintf(preset_status, sizeof(preset_status), "Command queue full; preset not loaded"); return false; }
    *current = next;
    snprintf(preset_status, sizeof(preset_status), "Loaded %s", entry->name);
    return true;
}

static int validate_preset_file(const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f) { fprintf(stderr, "Could not open preset %s\n", path); return 1; }
    uint8_t json[PW_PRESET_JSON_CAPACITY];
    const size_t n = fread(json, 1, sizeof(json), f);
    const bool too_long = !feof(f);
    fclose(f);
    PWSettings parsed;
    if (too_long || !pw_preset_parse(json, n, &parsed) || !pw_settings_valid(&parsed)) {
        fprintf(stderr, "Invalid preset: %s\n", path); return 1;
    }
    printf("Valid preset: %s\n", path);
    return 0;
}

static bool save_preset(const char *name, const PWSettings *settings) {
    if (!safe_name(name) || !pw_settings_valid(settings)) return false;
    uint8_t json[PW_PRESET_JSON_CAPACITY]; size_t written = 0, name_len = strlen(name);
    if (!pw_preset_encode((const uint8_t *)name, name_len, settings, json, sizeof(json) - 2, &written)) return false;
    json[written++] = '\n';
    char dest[1200], temp[1250];
    if (snprintf(dest, sizeof(dest), "%s/%s.json", preset_directory, name) >= (int)sizeof(dest) ||
        snprintf(temp, sizeof(temp), "%s/.%s.tmp.%ld", preset_directory, name, (long)getpid()) >= (int)sizeof(temp)) return false;
    const int fd = open(temp, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (fd < 0) return false;
    size_t done = 0;
    while (done < written) {
        ssize_t n = write(fd, json + done, written - done);
        if (n <= 0) { close(fd); unlink(temp); return false; }
        done += (size_t)n;
    }
    bool write_ok = fsync(fd) == 0;
    if (close(fd) != 0) write_ok = false;
    if (!write_ok || rename(temp, dest)) { unlink(temp); return false; }
    int dfd = open(preset_directory, O_RDONLY);
    if (dfd >= 0) { (void)fsync(dfd); close(dfd); }
    snprintf(preset_status, sizeof(preset_status), "Saved %s", name);
    scan_presets();
    return true;
}

static const char *parameter_value(PWSettings p, int index, char *buf, size_t cap) {
    switch (index) {
    case 0: return wave_name(p.waveform);
    case 1: return p.waveform == 1 && p.oscillator_mode ? "Naive (triangle)" : mode_name(p.oscillator_mode);
    case 2: snprintf(buf, cap, "%0.2f", p.pulse_width); break;
    case 3: snprintf(buf, cap, "%+d st", p.tuning_semitones); break;
    case 4: snprintf(buf, cap, "%+.1f ct", p.fine_cents); break;
    case 5: snprintf(buf, cap, "%.0f ms", p.attack * 1000); break;
    case 6: snprintf(buf, cap, "%.0f ms", p.decay * 1000); break;
    case 7: snprintf(buf, cap, "%.0f%%", p.sustain * 100); break;
    case 8: snprintf(buf, cap, "%.0f ms", p.release * 1000); break;
    case 9: snprintf(buf, cap, "%.2f", p.gain); break;
    default: return "?";
    }
    return buf;
}

static void draw_edit_panel(PWSettings p, int selected, uint32_t width) {
    static const char *labels[] = {"Waveform", "Oscillator", "Pulse width", "Coarse tune", "Fine tune", "Attack", "Decay", "Sustain", "Release", "Master gain"};
    char value[32];
    printf("EDIT  %s = %s  (↑/↓ select, ←/→ change; edits reach active voices)\n",
        labels[selected], parameter_value(p, selected, value, sizeof(value)));
    if (width < 64) puts("Compact layout; Tab switches Notes and Presets.");
}

static void draw_presets(void) {
    printf("PRESETS  (↑/↓ choose, Enter load, s save current patch, Tab return)\n");
    if (!preset_count) puts(" No presets found.");
    uint32_t start = preset_selected < 12 ? 0 : preset_selected - 11;
    uint32_t end = start + 12 < preset_count ? start + 12 : preset_count;
    for (uint32_t i = start; i < end; ++i)
        printf(" %c %-40s %s\n", i == preset_selected ? '>' : ' ', preset_entries[i].name, preset_entries[i].builtin ? "example" : "local");
    printf(" %u/%u\n", preset_count ? preset_selected + 1 : 0, preset_count);
    if (*preset_status) printf(" %s\n", preset_status);
}

static void draw_ui(PWSettings settings, Focus focus, bool help, int octave, bool latch, uint32_t gate_ms,
    uint32_t selected_param, uint32_t width, uint32_t height, float sample_rate,
    const char *internal_format, uint32_t internal_rate, uint32_t internal_period, const char *input_status) {
    const uint32_t plot_rows = height < 16 ? 2 : height < 22 || width < 72 ? 4 : 6;
    printf("\033[H\033[2J");
    printf("PATCHWORK / SYNTH LAB  M1     callback f32/2ch %.0f Hz   device %s %.0f Hz / %uf\n",
        (double)sample_rate, internal_format, (double)internal_rate, internal_period);
    printf("────────────────────────────────────────────────────────────────────────────────\n");
    draw_settings_line(settings, octave, latch, gate_ms,
        atomic_load_explicit(&stats.active_voices, memory_order_relaxed),
        atomic_load_explicit(&stats.peak, memory_order_relaxed), focus);
    printf("Plot snapshots: %s  |  Focus: Tab cycles Notes / Edit / Presets   Esc panic\n",
        have_snapshot ? "live" : "waiting for audio");
    if (focus == FOCUS_EDIT) draw_edit_panel(settings, (int)selected_param, width);
    else if (focus == FOCUS_PRESETS) draw_presets();
    else if (focus == FOCUS_NOTE) printf("NOTES  Z S X D C V G B H N J M  |  Q 2 W 3 E R 5 T 6 Y 7 U  |  octave %d\n", octave);
    if (help) {
        puts("HELP  Notes: Z/S/X/D/C/V/G/B/H/N/J/M and Q/2/W/3/E/R/5/T/6/Y/7/U play chromatic octaves.");
        puts("      Fixed gate is 250 ms by default; [/] changes it. L toggles latch; repeat the note to release.");
        puts("      Edit: arrows select/change parameters. Wave, tuning and ADSR edits reach active voices.");
        puts("      Presets: arrows and Enter load; s saves; existing names require y confirmation.");
        puts("      Esc is panic. Terminal key-up is unavailable; fixed gates do not depend on key-repeat timing.");
    }
    if (focus != FOCUS_PRESETS && !help) {
        draw_scope(width, plot_rows, sample_rate);
        draw_spectrum(width, plot_rows, sample_rate);
    }
    if (*input_status) printf("%s\n", input_status);
    printf("Keys: Tab focus  ? help  Esc panic  Ctrl-Q quit\n");
    fflush(stdout);
}

static uint32_t midi_for_key(char key, int octave) {
    static const char lower[] = "zsxdcvgbhnjm";
    static const uint8_t lower_semitone[] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11};
    static const char upper[] = "q2w3er5t6y7u";
    static const uint8_t upper_semitone[] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11};
    for (uint32_t i = 0; i < 12; ++i) {
        if (key == lower[i]) return (uint32_t)(12 * (octave + 1) + lower_semitone[i]);
        if (key == upper[i]) return (uint32_t)(12 * (octave + 2) + upper_semitone[i]);
    }
    return UINT32_MAX;
}

static bool queue_patch(PWSettings *current, PWSettings next) {
    if (!pw_settings_valid(&next)) return false;
    Command c = {.kind = CMD_PATCH, .settings = next};
    if (!enqueue(c)) return false;
    *current = next;
    return true;
}

static void change_parameter(PWSettings *p, int selected, int direction) {
    const float sign = (float)direction;
    switch (selected) {
    case 0: p->waveform = (p->waveform + (direction > 0 ? 1 : 3)) % 4; break;
    case 1: p->oscillator_mode = (p->oscillator_mode + 1) % 2; break;
    case 2: p->pulse_width = fmaxf(.05f, fminf(.95f, p->pulse_width + sign * .02f)); break;
    case 3: p->tuning_semitones = p->tuning_semitones + direction;
        if (p->tuning_semitones < -24) p->tuning_semitones = -24;
        if (p->tuning_semitones > 24) p->tuning_semitones = 24; break;
    case 4: p->fine_cents = fmaxf(-100, fminf(100, p->fine_cents + sign)); break;
    case 5: p->attack = fmaxf(0, fminf(5, p->attack + sign * .005f)); break;
    case 6: p->decay = fmaxf(0, fminf(5, p->decay + sign * .01f)); break;
    case 7: p->sustain = fmaxf(0, fminf(1, p->sustain + sign * .05f)); break;
    case 8: p->release = fmaxf(0, fminf(5, p->release + sign * .01f)); break;
    case 9: p->gain = fmaxf(0, fminf(.16f, p->gain + sign * .01f)); break;
    }
}

static int read_key(int timeout_ms) {
    struct pollfd fd = {.fd = STDIN_FILENO, .events = POLLIN};
    if (poll(&fd, 1, timeout_ms) <= 0 || !(fd.revents & POLLIN)) return -1;
    unsigned char c;
    if (read(STDIN_FILENO, &c, 1) != 1) return -1;
    if (c != 0x1b) return c;
    struct pollfd more = {.fd = STDIN_FILENO, .events = POLLIN};
    if (poll(&more, 1, 10) <= 0) return 0x1b;
    unsigned char seq[2];
    if (read(STDIN_FILENO, seq, 2) != 2 || seq[0] != '[') return 0x1b;
    switch (seq[1]) { case 'A': return 0x101; case 'B': return 0x102; case 'C': return 0x103; case 'D': return 0x104; default: return 0x1b; }
}

static int save_prompt_key(int key) {
    if (key == 0x1b) return 0x1b;
    if (key == '\r' || key == '\n') return '\n';
    if (key == 127 || key == 8) return 8;
    if (key >= 0 && key < 128) return key;
    return -1;
}

static int run_lab(bool stress, uint32_t stress_seconds) {
    struct termios old_tty, raw;
    if (!isatty(STDIN_FILENO) || !isatty(STDOUT_FILENO) || tcgetattr(STDIN_FILENO, &old_tty)) {
        fprintf(stderr, "The live synthesis lab requires an interactive terminal.\n"); return 2;
    }
    raw = old_tty; raw.c_lflag &= (tcflag_t)~(ICANON | ECHO); raw.c_iflag &= (tcflag_t)~(ICRNL | IXON); raw.c_cc[VMIN] = 0; raw.c_cc[VTIME] = 0;
    if (tcsetattr(STDIN_FILENO, TCSANOW, &raw)) return 2;
    printf("\033[?1049h\033[?25l"); fflush(stdout);
    signal(SIGINT, on_signal); signal(SIGTERM, on_signal); signal(SIGWINCH, on_resize);
    interrupted = 0;
    resized = 0;

    ma_backend backend = ma_backend_coreaudio;
    ma_context context;
    ma_result result = ma_context_init(&backend, 1, NULL, &context);
    if (result != MA_SUCCESS) {
        tcsetattr(STDIN_FILENO, TCSANOW, &old_tty); printf("\033[?25h\033[?1049l");
        fprintf(stderr, "CoreAudio initialization failed: %s (%d)\n", ma_result_description(result), result); return 2;
    }
    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_f32; config.playback.channels = 2;
    config.sampleRate = 48000; config.periodSizeInFrames = 256;
    config.performanceProfile = ma_performance_profile_low_latency; config.dataCallback = audio_callback;
    ma_device device;
    result = ma_device_init(&context, &config, &device);
    if (result != MA_SUCCESS) {
        ma_context_uninit(&context); tcsetattr(STDIN_FILENO, TCSANOW, &old_tty); printf("\033[?25h\033[?1049l");
        fprintf(stderr, "CoreAudio device initialization failed: %s (%d)\n", ma_result_description(result), result); return 2;
    }
    negotiated_rate = device.sampleRate;
    if (device.sampleRate != 48000 && !pw_engine_init(&engine, (float)device.sampleRate)) {
        ma_device_uninit(&device); ma_context_uninit(&context); tcsetattr(STDIN_FILENO, TCSANOW, &old_tty); printf("\033[?25h\033[?1049l"); return 2;
    }
    if (device.sampleRate == 48000 && !pw_engine_init(&engine, 48000)) {
        ma_device_uninit(&device); ma_context_uninit(&context); tcsetattr(STDIN_FILENO, TCSANOW, &old_tty); printf("\033[?25h\033[?1049l"); return 2;
    }
    if (device.playback.format != ma_format_f32 || device.playback.channels != 2) {
        ma_device_uninit(&device); ma_context_uninit(&context); tcsetattr(STDIN_FILENO, TCSANOW, &old_tty); printf("\033[?25h\033[?1049l");
        fprintf(stderr, "Unsupported negotiated callback format.\n"); return 2;
    }
    PWSettings patch = { .waveform = 0, .oscillator_mode = 1, .pulse_width = .5f, .tuning_semitones = 0, .fine_cents = 0,
        .attack = .01f, .decay = .12f, .sustain = .7f, .release = .25f, .gain = PW_DEFAULT_GAIN };
    (void)pw_engine_apply_settings(&engine, &patch);
    result = ma_device_start(&device);
    if (result != MA_SUCCESS) {
        ma_device_uninit(&device); ma_context_uninit(&context); tcsetattr(STDIN_FILENO, TCSANOW, &old_tty); printf("\033[?25h\033[?1049l");
        fprintf(stderr, "CoreAudio device start failed: %s (%d)\n", ma_result_description(result), result); return 2;
    }
    session_start_ns = now_ns();
    Focus focus = FOCUS_NOTE; InputMode input_mode = INPUT_NORMAL; bool show_help = false, latch = false;
    int octave = 4, selected_param = 0; uint32_t gate_ms = LIVE_FIXED_GATE_MS;
    char input_status[128] = "";
    char overwrite_name[MAX_PRESET_NAME + 1] = "";
    uint64_t start_time = now_ns(), next_stress_note = start_time, next_stress_patch = start_time + 1000000000ull;
    uint32_t stress_step = 0, stress_patch_step = 0;
    init_preset_directory(); scan_presets();
    uint64_t next_draw = 0, last_note_key_ns = 0; int last_note_key = -1;

    while (!interrupted) {
        if (resized) { resized = 0; next_draw = 0; }
        struct winsize ws = { .ws_col = 80, .ws_row = 24 };
        (void)ioctl(STDOUT_FILENO, TIOCGWINSZ, &ws);
        if (ws.ws_col == 0) ws.ws_col = 80;
        bool snapshot_updated = false;
        while (pop_snapshot(scope_data)) { have_snapshot = true; snapshot_updated = true; }
        if (snapshot_updated) pw_fft(scope_data, (float)device.sampleRate, spectrum_data);
        const uint64_t now = now_ns();
        if (stress && now >= next_stress_note) {
            static const uint8_t motif[] = {60, 67, 64, 72, 69, 76, 67, 74, 62, 71, 65, 74, 60, 72, 67, 76};
            Command c = {.kind = CMD_NOTE, .note = motif[stress_step % (sizeof(motif) / sizeof(motif[0]))],
                .gate_frames = (uint64_t)device.sampleRate * 2, .latch = false};
            (void)enqueue(c);
            ++stress_step; next_stress_note = now + 50000000ull;
        }
        if (stress && now >= next_stress_patch) {
            PWSettings next = patch;
            next.oscillator_mode = (stress_patch_step & 1u) ? 0 : 1;
            next.waveform = (stress_patch_step / 2u) % 4u;
            next.pulse_width = .18f + (float)(stress_patch_step % 5u) * .13f;
            next.fine_cents = (stress_patch_step & 1u) ? 0 : 7;
            if (queue_patch(&patch, next)) ++stress_patch_step;
            next_stress_patch += 1000000000ull;
        }

        if (now >= next_draw) {
            char preset_prompt[128];
            snprintf(preset_prompt, sizeof(preset_prompt), "Preset name: %s (letters, digits, dash, underscore; Enter confirms)", name_buffer);
            draw_ui(patch, focus, show_help, octave, latch, gate_ms,
                (uint32_t)selected_param, ws.ws_col, ws.ws_row, (float)device.sampleRate,
                format_name(device.playback.internalFormat), device.playback.internalSampleRate, device.playback.internalPeriodSizeInFrames,
            input_mode == INPUT_PRESET_NAME ? preset_prompt :
                input_mode == INPUT_OVERWRITE ? "Preset exists. Overwrite? y/N" : input_status);
            next_draw = now + 33333333ull;
        }

        const int key = read_key(10);
        if (key < 0) { if (stress && (now - start_time) >= (uint64_t)stress_seconds * 1000000000ull) break; continue; }
        if (input_mode == INPUT_PRESET_NAME) {
            const int c = save_prompt_key(key);
            if (c == 0x1b) { input_mode = INPUT_NORMAL; name_length = 0; name_buffer[0] = 0; snprintf(preset_status, sizeof(preset_status), "Save canceled"); }
            else if (c == 8) { if (name_length) name_buffer[--name_length] = 0; }
            else if (c == '\n') {
                if (!safe_name(name_buffer)) snprintf(preset_status, sizeof(preset_status), "Use 1-40 letters, digits, dash or underscore");
                else {
                    char path[1200]; snprintf(path, sizeof(path), "%s/%s.json", preset_directory, name_buffer);
                    struct stat st;
                    if (stat(path, &st) == 0) { snprintf(overwrite_name, sizeof(overwrite_name), "%s", name_buffer); input_mode = INPUT_OVERWRITE; }
                    else { if (!save_preset(name_buffer, &patch)) snprintf(preset_status, sizeof(preset_status), "Could not save preset"); else input_mode = INPUT_NORMAL; }
                }
            } else if (c >= 0 && name_length < MAX_PRESET_NAME &&
                (('a' <= c && c <= 'z') || ('A' <= c && c <= 'Z') || ('0' <= c && c <= '9') || c == '-' || c == '_')) name_buffer[name_length++] = (char)c, name_buffer[name_length] = 0;
            continue;
        }
        if (input_mode == INPUT_OVERWRITE) {
            if (key == 'y' || key == 'Y') { if (!save_preset(overwrite_name, &patch)) snprintf(preset_status, sizeof(preset_status), "Could not overwrite preset"); input_mode = INPUT_NORMAL; }
            else if (key == 'n' || key == 'N' || key == 0x1b) { snprintf(preset_status, sizeof(preset_status), "Overwrite canceled"); input_mode = INPUT_NORMAL; }
            continue;
        }

        if (key == 17 || ((key == 'q' || key == 'Q') && focus != FOCUS_NOTE)) break;
        if (key == '\t') { focus = (Focus)((focus + 1) % 3); show_help = false; if (focus == FOCUS_PRESETS) scan_presets(); continue; }
        if (key == '?') { show_help = !show_help; continue; }
        if (key == 0x1b) { atomic_store_explicit(&panic_requested, true, memory_order_release); snprintf(input_status, sizeof(input_status), "Panic: releasing all notes"); continue; }

        if (focus == FOCUS_NOTE) {
            if (key == '+' || key == '=') { if (octave < 7) ++octave; }
            else if (key == '-' || key == '_') { if (octave > 0) --octave; }
            else if (key == 'l' || key == 'L') {
                latch = !latch;
                if (!latch) atomic_store_explicit(&panic_requested, true, memory_order_release);
            }
            else if (key == '[' && gate_ms > 50) gate_ms -= 50;
            else if (key == ']' && gate_ms < 2000) gate_ms += 50;
            else if (key >= 0 && key < 128) {
                const uint64_t key_time = now_ns();
                if (key == last_note_key && key_time - last_note_key_ns < 30000000ull) continue;
                last_note_key = key; last_note_key_ns = key_time;
                const uint32_t note = midi_for_key((char)key, octave);
                if (note != UINT32_MAX) {
                    Command c = {.kind = CMD_NOTE, .note = (int32_t)note,
                        .gate_frames = latch ? 0 : (uint64_t)device.sampleRate * gate_ms / 1000,
                        .latch = latch};
                    if (!enqueue(c)) snprintf(input_status, sizeof(input_status), "Command queue full: newest note dropped");
                    else snprintf(input_status, sizeof(input_status), "Played %s", note_name(note));
                }
            }
        } else if (focus == FOCUS_EDIT) {
            if (key == 0x101 && selected_param > 0) --selected_param;
            else if (key == 0x102 && selected_param < 9) ++selected_param;
            else if (key == 0x103 || key == 0x104) {
                PWSettings next = patch; change_parameter(&next, selected_param, key == 0x103 ? 1 : -1);
                if (!queue_patch(&patch, next)) snprintf(input_status, sizeof(input_status), "Invalid parameter or command queue full");
            }
        } else if (focus == FOCUS_PRESETS) {
            if ((key == 0x101 || key == 'k') && preset_selected > 0) --preset_selected;
            else if ((key == 0x102 || key == 'j') && preset_selected + 1 < preset_count) ++preset_selected;
            else if ((key == '\r' || key == '\n') && preset_count) (void)load_preset(&preset_entries[preset_selected], &patch);
            else if (key == 's' || key == 'S') { name_length = 0; name_buffer[0] = 0; input_mode = INPUT_PRESET_NAME; }
        }
        if (stress && (now_ns() - start_time) >= (uint64_t)stress_seconds * 1000000000ull) break;
    }

    atomic_store_explicit(&panic_requested, true, memory_order_release);
    const uint64_t release_wait = now_ns() + 300000000ull;
    while (now_ns() < release_wait) usleep(1000);
    (void)ma_device_stop(&device);
    ma_device_uninit(&device); ma_context_uninit(&context);
    printf("\033[?25h\033[?1049l");
    tcsetattr(STDIN_FILENO, TCSANOW, &old_tty);
    report_stats();
    return 0;
}

int main(int argc, char **argv) {
    mach_timebase_info(&timebase);
    atomic_store_explicit(&stats.minimum_frames, UINT64_MAX, memory_order_relaxed);
    if (argc > 1 && !strcmp(argv[1], "--help")) {
        puts("Usage: patchwork [--offline FILE.wav [SECONDS] | --bench [SECONDS] | --spectral | --stress [SECONDS]]");
        return 0;
    }
    if (argc > 1 && !strcmp(argv[1], "--offline")) return write_wav(argc > 2 ? argv[2] : "patchwork-tone.wav", argc > 3 ? (uint32_t)strtoul(argv[3], NULL, 10) : 5);
    if (argc > 1 && !strcmp(argv[1], "--bench")) return benchmark(argc > 2 ? (uint32_t)strtoul(argv[2], NULL, 10) : 10);
    if (argc > 1 && !strcmp(argv[1], "--spectral")) return spectral_report();
    if (argc > 1 && !strcmp(argv[1], "--validate-preset")) return argc > 2 ? validate_preset_file(argv[2]) : 2;
    const bool stress = argc > 1 && !strcmp(argv[1], "--stress");
    const uint32_t duration = stress && argc > 2 ? (uint32_t)strtoul(argv[2], NULL, 10) : 600;
    return run_lab(stress, duration);
}
