//! Reading text in a part of a window with Tesseract, a program of the system. The picture goes through its standard
//! input and never to a file.

use crate::platform::meeting_screen::{Rect, Text};
use image::{imageops, GrayImage, RgbaImage};
use std::{
    io::{Read, Write},
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

/// A reading that takes longer is given up.
const LONGEST: Duration = Duration::from_secs(10);
/// Letters over a video are white: what is darker than this is its background.
const WHITE: u8 = 165;
/// How far around a letter its background is measured, in pixels of the larger picture.
const AROUND: f32 = 21.0;
/// How much larger the letters become: those of a window are smaller than what Tesseract learned. At twice their size, the
/// address of a dark browser comes in pieces.
const LARGER: u32 = 3;
/// A letter that differs this much from its background is as clear as black on white. A browser writes a part of the
/// address in a pale grey.
const CLEAR: u32 = 96;
/// A word that Tesseract is less sure of is noise (of 100).
const SURE: f32 = 30.0;

/// How the words are drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Drawn {
    /// White over anything, as the names on a video.
    White,
    /// Dark on light or light on dark, as the bars of a window.
    Bars,
}

impl Drawn {
    /// A name may be in Spanish. An address needs no accents, and one language takes half the time.
    fn languages(self) -> &'static str {
        match self {
            Self::White => "spa+eng",
            Self::Bars => "eng",
        }
    }
}

/// The lines of text in `part` of a window, with their places in the window. None when there is nothing to read with.
pub fn read(window: &RgbaImage, part: Rect, drawn: Drawn) -> Option<Vec<Text>> {
    let (width, height) = (window.width() as f32, window.height() as f32);
    let (x, y) = ((part.x * width) as u32, (part.y * height) as u32);
    let cut = imageops::crop_imm(window, x, y, (part.w * width) as u32, (part.h * height) as u32).to_image();
    if cut.width() == 0 || cut.height() == 0 {
        return Some(Vec::new());
    }
    let mut gray = imageops::grayscale(&cut);
    gray = imageops::resize(&gray, cut.width() * LARGER, cut.height() * LARGER, imageops::FilterType::CatmullRom);
    match drawn {
        Drawn::White => gray.pixels_mut().for_each(|pixel| pixel.0[0] = if pixel.0[0] > WHITE { 0 } else { 255 }),
        Drawn::Bars => {
            let around = imageops::fast_blur(&gray, AROUND);
            for (pixel, around) in gray.pixels_mut().zip(around.pixels()) {
                pixel.0[0] = 255 - (u32::from(pixel.0[0].abs_diff(around.0[0])) * 255 / CLEAR).min(255) as u8;
            }
        }
    }
    let table = tesseract(&gray, drawn.languages())?;
    let place = |[left, top, wide, high]: [f32; 4]| {
        let larger = LARGER as f32;
        Rect::new((x as f32 + left / larger) / width, (y as f32 + top / larger) / height, wide / larger / width, high / larger / height)
    };
    Some(lines(&table).into_iter().map(|(text, pixels)| Text { text, rect: place(pixels) }).collect())
}

fn tesseract(picture: &GrayImage, languages: &str) -> Option<String> {
    let mut child = crate::spawn::command("/usr/bin/tesseract")
        // Text with no order, as a window has it, answered as a table.
        .args(["stdin", "stdout", "-l", languages, "--psm", "11", "tsv"])
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (mut input, mut output) = (child.stdin.take()?, child.stdout.take()?);
    let mut bytes = format!("P5\n{} {}\n255\n", picture.width(), picture.height()).into_bytes();
    bytes.extend_from_slice(picture.as_raw());
    thread::spawn(move || drop(input.write_all(&bytes)));
    let answer = thread::spawn(move || {
        let mut text = String::new();
        output.read_to_string(&mut text).ok().map(|_| text)
    });
    let started = Instant::now();
    while started.elapsed() < LONGEST {
        match child.try_wait() {
            Ok(Some(status)) => return answer.join().ok().flatten().filter(|_| status.success()),
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

/// The lines of a table of Tesseract: the words with the same block, paragraph and line, and the box around them.
fn lines(table: &str) -> Vec<(String, [f32; 4])> {
    let mut found: Vec<([&str; 3], String, [f32; 4])> = Vec::new();
    for row in table.lines().skip(1) {
        let fields: Vec<&str> = row.split('\t').collect();
        let [_, _, block, paragraph, line, _, left, top, width, height, sure, word] = fields[..] else { continue };
        let (word, number) = (word.trim(), |field: &str| field.parse::<f32>().unwrap_or(0.0));
        if word.is_empty() || number(sure) < SURE {
            continue;
        }
        let (key, [x, y, w, h]) = ([block, paragraph, line], [left, top, width, height].map(number));
        match found.last_mut().filter(|(last, ..)| *last == key) {
            Some((_, text, place)) => {
                let (right, bottom) = ((place[0] + place[2]).max(x + w), (place[1] + place[3]).max(y + h));
                let (left, top) = (place[0].min(x), place[1].min(y));
                *place = [left, top, right - left, bottom - top];
                text.push(' ');
                text.push_str(word);
            }
            None => found.push((key, word.to_owned(), [x, y, w, h])),
        }
    }
    found.into_iter().map(|(_, text, place)| (text, place)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_a_line_come_together_and_noise_goes() {
        let table = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
            4\t1\t1\t1\t1\t0\t10\t20\t200\t30\t-1\t\n\
            5\t1\t1\t1\t1\t1\t10\t20\t80\t30\t96.1\tLaura\n\
            5\t1\t1\t1\t1\t2\t100\t22\t110\t30\t91\tMéndez\n\
            5\t1\t2\t1\t1\t1\t300\t20\t9\t9\t12\t~\n\
            5\t1\t3\t1\t1\t1\t10\t90\t50\t30\t80\tHost\n";
        assert_eq!(lines(table), vec![("Laura Méndez".to_owned(), [10.0, 20.0, 200.0, 32.0]), ("Host".to_owned(), [10.0, 90.0, 50.0, 30.0])]);
        assert!(lines("").is_empty());
    }

    /// The bars of Firefox on Ubuntu 26.04, light and dark, with the address of a call in its pale grey.
    #[test]
    #[ignore = "needs Tesseract"]
    fn the_pale_address_of_a_browser_is_read() {
        let browsers: [(&[u8], &str); 2] = [(include_bytes!("firefox.png"), "abc-defg-hij"), (include_bytes!("firefox-dark.png"), "qqq-zzzz-www")];
        for (bars, room) in browsers {
            let bars = image::load_from_memory(bars).unwrap().to_rgba8();
            let started = Instant::now();
            let read = read(&bars, Rect::new(0.0, 0.0, 1.0, 1.0), Drawn::Bars).unwrap();
            println!("{room}: {:?}", started.elapsed());
            let lines: Vec<String> = read.into_iter().map(|line| line.text).collect();
            let shown = super::super::page::call(super::super::page::Expected::Page, &lines).unwrap_or_else(|| panic!("{lines:?}"));
            assert_eq!(shown.layout, crate::platform::meeting_screen::Layout::Meet);
            assert!(shown.room.as_ref().is_some_and(|read| super::super::page::same_room(read, room)), "{shown:?}");
        }
    }
}
