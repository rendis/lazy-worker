use super::*;
use crate::platform::linux::screencast::Pointer;
use flate2::{Decompress, FlushDecompress};
use rfb::{answer, read, text, welcome, TILE};
use std::io::{Cursor, Read};
use zrle::Format;

/// Both ways of a connection: what the viewer sent, and what it hears.
struct Wire {
    said: Cursor<Vec<u8>>,
    heard: Vec<u8>,
}

impl Read for Wire {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.said.read(into)
    }
}

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.heard.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn picture(width: usize, height: usize, pixel: impl Fn(usize, usize) -> u32) -> Picture {
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| pixel(x, y)).collect();
    Picture { width, height, pixels: Arc::new(pixels), pointer: Arc::default() }
}

/// A screen with a flat part, some text of two colors, one of a few, and a photo.
fn screen(width: usize, height: usize) -> Picture {
    picture(width, height, |x, y| match x / TILE % 4 {
        0 => 0x00fa_faf8,
        1 => [0x0020_2020, 0x00ff_ffff][(x * 7 + y * 3) % 5 / 4],
        2 => [1, 2, 0x00aa_bbcc, 0x0011_2233, 5, 6, 7][(x + y) % 7],
        _ => ((x * 40_503) ^ (y * 2_654_435)) as u32 & 0x00ff_ffff,
    })
}

const CHALLENGE: [u8; 16] = *b"0123456789abcdef";

fn meet(version: &[u8; 12], rest: &[&[u8]]) -> (std::io::Result<()>, Vec<u8>) {
    let mut wire = Wire { said: Cursor::new([&version[..]].iter().chain(rest).flat_map(|part| part.to_vec()).collect()), heard: Vec::new() };
    let met = welcome(&mut wire, "aB3dE6gH", CHALLENGE, "Ubuntu", &screen(300, 200));
    (met, wire.heard)
}

#[test]
fn a_viewer_gets_in_with_the_password_of_the_link_only() {
    let right = answer("aB3dE6gH", CHALLENGE);
    // What OpenSSL gives for the same key.
    assert_eq!(right.iter().map(|byte| format!("{byte:02x}")).collect::<String>(), "fc70a13881edbabeb3f22192bb4d0525");
    // Screen Sharing of macOS speaks the oldest version, and the others the newest.
    for (version, rest) in [(b"RFB 003.003\n", vec![&right[..], &[1]]), (b"RFB 003.008\n", vec![&[2], &right[..], &[1]])] {
        let (met, heard) = meet(version, &rest);
        met.unwrap();
        assert!(heard.ends_with(b"\0\0\0\x06Ubuntu"));
        let hello = &heard[heard.len() - 10 - 20..];
        assert_eq!(hello[..4], [1, 44, 0, 200]);
    }
    let wrong = answer("aB3dE6gX", CHALLENGE);
    let (met, heard) = meet(b"RFB 003.008\n", &[&[2], &wrong[..], &[1]]);
    assert_eq!(met.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    assert!(heard.ends_with(&[0, 0, 0, 1]), "it hears the refusal, and nothing of the screen");
    // None asked for a way in without a password.
    assert!(meet(b"RFB 003.008\n", &[&[1], &[1]]).0.is_err());
    assert!(meet(b"HTTP/1.1 GET", &[]).0.is_err());
}

#[test]
fn what_a_viewer_sends_is_read_within_bounds() {
    let mut said = Cursor::new([&[4, 1, 0, 0, 0, 0, 0xff, 0x0d][..], &[5, 1, 1, 0, 0, 9], &[3, 0, 0, 0, 0, 0, 0, 5, 0, 5], &[2, 0, 0, 2, 0, 0, 0, 16, 0xff, 0xff, 0xff, 0x11], &[6, 0, 0, 0, 0, 0, 0, 2, b'a', 0xf1]].concat());
    assert_eq!(read(&mut said).unwrap(), Message::Key { symbol: 0xff0d, down: true });
    assert_eq!(read(&mut said).unwrap(), Message::Pointer { buttons: 1, x: 256, y: 9 });
    assert_eq!(read(&mut said).unwrap(), Message::Update { all: true });
    assert_eq!(read(&mut said).unwrap(), Message::Encodings(vec![16, -239]));
    assert_eq!(read(&mut said).unwrap(), Message::Text("añ".into()));
    // Too long, too many, a palette, or no message at all.
    for bad in [&[6, 0, 0, 0, 0xff, 0, 0, 0][..], &[2, 0, 0xff, 0xff], &[99], &[0, 0, 0, 0, 8, 8, 0, 0, 0, 7, 0, 7, 0, 3, 0, 3, 6, 0, 0, 0]] {
        assert_eq!(read(&mut Cursor::new(bad)).unwrap_err().kind(), std::io::ErrorKind::InvalidData, "{bad:?}");
    }
    assert_eq!(text("añ").unwrap(), [3, 0, 0, 0, 0, 0, 0, 2, b'a', 0xf1]);
    assert_eq!(text("日本"), None);
}

/// A viewer that keeps the picture it is sent.
struct Viewer {
    pixels: Vec<u32>,
    width: usize,
    inflate: Decompress,
    areas: usize,
}

impl Viewer {
    fn new(picture: &Picture) -> Self {
        Self { pixels: vec![0; picture.width * picture.height], width: picture.width, inflate: Decompress::new(true), areas: 0 }
    }

    /// Reads one update whose areas are in ZRLE, for pixels of the format of the screen.
    fn read(&mut self, message: &[u8]) {
        assert_eq!(message[0], 0);
        self.areas = u16::from_be_bytes([message[2], message[3]]).into();
        let mut rest = &message[4..];
        for _ in 0..self.areas {
            let number = |at: usize| usize::from(u16::from_be_bytes([rest[at], rest[at + 1]]));
            let (x, y, width, height) = (number(0), number(2), number(4), number(6));
            assert_eq!(i32::from_be_bytes(rest[8..12].try_into().unwrap()), 16);
            let length = u32::from_be_bytes(rest[12..16].try_into().unwrap()) as usize;
            let mut plain = Vec::with_capacity(width * height * 4 + 4096);
            self.inflate.decompress_vec(&rest[16..16 + length], &mut plain, FlushDecompress::Sync).unwrap();
            rest = &rest[16 + length..];
            let mut plain = &plain[..];
            for top in (y..y + height).step_by(TILE) {
                for left in (x..x + width).step_by(TILE) {
                    let (wide, high) = (TILE.min(x + width - left), TILE.min(y + height - top));
                    plain = self.tile(plain, left, top, wide, high);
                }
            }
            assert!(plain.is_empty());
        }
        assert!(rest.is_empty());
    }

    fn tile<'a>(&mut self, mut from: &'a [u8], left: usize, top: usize, width: usize, height: usize) -> &'a [u8] {
        let mut take = |count: usize| {
            let (taken, rest) = from.split_at(count);
            from = rest;
            taken
        };
        let color = |bytes: &[u8]| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]);
        let kind = usize::from(take(1)[0]);
        let palette: Vec<u32> = (0..kind).map(|_| color(take(3))).collect();
        let bits = match kind {
            0 | 1 => 0,
            2 => 1,
            3 | 4 => 2,
            _ => 4,
        };
        for y in top..top + height {
            let row: Vec<u32> = match kind {
                0 => (0..width).map(|_| color(take(3))).collect(),
                1 => vec![palette[0]; width],
                _ => {
                    let bytes = take((width * bits).div_ceil(8));
                    (0..width).map(|x| palette[usize::from(bytes[x * bits / 8] >> (8 - bits - x * bits % 8) & ((1 << bits) - 1))]).collect()
                }
            };
            self.pixels[y * self.width + left..][..width].copy_from_slice(&row);
        }
        from
    }
}

#[test]
fn a_viewer_sees_each_change_and_only_the_changes() {
    // Sides that are no whole number of squares.
    let first = screen(1000, 330);
    let mut painter = Painter::new(&first);
    painter.set_encodings(vec![16, -223]);
    let mut viewer = Viewer::new(&first);
    let whole = painter.paint(&first).unwrap().unwrap();
    viewer.read(&whole);
    assert_eq!(viewer.pixels, *first.pixels);
    assert!(whole.len() < 1000 * 330 * 3 / 2, "{}", whole.len());
    // The same picture again sends nothing.
    assert_eq!(painter.paint(&first).unwrap(), None);
    assert_eq!(painter.paint(&Picture { pixels: Arc::new(first.pixels.to_vec()), ..first.clone() }).unwrap(), None);
    // Two squares side by side and one far away.
    let mut pixels = first.pixels.to_vec();
    for (x, y) in [(70, 10), (130, 10), (999, 329)] {
        pixels[y * 1000 + x] ^= 0x00ff_00ff;
    }
    let second = Picture { pixels: Arc::new(pixels), ..first.clone() };
    let some = painter.paint(&second).unwrap().unwrap();
    viewer.read(&some);
    assert_eq!(viewer.pixels, *second.pixels);
    assert_eq!(viewer.areas, 2);
    assert!(some.len() < whole.len() / 10);
    // The viewer that asks for everything gets it.
    painter.send_all();
    viewer.read(&painter.paint(&second).unwrap().unwrap());
    assert_eq!(viewer.areas, 1);
}

#[test]
fn a_screen_that_changes_its_size_says_so_first() {
    let (small, big) = (screen(128, 64), screen(192, 128));
    let mut painter = Painter::new(&small);
    painter.set_encodings(vec![16, -223]);
    painter.paint(&small).unwrap();
    let message = painter.paint(&big).unwrap().unwrap();
    assert_eq!(message[..16], [0, 0, 0, 2, 0, 0, 0, 0, 0, 192, 0, 128, 0xff, 0xff, 0xff, 0x21]);
    let mut fixed = Painter::new(&small);
    fixed.set_encodings(vec![16]);
    assert!(fixed.paint(&big).is_err());
}

#[test]
fn a_pixel_goes_in_the_format_of_the_viewer() {
    let wire = |bits: u8, depth: u8, big: u8, max: [u8; 3], shift: [u8; 3]| Format::read([bits, depth, big, 1, 0, max[0], 0, max[1], 0, max[2], shift[0], shift[1], shift[2], 0, 0, 0]);
    let written = |format: Format, pixel: u32| {
        let mut out = Vec::new();
        format.write(pixel, &mut out);
        out
    };
    let swapped = wire(32, 24, 1, [255; 3], [0, 8, 16]).unwrap();
    assert_eq!(written(swapped, 0x0011_2233), [0, 0x33, 0x22, 0x11]);
    // The thousands of colors of the older viewers.
    let short = wire(16, 16, 0, [31, 63, 31], [11, 5, 0]).unwrap();
    assert_eq!(written(short, 0x00ff_0000), [0x00, 0xf8]);
    assert_eq!(written(short, 0x00ff_ffff), [0xff, 0xff]);
    assert_eq!(Format::read(Format::OURS.bytes()), Some(Format::OURS));
    // The format of Screen Sharing of macOS, whose compressed pixels have three bytes too.
    assert_eq!(wire(32, 32, 0, [255; 3], [16, 8, 0]).unwrap().short(), (0, 3));
    assert_eq!(wire(32, 24, 0, [255; 3], [24, 16, 8]).unwrap().short(), (1, 3));
    // Colors that do not fit, or that are no run of bits.
    assert_eq!(wire(16, 16, 0, [255; 3], [16, 8, 0]), None);
    assert_eq!(wire(32, 24, 0, [200; 3], [16, 8, 0]), None);
    assert_eq!(wire(24, 24, 0, [255; 3], [16, 8, 0]), None);
}

#[test]
fn the_pointer_goes_as_an_image_with_its_shape() {
    let mut picture = screen(64, 64);
    let mut painter = Painter::new(&picture);
    painter.set_encodings(vec![0, -239]);
    painter.paint(&picture).unwrap();
    let pixel = |alpha: u8| [0x11, 0x22, 0x33, alpha];
    picture.pointer = Arc::new(Pointer { width: 2, height: 1, hot: (1, 0), rgba: [pixel(255), pixel(0)].concat() });
    let message = painter.paint(&picture).unwrap().unwrap();
    assert_eq!(message, [0, 0, 0, 1, 0, 1, 0, 0, 0, 2, 0, 1, 0xff, 0xff, 0xff, 0x11, 0x33, 0x22, 0x11, 0, 0x33, 0x22, 0x11, 0, 0b1000_0000]);
}

#[test]
fn a_letter_of_no_key_goes_by_its_code() {
    let keys = by_code('ñ', &HashSet::from([SHIFT, 0x41]));
    assert_eq!(keys[0], (SHIFT, false));
    assert_eq!(keys.last(), Some(&(SHIFT, true)));
    let pressed: Vec<i32> = keys.iter().filter(|(_, down)| *down).map(|(key, _)| *key).collect();
    assert_eq!(pressed, [CONTROL, SHIFT, 0x75, 0x66, 0x31, 0x20, SHIFT]);
    // Nothing stays down that was not.
    for key in [CONTROL, 0x75, 0x66, 0x31, 0x20] {
        assert_eq!(keys.iter().filter(|(other, down)| *other == key && *down).count(), keys.iter().filter(|(other, down)| *other == key && !down).count());
    }
}

#[test]
fn the_password_is_new_and_reaches_the_viewer_hidden() {
    assert!(password().len() == 8 && password().bytes().all(|byte| byte.is_ascii_alphanumeric()));
    assert_eq!(encrypted("Encrypted password: mc+Va6/v2A=="), Some("mc+Va6/v2A=="));
    for bad in ["Encrypted password: ", "Encrypted password: a&b", "Enter the password you want to encrypt: x"] {
        assert_eq!(encrypted(bad), None, "{bad}");
    }
    let seen = SeenScreen { name: "Oficina\npassword=x", user: "ana", password: Some("aB3dE6gH"), port: 5123 };
    let text = connection(&seen, Some("mc+Va6/v2A=="));
    assert!(text.starts_with("[remmina]\nname=Oficina\\npassword=x\nprotocol=VNC\nserver=127.0.0.1:5123\n"), "{text}");
    assert!(text.contains("\npassword=mc+Va6/v2A==\n") && !text.contains("aB3dE6gH"));
}

/// Needs a desktop where the person allowed the screen: `cargo test the_desktop_shows_itself -- --ignored`.
#[test]
#[ignore = "needs a desktop session, and the person to allow it once"]
fn the_desktop_shows_itself_and_takes_the_pointer() {
    if !Desktop.status().on {
        Desktop.enable().unwrap();
    }
    let live = live().unwrap();
    let (turn, picture) = live.board.after(0, FIRST).unwrap().unwrap();
    eprintln!("{}x{} {:?}", picture.width, picture.height, live.session.shown);
    assert!(picture.pixels.iter().any(|pixel| *pixel != picture.pixels[0]));
    let mut held = Held::default();
    for at in 0..5u16 {
        held.pointer(&live.session, &live.board, 0, 200 + at * 40, 300).unwrap();
        thread::sleep(Duration::from_millis(100));
    }
    assert!(live.board.now.lock().unwrap().turn > turn);
    let moved = live.board.after(0, FIRST).unwrap().unwrap().1;
    assert!(moved.pointer.width > 0, "the image of the pointer comes apart");
}
