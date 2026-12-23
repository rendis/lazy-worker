//! The picture of a mirror as H.264, through GStreamer: made with little wait and only as large as the connection takes,
//! and shown by a widget of GTK.

use gstreamer::{self as gst, prelude::*};
use gstreamer_app::{AppSink, AppSinkCallbacks, AppSrc, AppStreamType};
use std::sync::Arc;

pub type Failed = Box<dyn std::error::Error + Send + Sync>;

/// Rows of four bytes a pixel: blue, green, red and one that says nothing.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// How good the picture is: the bits in a second, and the coarsest step, where a lower one keeps text sharp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    pub rate: u32,
    pub coarsest: u32,
}

/// One picture as it goes on the wire.
pub struct Encoded {
    /// What a decoder needs before this picture, which starts anew.
    pub format: Option<Vec<u8>>,
    pub data: Vec<u8>,
}

/// The parameter sets of an `avcC` box (ISO/IEC 14496-15) as the wire has them: a count, then each one after its length.
fn sets(avcc: &[u8]) -> Option<Vec<u8>> {
    let mut found: Vec<&[u8]> = Vec::new();
    let mut at = 5;
    for _ in 0..2 {
        let count = avcc.get(at)? & 0x1f;
        at += 1;
        for _ in 0..count {
            let length = usize::from(u16::from_be_bytes([*avcc.get(at)?, *avcc.get(at + 1)?]));
            found.push(avcc.get(at + 2..at + 2 + length)?);
            at += 2 + length;
        }
    }
    let mut out = vec![u8::try_from(found.len()).ok()?];
    for set in found {
        out.extend((set.len() as u16).to_be_bytes());
        out.extend(set);
    }
    Some(out)
}

/// The `avcC` box for the parameter sets of the wire.
fn avcc(wire: &[u8]) -> Option<Vec<u8>> {
    let mut found: Vec<&[u8]> = Vec::new();
    let mut at = 1;
    for _ in 0..*wire.first()? {
        let length = usize::from(u16::from_be_bytes([*wire.get(at)?, *wire.get(at + 1)?]));
        found.push(wire.get(at + 2..at + 2 + length)?);
        at += 2 + length;
    }
    let kind = |wanted: u8| found.iter().filter(move |set| set.first().is_some_and(|first| first & 0x1f == wanted)).collect::<Vec<_>>();
    let (sequence, picture) = (kind(7), kind(8));
    let first = sequence.first().filter(|set| set.len() >= 4)?;
    if picture.is_empty() {
        return None;
    }
    let mut out = vec![1, first[1], first[2], first[3], 0xff];
    for (mark, sets) in [(0xe0, sequence), (0, picture)] {
        out.push(mark | u8::try_from(sets.len()).ok()?);
        for set in sets {
            out.extend((set.len() as u16).to_be_bytes());
            out.extend(*set);
        }
    }
    Some(out)
}

/// A pipeline that ends when it drops.
struct Pipeline(gst::Pipeline);

impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

impl Pipeline {
    fn new(line: &str) -> Result<Self, Failed> {
        gst::init()?;
        let element = gst::parse_launch(line)?;
        Ok(Self(element.downcast::<gst::Pipeline>().map_err(|_| "not a pipeline")?))
    }

    fn part<T: IsA<gst::Element>>(&self, name: &str) -> Result<T, Failed> {
        self.0.by_name(name).and_then(|part| part.downcast().ok()).ok_or_else(|| format!("no {name}").into())
    }
}

pub struct Encoder {
    pipeline: Pipeline,
    source: AppSrc,
    size: (u32, u32),
    first: bool,
}

impl Encoder {
    /// `take` gets each picture on a thread of GStreamer.
    pub fn new(width: u32, height: u32, quality: Quality, take: impl Fn(Encoded) + Send + Sync + 'static) -> Result<Self, Failed> {
        // Whole pictures only when a viewer needs one: one that comes at a pace shows as a pulse.
        let pipeline = Pipeline::new(&format!(
            "appsrc name=in is-live=true format=time do-timestamp=true ! videoconvert ! \
             openh264enc usage-type=screen complexity=low rate-control=bitrate bitrate={rate} max-bitrate={most} qp-max={coarsest} \
             gop-size=0 scene-change-detection=false multi-thread=0 ! \
             h264parse ! video/x-h264,stream-format=avc,alignment=au ! appsink name=out sync=false",
            rate = quality.rate,
            most = quality.rate.saturating_mul(2),
            coarsest = quality.coarsest,
        ))?;
        let source: AppSrc = pipeline.part("in")?;
        source.set_stream_type(AppStreamType::Stream);
        source.set_caps(Some(
            &gst::Caps::builder("video/x-raw")
                .field("format", "BGRx")
                .field("width", i32::try_from(width)?)
                .field("height", i32::try_from(height)?)
                .field("framerate", gst::Fraction::new(0, 1))
                .field("max-framerate", gst::Fraction::new(60, 1))
                .build(),
        ));
        pipeline.part::<AppSink>("out")?.set_callbacks(
            AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                    let whole = !buffer.flags().contains(gst::BufferFlags::DELTA_UNIT);
                    let format = || {
                        let box_ = sample.caps()?.structure(0)?.get::<gst::Buffer>("codec_data").ok()?;
                        let found = sets(&box_.map_readable().ok()?);
                        found
                    };
                    let data = buffer.map_readable().map_err(|_| gst::FlowError::Error)?.to_vec();
                    take(Encoded { format: whole.then(format).flatten(), data });
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        pipeline.0.set_state(gst::State::Playing)?;
        Ok(Self { pipeline, source, size: (width, height), first: true })
    }

    pub fn fits(&self, picture: &Picture) -> bool {
        self.size == (picture.width, picture.height)
    }

    /// Encodes a picture. A `whole` one needs nothing before it.
    pub fn push(&mut self, picture: Arc<Picture>, whole: bool) -> Result<(), Failed> {
        struct Pixels(Arc<Picture>);
        impl AsRef<[u8]> for Pixels {
            fn as_ref(&self) -> &[u8] {
                &self.0.pixels
            }
        }
        if whole && !std::mem::take(&mut self.first) {
            // `gst_video_event_new_upstream_force_key_unit`, as the plugins read it.
            let ask = gst::Structure::builder("GstForceKeyUnit").field("all-headers", true).build();
            self.pipeline.part::<AppSink>("out")?.send_event(gst::event::CustomUpstream::new(ask));
        }
        self.source.push_buffer(gst::Buffer::from_slice(Pixels(picture)))?;
        Ok(())
    }
}

/// The pictures of the other device in a widget.
pub struct Decoder {
    pipeline: Pipeline,
    source: AppSrc,
    pub widget: gtk::Widget,
}

impl Decoder {
    /// `failed` runs on a thread of GStreamer when the pictures cannot be read.
    pub fn new(failed: impl Fn(String) + Send + Sync + 'static) -> Result<Self, Failed> {
        let pipeline = Pipeline::new(
            "appsrc name=in is-live=true format=time do-timestamp=true max-buffers=8 block=true ! h264parse ! decodebin ! \
             videoconvert ! gtksink name=out sync=false force-aspect-ratio=true",
        )?;
        let source: AppSrc = pipeline.part("in")?;
        let widget = pipeline.part::<gst::Element>("out")?.property::<gtk::Widget>("widget");
        let watch = pipeline.0.bus().ok_or("no bus")?;
        watch.set_sync_handler(move |_, message| {
            if let gst::MessageView::Error(error) = message.view() {
                failed(error.error().to_string());
            }
            gst::BusSyncReply::Drop
        });
        Ok(Self { pipeline, source, widget })
    }

    /// Starts once the widget is in its window: without one it would open a window of its own.
    pub fn play(&self) -> Result<(), Failed> {
        self.pipeline.0.set_state(gst::State::Playing)?;
        Ok(())
    }

    pub fn feed(&self) -> Feed {
        Feed { source: self.source.clone(), format: Vec::new() }
    }
}

/// Where the pictures of the wire go. It waits when the widget is behind, so the other device hears that it must send less.
pub struct Feed {
    source: AppSrc,
    format: Vec<u8>,
}

impl Feed {
    /// What the next pictures are made with. Answers whether it can be read.
    pub fn format(&mut self, wire: &[u8]) -> bool {
        if self.format == wire {
            return true;
        }
        let Some(avcc) = avcc(wire) else { return false };
        self.format = wire.to_vec();
        self.source.set_caps(Some(
            &gst::Caps::builder("video/x-h264")
                .field("stream-format", "avc")
                .field("alignment", "au")
                .field("codec_data", gst::Buffer::from_slice(avcc))
                .build(),
        ));
        true
    }

    pub fn picture(&self, data: Vec<u8>) {
        if !self.format.is_empty() {
            let _ = self.source.push_buffer(gst::Buffer::from_slice(data));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Duration};

    #[test]
    fn the_parameter_sets_go_to_the_wire_and_back() {
        let wire = [2, 0, 4, 0x67, 0x64, 0, 0x28, 0, 3, 0x68, 0xee, 0x3c];
        let made = avcc(&wire).unwrap();
        assert_eq!(made, [1, 0x64, 0, 0x28, 0xff, 0xe1, 0, 4, 0x67, 0x64, 0, 0x28, 1, 0, 3, 0x68, 0xee, 0x3c]);
        assert_eq!(sets(&made).unwrap(), wire);
        for cut in 0..wire.len() {
            assert_eq!(avcc(&wire[..cut]), None, "{cut}");
        }
        assert_eq!(sets(&made[..9]), None);
    }

    #[test]
    fn a_picture_is_encoded_at_once_and_whole_when_it_is_asked_for() {
        let (sender, encoded) = channel();
        let quality = Quality { rate: 12_000_000, coarsest: 30 };
        let mut encoder = Encoder::new(640, 480, quality, move |one| drop(sender.send(one))).unwrap();
        let picture = |shade: u8| Arc::new(Picture { width: 640, height: 480, pixels: vec![shade; 640 * 480 * 4] });
        let mut next = |shade, whole| {
            encoder.push(picture(shade), whole).unwrap();
            encoded.recv_timeout(Duration::from_secs(10)).expect("no picture waits for the next one")
        };
        let first = next(10, true);
        assert!(avcc(&first.format.unwrap()).is_some() && !first.data.is_empty());
        assert!(next(10, false).format.is_none());
        assert!(next(10, true).format.is_some());
    }
}
