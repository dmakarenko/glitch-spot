// ABOUTME: Public screen-capture API for Glitch Spot. OS-agnostic surface; impls behind cfg.
// ABOUTME: Currently macOS-only (v0.1); Windows lands in v1.

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
mod macos;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    /// PNG-encoded bytes.
    #[serde(with = "serde_bytes")]
    pub png: Vec<u8>,
    /// Index of the captured monitor in the OS's display list.
    pub display_index: usize,
}

/// A display's origin in global logical points. Tauri monitors carry no display
/// ID, and tao and `SCDisplay.frame()` both take the origin from `CGDisplayBounds`,
/// so the origin identifies one display across both lists.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayKey {
    pub x: f64,
    pub y: f64,
}

impl DisplayKey {
    pub fn matches(&self, x: f64, y: f64) -> bool {
        (self.x - x).abs() <= 1.0 && (self.y - y).abs() <= 1.0
    }
}

/// A Tauri monitor's frame in global logical points (the unit of `SCWindow`
/// frames), with its index in `available_monitors()` and its scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayFrame {
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
}

impl DisplayFrame {
    pub fn key(&self) -> DisplayKey {
        DisplayKey {
            x: self.x,
            y: self.y,
        }
    }
}

pub fn display_frames(monitors: &[tauri::Monitor]) -> Vec<DisplayFrame> {
    monitors
        .iter()
        .enumerate()
        .map(|(index, m)| {
            let scale = m.scale_factor();
            DisplayFrame {
                index,
                x: m.position().x as f64 / scale,
                y: m.position().y as f64 / scale,
                w: m.size().width as f64 / scale,
                h: m.size().height as f64 / scale,
                scale,
            }
        })
        .collect()
}

/// The display that holds the largest part of `rect` (x, y, w, h in logical
/// points), matching the macOS `NSWindow.screen` rule. `None` when off-screen.
pub fn owning_display(
    rect: (f64, f64, f64, f64),
    displays: &[DisplayFrame],
) -> Option<&DisplayFrame> {
    let (x, y, w, h) = rect;
    displays
        .iter()
        .filter_map(|d| {
            let iw = (x + w).min(d.x + d.w) - x.max(d.x);
            let ih = (y + h).min(d.y + d.h) - y.max(d.y);
            (iw > 0.0 && ih > 0.0).then_some((d, iw * ih))
        })
        .max_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(d, _)| d)
}

pub fn display_with_key(displays: &[DisplayFrame], key: DisplayKey) -> Option<&DisplayFrame> {
    displays.iter().find(|d| key.matches(d.x, d.y))
}

/// The key of the display under the cursor.
pub fn display_under_cursor(app: &tauri::AppHandle) -> Result<DisplayKey, CaptureError> {
    let cursor = app
        .cursor_position()
        .map_err(|e| CaptureError::Platform(format!("cursor position: {e}")))?;
    let monitors = app
        .available_monitors()
        .map_err(|e| CaptureError::Platform(format!("available monitors: {e}")))?;
    let index = monitors
        .iter()
        .position(|m| {
            let (p, s) = (m.position(), m.size());
            let (x0, y0) = (p.x as f64, p.y as f64);
            cursor.x >= x0
                && cursor.x < x0 + s.width as f64
                && cursor.y >= y0
                && cursor.y < y0 + s.height as f64
        })
        .ok_or(CaptureError::NoDisplay)?;
    Ok(display_frames(&monitors)[index].key())
}

/// The Tauri monitor with `key`, and its index in `available_monitors()`.
pub fn monitor_with_key(
    app: &tauri::AppHandle,
    key: DisplayKey,
) -> Result<(usize, tauri::Monitor), CaptureError> {
    let monitors = app
        .available_monitors()
        .map_err(|e| CaptureError::Platform(format!("available monitors: {e}")))?;
    let index = display_with_key(&display_frames(&monitors), key)
        .ok_or(CaptureError::NoDisplay)?
        .index;
    Ok((
        index,
        monitors
            .into_iter()
            .nth(index)
            .ok_or(CaptureError::NoDisplay)?,
    ))
}

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("no display found")]
    NoDisplay,
    #[error("platform error: {0}")]
    Platform(String),
    #[error("encoding error: {0}")]
    Encoding(String),
}

/// Encode an RGBA image to PNG. A single fixed `Up` filter avoids the default
/// Adaptive filter's per-row 5-filter search (~1.6s on a 23MP Retina frame)
/// while still compressing screen content well enough to keep the IPC payload
/// small.
pub(crate) fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, CaptureError> {
    let mut png_bytes: Vec<u8> = Vec::new();
    PngEncoder::new_with_quality(&mut png_bytes, CompressionType::Fast, FilterType::Up)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ColorType::Rgba8.into(),
        )
        .map_err(|e| CaptureError::Encoding(format!("png encode: {e}")))?;
    Ok(png_bytes)
}

pub fn capture_active_monitor(app: &tauri::AppHandle) -> Result<CapturedFrame, CaptureError> {
    capture_display(app, display_under_cursor(app)?)
}

#[cfg(target_os = "macos")]
pub fn capture_display(
    app: &tauri::AppHandle,
    key: DisplayKey,
) -> Result<CapturedFrame, CaptureError> {
    macos::capture_display(app, key)
}

#[cfg(not(target_os = "macos"))]
pub fn capture_display(
    _app: &tauri::AppHandle,
    _key: DisplayKey,
) -> Result<CapturedFrame, CaptureError> {
    Err(CaptureError::Platform(
        "only macOS is supported in v0.1".into(),
    ))
}

/// Capture one window at the scale factor of the display that owns it.
#[cfg(target_os = "macos")]
pub fn capture_window(window_id: u32, scale_factor: f32) -> Result<CapturedFrame, CaptureError> {
    macos::capture_window(window_id, scale_factor)
}

#[cfg(not(target_os = "macos"))]
pub fn capture_window(_window_id: u32, _scale_factor: f32) -> Result<CapturedFrame, CaptureError> {
    Err(CaptureError::Platform("only macOS is supported".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_frame_round_trips_through_json() {
        let frame = CapturedFrame {
            width: 1920,
            height: 1080,
            scale_factor: 2.0,
            png: vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A],
            display_index: 0,
        };
        let json = serde_json::to_string(&frame).unwrap();
        let back: CapturedFrame = serde_json::from_str(&json).unwrap();
        assert_eq!(frame, back);
    }

    #[test]
    fn encode_png_produces_a_decodable_png_of_the_same_dimensions() {
        let img = RgbaImage::from_fn(640, 400, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
        });
        let png = encode_png(&img).unwrap();
        let decoded = image::load_from_memory(&png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (640, 400));
    }

    fn display(index: usize, x: f64, w: f64, scale: f64) -> DisplayFrame {
        DisplayFrame {
            index,
            x,
            y: 0.0,
            w,
            h: 1080.0,
            scale,
        }
    }

    #[test]
    fn owning_display_prefers_largest_overlap() {
        // 1x display on the left, 2x display on the right.
        let displays = [
            display(0, 0.0, 1920.0, 1.0),
            display(1, 1920.0, 1512.0, 2.0),
        ];
        // Origin at x=1870 on the 1x display: 50 pt there, 750 pt on the 2x display.
        let owner = owning_display((1870.0, 100.0, 800.0, 600.0), &displays).unwrap();
        assert_eq!(owner.scale, 2.0);
        assert_eq!(owner.index, 1);
    }

    #[test]
    fn owning_display_of_a_window_fully_on_one_display_is_that_display() {
        let displays = [
            display(0, 0.0, 2560.0, 2.0),
            display(1, 2560.0, 2560.0, 2.0),
        ];
        let owner = owning_display((100.0, 100.0, 800.0, 600.0), &displays).unwrap();
        assert_eq!(owner.index, 0);
    }

    #[test]
    fn owning_display_of_an_off_screen_window_is_none() {
        let displays = [display(0, 0.0, 2560.0, 2.0)];
        assert!(owning_display((-200.0, -200.0, 100.0, 100.0), &displays).is_none());
    }

    #[test]
    fn display_key_matches_within_one_point() {
        let key = display(1, 1920.0, 1512.0, 2.0).key();
        assert!(key.matches(1920.6, -0.4));
        assert!(!key.matches(1922.0, 0.0));
    }

    #[test]
    fn display_with_key_returns_the_matching_frame_or_none() {
        let displays = [
            display(0, 0.0, 1920.0, 1.0),
            display(1, 1920.0, 1512.0, 2.0),
        ];
        let key = DisplayKey { x: 1920.0, y: 0.0 };
        assert_eq!(display_with_key(&displays, key).map(|d| d.index), Some(1));
        let gone = DisplayKey { x: 5000.0, y: 0.0 };
        assert!(display_with_key(&displays, gone).is_none());
    }
}
