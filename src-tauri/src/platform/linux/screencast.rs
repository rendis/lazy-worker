//! The pictures of a screen that the desktop lets this app see, through PipeWire. A thread takes each one as it comes;
//! the desktop sends one only when something changed. The pointer comes apart from the picture.

use crate::platform::Code;
use pipewire::{
    self as pw, keys,
    properties::properties,
    spa::{
        buffer::{
            meta::{MetaCursor, MetaVideoCrop},
            ChunkFlags,
        },
        param::{
            format::{FormatProperties, MediaSubtype, MediaType},
            video::{VideoFormat, VideoInfoRaw},
            ParamType,
        },
        pod::{self, serialize::PodSerializer, ChoiceValue, Object, Pod, Property, Value},
        sys,
        utils::{Choice, ChoiceEnum, ChoiceFlags, Direction, Fraction, Id, Rectangle, SpaTypes},
    },
    stream::{StreamFlags, StreamRc, StreamState},
};
use std::{io::Cursor, os::fd::OwnedFd, thread};

const FAILED: Code = "screenOpenFailed";
/// The name of our captures in PipeWire.
pub const NAME: &str = "lazy-worker-screen";
/// The largest side of a picture, and of the image of a pointer.
const MAX_SIDE: u32 = 16_384;
const MAX_POINTER: u32 = 1024;

/// The image of the pointer: rows of red, green, blue and alpha.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pointer {
    pub width: u16,
    pub height: u16,
    /// The point of it that points.
    pub hot: (u16, u16),
    pub rgba: Vec<u8>,
}

pub enum Seen<'a> {
    /// A picture, in rows of `stride` bytes, each pixel blue, green, red and a byte that says nothing.
    Picture { width: u32, height: u32, stride: usize, pixels: &'a [u8] },
    /// The pointer has another image. One without size is hidden.
    Pointer(Pointer),
    /// The desktop ended it: the person stopped sharing, or the screen locked.
    Ended,
}

/// A running capture. Dropping it ends it.
pub struct Screencast {
    quit: pw::channel::Sender<()>,
    runner: Option<thread::JoinHandle<()>>,
}

impl Screencast {
    /// Takes the pictures of `node` over the connection `remote`, at most `rate` in a second, on a thread of its own.
    /// A screen that the desktop makes for the capture gets the `size` that is asked for.
    pub fn start(remote: OwnedFd, node: u32, rate: u32, size: Option<(u32, u32)>, take: impl FnMut(Seen) + Send + 'static) -> Result<Self, Code> {
        let (quit, asked) = pw::channel::channel();
        let runner = thread::Builder::new()
            .name("screencast".into())
            .spawn(move || {
                let take = std::rc::Rc::new(std::cell::RefCell::new(take));
                if let Err(error) = run(remote, node, rate, size, asked, take.clone()) {
                    eprintln!("lazy-worker: the pictures of the screen do not come: {error}");
                }
                (take.borrow_mut())(Seen::Ended);
            })
            .map_err(|_| FAILED)?;
        Ok(Self { quit, runner: Some(runner) })
    }
}

impl Drop for Screencast {
    fn drop(&mut self) {
        let _ = self.quit.send(());
        if let Some(runner) = self.runner.take() {
            let _ = runner.join();
        }
    }
}

type Take<F> = std::rc::Rc<std::cell::RefCell<F>>;

fn run<F: FnMut(Seen) + 'static>(remote: OwnedFd, node: u32, rate: u32, size: Option<(u32, u32)>, quit: pw::channel::Receiver<()>, take: Take<F>) -> Result<(), pw::Error> {
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main, None)?;
    let core = context.connect_fd_rc(remote, None)?;
    let _quit = quit.attach(main.loop_(), {
        let main = main.clone();
        move |()| main.quit()
    });
    let stream = StreamRc::new(core, NAME, properties! { *keys::NODE_NAME => NAME, *keys::MEDIA_TYPE => "Video", *keys::MEDIA_CATEGORY => "Capture", *keys::MEDIA_ROLE => "Screen" })?;
    let _listener = stream
        .add_local_listener_with_user_data((VideoInfoRaw::default(), 0u32))
        .state_changed({
            let main = main.clone();
            move |_, _, old, new| {
                if matches!(new, StreamState::Error(_)) || (new == StreamState::Unconnected && old != StreamState::Unconnected) {
                    main.quit();
                }
            }
        })
        .param_changed(|stream, (format, _), id, param| {
            let Some(param) = param.filter(|_| id == ParamType::Format.as_raw()) else { return };
            if format.parse(param).is_ok() {
                let (buffers, pointer, crop) = (bytes(buffers()), bytes(pointer_meta()), bytes(crop_meta()));
                let mut asked = [&buffers, &pointer, &crop].map(|one| Pod::from_bytes(one).expect("a pod of ours"));
                let _ = stream.update_params(&mut asked);
            }
        })
        .process(move |stream, (format, shown)| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            if let Some(pointer) = buffer.find_meta::<MetaCursor>().and_then(|meta| pointer(meta, shown)) {
                (take.borrow_mut())(Seen::Pointer(pointer));
            }
            let part = buffer.find_meta::<MetaVideoCrop>().map(|meta| meta.meta_region()).filter(|region| region.is_valid()).map(|region| (region.position(), region.size()));
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let (size, chunk) = (format.size(), data.chunk());
            let (offset, stride) = (chunk.offset() as usize, usize::try_from(chunk.stride()).unwrap_or(0));
            // A change of the pointer alone comes with no picture.
            if chunk.size() == 0 || chunk.flags().contains(ChunkFlags::CORRUPTED) || stride < size.width as usize * 4 {
                return;
            }
            let Some([left, top, width, height]) = shown_part((size.width, size.height), part.map(|(at, size)| [at.x, at.y, size.width as i32, size.height as i32])) else { return };
            let from = offset + top as usize * stride + left as usize * 4;
            // The last row ends with its last pixel.
            let length = stride * (height as usize - 1) + width as usize * 4;
            if let Some(pixels) = data.data().and_then(|bytes| bytes.get(from..from + length)) {
                (take.borrow_mut())(Seen::Picture { width, height, stride, pixels });
            }
        })
        .register()?;
    let wanted = bytes(picture(rate, size));
    stream.connect(Direction::Input, Some(node), StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS, &mut [Pod::from_bytes(&wanted).expect("a pod of ours")])?;
    main.run();
    Ok(())
}

fn bytes(object: Object) -> Vec<u8> {
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(object)).expect("memory takes it").0.into_inner()
}

/// The pictures that we take: four bytes a pixel, in memory, of any size or of this one.
fn picture(rate: u32, size: Option<(u32, u32)>) -> Object {
    let square = |side| Rectangle { width: side, height: side };
    let (usual, least, most) = match size.map(|(width, height)| Rectangle { width, height }) {
        Some(size) => (size, size, size),
        None => (Rectangle { width: 1280, height: 800 }, square(1), square(MAX_SIDE)),
    };
    pod::object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        pod::property!(FormatProperties::VideoFormat, Choice, Enum, Id, VideoFormat::BGRx, VideoFormat::BGRx, VideoFormat::BGRA),
        pod::property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            usual,
            least,
            most
        ),
        // The desktop sends one when something changed, so there is no rate but a highest one.
        pod::property!(FormatProperties::VideoFramerate, Fraction, Fraction { num: 0, denom: 1 }),
        pod::property!(
            FormatProperties::VideoMaxFramerate,
            Choice,
            Range,
            Fraction,
            Fraction { num: rate, denom: 1 },
            Fraction { num: 1, denom: 1 },
            Fraction { num: rate, denom: 1 }
        ),
    )
}

/// Buffers in memory that we can read, never in the memory of the graphics card.
fn buffers() -> Object {
    let kinds = (1 << sys::SPA_DATA_MemPtr) | (1 << sys::SPA_DATA_MemFd);
    let kinds = Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Flags { default: kinds, flags: vec![kinds] })));
    Object { type_: SpaTypes::ObjectParamBuffers.as_raw(), id: ParamType::Buffers.as_raw(), properties: vec![Property::new(sys::SPA_PARAM_BUFFERS_dataType, kinds)] }
}

/// The part of the picture that holds something: one of a window comes in a picture as large as the screen.
fn crop_meta() -> Object {
    Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![
            Property::new(sys::SPA_PARAM_META_type, Value::Id(Id(sys::SPA_META_VideoCrop))),
            Property::new(sys::SPA_PARAM_META_size, Value::Int(size_of::<sys::spa_meta_region>() as i32)),
        ],
    }
}

/// Left, top, width and height of what a picture shows: the part that came with it, never outside the picture.
fn shown_part(size: (u32, u32), part: Option<[i32; 4]>) -> Option<[u32; 4]> {
    let Some(part) = part else { return (size.0 > 0 && size.1 > 0).then_some([0, 0, size.0, size.1]) };
    let [left, top, width, height] = part.map(|side| u32::try_from(side).unwrap_or(0));
    let (left, top) = (left.min(size.0), top.min(size.1));
    let (width, height) = (width.min(size.0 - left), height.min(size.1 - top));
    (width > 0 && height > 0).then_some([left, top, width, height])
}

/// The pointer beside each picture, with room for its image.
fn pointer_meta() -> Object {
    let size = |side: u32| {
        let pixels = (side * side * 4) as usize;
        (size_of::<sys::spa_meta_cursor>() + size_of::<sys::spa_meta_bitmap>() + pixels) as i32
    };
    let room = Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: size(64), min: size(1), max: size(MAX_POINTER) })));
    let kind = Value::Id(Id(sys::SPA_META_Cursor));
    Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![Property::new(sys::SPA_PARAM_META_type, kind), Property::new(sys::SPA_PARAM_META_size, room)],
    }
}

/// The image of the pointer, when it is a new one.
fn pointer(meta: &MetaCursor, shown: &mut u32) -> Option<Pointer> {
    if meta.id() == 0 {
        // The pointer is not on this screen, or the program hides it.
        return (std::mem::replace(shown, 0) != 0).then(Pointer::default);
    }
    // An image comes only when it changed.
    let bitmap = meta.bitmap()?;
    *shown = meta.id();
    let size = bitmap.size();
    let (width, height) = (size.width as usize, size.height as usize);
    if size.width == 0 || size.height == 0 || size.width > MAX_POINTER || size.height > MAX_POINTER {
        return Some(Pointer::default());
    }
    let stride = usize::try_from(bitmap.stride()).ok().filter(|stride| *stride >= width * 4)?;
    let red_first = bitmap.format() == VideoFormat::RGBA;
    if !red_first && bitmap.format() != VideoFormat::BGRA {
        return None;
    }
    let mut rgba: Vec<u8> = bitmap.bitmap_data()?.chunks(stride).take(height).flat_map(|row| &row[..width * 4]).copied().collect();
    if !red_first {
        rgba.chunks_exact_mut(4).for_each(|pixel| pixel.swap(0, 2));
    }
    let hot = |at: i32, side: u32| at.clamp(0, side as i32 - 1) as u16;
    let hot = (hot(meta.hotspot().x, size.width), hot(meta.hotspot().y, size.height));
    Some(Pointer { width: size.width as u16, height: size.height as u16, hot, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_part_that_holds_something_is_taken() {
        assert_eq!(shown_part((1280, 800), None), Some([0, 0, 1280, 800]));
        assert_eq!(shown_part((1280, 800), Some([0, 0, 1213, 768])), Some([0, 0, 1213, 768]));
        assert_eq!(shown_part((1280, 800), Some([100, 700, 1213, 768])), Some([100, 700, 1180, 100]), "never outside the picture");
        assert_eq!(shown_part((1280, 800), Some([1280, 0, 10, 10])), None);
        assert_eq!(shown_part((0, 0), None), None);
    }
}
