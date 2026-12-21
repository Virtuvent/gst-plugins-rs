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

fn record_tone(path: &std::path::Path, length: gst::ClockTime) {
    let recorder = gst::parse::launch(&format!(
        "audiotestsrc num-buffers={} samplesperbuffer=480 ! audio/x-raw,rate=48000,channels=1 \
         ! wavenc ! filesink location={}",
        length.mseconds() / 10,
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
    record_tone(&path, LENGTH);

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

fn assert_every_pass_starts_at_its_beginning(name: &str, length: gst::ClockTime) {
    init();

    let path = std::env::temp_dir().join(format!("fallbacksrc-{name}-{}.wav", std::process::id()));
    record_tone(&path, length);

    let pipeline = gst::Pipeline::new();
    pipeline.set_start_time(gst::ClockTime::NONE);
    pipeline.set_base_time(gst::ClockTime::ZERO);
    let src = gst::ElementFactory::make("fallbacksrc")
        .property("uri", format!("file://{}", path.display()))
        .property("enable-video", false)
        .build()
        .unwrap();
    let sink = gst_app::AppSink::builder().sync(true).build();
    pipeline.add_many([&src, sink.upcast_ref()]).unwrap();

    let sinkpad = sink.static_pad("sink").unwrap();
    src.connect_pad_added(move |_, pad| {
        pad.link(&sinkpad).unwrap();
    });

    pipeline.set_state(gst::State::Playing).unwrap();

    sink.try_pull_sample(TIMEOUT).unwrap();

    let filesrc = src
        .downcast_ref::<gst::Bin>()
        .unwrap()
        .iterate_recurse()
        .into_iter()
        .map(Result::unwrap)
        .find(|element| element.factory().is_some_and(|f| f.name() == "filesrc"))
        .unwrap();
    let post_buffering = |percent| {
        let message = gst::message::Buffering::builder(percent)
            .src(&filesrc)
            .build();
        filesrc.post_message(message).unwrap();
    };

    for pass in 0..100 {
        post_buffering(50);
        let seeked_at = pipeline.current_running_time().unwrap();
        pipeline
            .seek_simple(gst::SeekFlags::FLUSH, gst::ClockTime::ZERO)
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        post_buffering(100);

        let (sample, start) = std::iter::from_fn(|| sink.try_pull_sample(TIMEOUT))
            .map(|sample| {
                let start = sample.buffer().unwrap().pts().unwrap();
                (sample, start)
            })
            .find(|(_, start)| *start < length)
            .unwrap();
        assert!(start < 10.mseconds(), "pass {pass} started at {start}");

        let segment = sample.segment().unwrap();
        let segment = segment.downcast_ref::<gst::ClockTime>().unwrap();
        let played_at = segment.to_running_time(start).unwrap();
        assert!(
            played_at >= seeked_at,
            "pass {pass} played at {played_at}, before its seek at {seeked_at}"
        );
    }

    pipeline.set_state(gst::State::Null).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn test_every_pass_of_a_repeated_source_starts_at_its_beginning() {
    assert_every_pass_starts_at_its_beginning("long", LENGTH);
}

#[test]
fn test_every_pass_of_a_repeated_source_shorter_than_the_queue_starts_at_its_beginning() {
    assert_every_pass_starts_at_its_beginning("short", 500.mseconds());
}
