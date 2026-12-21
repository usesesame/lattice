use crate::{motion::blink::BlinkSettings, platform::Settings};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCaretBlinkTime, SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
};

pub(super) fn read() -> Settings {
    let mut animations = 0i32;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&raw mut animations).cast(),
            0,
        )
    };
    settings(ok != 0 && animations != 0, unsafe { GetCaretBlinkTime() })
}

fn settings(animations: bool, interval: u32) -> Settings {
    let blink = match interval {
        0 => BlinkSettings::default(),
        u32::MAX => BlinkSettings::from_desktop(Some(false), None, None),
        ms => BlinkSettings::from_desktop(None, Some(i64::from(ms) * 2), None),
    };
    Settings {
        reduced_motion: !animations,
        blink,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_reports_a_half_cycle_and_can_disable_blinking_independently() {
        let steady = settings(true, u32::MAX);
        assert!(!steady.blink.enabled && !steady.reduced_motion);
        let reduced = settings(false, 500);
        assert!(reduced.reduced_motion && reduced.blink.enabled);
        assert_eq!(reduced.blink.period, 1.);
        assert_eq!(settings(true, 0).blink, BlinkSettings::default());
        assert_eq!(settings(true, u32::MAX - 1).blink.period, 2.5);
    }
}
