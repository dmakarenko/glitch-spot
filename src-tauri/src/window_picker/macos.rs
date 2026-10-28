// ABOUTME: macOS-specific window enumeration via SCShareableContent + filter pipeline.
// ABOUTME: Translates SCWindow logical-point CGRects into PickableWindow physical-px bounds.

use core_foundation::array::{CFArrayGetCount, CFArrayGetValueAtIndex};
use core_foundation::base::TCFType;
use core_graphics::window::{
    create_window_list, kCGNullWindowID, kCGWindowListExcludeDesktopElements,
    kCGWindowListOptionOnScreenOnly,
};
use screencapturekit::shareable_content::SCShareableContent;

use crate::capture::{display_frames, owning_display};

use super::{
    coords::points_to_physical_bounds,
    filter::{filter_standard_windows, RawWindow},
    visible_regions::compute_visible_regions,
    z_order::sort_by_z_order,
    DisplayBounds, PickableWindow,
};

/// Window ids (`CGWindowID`) of on-screen, non-desktop windows in the window
/// server's true front-to-back order. This is the authoritative z-order;
/// `SCShareableContent`'s window list order is not reliable. `CGWindowListCreate`
/// stores each window id directly as the array's value pointer.
fn on_screen_window_order() -> Vec<u32> {
    let options = kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements;
    let Some(list) = create_window_list(options, kCGNullWindowID) else {
        return Vec::new();
    };
    let array_ref = list.as_concrete_TypeRef();
    let mut ids = Vec::new();
    unsafe {
        let count = CFArrayGetCount(array_ref);
        for i in 0..count {
            let value = CFArrayGetValueAtIndex(array_ref, i);
            ids.push(value as u32);
        }
    }
    ids
}

#[derive(Debug, thiserror::Error)]
pub enum EnumerateError {
    #[error("SCShareableContent: {0}")]
    ShareableContent(String),
}

/// Enumerate pickable windows and the displays they live on.
///
/// Returns the windows in the window server's front-to-back z-order (not
/// SCShareableContent's order), filtered to "standard app windows", with bounds
/// normalised to physical pixels in the global screen coordinate space.
pub fn enumerate(
    app: &tauri::AppHandle,
) -> Result<(Vec<PickableWindow>, Vec<DisplayBounds>), EnumerateError> {
    let monitors = app
        .available_monitors()
        .map_err(|e| EnumerateError::ShareableContent(format!("monitors: {e}")))?;

    let displays: Vec<DisplayBounds> = monitors
        .iter()
        .enumerate()
        .map(|(i, m)| DisplayBounds {
            display_index: i,
            x: m.position().x,
            y: m.position().y,
            w: m.size().width,
            h: m.size().height,
            scale_factor: m.scale_factor() as f32,
        })
        .collect();
    let frames = display_frames(&monitors);

    let content = SCShareableContent::get()
        .map_err(|e| EnumerateError::ShareableContent(format!("{e:?}")))?;

    let raws: Vec<RawWindow> = content
        .windows()
        .iter()
        .filter_map(|w| {
            let frame = w.frame();
            let app_obj = w.owning_application();
            let app_name = app_obj
                .as_ref()
                .map(|a| a.application_name())
                .unwrap_or_default();
            let bundle_id = app_obj
                .as_ref()
                .map(|a| a.bundle_identifier())
                .filter(|s| !s.is_empty());

            let owner = owning_display(
                (
                    frame.origin.x,
                    frame.origin.y,
                    frame.size.width,
                    frame.size.height,
                ),
                &frames,
            )?;
            let display_index = owner.index;
            let display = displays.get(display_index)?;
            let bounds = points_to_physical_bounds(
                (
                    frame.origin.x as f32,
                    frame.origin.y as f32,
                    frame.size.width as f32,
                    frame.size.height as f32,
                ),
                (owner.x.round() as i32, owner.y.round() as i32), // logical origin (points)
                (display.x, display.y),                           // physical origin (px) from Tauri
                display.scale_factor,
            );

            Some(RawWindow {
                window_id: w.window_id(),
                app_name,
                bundle_id,
                title: w.title().unwrap_or_default(),
                bounds,
                display_index,
                layer: w.window_layer(),
                is_on_screen: w.is_on_screen(),
            })
        })
        .collect();

    // SCShareableContent's window order is not reliable front-to-back z-order,
    // so reorder by the window server's true z-order before computing regions.
    // Both hit-testing and visible-region clipping depend on this order.
    let mut filtered = sort_by_z_order(filter_standard_windows(&raws), &on_screen_window_order());

    // Compute visible regions over the front-to-back list, then drop windows
    // whose visible region is empty (fully occluded by windows in front).
    let bounds: Vec<_> = filtered.iter().map(|w| w.bounds).collect();
    let regions = compute_visible_regions(&bounds);
    for (w, r) in filtered.iter_mut().zip(regions.into_iter()) {
        w.visible_regions = r;
    }
    filtered.retain(|w| !w.visible_regions.is_empty());

    Ok((filtered, displays))
}
