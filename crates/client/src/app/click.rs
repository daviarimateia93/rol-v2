//! Telling a click from a drag on the left mouse button (milestone 6, D4; docs/PLAN.md,
//! section 2: ROSE-style controls).
//!
//! The same button walks (a click on the ground) and turns the camera (a drag). Which one
//! it was is known only when the cursor moves far enough, or when the button comes up:
//! - while the cursor stays within [`CLICK_THRESHOLD`] of where the button went down, it is
//!   still maybe a click and the camera does not turn (a shaky click never turns the view);
//! - once it goes beyond, it is a drag: the camera turns by the whole movement since the
//!   press, then follows the cursor, and the release does not walk (also when the cursor
//!   came back);
//! - a release that was never a drag is a **click**: it acts on release, since only then is
//!   it known not to be a drag. Its goal is the ground point under the cursor **at the
//!   press** (what the marker showed): the chase camera moves with the character between
//!   press and release, so casting again at the release would aim elsewhere.
//!
//! The threshold is in logical pixels, scaled by the window's scale factor, so it feels the
//! same on a Retina display. Leaving the window or losing focus cancels a press (press,
//! leave, release outside is not a click). roseonline-like's `DragClickGuard` did the same
//! with 4 pixels.

use glam::{Vec2, Vec3};

/// How far the cursor may move between press and release for a click, in logical pixels.
pub const CLICK_THRESHOLD: f32 = 4.0;

/// The state of the left button: up, or down since a press.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClickOrDrag<T = Vec3> {
    press: Option<Press<T>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClickTarget {
    Ground(Vec3),
    Entity(u64),
    Interface(Option<InventoryClick>),
    Character(Option<rol_protocol::Action>),
    SkillBook(Option<rol_protocol::Action>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InventoryClick {
    Action(rol_protocol::Action),
    AskDiscard(rol_protocol::Action),
    ConfirmDiscard(rol_protocol::Action),
    CancelDiscard,
    InspectEquipment(u64),
    AskEquipment(rol_protocol::Action),
    ConfirmEquipment(rol_protocol::Action),
    CancelEquipment,
}

pub(super) fn pick_target(
    on_hud: bool,
    probe: impl FnOnce() -> (Option<Vec3>, Option<u64>),
) -> Option<ClickTarget> {
    if on_hud {
        return None;
    }
    let (ground, entity) = probe();
    entity
        .map(ClickTarget::Entity)
        .or_else(|| ground.map(ClickTarget::Ground))
}

#[test]
fn picking_prefers_the_interface_then_actors_then_the_ground() {
    let ground = Some(Vec3::X);
    assert_eq!(pick_target(true, || panic!("HUD consumes the click")), None);
    assert_eq!(
        pick_target(false, || (ground, Some(7))),
        Some(ClickTarget::Entity(7))
    );
    assert_eq!(
        pick_target(false, || (ground, None)),
        Some(ClickTarget::Ground(Vec3::X))
    );
}

#[test]
fn a_panel_drag_stays_captured_through_release_outside() {
    let mut input = ClickOrDrag::default();
    let item = ClickTarget::Interface(Some(InventoryClick::Action(rol_protocol::Action::Equip {
        item: 1,
    })));
    input.press_captured(Vec2::new(600.0, 140.0), Some(item));
    assert_eq!(input.moved(Vec2::new(200.0, 145.0), 1.0), None);
    assert_eq!(input.moved(Vec2::new(80.0, 180.0), 1.0), None);
    assert_eq!(input.release(), None);
    assert!(!input.is_pressed());

    input.press_captured(Vec2::new(600.0, 140.0), Some(item));
    assert_eq!(input.release(), Some(item));
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Press<T> {
    /// Where the button went down, in physical pixels.
    at: Vec2,
    /// The latest cursor position, in physical pixels.
    last: Vec2,
    /// The ground point under the cursor at the press, if any.
    target: Option<T>,
    /// Whether the cursor went beyond the threshold.
    dragging: bool,
    captured: bool,
}

impl<T> Default for ClickOrDrag<T> {
    fn default() -> Self {
        Self { press: None }
    }
}

impl<T> ClickOrDrag<T> {
    /// The button went down with the cursor at `cursor` (physical pixels), over `ground`.
    pub fn press(&mut self, cursor: Vec2, target: Option<T>) {
        self.press = Some(Press {
            at: cursor,
            last: cursor,
            target,
            dragging: false,
            captured: false,
        });
    }

    /// A gesture started over UI may click its press target, but cannot turn the camera.
    pub fn press_captured(&mut self, cursor: Vec2, target: Option<T>) {
        self.press(cursor, target);
        if let Some(press) = &mut self.press {
            press.captured = true;
        }
    }

    /// The cursor moved to `cursor` (physical pixels). Returns how much to turn the camera
    /// now, in pixels: nothing while the button is up or the press may still be a click;
    /// the whole movement since the press when it becomes a drag; then the movement since
    /// the last position.
    pub fn moved(&mut self, cursor: Vec2, scale_factor: f32) -> Option<Vec2> {
        let press = self.press.as_mut()?;
        let turn = if press.dragging {
            Some(cursor - press.last)
        } else if cursor.distance(press.at) > CLICK_THRESHOLD * scale_factor {
            press.dragging = true;
            Some(cursor - press.at)
        } else {
            None
        };
        press.last = cursor;
        turn.filter(|_| !press.captured)
    }

    /// The button came up. Returns the ground point to walk to if it was a click on the
    /// ground; nothing after a drag, a click on the background or no press.
    pub fn release(&mut self) -> Option<T> {
        let press = self.press.take()?;
        if press.dragging { None } else { press.target }
    }

    /// The cursor left the window or the window lost focus: the press is forgotten.
    pub fn cancel(&mut self) {
        self.press = None;
    }

    /// Whether the button is down (since a press this guard saw).
    #[cfg(test)]
    pub fn is_pressed(&self) -> bool {
        self.press.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUND: Vec3 = Vec3::new(3.0, 0.5, -7.0);

    fn pressed_at(x: f32, y: f32) -> ClickOrDrag {
        let mut guard = ClickOrDrag::default();
        guard.press(Vec2::new(x, y), Some(GROUND));
        guard
    }

    #[test]
    fn a_release_within_the_threshold_is_a_click_on_the_ground_of_the_press() {
        let mut guard = pressed_at(100.0, 100.0);
        assert_eq!(guard.release(), Some(GROUND));
        // shaky: moved, but never beyond 4 pixels, and the camera never turned
        let mut guard = pressed_at(100.0, 100.0);
        assert_eq!(guard.moved(Vec2::new(102.0, 101.0), 1.0), None);
        assert_eq!(guard.moved(Vec2::new(103.0, 102.5), 1.0), None);
        assert!(guard.is_pressed());
        // the goal is the ground of the press, whatever is under the cursor now
        assert_eq!(guard.release(), Some(GROUND));
        assert!(!guard.is_pressed());
        // a click on the background walks nowhere
        let mut guard: ClickOrDrag = ClickOrDrag::default();
        guard.press(Vec2::ZERO, None);
        assert_eq!(guard.release(), None);
    }

    /// Beyond the threshold it is a drag: the camera turns by the whole movement since the
    /// press, then by each movement; the release never walks, also after coming back.
    #[test]
    fn beyond_the_threshold_it_is_a_drag_that_turns_and_never_walks() {
        let mut guard = pressed_at(100.0, 100.0);
        assert_eq!(guard.moved(Vec2::new(103.0, 100.0), 1.0), None);
        assert_eq!(
            guard.moved(Vec2::new(105.0, 98.0), 1.0),
            Some(Vec2::new(5.0, -2.0))
        );
        assert_eq!(
            guard.moved(Vec2::new(107.0, 99.0), 1.0),
            Some(Vec2::new(2.0, 1.0))
        );
        // back to where it started: still a drag
        assert_eq!(
            guard.moved(Vec2::new(100.0, 100.0), 1.0),
            Some(Vec2::new(-7.0, 1.0))
        );
        assert_eq!(guard.release(), None);
        // no press, no turn
        assert_eq!(guard.moved(Vec2::new(300.0, 300.0), 1.0), None);
    }

    /// The threshold is in logical pixels: twice as many physical pixels at scale factor 2.
    #[test]
    fn the_threshold_scales_with_the_display() {
        let mut guard = pressed_at(0.0, 0.0);
        assert_eq!(guard.moved(Vec2::new(6.0, 0.0), 2.0), None);
        assert_eq!(guard.release(), Some(GROUND));
        let mut guard = pressed_at(0.0, 0.0);
        assert_eq!(
            guard.moved(Vec2::new(8.5, 0.0), 2.0),
            Some(Vec2::new(8.5, 0.0))
        );
        assert_eq!(guard.release(), None);
    }

    #[test]
    fn leaving_the_window_cancels_a_press() {
        let mut guard = pressed_at(10.0, 10.0);
        guard.cancel();
        assert_eq!(guard.release(), None);
        assert_eq!(guard.moved(Vec2::new(40.0, 10.0), 1.0), None);
    }
}
