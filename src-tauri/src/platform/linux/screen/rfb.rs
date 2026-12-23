//! The server side of RFB (RFC 6143), the protocol of the screen viewers: one connection over any stream. It sends only
//! the parts of the screen that changed, when the viewer asks, so a slow link gets fewer pictures and never old ones.

use super::zrle::{Format, Zrle};
use crate::platform::linux::screencast::Pointer;
use des::{
    cipher::{Block, BlockCipherEncrypt, KeyInit},
    Des,
};
use std::{
    io::{self, Read, Write},
    sync::Arc,
};

/// The side of the squares that are compared, which are those of ZRLE.
pub const TILE: usize = 64;
const RAW: i32 = 0;
const ZRLE: i32 = 16;
const POINTER: i32 = -239;
const SIZE: i32 = -223;
const MAX_ENCODINGS: u16 = 256;
/// The longest text that a viewer may put in the clipboard.
const MAX_TEXT: usize = 1 << 20;

/// The screen as it is now.
#[derive(Clone, Default)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// One number a pixel, `0x??RRGGBB`.
    pub pixels: Arc<Vec<u32>>,
    pub pointer: Arc<Pointer>,
}

/// What a viewer sends once it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Format(Format),
    Encodings(Vec<i32>),
    /// It wants what changed, or everything.
    Update { all: bool },
    Key { symbol: u32, down: bool },
    Pointer { buttons: u8, x: u16, y: u16 },
    Text(String),
}

fn invalid(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn array<const N: usize>(from: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Says hello, checks the password, and tells the screen. The password is not what protects the screen, which only comes
/// over the link of a device that may see it: the viewer of macOS takes no screen without one.
pub fn welcome(stream: &mut (impl Read + Write), password: &str, challenge: [u8; 16], name: &str, picture: &Picture) -> io::Result<()> {
    stream.write_all(b"RFB 003.008\n")?;
    let old = match &array::<12>(stream)? {
        b"RFB 003.003\n" => true,
        b"RFB 003.007\n" | b"RFB 003.008\n" => false,
        // The number that macOS gives itself with another server.
        b"RFB 003.889\n" => false,
        _ => return Err(invalid("version")),
    };
    if old {
        stream.write_all(&2u32.to_be_bytes())?;
    } else {
        stream.write_all(&[1, 2])?;
        if array::<1>(stream)? != [2] {
            return Err(invalid("security"));
        }
    }
    stream.write_all(&challenge)?;
    if array::<16>(stream)? != answer(password, challenge) {
        stream.write_all(&1u32.to_be_bytes())?;
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "password"));
    }
    stream.write_all(&0u32.to_be_bytes())?;
    // Whether others may stay. They may.
    array::<1>(stream)?;
    let mut hello = Vec::new();
    hello.extend(side(picture.width)?.to_be_bytes());
    hello.extend(side(picture.height)?.to_be_bytes());
    hello.extend(Format::OURS.bytes());
    hello.extend((name.len() as u32).to_be_bytes());
    hello.extend(name.as_bytes());
    stream.write_all(&hello)
}

fn side(length: usize) -> io::Result<u16> {
    u16::try_from(length).map_err(|_| invalid("size"))
}

/// What a viewer answers to the challenge: DES with the password as its key, each byte of it with its bits turned around.
pub fn answer(password: &str, challenge: [u8; 16]) -> [u8; 16] {
    let mut key = [0u8; 8];
    for (into, byte) in key.iter_mut().zip(password.bytes()) {
        *into = byte.reverse_bits();
    }
    let des = Des::new(&key.into());
    let mut answer = challenge;
    for half in answer.chunks_exact_mut(8) {
        let mut block = Block::<Des>::try_from(&*half).expect("eight bytes");
        des.encrypt_block(&mut block);
        half.copy_from_slice(&block);
    }
    answer
}

/// Reads the next message.
pub fn read(from: &mut impl Read) -> io::Result<Message> {
    match array::<1>(from)?[0] {
        0 => {
            let bytes = array::<19>(from)?;
            Format::read(bytes[3..].try_into().expect("sixteen bytes")).map(Message::Format).ok_or_else(|| invalid("format"))
        }
        2 => {
            let [_, a, b] = array(from)?;
            let count = u16::from_be_bytes([a, b]);
            if count > MAX_ENCODINGS {
                return Err(invalid("encodings"));
            }
            (0..count).map(|_| array(from).map(i32::from_be_bytes)).collect::<io::Result<_>>().map(Message::Encodings)
        }
        3 => array::<9>(from).map(|bytes| Message::Update { all: bytes[0] == 0 }),
        4 => {
            let [down, _, _, a, b, c, d] = array(from)?;
            Ok(Message::Key { symbol: u32::from_be_bytes([a, b, c, d]), down: down != 0 })
        }
        5 => {
            let [buttons, a, b, c, d] = array(from)?;
            Ok(Message::Pointer { buttons, x: u16::from_be_bytes([a, b]), y: u16::from_be_bytes([c, d]) })
        }
        6 => {
            let [_, _, _, a, b, c, d] = array(from)?;
            let length = u32::from_be_bytes([a, b, c, d]) as usize;
            if length > MAX_TEXT {
                return Err(invalid("text"));
            }
            let mut text = vec![0; length];
            from.read_exact(&mut text)?;
            // The protocol has only the letters of Latin-1, where each byte is its number.
            Ok(Message::Text(text.into_iter().map(char::from).collect()))
        }
        _ => Err(invalid("message")),
    }
}

/// A text for the clipboard of the viewer, or nothing when the protocol cannot write its letters.
pub fn text(text: &str) -> Option<Vec<u8>> {
    let letters: Vec<u8> = text.chars().map(|letter| u8::try_from(u32::from(letter)).ok()).collect::<Option<_>>()?;
    let length = u32::try_from(letters.len()).ok().filter(|length| *length as usize <= MAX_TEXT)?;
    let mut message = vec![3, 0, 0, 0];
    message.extend(length.to_be_bytes());
    message.extend(letters);
    Some(message)
}

/// What a viewer has, and how it wants the rest.
pub struct Painter {
    format: Format,
    encodings: Vec<i32>,
    zrle: Zrle,
    sent: Picture,
    /// It has nothing yet, or asked for everything.
    all: bool,
}

/// A part of the screen, from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Painter {
    /// `picture` is the one whose size the viewer was told.
    pub fn new(picture: &Picture) -> Self {
        let sent = Picture { pixels: Arc::default(), pointer: Arc::default(), ..*picture };
        Self { format: Format::OURS, encodings: vec![RAW], zrle: Zrle::new(), sent, all: true }
    }

    pub fn set_format(&mut self, format: Format) {
        self.format = format;
        self.all = true;
    }

    pub fn set_encodings(&mut self, encodings: Vec<i32>) {
        self.encodings = encodings;
        // The viewer may only now take the image of the pointer.
        self.sent.pointer = Arc::default();
    }

    pub fn send_all(&mut self) {
        self.all = true;
    }

    /// The message with what changed, or nothing when nothing did.
    pub fn paint(&mut self, picture: &Picture) -> io::Result<Option<Vec<u8>>> {
        let takes = |encoding: i32| self.encodings.contains(&encoding);
        let mut message = vec![0, 0, 0, 0];
        let mut count: u16 = 0;
        let mut head = |message: &mut Vec<u8>, area: Area, encoding: i32| -> io::Result<()> {
            for number in [area.x, area.y, area.width, area.height] {
                message.extend(side(number)?.to_be_bytes());
            }
            message.extend(encoding.to_be_bytes());
            count += 1;
            Ok(())
        };
        if (picture.width, picture.height) != (self.sent.width, self.sent.height) {
            if !takes(SIZE) {
                return Err(invalid("the viewer cannot change its size"));
            }
            head(&mut message, Area { x: 0, y: 0, width: picture.width, height: picture.height }, SIZE)?;
            self.all = true;
        }
        if takes(POINTER) && picture.pointer != self.sent.pointer {
            let pointer = &picture.pointer;
            let area = Area { x: pointer.hot.0.into(), y: pointer.hot.1.into(), width: pointer.width.into(), height: pointer.height.into() };
            head(&mut message, area, POINTER)?;
            image(&mut message, pointer, &self.format);
        }
        let changed = match self.all {
            true => vec![Area { x: 0, y: 0, width: picture.width, height: picture.height }],
            false => changes(&self.sent, picture),
        };
        let zrle = takes(ZRLE);
        for area in changed.into_iter().filter(|area| area.width > 0 && area.height > 0) {
            head(&mut message, area, if zrle { ZRLE } else { RAW })?;
            if zrle {
                self.zrle.write(&mut message, picture, area, &self.format)?;
            } else {
                for row in area.y..area.y + area.height {
                    let start = row * picture.width + area.x;
                    picture.pixels[start..start + area.width].iter().for_each(|pixel| self.format.write(*pixel, &mut message));
                }
            }
        }
        self.sent = picture.clone();
        self.all = false;
        message[2..4].copy_from_slice(&count.to_be_bytes());
        Ok((count > 0).then_some(message))
    }
}

/// The image of the pointer in the format of the viewer, then one bit a pixel: whether it is seen.
fn image(message: &mut Vec<u8>, pointer: &Pointer, format: &Format) {
    for pixel in pointer.rgba.chunks_exact(4) {
        format.write(u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]), message);
    }
    if pointer.width == 0 {
        return;
    }
    for row in pointer.rgba.chunks_exact(usize::from(pointer.width) * 4) {
        let seen: Vec<bool> = row.chunks_exact(4).map(|pixel| pixel[3] >= 128).collect();
        message.extend(seen.chunks(8).map(|eight| eight.iter().enumerate().fold(0, |byte, (at, seen)| byte | u8::from(*seen) << (7 - at))));
    }
}

/// The squares that differ between two pictures of one size, those side by side as one.
fn changes(before: &Picture, after: &Picture) -> Vec<Area> {
    let mut found: Vec<Area> = Vec::new();
    if Arc::ptr_eq(&before.pixels, &after.pixels) {
        return found;
    }
    for y in (0..after.height).step_by(TILE) {
        let height = TILE.min(after.height - y);
        let mut open = false;
        for x in (0..after.width).step_by(TILE) {
            let width = TILE.min(after.width - x);
            let differs = (y..y + height).any(|row| {
                let start = row * after.width + x;
                before.pixels[start..start + width] != after.pixels[start..start + width]
            });
            match found.last_mut().filter(|_| open && differs) {
                Some(area) => area.width += width,
                None if differs => found.push(Area { x, y, width, height }),
                None => {}
            }
            open = differs;
        }
    }
    found
}
