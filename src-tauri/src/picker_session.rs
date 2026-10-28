// ABOUTME: Picker-mode runtime state holder. Enforces mutual exclusion across
// ABOUTME: live/frozen/picking/annotating modes via a single RunMode enum.

use std::sync::Mutex;

use crate::window_picker::{DisplayBounds, PickableWindow};

#[derive(Debug, Clone, PartialEq)]
pub enum RunMode {
    Idle,
    Live,
    Frozen,
    Picking { session: PickerSession },
    Annotating { session: AnnotatingSession },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickerSession {
    pub windows: Vec<PickableWindow>,
    pub displays: Vec<DisplayBounds>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnnotatingSession {
    pub window_id: u32,
    pub window: PickableWindow,
    pub display: DisplayBounds,
}

struct State {
    mode: RunMode,
    /// Bumped on every transition, so a value names one session.
    generation: u64,
}

impl State {
    fn enter(&mut self, mode: RunMode) -> u64 {
        self.mode = mode;
        self.generation += 1;
        self.generation
    }
}

pub struct PickerStateHolder {
    inner: Mutex<State>,
}

impl PickerStateHolder {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(State {
                mode: RunMode::Idle,
                generation: 0,
            }),
        }
    }

    pub fn current(&self) -> RunMode {
        self.inner.lock().unwrap().mode.clone()
    }

    pub fn generation(&self) -> u64 {
        self.inner.lock().unwrap().generation
    }

    pub fn try_enter_live(&self) -> Result<u64, String> {
        let mut g = self.inner.lock().unwrap();
        if !matches!(g.mode, RunMode::Idle) {
            return Err(format!("cannot enter live from {:?}", g.mode));
        }
        Ok(g.enter(RunMode::Live))
    }

    pub fn try_enter_frozen(&self) -> Result<u64, String> {
        let mut g = self.inner.lock().unwrap();
        if !matches!(g.mode, RunMode::Idle) {
            return Err(format!("cannot enter frozen from {:?}", g.mode));
        }
        Ok(g.enter(RunMode::Frozen))
    }

    pub fn try_enter_picking(&self, session: PickerSession) -> Result<u64, String> {
        let mut g = self.inner.lock().unwrap();
        if !matches!(g.mode, RunMode::Idle) {
            return Err(format!("cannot enter picking from {:?}", g.mode));
        }
        Ok(g.enter(RunMode::Picking { session }))
    }

    pub fn try_select_window(&self, session: AnnotatingSession) -> Result<u64, String> {
        let mut g = self.inner.lock().unwrap();
        if !matches!(g.mode, RunMode::Picking { .. }) {
            return Err(format!("cannot select window from {:?}", g.mode));
        }
        Ok(g.enter(RunMode::Annotating { session }))
    }

    pub fn reset_to_idle(&self) {
        self.inner.lock().unwrap().enter(RunMode::Idle);
    }

    /// Reset to idle only if the session `generation` is still current. Never
    /// panics, so a `Drop` guard can call it.
    pub fn reset_if_generation(&self, generation: u64) -> bool {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.generation != generation {
            return false;
        }
        g.enter(RunMode::Idle);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window_picker::WindowBounds;

    fn session() -> PickerSession {
        PickerSession {
            windows: vec![],
            displays: vec![DisplayBounds {
                display_index: 0,
                x: 0,
                y: 0,
                w: 2560,
                h: 1414,
                scale_factor: 2.0,
            }],
        }
    }

    fn pw() -> PickableWindow {
        PickableWindow {
            window_id: 7,
            app_name: "Safari".into(),
            title: "x".into(),
            bounds: WindowBounds {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            display_index: 0,
            layer: 0,
            visible_regions: vec![],
        }
    }

    fn ann() -> AnnotatingSession {
        AnnotatingSession {
            window_id: 7,
            window: pw(),
            display: DisplayBounds {
                display_index: 0,
                x: 0,
                y: 0,
                w: 1,
                h: 1,
                scale_factor: 1.0,
            },
        }
    }

    #[test]
    fn starts_idle() {
        let h = PickerStateHolder::new();
        assert!(matches!(h.current(), RunMode::Idle));
    }

    #[test]
    fn enters_picking_from_idle() {
        let h = PickerStateHolder::new();
        h.try_enter_picking(session()).unwrap();
        assert!(matches!(h.current(), RunMode::Picking { .. }));
    }

    #[test]
    fn rejects_picking_from_live() {
        let h = PickerStateHolder::new();
        h.try_enter_live().unwrap();
        let err = h.try_enter_picking(session()).unwrap_err();
        assert!(err.contains("Live"), "got: {err}");
    }

    #[test]
    fn picker_to_annotating_succeeds() {
        let h = PickerStateHolder::new();
        h.try_enter_picking(session()).unwrap();
        h.try_select_window(ann()).unwrap();
        assert!(matches!(h.current(), RunMode::Annotating { .. }));
    }

    #[test]
    fn select_window_rejected_from_idle() {
        let h = PickerStateHolder::new();
        let err = h.try_select_window(ann()).unwrap_err();
        assert!(err.contains("Idle"));
    }

    #[test]
    fn each_session_start_and_reset_bumps_the_generation() {
        let h = PickerStateHolder::new();
        let live = h.try_enter_live().unwrap();
        assert_eq!(h.generation(), live);
        h.reset_to_idle();
        let frozen = h.try_enter_frozen().unwrap();
        assert!(frozen > live + 1, "reset must bump too: {live} -> {frozen}");
        h.reset_to_idle();
        let picking = h.try_enter_picking(session()).unwrap();
        let annotating = h.try_select_window(ann()).unwrap();
        assert!(picking > frozen && annotating > picking);
    }

    #[test]
    fn failed_transition_keeps_the_generation() {
        let h = PickerStateHolder::new();
        let live = h.try_enter_live().unwrap();
        assert!(h.try_enter_frozen().is_err());
        assert_eq!(h.generation(), live);
    }

    #[test]
    fn reset_if_generation_resets_its_own_session() {
        let h = PickerStateHolder::new();
        let live = h.try_enter_live().unwrap();
        assert!(h.reset_if_generation(live));
        assert!(matches!(h.current(), RunMode::Idle));
    }

    #[test]
    fn reset_if_generation_leaves_a_newer_session() {
        let h = PickerStateHolder::new();
        let old = h.try_enter_live().unwrap();
        h.reset_to_idle();
        h.try_enter_picking(session()).unwrap();
        assert!(!h.reset_if_generation(old));
        assert!(matches!(h.current(), RunMode::Picking { .. }));
    }

    #[test]
    fn reset_if_generation_survives_a_poisoned_lock() {
        let h = std::sync::Arc::new(PickerStateHolder::new());
        let live = h.try_enter_live().unwrap();
        let poisoner = h.clone();
        let _ = std::thread::spawn(move || {
            let _g = poisoner.inner.lock().unwrap();
            panic!("poison the lock");
        })
        .join();
        assert!(h.reset_if_generation(live));
    }

    #[test]
    fn reset_to_idle_from_annotating() {
        let h = PickerStateHolder::new();
        h.try_enter_picking(session()).unwrap();
        h.try_select_window(ann()).unwrap();
        h.reset_to_idle();
        assert!(matches!(h.current(), RunMode::Idle));
    }
}
