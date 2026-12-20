use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use patchwork::{
    Engine, Preset,
    audition::{RealtimeCommandKind, realtime_channel},
    graph::{InstrumentDefinition, ParameterUpdate, reference_instruments, stereo_effect_graph},
};

thread_local! {
    static MEASURE: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static DEALLOCS: Cell<usize> = const { Cell::new(0) };
}

struct CountAllocator;

unsafe impl GlobalAlloc for CountAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MEASURE.with(|active| {
            if active.get() {
                ALLOCS.with(|count| count.set(count.get() + 1))
            }
        });
        // SAFETY: this allocator delegates the unchanged layout to System.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        MEASURE.with(|active| {
            if active.get() {
                DEALLOCS.with(|count| count.set(count.get() + 1))
            }
        });
        // SAFETY: pointer and layout came from the delegated System allocator.
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        MEASURE.with(|active| {
            if active.get() {
                ALLOCS.with(|count| count.set(count.get() + 1));
                DEALLOCS.with(|count| count.set(count.get() + 1));
            }
        });
        // SAFETY: pointer and layout came from the delegated System allocator.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountAllocator = CountAllocator;

fn begin_measurement() {
    ALLOCS.with(|value| value.set(0));
    DEALLOCS.with(|value| value.set(0));
    MEASURE.with(|value| value.set(true));
}

fn end_measurement() -> (usize, usize) {
    MEASURE.with(|value| value.set(false));
    (ALLOCS.with(Cell::get), DEALLOCS.with(Cell::get))
}

#[test]
fn callback_reachable_runtime_paths_do_not_allocate_or_deallocate() {
    // Ladder and saturation parameter automation exercises the new mono DSP
    // paths in active voices while the global allocator is being counted.
    for (name, graph) in reference_instruments(&Preset::default())
        .into_iter()
        .filter(|(name, _)| {
            matches!(
                *name,
                "acid-wire-ii" | "copper-ladder" | "velvet-circuit-driven"
            )
        })
    {
        let mut engine = Engine::from_graph(48_000.0, graph.compile().unwrap(), 1.0).unwrap();
        engine.note_on_velocity(48, 1.0, None).unwrap();
        let module = if name == "velvet-circuit-driven" {
            "voice-drive"
        } else {
            "filter"
        };
        let mut frame = [0.0_f32; 2];
        begin_measurement();
        for event in 0..10_000 {
            let value = (event % 101) as f32 / 100.0;
            if name == "velvet-circuit-driven" {
                engine
                    .schedule_parameter(
                        engine.sample_clock(),
                        module,
                        ParameterUpdate::SaturationDrive(value * 24.0),
                    )
                    .unwrap();
            } else {
                engine
                    .schedule_parameter(
                        engine.sample_clock(),
                        module,
                        ParameterUpdate::LadderResonance(value),
                    )
                    .unwrap();
            }
            engine.render(&mut frame).unwrap();
        }
        let (allocations, deallocations) = end_measurement();
        assert_eq!(allocations, 0, "{name} allocated during automation/render");
        assert_eq!(
            deallocations, 0,
            "{name} deallocated during automation/render"
        );
    }

    let prepared = reference_instruments(&Preset::default())
        .into_iter()
        .find(|(name, _)| *name == "deep-current")
        .unwrap()
        .1
        .compile()
        .unwrap();
    let mut engine = Engine::from_graph(48_000.0, prepared, 1.0).unwrap();
    let mut frame = [0.0_f32; 2];

    begin_measurement();
    for event in 0..100_000 {
        engine
            .schedule_parameter(
                engine.sample_clock(),
                "mix",
                ParameterUpdate::MixerGain {
                    input: 0,
                    value: (event % 40) as f32 / 10.0,
                },
            )
            .unwrap();
        engine.render(&mut frame).unwrap();
    }
    engine.panic_immediate();
    engine.reset();
    let (allocations, deallocations) = end_measurement();
    assert_eq!(
        allocations, 0,
        "parameter scheduling/render/reset allocated"
    );
    assert_eq!(
        deallocations, 0,
        "parameter scheduling/render/reset deallocated"
    );

    let cathedral_voice = reference_instruments(&Preset::default())
        .into_iter()
        .find(|(name, _)| *name == "glass-tide-cathedral")
        .unwrap()
        .1;
    let cathedral = InstrumentDefinition {
        id: "glass-tide-cathedral".into(),
        voice_graph: cathedral_voice,
        effects_graph: stereo_effect_graph("glass-tide-cathedral"),
    }
    .prepare(48_000.0)
    .unwrap()
    .instantiate(48_000.0, 1.0)
    .unwrap();
    let second = Engine::new(48_000.0, Preset::default()).unwrap();
    let (mut client, mut audio) = realtime_channel(vec![cathedral, second], 0, 1.0).unwrap();
    let mut output = [0.0_f32; 512];
    audio.process(&mut output);
    assert!(client.publish(RealtimeCommandKind::NoteOn {
        note: 60,
        velocity: 1.0
    }));
    assert!(client.publish(RealtimeCommandKind::NoteOn {
        note: 255,
        velocity: 1.0
    }));
    begin_measurement();
    for _ in 0..8 {
        audio.process(&mut output);
    }
    let note_callbacks = end_measurement();
    assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 1 }));
    begin_measurement();
    audio.process(&mut output);
    let first_callback = end_measurement();
    begin_measurement();
    audio.process(&mut output);
    let second_callback = end_measurement();
    client.panic();
    begin_measurement();
    audio.process(&mut output);
    let panic_callback = end_measurement();
    let (allocations, deallocations) = (
        note_callbacks.0 + first_callback.0 + second_callback.0 + panic_callback.0,
        note_callbacks.1 + first_callback.1 + second_callback.1 + panic_callback.1,
    );
    assert_eq!(allocations, 0, "audio callback allocated");
    assert_eq!(deallocations, 0, "audio callback deallocated");
}
