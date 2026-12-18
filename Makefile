.PHONY: build test run offline bench spectral stress clean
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
	cargo run --release -- analyze --instrument foundation --note A4 --wave saw
	cargo run --release -- presets validate soft-sine
	cargo run --release -- presets validate pulse-lead
	cargo run --release -- presets validate saw-pad
run:
	cargo run --release -- play --demo arpeggio
offline:
	cargo run --release -- render --demo arpeggio --output /tmp/patchwork-arpeggio.wav
bench:
	cargo run --release -- bench --instrument baseline
	cargo run --release -- bench --instrument twin
	cargo run --release -- bench --instrument foundation
spectral:
	cargo run --release -- spectral
stress:
	cargo run --release -- stress --seconds 600
clean:
	cargo clean
