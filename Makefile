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
	cargo run --release -- render --demo delay-tour --output /tmp/patchwork-delay-tour.wav
	cargo run --release -- render --demo delay-tour --output /tmp/patchwork-delay-tour-repeat.wav
	cmp /tmp/patchwork-delay-tour.wav /tmp/patchwork-delay-tour-repeat.wav
	cargo run --release -- render --demo ping-pong --output /tmp/patchwork-ping-pong.wav
	cargo run --release -- render --demo chorus-pad --output /tmp/patchwork-chorus-pad.wav
	cargo run --release -- render --demo echo-tails --output /tmp/patchwork-echo-tails.wav
	cargo run --release -- render --demo modulated-delay --output /tmp/patchwork-modulated-delay.wav
	cargo run --release -- render --demo room-tour --output /tmp/patchwork-room-tour-a.wav
	cargo run --release -- render --demo room-tour --output /tmp/patchwork-room-tour-b.wav
	cmp /tmp/patchwork-room-tour-a.wav /tmp/patchwork-room-tour-b.wav
	cargo run --release -- render --demo cathedral-pad --output /tmp/patchwork-cathedral-pad.wav
	cargo run --release -- render --demo reverb-tails --output /tmp/patchwork-reverb-tails.wav
	cargo run --release -- render --demo spatial-echoes --output /tmp/patchwork-spatial-echoes.wav
	cargo run --release -- render --demo stereo-width --output /tmp/patchwork-stereo-width-a.wav
	cargo run --release -- render --demo stereo-width --output /tmp/patchwork-stereo-width-b.wav
	cmp /tmp/patchwork-stereo-width-a.wav /tmp/patchwork-stereo-width-b.wav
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
	@for instrument in baseline velvet-circuit velvet-circuit-ii velvet-circuit-stereo velvet-circuit-chorus glass-tide-echo signal-drift-echo; do \
	  for voices in 0 1 4 16 32; do \
	    cargo run --release --quiet -- bench --instrument $$instrument --voices $$voices || exit $$?; \
	  done; \
	done
	cargo run --release --quiet -- bench --instrument glass-tide-echo --voices 0 --populate-delay-history
spectral:
	cargo run --release -- spectral
stress:
	cargo run --release -- stress --instrument glass-tide-echo --seconds 600
clean:
	cargo clean
