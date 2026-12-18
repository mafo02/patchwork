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
	cargo run --release -- presets validate soft-sine
	cargo run --release -- presets validate pulse-lead
	cargo run --release -- presets validate saw-pad
run:
	cargo run --release -- play --demo arpeggio
offline:
	cargo run --release -- render --demo arpeggio --output /tmp/patchwork-arpeggio.wav
bench:
	cargo run --release -- bench
spectral:
	cargo run --release -- spectral
stress:
	cargo run --release -- stress --seconds 600
clean:
	cargo clean
