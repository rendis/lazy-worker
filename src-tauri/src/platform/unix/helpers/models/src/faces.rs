//! The face gate of shared screens: YuNet (OpenCV Zoo, `face_detection_yunet_2023mar.onnx`, MIT) run with the
//! onnxruntime that sherpa-onnx already links into this program, through its C API (`ort-sys` carries the bindings only:
//! it links nothing, so no second copy of onnxruntime is in the binary).
//!
//! Pre and post processing follow OpenCV's own `FaceDetectorYN` (`modules/objdetect/src/face_detect.cpp`), the code that
//! the OpenCV Zoo demo calls:
//! - the input is a BGR picture as `float32` in `0..=255`, no mean and no scale, laid out `1x3xHxW`, padded at the right and
//!   bottom with zeros (OpenCV pads to a multiple of 32; this ONNX file has a fixed input of 640 by 640, which onnxruntime
//!   enforces and OpenCV's own runtime does not, so each part is fitted into that square);
//! - the outputs `cls_8`, `cls_16`, `cls_32` and `obj_8`, `obj_16`, `obj_32` hold one value for each cell of the grid of
//!   that stride, and the score of a candidate is `sqrt(clamp(cls, 0, 1) * clamp(obj, 0, 1))`.
//!
//! - the output `bbox_*` holds the middle of a face (as an offset in cells) and the logarithm of its size in cells. Of the
//!   candidates that cover the same place only the highest stays. The landmarks are not read.
//!
//! Anything that goes wrong is an error, and the app drops the frame: a picture is never kept without this gate.

use ort_sys::{
    ONNXTensorElementDataType, OrtAllocatorType, OrtApi, OrtApiBase, OrtEnv, OrtGetApiBase, OrtLoggingLevel, OrtMemType, OrtMemoryInfo,
    OrtSession, OrtSessionOptions, OrtStatusPtr, OrtValue,
};
use meetings_wire::Face;
use std::{
    ffi::{c_char, c_void, CStr},
    ptr,
};

/// The side of the input of the model: the YuNet file of the Zoo has a fixed input of 640 by 640 (onnxruntime refuses another
/// size, where OpenCV's own runtime reshapes). A picture is fitted into that square, and padded with zeros at the right and
/// bottom as OpenCV pads to a multiple of 32.
const SIDE: usize = 640;
/// A picture whose long side is over this is scanned in tiles as well, at its own size: shrunk to 640 a small face would
/// be too small for the detector.
const TILED_OVER: usize = 960;
/// A candidate under this score is not reported. The app's own bar is higher.
const REPORT_FLOOR: f32 = 0.05;
/// Two candidates that share more than this part of their area are one face (OpenCV's own default).
const SAME: f32 = 0.3;
/// The most faces one picture answers with, the highest first.
const MOST: usize = 64;
const STRIDES: [usize; 3] = [8, 16, 32];
/// Names of the input and the outputs that the gate reads, in the order of the model.
const INPUT: &CStr = c"input";
const OUTPUTS: [&CStr; 9] = [c"cls_8", c"cls_16", c"cls_32", c"obj_8", c"obj_16", c"obj_32", c"bbox_8", c"bbox_16", c"bbox_32"];

/// A part of the picture, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// The parts to scan: the whole picture, and for a large one tiles of 640 pixels that overlap by a quarter, so a face on the
/// edge of a tile is whole in the next one.
pub fn regions(width: usize, height: usize) -> Vec<Region> {
    let mut all = vec![Region { x: 0, y: 0, width, height }];
    if width.max(height) > TILED_OVER {
        let starts = |length: usize| -> Vec<usize> {
            if length <= SIDE {
                return vec![0];
            }
            let step = SIDE * 3 / 4;
            let mut starts: Vec<usize> = (0..length - SIDE).step_by(step).collect();
            starts.push(length - SIDE);
            starts.dedup();
            starts
        };
        for y in starts(height) {
            for x in starts(width) {
                all.push(Region { x, y, width: SIDE.min(width), height: SIDE.min(height) });
            }
        }
    }
    all
}

/// The size that a part has inside the square of the model.
fn fitted(region: Region) -> (usize, usize) {
    let scale = (SIDE as f32 / region.width.max(region.height) as f32).min(1.0);
    let side = |length: usize| ((length as f32 * scale).round() as usize).clamp(1, SIDE);
    (side(region.width), side(region.height))
}

/// A part of the picture as the blob of the model: planar blue, green, red in `0..=255`, 640 by 640, scaled down to fit when
/// it is larger, and zero where there is no picture.
pub fn blob(rgb: &[u8], width: usize, region: Region) -> Vec<f32> {
    let (w, h) = fitted(region);
    let mut blob = vec![0f32; 3 * SIDE * SIDE];
    for y in 0..h {
        // The centre of each output pixel in the source, bilinear.
        let sy = ((y as f32 + 0.5) * region.height as f32 / h as f32 - 0.5).clamp(0.0, region.height as f32 - 1.0);
        let (y0, fy) = (sy.floor() as usize, sy.fract());
        let y1 = (y0 + 1).min(region.height - 1);
        for x in 0..w {
            let sx = ((x as f32 + 0.5) * region.width as f32 / w as f32 - 0.5).clamp(0.0, region.width as f32 - 1.0);
            let (x0, fx) = (sx.floor() as usize, sx.fract());
            let x1 = (x0 + 1).min(region.width - 1);
            for channel in 0..3 {
                let at = |xx: usize, yy: usize| f32::from(rgb[((region.y + yy) * width + region.x + xx) * 3 + channel]);
                let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
                let bottom = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
                // Blue first: the model was trained on OpenCV's BGR pictures.
                blob[(2 - channel) * SIDE * SIDE + y * SIDE + x] = top * (1.0 - fy) + bottom * fy;
            }
        }
    }
    blob
}

/// The candidates of one stride from its values, in pixels of the square of the model.
pub fn candidates(stride: usize, cls: &[f32], obj: &[f32], boxes: &[f32]) -> Vec<Face> {
    let (across, stride) = (SIDE / stride, stride as f32);
    cls.iter()
        .zip(obj)
        .zip(boxes.chunks_exact(4))
        .enumerate()
        .filter_map(|(cell, ((cls, obj), place))| {
            let score = (cls.clamp(0.0, 1.0) * obj.clamp(0.0, 1.0)).sqrt();
            // A value that is not a number is no score, and is not over the floor.
            if score.is_nan() || score < REPORT_FLOOR {
                return None;
            }
            let (column, row) = ((cell % across) as f32, (cell / across) as f32);
            let (width, height) = (place[2].exp() * stride, place[3].exp() * stride);
            Some(Face { score, place: [(column + place[0]) * stride - width / 2.0, (row + place[1]) * stride - height / 2.0, width, height] })
        })
        .filter(|face| face.place.iter().all(|side| side.is_finite()))
        .collect()
}

/// A face that was found in the square of a part, as fractions of the whole picture.
fn in_picture(face: Face, region: Region, width: usize, height: usize) -> Face {
    let (w, h) = fitted(region);
    let (across, down) = (region.width as f32 / w as f32, region.height as f32 / h as f32);
    let [x, y, wide, high] = face.place;
    let (width, height) = (width as f32, height as f32);
    Face { score: face.score, place: [(region.x as f32 + x * across) / width, (region.y as f32 + y * down) / height, wide * across / width, high * down / height] }
}

/// How much of the area of two places they share.
fn shared([ax, ay, aw, ah]: [f32; 4], [bx, by, bw, bh]: [f32; 4]) -> f32 {
    let (width, height) = ((ax + aw).min(bx + bw) - ax.max(bx), (ay + ah).min(by + bh) - ay.max(by));
    let both = width.max(0.0) * height.max(0.0);
    both / (aw * ah + bw * bh - both).max(f32::MIN_POSITIVE)
}

/// One face for each place, the highest score first.
pub fn top(mut all: Vec<Face>) -> Vec<Face> {
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Face> = Vec::new();
    for face in all {
        if kept.len() < MOST && kept.iter().all(|other| shared(other.place, face.place) <= SAME) {
            kept.push(face);
        }
    }
    kept
}

/// The loaded detector.
pub struct Detector {
    api: &'static OrtApi,
    env: *mut OrtEnv,
    session: *mut OrtSession,
    memory: *mut OrtMemoryInfo,
}

// The detector is used by one thread: the helper's request loop.
unsafe impl Send for Detector {}

/// The first version of the C API that has everything used here (1.17). A newer runtime serves it as it is.
const API_VERSION: u32 = 17;

/// The text of a status, and the status released.
unsafe fn check(api: &OrtApi, status: OrtStatusPtr) -> Result<(), String> {
    if status.0.is_null() {
        return Ok(());
    }
    let text = CStr::from_ptr((api.GetErrorMessage)(status.0)).to_string_lossy().into_owned();
    (api.ReleaseStatus)(status.0);
    Err(text)
}

impl Detector {
    /// Loads the model, whose bytes the caller read from its descriptor.
    pub fn load(model: &[u8]) -> Result<Self, String> {
        // SAFETY: calls into onnxruntime with pointers that live through each call; every status is checked.
        unsafe {
            let base: *const OrtApiBase = OrtGetApiBase();
            if base.is_null() {
                return Err("no api".into());
            }
            let api = ((*base).GetApi)(API_VERSION);
            if api.is_null() {
                return Err("api version".into());
            }
            let api: &'static OrtApi = &*api;
            let mut env = ptr::null_mut();
            check(api, (api.CreateEnv)(OrtLoggingLevel::ORT_LOGGING_LEVEL_ERROR, c"yunet".as_ptr(), &mut env))?;
            let mut options: *mut OrtSessionOptions = ptr::null_mut();
            if let Err(error) = check(api, (api.CreateSessionOptions)(&mut options)) {
                (api.ReleaseEnv)(env);
                return Err(error);
            }
            let mut session = ptr::null_mut();
            let created = check(api, (api.SetIntraOpNumThreads)(options, 2))
                .and_then(|()| check(api, (api.CreateSessionFromArray)(env, model.as_ptr().cast::<c_void>(), model.len(), options, &mut session)));
            (api.ReleaseSessionOptions)(options);
            if let Err(error) = created {
                (api.ReleaseEnv)(env);
                return Err(error);
            }
            let mut memory = ptr::null_mut();
            if let Err(error) = check(api, (api.CreateCpuMemoryInfo)(OrtAllocatorType::OrtArenaAllocator, OrtMemType::OrtMemTypeDefault, &mut memory)) {
                (api.ReleaseSession)(session);
                (api.ReleaseEnv)(env);
                return Err(error);
            }
            Ok(Self { api, env, session, memory })
        }
    }

    /// The faces in a picture of `width` by `height` pixels of red, green, blue: the highest score first.
    pub fn detect(&mut self, rgb: &[u8], width: usize, height: usize) -> Result<Vec<Face>, String> {
        if width == 0 || height == 0 || rgb.len() != width * height * 3 {
            return Err("picture".into());
        }
        let mut all = Vec::new();
        for region in regions(width, height) {
            all.extend(self.run(&mut blob(rgb, width, region))?.into_iter().map(|face| in_picture(face, region, width, height)));
        }
        Ok(top(all))
    }

    fn run(&mut self, blob: &mut [f32]) -> Result<Vec<Face>, String> {
        let shape = [1i64, 3, SIDE as i64, SIDE as i64];
        let api = self.api;
        // SAFETY: the tensor borrows `blob`, which outlives the run; the outputs are read before they are released.
        unsafe {
            let mut input: *mut OrtValue = ptr::null_mut();
            check(
                api,
                (api.CreateTensorWithDataAsOrtValue)(
                    self.memory,
                    blob.as_mut_ptr().cast::<c_void>(),
                    blob.len() * 4,
                    shape.as_ptr(),
                    shape.len(),
                    ONNXTensorElementDataType::ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT,
                    &mut input,
                ),
            )?;
            let names: [*const c_char; 9] = OUTPUTS.map(CStr::as_ptr);
            let mut outputs: [*mut OrtValue; 9] = [ptr::null_mut(); 9];
            let inputs = [input.cast_const()];
            let input_names = [INPUT.as_ptr()];
            let run = check(api, (api.Run)(self.session, ptr::null(), input_names.as_ptr(), inputs.as_ptr(), 1, names.as_ptr(), names.len(), outputs.as_mut_ptr()));
            (api.ReleaseValue)(input);
            let result = run.and_then(|()| self.read(&outputs));
            for output in outputs {
                if !output.is_null() {
                    (api.ReleaseValue)(output);
                }
            }
            result
        }
    }

    /// Reads the values of each stride, and checks that each output holds what its grid needs.
    unsafe fn read(&self, outputs: &[*mut OrtValue; 9]) -> Result<Vec<Face>, String> {
        let mut all = Vec::new();
        for (index, stride) in STRIDES.into_iter().enumerate() {
            let cells = (SIDE / stride) * (SIDE / stride);
            let read = |value: *mut OrtValue, length: usize| -> Result<&[f32], String> {
                if value.is_null() {
                    return Err("output".into());
                }
                self.expect_cells(value, length)?;
                let mut data: *mut c_void = ptr::null_mut();
                check(self.api, (self.api.GetTensorMutableData)(value, &mut data))?;
                if data.is_null() {
                    return Err("output".into());
                }
                Ok(std::slice::from_raw_parts(data.cast::<f32>(), length))
            };
            all.extend(candidates(stride, read(outputs[index], cells)?, read(outputs[3 + index], cells)?, read(outputs[6 + index], cells * 4)?));
        }
        Ok(all)
    }

    /// The tensor must hold `cells` values: the slice made from it reads no more than that.
    unsafe fn expect_cells(&self, value: *mut OrtValue, cells: usize) -> Result<(), String> {
        let mut info = ptr::null_mut();
        check(self.api, (self.api.GetTensorTypeAndShape)(value, &mut info))?;
        let mut count = 0usize;
        let mut dims = [0i64; 4];
        let result = check(self.api, (self.api.GetDimensionsCount)(info, &mut count)).and_then(|()| {
            if count == 0 || count > dims.len() {
                return Err("shape".to_owned());
            }
            check(self.api, (self.api.GetDimensions)(info, dims.as_mut_ptr(), count))
        });
        (self.api.ReleaseTensorTypeAndShapeInfo)(info);
        result?;
        let total: i64 = dims[..count].iter().product();
        if total == cells as i64 {
            Ok(())
        } else {
            Err("shape".into())
        }
    }
}

impl Drop for Detector {
    fn drop(&mut self) {
        // SAFETY: each handle was made by `load` and is released once.
        unsafe {
            (self.api.ReleaseMemoryInfo)(self.memory);
            (self.api.ReleaseSession)(self.session);
            (self.api.ReleaseEnv)(self.env);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(width: usize, height: usize) -> Region {
        Region { x: 0, y: 0, width, height }
    }

    #[test]
    fn the_blob_is_planar_bgr_at_640_with_zeros_where_there_is_no_picture() {
        // A picture of 3 by 2 pixels: red 200, green 100, blue 50.
        let rgb: Vec<u8> = (0..6).flat_map(|_| [200, 100, 50]).collect();
        let blob = blob(&rgb, 3, whole(3, 2));
        let plane = SIDE * SIDE;
        assert_eq!(blob.len(), 3 * plane);
        assert_eq!(blob[0], 50.0, "blue first");
        assert_eq!(blob[plane], 100.0);
        assert_eq!(blob[2 * plane], 200.0, "red last");
        assert_eq!(blob[SIDE + 1], 50.0, "the second row of the picture");
        assert_eq!(blob[3], 0.0, "the pad is black");
        assert_eq!(blob[2 * SIDE], 0.0);
    }

    #[test]
    fn a_large_picture_is_scaled_down_to_fit_and_a_region_reads_its_own_pixels() {
        let rgb = vec![10u8; 1920 * 1080 * 3];
        let scaled = blob(&rgb, 1920, whole(1920, 1080));
        assert_eq!(scaled[0], 10.0);
        // 1920 by 1080 fits as 640 by 360: the row below it is the pad.
        assert_eq!(scaled[359 * SIDE], 10.0);
        assert_eq!(scaled[360 * SIDE], 0.0);
        // A tile that sits on a red block reads red only.
        let mut picture = vec![0u8; 1000 * 700 * 3];
        for y in 100..300 {
            for x in 400..600 {
                picture[(y * 1000 + x) * 3] = 255;
            }
        }
        let tile = blob(&picture, 1000, Region { x: 360, y: 60, width: 640, height: 640 });
        assert_eq!(tile[2 * SIDE * SIDE + 40 * SIDE + 50], 255.0, "the red plane at (50, 40) of the tile is the block at (410, 100)");
        assert_eq!(tile[0], 0.0);
    }

    #[test]
    fn a_large_picture_is_scanned_whole_and_in_overlapping_tiles_a_small_one_whole_only() {
        assert_eq!(regions(800, 600), vec![whole(800, 600)]);
        let all = regions(1600, 900);
        assert_eq!(all[0], whole(1600, 900));
        // Every pixel is in a tile of native size, and the tiles stay inside the picture.
        assert!(all[1..].iter().all(|r| r.width == SIDE && r.height == SIDE && r.x + r.width <= 1600 && r.y + r.height <= 900));
        for (x, y) in [(0, 0), (799, 449), (1599, 899), (1599, 0), (0, 899)] {
            assert!(all[1..].iter().any(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height), "({x}, {y}) is in no tile");
        }
        // A picture narrower than a tile is cut at its own width.
        assert!(regions(500, 1200)[1..].iter().all(|r| r.width == 500 && r.height == SIDE));
    }

    #[test]
    fn a_candidate_has_the_root_of_cls_times_obj_and_a_place_around_its_cell() {
        // Four cells of the first row of the stride of 32: the second is 2 cells wide, 1 high, in the middle of its cell.
        let boxes = [[0.0; 4], [0.5, 0.5, 2f32.ln(), 0.0], [0.0; 4], [0.0; 4]].concat();
        let all = candidates(32, &[0.81, 4.0, -1.0, f32::NAN], &[1.0, 0.25, 1.0, 1.0], &boxes);
        assert_eq!(all.len(), 2, "a score of zero or that is no number is no face");
        assert!((all[0].score - 0.9).abs() < 1e-6);
        assert!((all[1].score - 0.5).abs() < 1e-6, "cls is clamped to 1");
        let expected = [48.0 - 32.0, 0.0, 64.0, 32.0];
        assert!(all[1].place.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-3), "{:?}", all[1].place);
        assert!(candidates(32, &[1.0], &[1.0], &[0.0, 0.0, f32::INFINITY, 0.0]).is_empty(), "a place that is no place");
    }

    #[test]
    fn a_face_of_a_part_is_placed_in_the_whole_picture() {
        let face = Face { score: 1.0, place: [320.0, 180.0, 64.0, 36.0] };
        // The whole of 1920 by 1080 is three times smaller in the square.
        let near = |found: Face, expected: [f32; 4]| assert!(found.place.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5), "{:?}", found.place);
        near(in_picture(face, whole(1920, 1080), 1920, 1080), [0.5, 0.5, 0.1, 0.1]);
        near(in_picture(face, Region { x: 640, y: 180, width: 640, height: 640 }, 1920, 1080), [0.5, 1.0 / 3.0, 1.0 / 30.0, 1.0 / 30.0]);
    }

    #[test]
    fn one_face_stays_for_each_place_the_highest_first() {
        let face = |score: f32, left: f32| Face { score, place: [left, 0.0, 0.1, 0.1] };
        let kept = top(vec![face(0.4, 0.01), face(0.5, 0.5), face(0.9, 0.0)]);
        assert_eq!(kept, vec![face(0.9, 0.0), face(0.5, 0.5)]);
        assert_eq!(top((0..200).map(|n| face(0.5, n as f32)).collect()).len(), MOST);
    }
}
