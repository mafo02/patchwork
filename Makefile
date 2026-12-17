ZIG ?= zig
CC ?= clang
BUILD := build
GLOBAL_ZIG_CACHE ?= /private/tmp/patchwork-zig-cache
LOCAL_ZIG_CACHE := $(BUILD)/zig-cache
ZIG_ENV := ZIG_GLOBAL_CACHE_DIR=$(GLOBAL_ZIG_CACHE) ZIG_LOCAL_CACHE_DIR=$(LOCAL_ZIG_CACHE)
.PHONY: all build test run offline bench spectral stress clean check-toolchain

all: build

check-toolchain:
	@test "$$($(ZIG) version)" = "0.17.1" || (echo "Patchwork requires Zig 0.17.1" >&2; exit 1)
	@$(CC) --version >/dev/null

build: $(BUILD)/patchwork

$(BUILD)/patchwork: check-toolchain src/dsp.zig src/host.c include/patchwork.h vendor/miniaudio/miniaudio.c vendor/miniaudio/miniaudio.h presets/soft-sine.json presets/pulse-lead.json presets/saw-pad.json | $(BUILD)/.dir
	$(ZIG_ENV) $(ZIG) build-lib src/dsp.zig -O ReleaseFast -static -target aarch64-macos -fcompiler-rt -femit-bin=$(BUILD)/libpatchwork_dsp.a
	$(CC) -std=c11 -O2 -DNDEBUG -Wall -Wextra -Werror -Iinclude -Ivendor/miniaudio src/host.c vendor/miniaudio/miniaudio.c $(BUILD)/libpatchwork_dsp.a -framework CoreAudio -framework AudioToolbox -framework AudioUnit -framework CoreFoundation -lm -o $(BUILD)/patchwork

$(BUILD)/.dir:
	mkdir -p $(BUILD)
	touch $@

test: build
	$(ZIG_ENV) $(ZIG) test src/dsp.zig -O Debug
	./$(BUILD)/patchwork --offline $(BUILD)/test-a.wav 2
	./$(BUILD)/patchwork --offline $(BUILD)/test-b.wav 2
	cmp $(BUILD)/test-a.wav $(BUILD)/test-b.wav
	file $(BUILD)/test-a.wav
	./$(BUILD)/patchwork --validate-preset presets/soft-sine.json
	./$(BUILD)/patchwork --validate-preset presets/pulse-lead.json
	./$(BUILD)/patchwork --validate-preset presets/saw-pad.json

run: build
	./$(BUILD)/patchwork

offline: build
	./$(BUILD)/patchwork --offline patchwork-tone.wav 5

bench: build
	./$(BUILD)/patchwork --bench 10

spectral: build
	./$(BUILD)/patchwork --spectral

stress: build
	./$(BUILD)/patchwork --stress 600

clean:
	rm -rf $(BUILD)
