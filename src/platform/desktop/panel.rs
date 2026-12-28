use crate::platform::{WindowOptions, panel::place};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;
use winit::window::{Window, WindowAttributes, WindowLevel};

pub(super) struct Spot {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
}

impl Spot {
    pub fn find(el: &ActiveEventLoop, options: &WindowOptions) -> Option<Self> {
        let pointer = pointer();
        let screen = el
            .available_monitors()
            .find(|screen| pointer.is_some_and(|at| holds(screen, at)))
            .or_else(|| el.primary_monitor())?;
        Some(Self::on(
            screen.position(),
            screen.size(),
            screen.scale_factor(),
            (options.width, options.height),
        ))
    }

    fn on(
        origin: PhysicalPosition<i32>,
        screen: PhysicalSize<u32>,
        scale: f64,
        panel: (u32, u32),
    ) -> Self {
        let pixels = |length: u32| (f64::from(length) * scale).round() as i32;
        let whole = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
        let place = place(
            (whole(screen.width), whole(screen.height)),
            (pixels(panel.0), pixels(panel.1)),
        );
        Self {
            position: PhysicalPosition::new(
                origin.x.saturating_add(place.x),
                origin.y.saturating_add(place.y),
            ),
            size: PhysicalSize::new(place.width.unsigned_abs(), place.height.unsigned_abs()),
        }
    }

    pub fn apply(&self, window: &Window) {
        window.set_outer_position(self.position);
        let _ = window.request_inner_size(self.size);
    }
}

pub(super) fn attributes(window: WindowAttributes) -> WindowAttributes {
    let window = window
        .with_decorations(false)
        .with_resizable(false)
        .with_window_level(WindowLevel::AlwaysOnTop);
    #[cfg(target_os = "windows")]
    let window = {
        use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
        window
            .with_skip_taskbar(true)
            .with_undecorated_shadow(true)
            .with_corner_preference(CornerPreference::Round)
    };
    window
}

fn holds(screen: &MonitorHandle, at: (i32, i32)) -> bool {
    let (origin, size) = (screen.position(), screen.size());
    let within = |at: i32, start: i32, length: u32| {
        (0..i64::from(length)).contains(&(i64::from(at) - i64::from(start)))
    };
    within(at.0, origin.x, size.width) && within(at.1, origin.y, size.height)
}

#[cfg(target_os = "windows")]
fn pointer() -> Option<(i32, i32)> {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut at = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut at) } != 0).then_some((at.x, at.y))
}

#[cfg(not(target_os = "windows"))]
fn pointer() -> Option<(i32, i32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_has_no_frame_and_one_size_and_stays_on_top() {
        let asked = attributes(WindowAttributes::default());
        assert!(!asked.decorations && !asked.resizable);
        assert_eq!(asked.window_level, WindowLevel::AlwaysOnTop);
        #[cfg(target_os = "windows")]
        assert!(format!("{asked:?}").contains("skip_taskbar: true"));
    }

    #[test]
    fn a_panel_follows_the_screen_and_its_scale() {
        let spot = Spot::on(
            PhysicalPosition::new(-2560, 40),
            PhysicalSize::new(2560, 1440),
            1.5,
            (600, 460),
        );
        assert_eq!(spot.position, PhysicalPosition::new(-1730, 328));
        assert_eq!(spot.size, PhysicalSize::new(900, 690));
        let small = Spot::on(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(800, 600),
            2.0,
            (600, 460),
        );
        assert_eq!(small.position, PhysicalPosition::new(0, 0));
        assert_eq!(small.size, PhysicalSize::new(800, 600));
    }
}
