# Runtime contracts

Status: M2.8.1 corrective contract, 2026-12-19.

These rules apply to every operation reachable from an audio callback, including command failure, panic, reset, switching, crossfades, statistics and recovery. Callback code must not allocate or free heap memory, block, perform I/O, format user-facing errors, log, or prepare/destroy instruments. Instrument preparation and destruction belong to the control thread. `tests/callback_allocations.rs` instruments allocations and deallocations in selected callback-reachable paths; its coverage and limits are recorded in the M2.8.1 engineering report.

## Runtime state ownership

- An instrument runtime owns its voice states, current applied module parameters and instrument effect histories.
- The audition runtime owns the active instrument index, an optional outgoing index, crossfade progress and at most one coalesced pending activation.
- The audition client owns requested master gain. A coalesced atomic target is authoritative; audio-thread command processing cannot publish an older target back to application state.
- Bounded parameter events are pending work, not an event history. Events are ordered by sample frame; equal-frame events apply in stable submission order. An event scheduled at or before the current clock applies before synthesis of the next rendered frame. Applied entries are reclaimed in-place. Capacity is 256 simultaneously pending updates; a full queue returns an error. A panic clears pending events and invalidates their generation while retaining current applied parameters. Full reset restores prepared defaults.
- Switching back to a prepared instrument preserves current parameters but not voices, pending note triggers or effect history.

## Panic and transitions

Instrument activation crossfades pre-master outputs, then applies master gain once. At most two engines render during one transition. Requests received during a crossfade coalesce to the latest request and start after the current fade. Panic fades the currently audible combined pre-master signal with persistent sample-clock progress and a fixed total-frame denominator; it then resets all participating runtimes. Panic supersedes earlier pending activation. A subsequent valid activation request may be retained and starts after reset. Rendering errors produce silence for the affected output, increment a diagnostic counter and reset affected state into a consistent transition state.

The panic fade uses 64 reference frames at 48 kHz. Its gain is `(remaining_frames - 1) / total_frames`: the first faded sample is `63/64` at 48 kHz, the last is zero, and every intervening frame is nonincreasing. Histories are invalidated after that final sample. Crossfade duration remains 128 reference frames. Both frame counts scale from the prepared sample rate.

## Notes, rates and output

`Some(0)` gate duration is invalid; positive gates are sample-clock durations. Same-frame note commands apply in queue order before synthesis of that frame. A note-on followed by note-off can therefore produce no excitation; note-off followed by note-on leaves the latter active. Device playback prepares the runtime and generates events using the negotiated device rate. Supported graph rates are 8–384 kHz. Time-based smoothing and fades preserve their 48 kHz reference behaviour by deriving coefficients/counts at preparation.

Instrument stereo effects produce pre-master output. Audition crossfades that output and then applies a single master stage. The master requested target, applied target and smoothed gain are separate observables. Runtime meter values are read from the same master output stage that produces audio; diagnostics expose invalid buffers/events, rendering/device errors and timing histogram overflow.

## Timing diagnostics

Callback histograms use 100 microsecond buckets through 100 ms and retain an overflow bucket. Max duration is independent of the histogram range. Percentiles return no value when the selected quantile lies in the overflow bucket, rather than reporting a truncated duration. Empty windows likewise produce no percentile or minimum. These measurements describe callback execution or paced simulation only; they do not prove physical device deadlines.

## Bounded failure policy

Invalid commands are rejected before APIs that create dynamic error text. Invalid callback buffers are fully silenced. Pending parameter capacity applies to simultaneously pending events; insertion fails explicitly when full. Response workloads account for command publication, panic invalidation, recovery and timing records and stop with a diagnostic bound if the timing ring cannot produce a complete report.
