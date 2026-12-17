#ifndef PATCHWORK_H
#define PATCHWORK_H

#include <stdbool.h>
#include <stdint.h>

#define PW_MAX_VOICES 32

typedef struct {
    float attack, decay, sustain, release, level, release_start;
    uint32_t stage, gate;
} PWEnvelope;

typedef struct {
    double phase;
    float frequency, target_frequency;
    PWEnvelope envelope;
} PWVoice;

typedef struct {
    float sample_rate, gain, target_gain, pulse_width, target_pulse_width;
    uint32_t voice_count, waveform, previous_waveform, waveform_fade_remaining, waveform_fade_total;
    PWVoice voices[PW_MAX_VOICES];
} PWEngine;

bool pw_engine_init(PWEngine *engine, float sample_rate);
bool pw_engine_set_waveform(PWEngine *engine, uint32_t value);
bool pw_engine_set_frequency(PWEngine *engine, float value);
bool pw_engine_set_pulse_width(PWEngine *engine, float value);
bool pw_engine_set_envelope(PWEngine *engine, float attack, float decay, float sustain, float release);
bool pw_engine_set_voice_count(PWEngine *engine, uint32_t value);
bool pw_engine_set_gain(PWEngine *engine, float value);
void pw_engine_gate_on(PWEngine *engine);
void pw_engine_gate_off(PWEngine *engine);
void pw_engine_render(PWEngine *engine, float *output, uint32_t frames);

#endif
