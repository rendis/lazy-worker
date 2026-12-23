//! In-memory transcription with the pinned Cohere Metal backend.

use crate::words::{Recognition, Word};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr::{self, NonNull};

#[repr(C)]
struct Options {
    language: *const c_char,
    clean: c_int,
    segment_sec: f64,
    search_sec: f64,
    emit: Option<unsafe extern "C" fn(*const c_char, *mut c_void)>,
    userdata: *mut c_void,
    word: Option<unsafe extern "C" fn(*const c_char, f64, f64, *mut c_void)>,
    parallel: c_int,
}

unsafe extern "C" {
    fn cohere_load_timed_fds(
        weights: c_int,
        tokenizer: c_int,
        alignment: c_int,
        threads: c_int,
    ) -> *mut c_void;
    fn cohere_transcribe(
        model: *mut c_void,
        audio: *const f32,
        count: usize,
        options: *const Options,
        stats: *mut c_void,
    ) -> *mut c_char;
    fn cohere_free(model: *mut c_void);
    fn cohere_language_id(name: *const c_char) -> c_int;
}

pub struct Model(NonNull<c_void>);

impl Model {
    pub fn load(weights: c_int, tokenizer: c_int, alignment: c_int) -> Option<Self> {
        // The app checked and opened the model files. The loader borrows them and keeps its own weights.
        NonNull::new(unsafe { cohere_load_timed_fds(weights, tokenizer, alignment, 0) }).map(Self)
    }

    pub fn recognize(
        &mut self,
        language: &CString,
        samples: &[f32],
        quick: bool,
    ) -> Option<Recognition> {
        let mut words = Vec::new();
        let mut options = Options {
            language: language.as_ptr(),
            clean: 0,
            segment_sec: 0.0,
            search_sec: 0.0,
            emit: None,
            userdata: (&mut words as *mut Vec<Word>).cast(),
            word: (!quick).then_some(read_word),
            parallel: 1,
        };
        // The audio and options live through the synchronous call. The decoder only borrows their pointers.
        let mut text = unsafe {
            cohere_transcribe(
                self.0.as_ptr(),
                samples.as_ptr(),
                samples.len(),
                &options,
                ptr::null_mut(),
            )
        };
        if text.is_null() && !quick {
            // If word alignment fails on a dense utterance, ask for the transcript without alignment.
            words.clear();
            options.word = None;
            text = unsafe {
                cohere_transcribe(
                    self.0.as_ptr(),
                    samples.as_ptr(),
                    samples.len(),
                    &options,
                    ptr::null_mut(),
                )
            };
        }
        let text = NonNull::new(text)?;
        // The C function allocates the string with malloc. Own the UTF-8 text before releasing it.
        let decoded = unsafe { CStr::from_ptr(text.as_ptr()) }
            .to_string_lossy()
            .trim()
            .to_owned();
        unsafe { libc::free(text.as_ptr().cast()) };
        Some(Recognition {
            text: decoded,
            words,
        })
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        unsafe { cohere_free(self.0.as_ptr()) };
    }
}

pub fn supported(language: &str) -> Option<CString> {
    let code = CString::new(language).ok()?;
    (unsafe { cohere_language_id(code.as_ptr()) } >= 0).then_some(code)
}

unsafe extern "C" fn read_word(text: *const c_char, start: f64, end: f64, data: *mut c_void) {
    if text.is_null() || !start.is_finite() || !end.is_finite() || start < 0.0 || end < start {
        return;
    }
    // The runtime gives us a borrowed string and the Vec passed in Options, both valid during this callback.
    let text = unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned();
    let words = unsafe { &mut *data.cast::<Vec<Word>>() };
    if !text.is_empty() {
        words.push(Word {
            text,
            start: (start * 1000.0).round() as u64,
            end: (end * 1000.0).round() as u64,
        });
    }
}
