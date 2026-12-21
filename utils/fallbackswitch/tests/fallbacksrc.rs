use gst::prelude::*;

const LENGTH: gst::ClockTime = gst::ClockTime::from_seconds(3);
const TIMEOUT: gst::ClockTime = gst::ClockTime::from_seconds(20);

fn init() {
    use std::sync::Once;
    static INIT: Once = Once::new();

    INIT.call_once(|| {
        gst::init().unwrap();
        gstfallbackswitch::plugin_register_static().expect("gstfallbackswitch test");
    });
}

fn record_tone(path: &std::path::Path) {
    let recorder = gst::parse::launch(&format!(
        "audiotestsrc num-buffers={} samplesperbuffer=480 ! audio/x-raw,rate=48000,channels=1 \
         ! wavenc ! filesink location={}",
        LENGTH.mseconds() / 10,
        path.display()
    ))
    .unwrap();

    recorder.set_state(gst::State::Playing).unwrap();
    let message = recorder
        .bus()
        .unwrap()
        .timed_pop_filtered(TIMEOUT, &[gst::MessageType::Eos, gst::MessageType::Error])
        .unwrap();
    recorder.set_state(gst::State::Null).unwrap();

    assert_eq!(message.type_(), gst::MessageType::Eos);
}

#[test]
fn test_every_pass_of_a_repeated_source_plays_to_its_end() {
    init();

    let path = std::env::temp_dir().join(format!("fallbacksrc-{}.wav", std::process::id()));
    record_tone(&path);

    let pipeline = gst::Pipeline::new();
    let src = gst::ElementFactory::make("fallbacksrc")
        .property("uri", format!("file://{}", path.display()))
        .property("enable-video", false)
        .property("timeout", 200.mseconds())
        .build()
        .unwrap();
    let sink = gst_app::AppSink::builder().sync(true).build();
    pipeline.add_many([&src, sink.upcast_ref()]).unwrap();

    let sinkpad = sink.static_pad("sink").unwrap();
    src.connect_pad_added(move |_, pad| {
        pad.link(&sinkpad).unwrap();
    });

    pipeline.set_state(gst::State::Playing).unwrap();

    for pass in 0..3 {
        let mut end = gst::ClockTime::ZERO;
        while let Some(sample) = sink.try_pull_sample(TIMEOUT) {
            let buffer = sample.buffer().unwrap();
            end = end.max(buffer.pts().unwrap() + buffer.duration().unwrap());
        }

        assert!(sink.is_eos(), "pass {pass} stopped at {end}");
        assert_eq!(end, LENGTH, "pass {pass} was cut short");

        pipeline
            .seek_simple(gst::SeekFlags::FLUSH, gst::ClockTime::ZERO)
            .unwrap();
    }

    pipeline.set_state(gst::State::Null).unwrap();
    std::fs::remove_file(path).unwrap();
}
