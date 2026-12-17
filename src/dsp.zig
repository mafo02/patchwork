const std = @import("std");

pub const max_voices: usize = 32;
pub const Waveform = enum(u32) { sine = 0, triangle = 1, saw = 2, pulse = 3 };
pub const EnvelopeStage = enum(u32) { idle = 0, attack = 1, decay = 2, sustain = 3, release = 4 };

pub const Envelope = extern struct {
    attack: f32 = 0.01,
    decay: f32 = 0.15,
    sustain: f32 = 0.7,
    release: f32 = 0.25,
    level: f32 = 0,
    release_start: f32 = 0,
    stage: EnvelopeStage = .idle,
    gate: u32 = 0,
};

pub const Voice = extern struct {
    phase: f64 = 0,
    frequency: f32 = 440,
    target_frequency: f32 = 440,
    envelope: Envelope = .{},
};

pub const Engine = extern struct {
    sample_rate: f32 = 48000,
    gain: f32 = 0.045,
    target_gain: f32 = 0.045,
    pulse_width: f32 = 0.5,
    target_pulse_width: f32 = 0.5,
    voice_count: u32 = 1,
    waveform: Waveform = .sine,
    previous_waveform: Waveform = .sine,
    waveform_fade_remaining: u32 = 0,
    waveform_fade_total: u32 = 0,
    voices: [max_voices]Voice = undefined,
};

const tau: f64 = 6.2831853071795864769;

fn validDuration(x: f32) bool {
    return std.math.isFinite(x) and x >= 0 and x <= 30;
}

fn validEnvelope(a: f32, d: f32, s: f32, r: f32) bool {
    return validDuration(a) and validDuration(d) and validDuration(r) and
        std.math.isFinite(s) and s >= 0 and s <= 1;
}

fn envelopeNext(e: *Envelope, sample_rate: f32) f32 {
    const dt = 1.0 / sample_rate;
    switch (e.stage) {
        .idle => e.level = 0,
        .attack => {
            if (e.attack == 0) {
                e.level = 1;
                e.stage = if (e.decay == 0) .sustain else .decay;
                if (e.decay == 0) e.level = e.sustain;
            } else {
                e.level += dt / e.attack;
                if (e.level >= 1) {
                    e.level = 1;
                    e.stage = if (e.decay == 0) .sustain else .decay;
                    if (e.decay == 0) e.level = e.sustain;
                }
            }
        },
        .decay => {
            if (e.decay == 0) {
                e.level = e.sustain;
                e.stage = .sustain;
            } else {
                e.level -= dt * (1 - e.sustain) / e.decay;
                if (e.level <= e.sustain) {
                    e.level = e.sustain;
                    e.stage = .sustain;
                }
            }
        },
        .sustain => e.level = e.sustain,
        .release => {
            if (e.release == 0) {
                e.level = 0;
                e.stage = .idle;
            } else {
                e.level -= dt * e.release_start / e.release;
                if (e.level <= 0) {
                    e.level = 0;
                    e.stage = .idle;
                }
            }
        },
    }
    return e.level;
}

fn oscillator(wave: Waveform, phase: f64, pulse_width: f32) f32 {
    const p: f32 = @floatCast(phase);
    return switch (wave) {
        .sine => @floatCast(@sin(phase * tau)),
        .triangle => 1 - 4 * @abs(p - 0.5),
        .saw => 2 * p - 1,
        .pulse => if (p < pulse_width) 1 else -1,
    };
}

pub fn init(e: *Engine, sample_rate: f32) bool {
    if (!std.math.isFinite(sample_rate) or sample_rate < 8000 or sample_rate > 192000) return false;
    e.* = .{ .sample_rate = sample_rate };
    for (&e.voices) |*voice| voice.* = .{};
    return true;
}

pub fn configureEnvelope(e: *Engine, a: f32, d: f32, s: f32, r: f32) bool {
    if (!validEnvelope(a, d, s, r)) return false;
    for (&e.voices) |*voice| {
        voice.envelope.attack = a;
        voice.envelope.decay = d;
        voice.envelope.sustain = s;
        voice.envelope.release = r;
    }
    return true;
}

pub fn setWaveform(e: *Engine, value: u32) bool {
    if (value > @backingInt(Waveform.pulse)) return false;
    const next: Waveform = @fromBackingInt(@intCast(value));
    if (next != e.waveform) {
        e.previous_waveform = e.waveform;
        e.waveform = next;
        e.waveform_fade_total = @max(1, @as(u32, @intFromFloat(e.sample_rate * 0.005)));
        e.waveform_fade_remaining = e.waveform_fade_total;
    }
    return true;
}

pub fn setPulseWidth(e: *Engine, value: f32) bool {
    if (!std.math.isFinite(value) or value < 0.05 or value > 0.95) return false;
    e.target_pulse_width = value;
    return true;
}

pub fn setFrequency(e: *Engine, value: f32) bool {
    if (!std.math.isFinite(value) or value < 20 or value >= e.sample_rate * 0.5) return false;
    for (&e.voices, 0..) |*voice, i| {
        voice.target_frequency = value * (1 + @as(f32, @floatFromInt(i)) * 0.0125);
        if (voice.target_frequency >= e.sample_rate * 0.5) voice.target_frequency = e.sample_rate * 0.49;
    }
    return true;
}

pub fn setVoiceCount(e: *Engine, value: u32) bool {
    if (value == 0 or value > max_voices) return false;
    e.voice_count = value;
    return true;
}

pub fn setGain(e: *Engine, value: f32) bool {
    if (!std.math.isFinite(value) or value < 0 or value > 0.15) return false;
    e.target_gain = value;
    return true;
}

pub fn gateOn(e: *Engine) void {
    for (&e.voices) |*voice| {
        voice.envelope.gate = 1;
        voice.envelope.level = 0;
        voice.envelope.stage = if (voice.envelope.attack == 0)
            (if (voice.envelope.decay == 0) .sustain else .decay)
        else
            .attack;
        if (voice.envelope.attack == 0) voice.envelope.level = 1;
        if (voice.envelope.attack == 0 and voice.envelope.decay == 0) voice.envelope.level = voice.envelope.sustain;
    }
}

pub fn gateOff(e: *Engine) void {
    for (&e.voices) |*voice| {
        const env = &voice.envelope;
        env.gate = 0;
        if (env.stage != .idle) {
            env.release_start = env.level;
            env.stage = if (env.release == 0) .idle else .release;
            if (env.release == 0) env.level = 0;
        }
    }
}

pub fn render(e: *Engine, output: [*]f32, frames: u32) void {
    if (e.voice_count == 0 or e.voice_count > max_voices or e.sample_rate <= 0) return;
    for (0..frames) |frame| {
        e.gain += (e.target_gain - e.gain) * 0.0025;
        e.pulse_width += (e.target_pulse_width - e.pulse_width) * 0.0025;
        var sum: f32 = 0;
        for (e.voices[0..e.voice_count]) |*voice| {
            voice.frequency += (voice.target_frequency - voice.frequency) * 0.001;
            const env = envelopeNext(&voice.envelope, e.sample_rate);
            var wave_sample = oscillator(e.waveform, voice.phase, e.pulse_width);
            if (e.waveform_fade_remaining > 0) {
                const old_sample = oscillator(e.previous_waveform, voice.phase, e.pulse_width);
                const mix = 1 - @as(f32, @floatFromInt(e.waveform_fade_remaining)) /
                    @as(f32, @floatFromInt(e.waveform_fade_total));
                wave_sample = old_sample * (1 - mix) + wave_sample * mix;
            }
            sum += wave_sample * env;
            voice.phase += @as(f64, voice.frequency) / e.sample_rate;
            if (voice.phase >= 1) voice.phase -= @floor(voice.phase);
        }
        if (e.waveform_fade_remaining > 0) e.waveform_fade_remaining -= 1;
        const sample = sum / @as(f32, @floatFromInt(e.voice_count)) * e.gain;
        output[frame * 2] = sample;
        output[frame * 2 + 1] = sample;
    }
}

export fn pw_engine_init(e: *Engine, sample_rate: f32) bool {
    return init(e, sample_rate);
}
export fn pw_engine_set_waveform(e: *Engine, value: u32) bool {
    return setWaveform(e, value);
}
export fn pw_engine_set_frequency(e: *Engine, value: f32) bool {
    return setFrequency(e, value);
}
export fn pw_engine_set_pulse_width(e: *Engine, value: f32) bool {
    return setPulseWidth(e, value);
}
export fn pw_engine_set_envelope(e: *Engine, a: f32, d: f32, s: f32, r: f32) bool {
    return configureEnvelope(e, a, d, s, r);
}
export fn pw_engine_set_voice_count(e: *Engine, value: u32) bool {
    return setVoiceCount(e, value);
}
export fn pw_engine_set_gain(e: *Engine, value: f32) bool {
    return setGain(e, value);
}
export fn pw_engine_gate_on(e: *Engine) void {
    gateOn(e);
}
export fn pw_engine_gate_off(e: *Engine) void {
    gateOff(e);
}
export fn pw_engine_render(e: *Engine, output: [*]f32, frames: u32) void {
    render(e, output, frames);
}

test "phase wraps and sine frequency follows sample rate" {
    var e: Engine = .{};
    try std.testing.expect(init(&e, 48000));
    try std.testing.expect(setWaveform(&e, 0));
    try std.testing.expect(setFrequency(&e, 440));
    try std.testing.expect(configureEnvelope(&e, 0, 0, 1, 0.01));
    gateOn(&e);
    var output: [960 * 2]f32 = undefined;
    render(&e, &output, 960);
    try std.testing.expect(e.voices[0].phase >= 0 and e.voices[0].phase < 1);
    try std.testing.expectApproxEqAbs(0.8, @as(f32, @floatCast(e.voices[0].phase)), 0.001);
    try std.testing.expect(output[0] == output[1]);
}

test "waveforms stay bounded and pulse width is validated" {
    for (0..4) |w| {
        var e: Engine = .{};
        _ = init(&e, 48000);
        try std.testing.expect(setWaveform(&e, @intCast(w)));
        try std.testing.expect(!setPulseWidth(&e, 0));
        try std.testing.expect(setPulseWidth(&e, 0.25));
        try std.testing.expect(configureEnvelope(&e, 0, 0, 1, 0));
        gateOn(&e);
        var out: [512 * 2]f32 = undefined;
        render(&e, &out, 512);
        for (out) |sample| try std.testing.expect(std.math.isFinite(sample) and @abs(sample) <= 0.151);
    }
}

test "envelope stages, zero durations, retrigger, and continuous release" {
    var e: Engine = .{};
    _ = init(&e, 10000);
    try std.testing.expect(configureEnvelope(&e, 0.01, 0.02, 0.5, 0.04));
    gateOn(&e);
    var out: [250 * 2]f32 = undefined;
    render(&e, &out, 80);
    try std.testing.expect(e.voices[0].envelope.stage == .attack);
    render(&e, &out, 40);
    try std.testing.expect(e.voices[0].envelope.stage == .decay);
    render(&e, &out, 250);
    try std.testing.expect(e.voices[0].envelope.stage == .sustain);
    gateOff(&e);
    const before = e.voices[0].envelope.level;
    try std.testing.expectEqual(before, e.voices[0].envelope.level);
    render(&e, &out, 1);
    try std.testing.expect(e.voices[0].envelope.level < before);
    try std.testing.expect(e.voices[0].envelope.level > 0);
    gateOn(&e);
    try std.testing.expect(e.voices[0].envelope.level == 0);
    try std.testing.expect(e.voices[0].envelope.stage == .attack);
    try std.testing.expect(!configureEnvelope(&e, -1, 0, 1, 0));
    try std.testing.expect(configureEnvelope(&e, 0, 0, 0.4, 0));
    gateOn(&e);
    try std.testing.expect(e.voices[0].envelope.level == 0.4);
    gateOff(&e);
    try std.testing.expect(e.voices[0].envelope.level == 0);
    try std.testing.expect(e.voices[0].envelope.stage == .idle);
}

test "block partitioning preserves state and finite stereo samples" {
    var a: Engine = .{};
    var b: Engine = .{};
    _ = init(&a, 48000);
    _ = init(&b, 48000);
    _ = configureEnvelope(&a, 0.003, 0.05, 0.3, 0.08);
    _ = configureEnvelope(&b, 0.003, 0.05, 0.3, 0.08);
    _ = setVoiceCount(&a, 32);
    _ = setVoiceCount(&b, 32);
    _ = setFrequency(&a, 220);
    _ = setFrequency(&b, 220);
    gateOn(&a);
    gateOn(&b);
    var whole: [1024 * 2]f32 = undefined;
    var pieces: [1024 * 2]f32 = undefined;
    render(&a, &whole, 512);
    gateOff(&a);
    try std.testing.expect(setWaveform(&a, 2));
    try std.testing.expect(setPulseWidth(&a, 0.3));
    render(&a, whole[1024..].ptr, 512);
    render(&b, &pieces, 256);
    render(&b, pieces[512..].ptr, 256);
    gateOff(&b);
    try std.testing.expect(setWaveform(&b, 2));
    try std.testing.expect(setPulseWidth(&b, 0.3));
    render(&b, pieces[1024..].ptr, 256);
    render(&b, pieces[1536..].ptr, 256);
    for (whole, pieces) |x, y| try std.testing.expectEqual(x, y);
    for (whole) |sample| try std.testing.expect(std.math.isFinite(sample) and @abs(sample) <= 0.151);
}
