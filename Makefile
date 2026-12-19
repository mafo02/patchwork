.PHONY: build test run audition bench-response offline bench spectral stress clean
build:
	cargo build --release
test:
	cargo test
	cargo run --release -- render --demo arpeggio --output /tmp/patchwork-test-a.wav
	cargo run --release -- render --demo arpeggio --output /tmp/patchwork-test-b.wav
	cmp /tmp/patchwork-test-a.wav /tmp/patchwork-test-b.wav
	cargo run --release -- render --demo polyphony --output /tmp/patchwork-polyphony.wav
	cargo run --release -- render --demo oscillator-tour --output /tmp/patchwork-oscillator-tour.wav
	cargo run --release -- render --demo graph-comparison --instrument baseline --output /tmp/patchwork-baseline.wav
	cargo run --release -- render --demo graph-comparison --instrument twin --output /tmp/patchwork-twin.wav
	cargo run --release -- render --demo graph-comparison --instrument foundation --output /tmp/patchwork-foundation.wav
	cargo run --release -- render --demo detuning --instrument twin --output /tmp/patchwork-detuning.wav
	cargo run --release -- render --demo sub-oscillator --instrument foundation --output /tmp/patchwork-sub-oscillator.wav
	cargo run --release -- render --demo parameter-movement --instrument foundation --output /tmp/patchwork-parameter-movement.wav
	cargo run --release -- render --demo parameter-movement --output /tmp/patchwork-parameter-movement-baseline.wav
	cargo run --release -- render --demo bass-phrase --instrument deep-current --output /tmp/patchwork-deep-current.wav
	cargo run --release -- render --demo pad-progression --instrument velvet-circuit --output /tmp/patchwork-velvet-circuit.wav
	cargo run --release -- render --demo resonant-lead --instrument acid-wire --output /tmp/patchwork-acid-wire.wav
	cargo run --release -- render --demo noise-percussion --instrument dust --output /tmp/patchwork-dust-a.wav
	cargo run --release -- render --demo noise-percussion --instrument dust --output /tmp/patchwork-dust-b.wav
	cmp /tmp/patchwork-dust-a.wav /tmp/patchwork-dust-b.wav
	cargo run --release -- render --demo filter-tour --output /tmp/patchwork-filter-tour.wav
	cargo run --release -- render --demo cutoff-sweep --output /tmp/patchwork-cutoff-sweep.wav
	cargo run --release -- render --demo cutoff-sweep-resonant --output /tmp/patchwork-cutoff-sweep-resonant.wav
	cargo run --release -- render --demo modulation-tour --output /tmp/patchwork-modulation-tour.wav
	cargo run --release -- render --demo delayed-vibrato --output /tmp/patchwork-delayed-vibrato.wav
	cargo run --release -- render --demo pulse-width-sweep --output /tmp/patchwork-pulse-width-sweep.wav
	cargo run --release -- render --demo evolving-pad --output /tmp/patchwork-evolving-pad.wav
	cargo run --release -- render --demo random-steps --output /tmp/patchwork-random-steps-a.wav
	cargo run --release -- render --demo random-steps --output /tmp/patchwork-random-steps-b.wav
	cmp /tmp/patchwork-random-steps-a.wav /tmp/patchwork-random-steps-b.wav
	cargo run --release -- render --demo rhythmic-modulation --output /tmp/patchwork-rhythmic-modulation.wav
	cargo run --release -- render --demo stereo-motion --output /tmp/patchwork-stereo-motion-a.wav
	cargo run --release -- render --demo stereo-motion --output /tmp/patchwork-stereo-motion-b.wav
	cmp /tmp/patchwork-stereo-motion-a.wav /tmp/patchwork-stereo-motion-b.wav
	cargo run --release -- render --demo parallel-effects --output /tmp/patchwork-parallel-effects.wav
	cargo run --release -- render --note A4 --volume 0.8 --output /tmp/patchwork-volume-override.wav
	cargo run --release -- analyze --instrument foundation --note A4 --wave saw
	cargo run --release -- presets validate soft-sine
	cargo run --release -- presets validate pulse-lead
	cargo run --release -- presets validate saw-pad
run:
	cargo run --release -- play --demo arpeggio
audition:
	cargo run --release -- audition
bench-response:
	cargo run --release -- bench-response
offline:
	cargo run --release -- render --instrument velvet-circuit --demo pad-progression --output /tmp/patchwork-pad-progression.wav
bench:
	cargo run --release -- bench --instrument baseline
	cargo run --release -- bench --instrument twin
	cargo run --release -- bench --instrument foundation
	cargo run --release -- bench --instrument deep-current
	cargo run --release -- bench --instrument velvet-circuit
	cargo run --release -- bench --instrument acid-wire
	cargo run --release -- bench --instrument dust
	cargo run --release -- bench --instrument filter-sweep
	cargo run --release -- bench --instrument velvet-circuit-ii
	cargo run --release -- bench --instrument sid-ghost
	cargo run --release -- bench --instrument glass-tide
	cargo run --release -- bench --instrument signal-drift
	cargo run --release -- bench --instrument tremor
	cargo run --release -- bench --instrument velvet-circuit-stereo --voices 0
	cargo run --release -- bench --instrument velvet-circuit-stereo --voices 4
	cargo run --release -- bench --instrument velvet-circuit-stereo --voices 32
	cargo run --release -- bench --instrument tremor-stereo --voices 0
	cargo run --release -- bench --instrument tremor-stereo --voices 4
	cargo run --release -- bench --instrument tremor-stereo --voices 32
spectral:
	cargo run --release -- spectral
stress:
	cargo run --release -- stress --instrument velvet-circuit-stereo --seconds 600
clean:
	cargo clean
