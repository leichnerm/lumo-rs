use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::Path,
    ptr::NonNull,
    slice,
};

use anyhow::{Result, bail, ensure};

use super::Pixels;
use crate::config::Source;

unsafe extern "C" {
    fn lumo_cv_version() -> *const c_char;
    fn lumo_open(path: *const c_char, index: i32, width: i32, height: i32, fps: i32)
    -> *mut c_void;
    fn lumo_close(capture: *mut c_void);
    fn lumo_fps(capture: *mut c_void) -> f64;
    fn lumo_read(
        capture: *mut c_void,
        buffer: *mut u8,
        data: *mut *const u8,
        width: *mut i32,
        height: *mut i32,
    ) -> i32;
    fn lumo_jpeg(
        pixels: *const u8,
        width: i32,
        height: i32,
        data: *mut *const u8,
        length: *mut usize,
    ) -> *mut c_void;
    fn lumo_free_jpeg(bytes: *mut c_void);
}

pub fn version() -> &'static str {
    // The adapter returns a static, null-terminated version literal.
    unsafe { CStr::from_ptr(lumo_cv_version()) }
        .to_str()
        .unwrap_or("unknown")
}

pub struct Native {
    handle: NonNull<c_void>,
    size: [i32; 2],
}

impl Native {
    pub fn open(source: &Source) -> Result<Self> {
        let path;
        let handle = match source {
            Source::File { path: file, .. } => {
                let file = std::fs::canonicalize(file)?;
                ensure!(
                    file.is_absolute() && Path::is_file(&file),
                    "Expected a regular local video file."
                );
                path = CString::new(file.as_os_str().as_encoded_bytes())?;
                unsafe { lumo_open(path.as_ptr(), 0, 0, 0, 0) }
            }
            Source::Camera {
                index,
                width,
                height,
                fps,
            } => {
                #[cfg(target_os = "macos")]
                match unsafe { lumo_camera_permission(*index as i32) } {
                    1 => {}
                    -2 => bail!(
                        "Camera index is missing. Connect the camera and refresh the device list."
                    ),
                    0 => bail!("Allow camera access in the macOS permission prompt."),
                    _ => bail!(
                        "Enable camera access for the launching app in System Settings → Privacy & Security → Camera."
                    ),
                }
                unsafe {
                    lumo_open(
                        std::ptr::null(),
                        *index as i32,
                        *width as i32,
                        *height as i32,
                        *fps as i32,
                    )
                }
            }
            Source::LumoUdp { .. } | Source::HyperHdr | Source::Synthetic { .. } => unreachable!(),
        };
        let Some(handle) = NonNull::new(handle) else {
            match source {
                Source::Camera { .. } => bail!(
                    "Camera unavailable. Check the device index, connection and camera permissions."
                ),
                _ => bail!("OpenCV could not open this video."),
            }
        };
        Ok(Self {
            handle,
            size: [0, 0],
        })
    }

    pub fn fps(&self) -> Option<f64> {
        let fps = unsafe { lumo_fps(self.handle.as_ptr()) };
        (fps.is_finite() && fps > 0.0).then_some(fps)
    }

    pub fn read(
        &mut self,
        mut bgr: Vec<u8>,
        metrics: &crate::performance::Metrics,
    ) -> Result<Option<Pixels>> {
        let [mut width, mut height] = self.size;
        let mut data = std::ptr::null();
        bgr.resize(width as usize * height as usize * 3, 0);
        let buffer = if bgr.is_empty() {
            std::ptr::null_mut()
        } else {
            bgr.as_mut_ptr()
        };
        // OpenCV borrows the exact BGR8 allocation only for this call.
        let start = std::time::Instant::now();
        let result = unsafe {
            lumo_read(
                self.handle.as_ptr(),
                buffer,
                &mut data,
                &mut width,
                &mut height,
            )
        };
        let read = start.elapsed();
        let copy = match result {
            0 => return Ok(None),
            2 => None,
            1 => {
                let start = std::time::Instant::now();
                // The fallback Mat stays alive until the next read.
                let bytes =
                    unsafe { slice::from_raw_parts(data, width as usize * height as usize * 3) };
                bgr.clear();
                bgr.extend_from_slice(bytes);
                Some(start.elapsed())
            }
            _ => bail!("OpenCV could not decode a BGR frame."),
        };
        metrics.capture(read, copy);
        self.size = [width, height];
        Ok(Some(Pixels {
            width: width as u32,
            height: height as u32,
            bgr,
        }))
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        unsafe { lumo_close(self.handle.as_ptr()) };
    }
}

pub fn jpeg(pixels: &Pixels) -> Option<Vec<u8>> {
    let (mut data, mut length) = (std::ptr::null(), 0);
    let bytes = NonNull::new(unsafe {
        lumo_jpeg(
            pixels.bgr.as_ptr(),
            pixels.width as i32,
            pixels.height as i32,
            &mut data,
            &mut length,
        )
    })?;
    let encoded = unsafe { slice::from_raw_parts(data, length) }.to_vec();
    unsafe { lumo_free_jpeg(bytes.as_ptr()) };
    Some(encoded)
}

#[derive(serde::Serialize)]
pub struct Device {
    pub index: u32,
    name: String,
    pub modes: Vec<Mode>,
}

#[derive(PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub min_fps: f64,
    pub max_fps: f64,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn lumo_camera_permission(index: i32) -> i32;
    fn lumo_devices(
        context: *mut c_void,
        device: extern "C" fn(*mut c_void, i32, *const c_char),
        mode: extern "C" fn(*mut c_void, i32, i32, i32, f64, f64),
    );
}

#[cfg(target_os = "macos")]
pub fn devices() -> Vec<Device> {
    extern "C" fn device(context: *mut c_void, index: i32, name: *const c_char) {
        let devices = unsafe { &mut *context.cast::<Vec<Device>>() };
        let name = if name.is_null() {
            format!("Camera {index}")
        } else {
            unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned()
        };
        devices.push(Device {
            index: index as u32,
            name,
            modes: Vec::new(),
        });
    }

    extern "C" fn mode(
        context: *mut c_void,
        index: i32,
        width: i32,
        height: i32,
        min_fps: f64,
        max_fps: f64,
    ) {
        let devices = unsafe { &mut *context.cast::<Vec<Device>>() };
        let mode = Mode {
            width: width as u32,
            height: height as u32,
            min_fps,
            max_fps,
        };
        if let Some(device) = devices.get_mut(index as usize)
            && min_fps.is_finite()
            && max_fps.is_finite()
            && !device.modes.contains(&mode)
        {
            device.modes.push(mode);
        }
    }

    let mut devices = Vec::new();
    // Callbacks run synchronously. The vector remains owned by this function.
    unsafe { lumo_devices((&mut devices as *mut Vec<Device>).cast(), device, mode) };
    devices
}

#[cfg(not(target_os = "macos"))]
pub fn devices() -> Vec<Device> {
    (0..32)
        .filter_map(|index| {
            let path = format!("/dev/video{index}");
            std::fs::metadata(&path).ok()?;
            let name = std::fs::read_to_string(format!("/sys/class/video4linux/video{index}/name"))
                .map(|name| name.trim().to_owned())
                .unwrap_or(path);
            Some(Device {
                index,
                name,
                modes: Vec::new(),
            })
        })
        .collect()
}

unsafe extern "C" {
    fn lumo_transform(corners: *const f32, matrix: *mut f64) -> bool;
    fn lumo_warp(
        input: *const u8,
        width: i32,
        height: i32,
        output: *mut u8,
        out_width: i32,
        out_height: i32,
        matrix: *const f64,
    ) -> bool;
}

pub fn transform(corners: [[f64; 2]; 4]) -> Option<[f64; 9]> {
    let corners = corners.map(|point| point.map(|value| value as f32));
    let mut matrix = [0.; 9];
    unsafe { lumo_transform(corners.as_flattened().as_ptr(), matrix.as_mut_ptr()) }
        .then_some(matrix)
}

pub fn warp(input: &Pixels, [width, height]: [u32; 2], matrix: &[f64; 9]) -> Option<Pixels> {
    if input.width == width
        && input.height == height
        && *matrix == [1., 0., 0., 0., 1., 0., 0., 0., 1.]
    {
        return Some(input.clone());
    }
    let mut bgr = vec![0; width as usize * height as usize * 3];
    unsafe {
        lumo_warp(
            input.bgr.as_ptr(),
            input.width as i32,
            input.height as i32,
            bgr.as_mut_ptr(),
            width as i32,
            height as i32,
            matrix.as_ptr(),
        )
    }
    .then_some(Pixels { width, height, bgr })
}

pub fn target(pixels: &Pixels) -> Option<[[f64; 2]; 4]> {
    unsafe extern "C" {
        fn lumo_target(data: *const u8, width: i32, height: i32, corners: *mut f64) -> bool;
    }
    let mut corners = [[0.; 2]; 4];
    // The adapter reads a packed BGR frame and writes eight doubles.
    unsafe {
        lumo_target(
            pixels.bgr.as_ptr(),
            pixels.width as i32,
            pixels.height as i32,
            corners.as_flattened_mut().as_mut_ptr(),
        )
    }
    .then_some(corners)
}
