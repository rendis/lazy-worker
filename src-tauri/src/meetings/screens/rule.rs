//! Which frames of a meeting window become pictures: shared content, and nothing else. Two answers of the platform
//! decide, and both are untrusted data: the model's analysis of the frame (is there shared content, where, are there
//! people in it) and the face gate on the cut (`Command::Screen`). Anything that is not a clear yes drops the frame
//! and never keeps part of it: no answer, content that is not shared, people in it, a box that is not a box, a face
//! or a doubtful score of one, a gate that could not look. The model's "people" is one more reason to drop and never a
//! reason to keep.

use crate::platform::meeting_screen::{Analysis, Rect};

/// The smallest shared area that is a picture: a smaller box is a thumbnail, a toolbar, or a wrong box.
pub const MIN_WIDTH: f32 = 0.25;
pub const MIN_HEIGHT: f32 = 0.20;
/// A face with at least this score drops the frame. The detector's usual bar is 0.6 to 0.9; this is the low band of
/// "maybe a face", where a picture of a person is worse than a lost slide.
pub const FACE_FLOOR: f32 = 0.3;

/// Why a frame was dropped. For tests and counters, never shown, and never holds content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    NoAnswer,
    NotShared,
    People,
    BadBox,
    Face,
    NoGate,
}

impl Dropped {
    /// A fixed word for the dev-only diagnostics.
    pub fn code(self) -> &'static str {
        match self {
            Dropped::NoAnswer => "no_answer",
            Dropped::NotShared => "not_shared",
            Dropped::People => "people",
            Dropped::BadBox => "bad_box",
            Dropped::Face => "face",
            Dropped::NoGate => "no_gate",
        }
    }
}

/// The area to cut, from the model's answer. The box is checked as data from outside: finite, inside the window and big enough.
pub fn shared_area(answer: Option<&Analysis>) -> Result<Rect, Dropped> {
    let answer = answer.ok_or(Dropped::NoAnswer)?;
    if !answer.shared {
        return Err(Dropped::NotShared);
    }
    if answer.people {
        return Err(Dropped::People);
    }
    let rect = answer.rect.ok_or(Dropped::BadBox)?;
    let inside = [rect.x, rect.y, rect.w, rect.h].iter().all(|n| n.is_finite())
        && rect.x >= 0.0
        && rect.y >= 0.0
        && rect.right() <= 1.0 + 1e-4
        && rect.bottom() <= 1.0 + 1e-4;
    if inside && rect.w >= MIN_WIDTH && rect.h >= MIN_HEIGHT {
        Ok(rect)
    } else {
        Err(Dropped::BadBox)
    }
}

/// The face gate: `Ok` only for an answer with no face, even a doubtful one. No answer is no gate, and no gate is no picture.
pub fn faces_clear(scores: Option<&[f32]>) -> Result<(), Dropped> {
    let scores = scores.ok_or(Dropped::NoGate)?;
    if scores.iter().any(|score| !score.is_finite() || *score >= FACE_FLOOR) {
        return Err(Dropped::Face);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(shared: bool, people: bool, rect: Option<Rect>) -> Analysis {
        Analysis { shared, people, rect }
    }

    #[test]
    fn a_clear_answer_gives_the_box_and_anything_else_drops_the_frame() {
        let slide = Rect::new(0.05, 0.22, 0.9, 0.76);
        assert_eq!(shared_area(Some(&answer(true, false, Some(slide)))), Ok(slide));
        assert_eq!(shared_area(None), Err(Dropped::NoAnswer));
        assert_eq!(shared_area(Some(&answer(false, false, Some(slide)))), Err(Dropped::NotShared));
        assert_eq!(shared_area(Some(&answer(true, true, Some(slide)))), Err(Dropped::People));
        assert_eq!(shared_area(Some(&answer(true, false, None))), Err(Dropped::BadBox));
    }

    #[test]
    fn a_box_that_is_not_inside_the_window_or_is_too_small_or_not_a_number_is_dropped() {
        for rect in [
            Rect::new(0.5, 0.5, 0.6, 0.4),
            Rect::new(-0.1, 0.0, 0.5, 0.5),
            Rect::new(0.1, 0.1, 0.1, 0.5),
            Rect::new(0.1, 0.1, 0.5, 0.1),
            Rect::new(f32::NAN, 0.0, 0.5, 0.5),
            Rect::new(0.0, 0.0, f32::INFINITY, 0.5),
        ] {
            assert_eq!(shared_area(Some(&answer(true, false, Some(rect)))), Err(Dropped::BadBox), "{rect:?}");
        }
    }

    #[test]
    fn any_face_even_a_doubtful_one_or_no_gate_drops_the_frame() {
        assert_eq!(faces_clear(Some(&[])), Ok(()));
        assert_eq!(faces_clear(Some(&[0.05, 0.29])), Ok(()));
        assert_eq!(faces_clear(Some(&[0.05, FACE_FLOOR])), Err(Dropped::Face));
        assert_eq!(faces_clear(Some(&[0.95])), Err(Dropped::Face));
        assert_eq!(faces_clear(Some(&[f32::NAN])), Err(Dropped::Face));
        assert_eq!(faces_clear(None), Err(Dropped::NoGate));
    }
}
