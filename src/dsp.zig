const std = @import("std");

pub const voice_count: usize = 32;
pub const fft_size: usize = 2048;
pub const max_preset_name: usize = 40;
const gate_forever: u64 = 0;
const retrigger_fade_frames: u32 = 64;
const tau: f64 = 6.2831853071795864769;

pub const Waveform = enum(u32) { sine = 0, triangle = 1, saw = 2, pulse = 3 };
pub const OscillatorMode = enum(u32) { naive = 0, polyblep = 1 };
pub const EnvelopeStage = enum(u32) { idle = 0, attack = 1, decay = 2, sustain = 3, release = 4 };

pub const Settings = extern struct {
    waveform: u32 = 0,
    oscillator_mode: u32 = 0,
    pulse_width: f32 = 0.5,
    tuning_semitones: i32 = 0,
    fine_cents: f32 = 0,
    attack: f32 = 0.01,
    decay: f32 = 0.12,
    sustain: f32 = 0.7,
    release: f32 = 0.25,
    gain: f32 = 0.16,
};

pub const Envelope = extern struct {
    attack: f32 = 0.01,
    decay: f32 = 0.12,
    sustain: f32 = 0.7,
    release: f32 = 0.25,
    level: f32 = 0,
    release_start: f32 = 0,
    stage: EnvelopeStage = .idle,
    gate: u32 = 0,
};

pub const Voice = extern struct {
    phase: f64 = 0,
    frequency: f32 = 0,
    target_frequency: f32 = 0,
    midi_note: i32 = -1,
    held: u32 = 0,
    age: u64 = 0,
    gate_off_sample: u64 = gate_forever,
    last_sample: f32 = 0,
    transition_from: f32 = 0,
    transition_remaining: u32 = 0,
    envelope: Envelope = .{},
};

pub const Engine = extern struct {
    sample_rate: f32 = 48000,
    sample_clock: u64 = 0,
    age_counter: u64 = 0,
    settings: Settings = .{},
    target_gain: f32 = 0.16,
    smoothed_gain: f32 = 0.16,
    smoothed_pulse_width: f32 = 0.5,
    previous_waveform: u32 = 0,
    waveform_fade_remaining: u32 = 0,
    waveform_fade_total: u32 = 0,
    peak: f32 = 0,
    voices: [voice_count]Voice = undefined,
};

const PresetDocument = struct {
    schema_version: u32,
    name: []const u8,
    waveform: []const u8,
    oscillator_mode: []const u8,
    pulse_width: f32,
    tuning_semitones: i32,
    fine_cents: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    gain: f32,
};

const Complex = struct { re: f64, im: f64 };

fn validDuration(x: f32) bool {
    return std.math.isFinite(x) and x >= 0 and x <= 30;
}

pub fn validSettings(p: Settings) bool {
    return p.waveform <= 3 and p.oscillator_mode <= 1 and
        std.math.isFinite(p.pulse_width) and p.pulse_width >= 0.05 and p.pulse_width <= 0.95 and
        p.tuning_semitones >= -24 and p.tuning_semitones <= 24 and
        std.math.isFinite(p.fine_cents) and p.fine_cents >= -100 and p.fine_cents <= 100 and
        validDuration(p.attack) and validDuration(p.decay) and validDuration(p.release) and
        std.math.isFinite(p.sustain) and p.sustain >= 0 and p.sustain <= 1 and
        std.math.isFinite(p.gain) and p.gain >= 0 and p.gain <= 0.16;
}

pub fn noteFrequency(note: i32, p: Settings) f32 {
    const semitones = @as(f64, @floatFromInt(note + p.tuning_semitones - 69)) + @as(f64, p.fine_cents) / 100.0;
    return @floatCast(440.0 * @exp2(semitones / 12.0));
}

fn envInit(env: *Envelope, p: Settings) void {
    env.* = .{ .attack = p.attack, .decay = p.decay, .sustain = p.sustain, .release = p.release };
}

fn envGateOn(env: *Envelope, p: Settings) void {
    envInit(env, p);
    env.gate = 1;
    env.stage = .attack;
    env.level = 0;
    if (env.attack == 0) {
        env.level = 1;
        if (env.decay == 0) {
            env.level = env.sustain;
            env.stage = .sustain;
        } else env.stage = .decay;
    }
}

fn envGateOff(env: *Envelope) void {
    env.gate = 0;
    if (env.stage == .idle) return;
    env.release_start = env.level;
    env.stage = if (env.release == 0) .idle else .release;
    if (env.release == 0) env.level = 0;
}

fn envelopeNext(env: *Envelope, sample_rate: f32) f32 {
    const dt = 1.0 / sample_rate;
    switch (env.stage) {
        .idle => env.level = 0,
        .attack => {
            if (env.attack == 0) {
                env.level = 1;
                env.stage = if (env.decay == 0) .sustain else .decay;
                if (env.decay == 0) env.level = env.sustain;
            } else {
                env.level += dt / env.attack;
                if (env.level >= 1) {
                    env.level = 1;
                    env.stage = if (env.decay == 0) .sustain else .decay;
                    if (env.decay == 0) env.level = env.sustain;
                }
            }
        },
        .decay => {
            if (env.decay == 0) {
                env.level = env.sustain;
                env.stage = .sustain;
            } else {
                env.level -= dt * (1 - env.sustain) / env.decay;
                if (env.level <= env.sustain) {
                    env.level = env.sustain;
                    env.stage = .sustain;
                }
            }
        },
        .sustain => env.level = env.sustain,
        .release => {
            if (env.release == 0) {
                env.level = 0;
                env.stage = .idle;
            } else {
                env.level -= dt * env.release_start / env.release;
                if (env.level <= 0) {
                    env.level = 0;
                    env.stage = .idle;
                }
            }
        },
    }
    return env.level;
}

fn polyBlep(phase: f64, dt: f64) f64 {
    if (phase < dt) {
        const x = phase / dt;
        return x + x - x * x - 1;
    }
    if (phase > 1 - dt) {
        const x = (phase - 1) / dt;
        return x * x + x + x + 1;
    }
    return 0;
}

pub fn oscillatorSample(wave: Waveform, mode: OscillatorMode, phase: f64, frequency: f64, sample_rate: f64, pulse_width: f64) f64 {
    const p = @mod(phase, 1.0);
    const dt = @min(0.49, frequency / sample_rate);
    const raw = switch (wave) {
        .sine => @sin(tau * p),
        .triangle => 1 - 4 * @abs(p - 0.5),
        .saw => 2 * p - 1 - (if (mode == .polyblep) polyBlep(p, dt) else 0),
        .pulse => blk: {
            var x: f64 = if (p < pulse_width) 1 else -1;
            if (mode == .polyblep) {
                const trailing = @mod(p - pulse_width + 1, 1.0);
                x += polyBlep(p, dt) - polyBlep(trailing, dt);
            }
            break :blk x;
        },
    };
    return std.math.clamp(raw, -1, 1);
}

fn updateTargetFrequency(e: *Engine, v: *Voice) void {
    if (v.midi_note < 0) return;
    const hz = noteFrequency(v.midi_note, e.settings);
    v.target_frequency = @min(hz, e.sample_rate * 0.49);
}

pub fn init(e: *Engine, sample_rate: f32) bool {
    if (!std.math.isFinite(sample_rate) or sample_rate < 8000 or sample_rate > 192000) return false;
    e.* = .{ .sample_rate = sample_rate };
    for (&e.voices) |*v| v.* = .{};
    return true;
}

pub fn applySettings(e: *Engine, p: Settings) bool {
    if (!validSettings(p)) return false;
    if (p.waveform != e.settings.waveform) {
        e.previous_waveform = e.settings.waveform;
        e.waveform_fade_total = @max(1, @as(u32, @intFromFloat(e.sample_rate * 0.005)));
        e.waveform_fade_remaining = e.waveform_fade_total;
    }
    e.settings = p;
    e.target_gain = p.gain;
    for (&e.voices) |*v| {
        v.envelope.attack = p.attack;
        v.envelope.decay = p.decay;
        v.envelope.sustain = p.sustain;
        v.envelope.release = p.release;
        updateTargetFrequency(e, v);
    }
    return true;
}

fn startVoice(e: *Engine, v: *Voice, note: i32, gate_frames: u64, latch: bool) void {
    v.transition_from = v.last_sample;
    v.transition_remaining = retrigger_fade_frames;
    v.midi_note = note;
    v.held = @intFromBool(latch);
    e.age_counter +%= 1;
    v.age = e.age_counter;
    v.gate_off_sample = if (latch or gate_frames == 0) gate_forever else e.sample_clock + gate_frames;
    updateTargetFrequency(e, v);
    v.frequency = if (v.frequency <= 0) v.target_frequency else v.frequency;
    envGateOn(&v.envelope, e.settings);
}

fn findNote(e: *Engine, note: i32) ?*Voice {
    for (&e.voices) |*v| if (v.midi_note == note and v.envelope.stage != .idle) {
        return v;
    };
    return null;
}

fn allocateVoice(e: *Engine) *Voice {
    for (&e.voices) |*v| if (v.envelope.stage == .idle) {
        return v;
    };
    for (&e.voices) |*v| if (v.envelope.stage == .release) {
        return v;
    };
    var oldest: *Voice = &e.voices[0];
    for (e.voices[1..]) |*v| if (v.age < oldest.age) {
        oldest = v;
    };
    return oldest;
}

pub fn noteOn(e: *Engine, note: i32, gate_frames: u64, latch: bool) bool {
    if (note < 0 or note > 127 or (!latch and gate_frames == 0)) return false;
    if (findNote(e, note)) |existing| {
        if (latch and existing.held != 0) {
            envGateOff(&existing.envelope);
            existing.held = 0;
            existing.gate_off_sample = gate_forever;
        } else {
            startVoice(e, existing, note, gate_frames, latch);
        }
        return true;
    }
    startVoice(e, allocateVoice(e), note, gate_frames, latch);
    return true;
}

pub fn allNotesOff(e: *Engine) void {
    for (&e.voices) |*v| {
        if (v.envelope.stage != .idle) {
            envGateOff(&v.envelope);
            v.held = 0;
            v.gate_off_sample = gate_forever;
        }
    }
}

pub fn activeCount(e: *const Engine) u32 {
    var n: u32 = 0;
    for (&e.voices) |*v| if (v.envelope.stage != .idle) {
        n += 1;
    };
    return n;
}

fn waveFromU32(v: u32) Waveform {
    return @fromBackingInt(@intCast(v));
}

fn modeFromU32(v: u32) OscillatorMode {
    return @fromBackingInt(@intCast(v));
}

pub fn render(e: *Engine, output: [*]f32, frames: u32) void {
    if (e.sample_rate <= 0) return;
    const voice_scale = 1.0 / @sqrt(@as(f32, @floatFromInt(voice_count)));
    var peak: f32 = 0;
    for (0..frames) |frame| {
        e.smoothed_gain += (e.target_gain - e.smoothed_gain) * 0.0025;
        e.smoothed_pulse_width += (e.settings.pulse_width - e.smoothed_pulse_width) * 0.0025;
        var sum: f32 = 0;
        for (&e.voices) |*v| {
            if (v.midi_note < 0) continue;
            if (v.gate_off_sample != gate_forever and e.sample_clock >= v.gate_off_sample) {
                envGateOff(&v.envelope);
                v.held = 0;
                v.gate_off_sample = gate_forever;
            }
            v.frequency += (v.target_frequency - v.frequency) * 0.001;
            const env = envelopeNext(&v.envelope, e.sample_rate);
            const new_wave = oscillatorSample(waveFromU32(e.settings.waveform), modeFromU32(e.settings.oscillator_mode), v.phase, v.frequency, e.sample_rate, e.smoothed_pulse_width);
            var wave = new_wave;
            if (e.waveform_fade_remaining > 0) {
                const old = oscillatorSample(waveFromU32(e.previous_waveform), modeFromU32(e.settings.oscillator_mode), v.phase, v.frequency, e.sample_rate, e.smoothed_pulse_width);
                const mix = 1 - @as(f64, @floatFromInt(e.waveform_fade_remaining)) / @as(f64, @floatFromInt(e.waveform_fade_total));
                wave = old * (1 - mix) + new_wave * mix;
            }
            var sample: f32 = @floatCast(wave * env * voice_scale);
            if (v.transition_remaining > 0) {
                const mix = 1 - @as(f32, @floatFromInt(v.transition_remaining)) / @as(f32, @floatFromInt(retrigger_fade_frames));
                sample = v.transition_from * (1 - mix) + sample * mix;
                v.transition_remaining -= 1;
            }
            v.last_sample = sample;
            sum += sample;
            v.phase += @as(f64, v.frequency) / e.sample_rate;
            if (v.phase >= 1) v.phase -= @floor(v.phase);
            if (v.envelope.stage == .idle) {
                v.midi_note = -1;
                v.held = 0;
                v.gate_off_sample = gate_forever;
                v.last_sample = 0;
            }
        }
        if (e.waveform_fade_remaining > 0) e.waveform_fade_remaining -= 1;
        const mixed = std.math.clamp(sum * e.smoothed_gain, -0.95, 0.95);
        output[frame * 2] = mixed;
        output[frame * 2 + 1] = mixed;
        peak = @max(peak, @abs(mixed));
        e.sample_clock +%= 1;
    }
    e.peak = peak;
}

fn fft(data: *[fft_size]Complex) void {
    for (0..fft_size) |i| {
        var source = i;
        var reversed: usize = 0;
        for (0..11) |_| {
            reversed = (reversed << 1) | (source & 1);
            source >>= 1;
        }
        if (i < reversed) std.mem.swap(Complex, &data[i], &data[reversed]);
    }
    var len: usize = 2;
    while (len <= fft_size) : (len *= 2) {
        var base: usize = 0;
        while (base < fft_size) : (base += len) {
            for (0..len / 2) |k| {
                const angle = -tau * @as(f64, @floatFromInt(k)) / @as(f64, @floatFromInt(len));
                const twiddle = Complex{ .re = @cos(angle), .im = @sin(angle) };
                const even = data[base + k];
                const odd_raw = data[base + k + len / 2];
                const odd = Complex{ .re = odd_raw.re * twiddle.re - odd_raw.im * twiddle.im, .im = odd_raw.re * twiddle.im + odd_raw.im * twiddle.re };
                data[base + k] = .{ .re = even.re + odd.re, .im = even.im + odd.im };
                data[base + k + len / 2] = .{ .re = even.re - odd.re, .im = even.im - odd.im };
            }
        }
    }
}

pub fn spectrum(samples: *const [fft_size]f32, sample_rate: f32, magnitudes: *[fft_size / 2 + 1]f32) void {
    var data: [fft_size]Complex = undefined;
    var window_sum: f64 = 0;
    for (0..fft_size) |i| {
        const n: f64 = @floatFromInt(i);
        const window = 0.5 - 0.5 * @cos(tau * n / @as(f64, @floatFromInt(fft_size)));
        window_sum += window;
        data[i] = .{ .re = @as(f64, samples[i]) * window, .im = 0 };
    }
    fft(&data);
    for (0..fft_size / 2 + 1) |bin| {
        const scale: f64 = if (bin == 0 or bin == fft_size / 2) 1 else 2;
        const mag = @sqrt(data[bin].re * data[bin].re + data[bin].im * data[bin].im) * scale / window_sum;
        magnitudes[bin] = @floatCast(if (std.math.isFinite(mag)) mag else 0);
    }
    _ = sample_rate;
}

pub fn nonharmonicEnergy(samples: *const [fft_size]f32, fundamental_bin: usize) f64 {
    var mags: [fft_size / 2 + 1]f32 = undefined;
    spectrum(samples, 48000, &mags);
    const harmonics = (fft_size / 2) / fundamental_bin;
    var energy: f64 = 0;
    for (1..fft_size / 2) |bin| {
        var harmonic_bin = false;
        for (1..harmonics + 1) |h| {
            const target = h * fundamental_bin;
            const distance = if (bin > target) bin - target else target - bin;
            if (distance <= 2) {
                harmonic_bin = true;
                break;
            }
        }
        if (!harmonic_bin) energy += @as(f64, mags[bin]) * mags[bin];
    }
    return energy;
}

pub fn measureNonharmonicEnergy(wave: Waveform, mode: OscillatorMode, fundamental_bin: usize, pulse_width: f64) f64 {
    if (fundamental_bin == 0 or fundamental_bin >= fft_size / 2) return 0;
    const frequency = @as(f64, @floatFromInt(fundamental_bin)) * 48000 / fft_size;
    var samples: [fft_size]f32 = undefined;
    var phase: f64 = 0;
    for (0..fft_size) |i| {
        samples[i] = @floatCast(oscillatorSample(wave, mode, phase, frequency, 48000, pulse_width));
        phase += frequency / 48000;
        if (phase >= 1) phase -= 1;
    }
    return nonharmonicEnergy(&samples, fundamental_bin);
}

fn presetWaveformName(value: u32) ?[]const u8 {
    return switch (value) {
        0 => "sine",
        1 => "triangle",
        2 => "saw",
        3 => "pulse",
        else => null,
    };
}

fn presetModeName(value: u32) ?[]const u8 {
    return switch (value) {
        0 => "naive",
        1 => "polyblep",
        else => null,
    };
}

fn mapName(value: []const u8, comptime T: type) ?u32 {
    if (T == Waveform) {
        if (std.mem.eql(u8, value, "sine")) return 0;
        if (std.mem.eql(u8, value, "triangle")) return 1;
        if (std.mem.eql(u8, value, "saw")) return 2;
        if (std.mem.eql(u8, value, "pulse")) return 3;
    } else {
        if (std.mem.eql(u8, value, "naive")) return 0;
        if (std.mem.eql(u8, value, "polyblep")) return 1;
    }
    return null;
}

fn validPresetName(name: []const u8) bool {
    if (name.len == 0 or name.len > max_preset_name) return false;
    for (name) |c| if (!std.ascii.isAlphanumeric(c) and c != '-' and c != '_') return false;
    return true;
}

pub fn parsePreset(json_text: []const u8) ?Settings {
    const parsed = std.json.parseFromSlice(PresetDocument, std.heap.page_allocator, json_text, .{}) catch return null;
    defer parsed.deinit();
    const doc = parsed.value;
    if (doc.schema_version != 1 or !validPresetName(doc.name)) return null;
    const wf = mapName(doc.waveform, Waveform) orelse return null;
    const mode = mapName(doc.oscillator_mode, OscillatorMode) orelse return null;
    const settings = Settings{
        .waveform = wf,
        .oscillator_mode = mode,
        .pulse_width = doc.pulse_width,
        .tuning_semitones = doc.tuning_semitones,
        .fine_cents = doc.fine_cents,
        .attack = doc.attack,
        .decay = doc.decay,
        .sustain = doc.sustain,
        .release = doc.release,
        .gain = doc.gain,
    };
    if (!validSettings(settings)) return null;
    return settings;
}

pub fn encodePreset(name: []const u8, settings: Settings, allocator: std.mem.Allocator) ?[]u8 {
    if (!validPresetName(name) or !validSettings(settings)) return null;
    const doc = PresetDocument{
        .schema_version = 1,
        .name = name,
        .waveform = presetWaveformName(settings.waveform) orelse return null,
        .oscillator_mode = presetModeName(settings.oscillator_mode) orelse return null,
        .pulse_width = settings.pulse_width,
        .tuning_semitones = settings.tuning_semitones,
        .fine_cents = settings.fine_cents,
        .attack = settings.attack,
        .decay = settings.decay,
        .sustain = settings.sustain,
        .release = settings.release,
        .gain = settings.gain,
    };
    return std.json.Stringify.valueAlloc(allocator, doc, .{ .whitespace = .indent_2 }) catch null;
}

export fn pw_engine_init(e: *Engine, sample_rate: f32) bool {
    return init(e, sample_rate);
}
export fn pw_engine_apply_settings(e: *Engine, p: *const Settings) bool {
    return applySettings(e, p.*);
}
export fn pw_engine_note_on(e: *Engine, note: i32, gate_frames: u64, latch: bool) bool {
    return noteOn(e, note, gate_frames, latch);
}
export fn pw_engine_all_notes_off(e: *Engine) void {
    allNotesOff(e);
}
export fn pw_engine_active_count(e: *const Engine) u32 {
    return activeCount(e);
}
export fn pw_engine_peak(e: *const Engine) f32 {
    return e.peak;
}
export fn pw_engine_render(e: *Engine, output: [*]f32, frames: u32) void {
    render(e, output, frames);
}
export fn pw_settings_valid(p: *const Settings) bool {
    return validSettings(p.*);
}
export fn pw_preset_parse(text: [*]const u8, length: usize, output: *Settings) bool {
    if (parsePreset(text[0..length])) |parsed| {
        output.* = parsed;
        return true;
    }
    return false;
}
export fn pw_preset_encode(name: [*]const u8, name_length: usize, settings: *const Settings, output: [*]u8, capacity: usize, written: *usize) bool {
    const encoded = encodePreset(name[0..name_length], settings.*, std.heap.page_allocator) orelse return false;
    defer std.heap.page_allocator.free(encoded);
    if (encoded.len > capacity) return false;
    @memcpy(output[0..encoded.len], encoded);
    written.* = encoded.len;
    return true;
}
export fn pw_fft(samples: [*]const f32, sample_rate: f32, magnitudes: [*]f32) void {
    const input: *const [fft_size]f32 = @ptrCast(samples);
    const result: *[fft_size / 2 + 1]f32 = @ptrCast(magnitudes);
    spectrum(input, sample_rate, result);
}
export fn pw_measure_nonharmonic_energy(wave: u32, mode: u32, fundamental_bin: u32, pulse_width: f32) f64 {
    if (wave > 3 or mode > 1) return 0;
    return measureNonharmonicEnergy(@enumFromInt(wave), @enumFromInt(mode), fundamental_bin, pulse_width);
}

test "chromatic keyboard notes and tuning map to equal temperament" {
    const p = Settings{};
    try std.testing.expectApproxEqAbs(@as(f32, 440), noteFrequency(69, p), 0.001);
    try std.testing.expectApproxEqAbs(@as(f32, 261.6256), noteFrequency(60, p), 0.002);
    var tuned = p;
    tuned.tuning_semitones = 12;
    tuned.fine_cents = 50;
    try std.testing.expectApproxEqAbs(@as(f32, 905.78595), noteFrequency(69, tuned), 0.01);
}

test "voice allocation prefers idle, releasing, then oldest with stable ties" {
    var e: Engine = .{};
    try std.testing.expect(init(&e, 48000));
    var p = Settings{};
    p.attack = 0;
    p.decay = 0;
    p.sustain = 1;
    try std.testing.expect(applySettings(&e, p));
    try std.testing.expect(noteOn(&e, 48, 0, true));
    try std.testing.expect(noteOn(&e, 49, 0, true));
    try std.testing.expect(noteOn(&e, 48, 0, true)); // Voice zero is releasing.
    try std.testing.expect(noteOn(&e, 50, 0, true)); // Idle voice two wins over release voice zero.
    try std.testing.expectEqual(@as(i32, 50), e.voices[2].midi_note);

    var full: Engine = .{};
    try std.testing.expect(init(&full, 48000));
    try std.testing.expect(applySettings(&full, p));
    for (0..voice_count) |i| try std.testing.expect(noteOn(&full, @intCast(48 + i), 0, true));
    try std.testing.expectEqual(@as(u32, 32), activeCount(&full));
    try std.testing.expect(noteOn(&full, 48, 0, true)); // Release voice zero.
    try std.testing.expect(noteOn(&full, 80, 0, true));
    try std.testing.expectEqual(@as(i32, 80), full.voices[0].midi_note); // Releasing beats held.

    var tied: Engine = .{};
    try std.testing.expect(init(&tied, 48000));
    try std.testing.expect(applySettings(&tied, p));
    for (0..voice_count) |i| try std.testing.expect(noteOn(&tied, @intCast(48 + i), 0, true));
    for (&tied.voices) |*v| v.age = 100;
    try std.testing.expect(noteOn(&tied, 90, 0, true));
    try std.testing.expectEqual(@as(i32, 90), tied.voices[0].midi_note); // Equal age uses lower index.
}

test "retrigger and latch toggle reuse voice without duplication" {
    var e: Engine = .{};
    try std.testing.expect(init(&e, 48000));
    try std.testing.expect(noteOn(&e, 60, 12000, false));
    try std.testing.expect(noteOn(&e, 60, 12000, false));
    try std.testing.expectEqual(@as(u32, 1), activeCount(&e));
    try std.testing.expect(e.voices[0].transition_remaining == retrigger_fade_frames);
    try std.testing.expect(noteOn(&e, 62, 0, true));
    try std.testing.expect(noteOn(&e, 62, 0, true));
    try std.testing.expectEqual(@as(u32, 2), activeCount(&e));
    try std.testing.expectEqual(@as(u32, 0), e.voices[1].held);
    allNotesOff(&e);
    try std.testing.expectEqual(@as(u32, 2), activeCount(&e));
}

test "retrigger and steal de-click transitions bound the first output step" {
    var e: Engine = .{};
    try std.testing.expect(init(&e, 48000));
    const p = Settings{ .attack = 0, .decay = 0, .sustain = 1, .release = 0.1 };
    try std.testing.expect(applySettings(&e, p));
    try std.testing.expect(noteOn(&e, 60, 0, true));
    var first: [256 * 2]f32 = undefined;
    render(&e, &first, 256);
    const before = first[510];
    try std.testing.expect(noteOn(&e, 60, 0, true));
    var after_retrigger: [8]f32 = undefined;
    render(&e, &after_retrigger, 4);
    try std.testing.expect(@abs(after_retrigger[0] - before) < 0.01);

    var full: Engine = .{};
    try std.testing.expect(init(&full, 48000));
    try std.testing.expect(applySettings(&full, p));
    for (0..voice_count) |i| try std.testing.expect(noteOn(&full, @intCast(36 + i), 0, true));
    var before_steal: [64 * 2]f32 = undefined;
    render(&full, &before_steal, 64);
    const old = before_steal[126];
    try std.testing.expect(noteOn(&full, 100, 0, true));
    var after_steal: [8]f32 = undefined;
    render(&full, &after_steal, 4);
    try std.testing.expect(@abs(after_steal[0] - old) < 0.02);
}

test "sample-time gate expiry and event schedule survive block partitions" {
    var whole: Engine = .{};
    var split: Engine = .{};
    try std.testing.expect(init(&whole, 48000));
    try std.testing.expect(init(&split, 48000));
    var p = Settings{};
    p.attack = 0;
    p.decay = 0;
    p.sustain = 1;
    p.release = 0.01;
    try std.testing.expect(applySettings(&whole, p));
    try std.testing.expect(applySettings(&split, p));
    try std.testing.expect(noteOn(&whole, 60, 1000, false));
    try std.testing.expect(noteOn(&split, 60, 1000, false));
    var a: [2048 * 2]f32 = undefined;
    var b: [2048 * 2]f32 = undefined;
    render(&whole, &a, 2048);
    render(&split, &b, 256);
    render(&split, b[512..].ptr, 256);
    render(&split, b[1024..].ptr, 512);
    render(&split, b[2048..].ptr, 1024);
    for (a, b) |x, y| try std.testing.expectEqual(x, y);
    try std.testing.expectEqual(whole.voices[0].midi_note, split.voices[0].midi_note);
    try std.testing.expect(whole.sample_clock == 2048 and split.sample_clock == 2048);
}

test "polyblep oscillator stays finite and bounded near nyquist" {
    for ([_]f64{ 20, 440, 7980, 23900 }) |frequency| {
        for ([_]Waveform{ .saw, .pulse }) |wave| {
            for ([_]f64{ 0.05, 0.23, 0.5, 0.95 }) |width| {
                for (0..4096) |i| {
                    const phase = @as(f64, @floatFromInt(i)) * frequency / 48000;
                    const sample = oscillatorSample(wave, .polyblep, phase, frequency, 48000, width);
                    try std.testing.expect(std.math.isFinite(sample));
                    try std.testing.expect(@abs(sample) <= 1.01);
                }
            }
        }
    }
}

test "radix-2 FFT locates a sine and normalizes its peak magnitude" {
    var samples: [fft_size]f32 = undefined;
    const bin = 37;
    for (0..fft_size) |i| samples[i] = @floatCast(@sin(tau * @as(f64, @floatFromInt(bin * i)) / fft_size));
    var mags: [fft_size / 2 + 1]f32 = undefined;
    spectrum(&samples, 48000, &mags);
    var peak_bin: usize = 0;
    for (mags, 0..) |mag, i| if (mag > mags[peak_bin]) {
        peak_bin = i;
    };
    try std.testing.expectEqual(@as(usize, bin), peak_bin);
    try std.testing.expectApproxEqAbs(@as(f32, 1), mags[bin], 0.002);
    @memset(&samples, 0);
    spectrum(&samples, 48000, &mags);
    for (mags) |mag| try std.testing.expectEqual(@as(f32, 0), mag);
}

test "polyblep lowers out-of-harmonic energy at several coherent pitches" {
    for ([_]usize{ 37, 137, 341 }) |bin| {
        const frequency = @as(f64, @floatFromInt(bin)) * 48000 / fft_size;
        for ([_]Waveform{ .saw, .pulse }) |wave| {
            var naive: [fft_size]f32 = undefined;
            var corrected: [fft_size]f32 = undefined;
            var phase: f64 = 0;
            for (0..fft_size) |i| {
                naive[i] = @floatCast(oscillatorSample(wave, .naive, phase, frequency, 48000, 0.23));
                corrected[i] = @floatCast(oscillatorSample(wave, .polyblep, phase, frequency, 48000, 0.23));
                phase += frequency / 48000;
                if (phase >= 1) phase -= 1;
            }
            const naive_energy = nonharmonicEnergy(&naive, bin);
            const corrected_energy = nonharmonicEnergy(&corrected, bin);
            const maximum_ratio: f64 = if (wave == .saw) 0.05 else if (bin == 37) 0.92 else if (bin == 137) 0.70 else 0.65;
            try std.testing.expect(corrected_energy < naive_energy * maximum_ratio);
        }
    }
}

test "preset round trip, schema rejection, and invalid values are atomic" {
    const original = Settings{ .waveform = 3, .oscillator_mode = 1, .pulse_width = 0.23, .tuning_semitones = -3, .fine_cents = 12.5 };
    const json_text = encodePreset("pulse-lead", original, std.testing.allocator) orelse return error.OutOfMemory;
    defer std.testing.allocator.free(json_text);
    const loaded = parsePreset(json_text) orelse return error.InvalidPreset;
    try std.testing.expectEqual(original.waveform, loaded.waveform);
    try std.testing.expectEqual(original.oscillator_mode, loaded.oscillator_mode);
    try std.testing.expectEqual(original.pulse_width, loaded.pulse_width);
    try std.testing.expect(parsePreset("{\"schema_version\":2}") == null);
    try std.testing.expect(parsePreset("{\"schema_version\":1,\"name\":\"../x\",\"waveform\":\"sine\",\"oscillator_mode\":\"naive\",\"pulse_width\":0.5,\"tuning_semitones\":0,\"fine_cents\":0,\"attack\":0.1,\"decay\":0.1,\"sustain\":0.5,\"release\":0.1,\"gain\":0.1}") == null);
    var e: Engine = .{};
    try std.testing.expect(init(&e, 48000));
    const before = e.settings;
    try std.testing.expect(!applySettings(&e, .{ .gain = std.math.nan(f32) }));
    try std.testing.expectEqual(before, e.settings);
}

test "fixed gain staging clamps finite output across all voices" {
    var e: Engine = .{};
    try std.testing.expect(init(&e, 48000));
    const p = Settings{ .waveform = 3, .gain = 0.16, .attack = 0, .decay = 0, .sustain = 1 };
    try std.testing.expect(applySettings(&e, p));
    for (0..voice_count) |i| try std.testing.expect(noteOn(&e, @intCast(36 + i), 0, true));
    for (&e.voices) |*v| {
        v.phase = 0;
        v.frequency = 440;
        v.target_frequency = 440;
        v.transition_remaining = 0;
    }
    e.smoothed_gain = 4;
    e.target_gain = 4;
    var output: [1024 * 2]f32 = undefined;
    render(&e, &output, 1024);
    for (output) |sample| try std.testing.expect(std.math.isFinite(sample) and @abs(sample) <= 0.95001);
    try std.testing.expectEqual(@as(f32, 0.95), e.peak);
}
