#ifndef PATCHWORK_H
#define PATCHWORK_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define PW_MAX_VOICES 32
#define PW_FFT_SIZE 2048
#define PW_SPECTRUM_BINS (PW_FFT_SIZE / 2 + 1)
#define PW_PRESET_JSON_CAPACITY 2048

typedef struct {
    uint32_t waveform;
    uint32_t oscillator_mode;
    float pulse_width;
    int32_t tuning_semitones;
    float fine_cents;
    float attack, decay, sustain, release, gain;
} PWSettings;

typedef struct {
    float attack, decay, sustain, release, level, release_start;
    uint32_t stage, gate;
} PWEnvelope;

typedef struct {
    double phase;
    float frequency, target_frequency;
    int32_t midi_note;
    uint32_t held;
    uint64_t age, gate_off_sample;
    float last_sample, transition_from;
    uint32_t transition_remaining;
    PWEnvelope envelope;
} PWVoice;

typedef struct {
    float sample_rate;
    uint64_t sample_clock, age_counter;
    PWSettings settings;
    float target_gain, smoothed_gain, smoothed_pulse_width;
    uint32_t previous_waveform, waveform_fade_remaining, waveform_fade_total;
    float peak;
    PWVoice voices[PW_MAX_VOICES];
} PWEngine;

bool pw_engine_init(PWEngine *engine, float sample_rate);
bool pw_engine_apply_settings(PWEngine *engine, const PWSettings *settings);
bool pw_engine_note_on(PWEngine *engine, int32_t midi_note, uint64_t gate_frames, bool latch);
void pw_engine_all_notes_off(PWEngine *engine);
uint32_t pw_engine_active_count(const PWEngine *engine);
float pw_engine_peak(const PWEngine *engine);
void pw_engine_render(PWEngine *engine, float *output, uint32_t frames);
bool pw_settings_valid(const PWSettings *settings);
bool pw_preset_parse(const uint8_t *text, size_t length, PWSettings *output);
bool pw_preset_encode(const uint8_t *name, size_t name_length, const PWSettings *settings,
    uint8_t *output, size_t capacity, size_t *written);
void pw_fft(const float *samples, float sample_rate, float *magnitudes);
double pw_measure_nonharmonic_energy(uint32_t waveform, uint32_t mode, uint32_t fundamental_bin, float pulse_width);

#endif
