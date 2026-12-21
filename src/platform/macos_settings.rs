use crate::{motion::blink::BlinkSettings, platform::Settings};

#[cfg(target_os = "macos")]
pub(super) fn read() -> Settings {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSUserDefaults, ns_string};
    let defaults = unsafe { NSUserDefaults::standardUserDefaults() };
    let value = |key| unsafe {
        defaults
            .objectForKey(key)
            .map(|_| defaults.integerForKey(key) as i64)
    };
    settings(
        unsafe { NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() },
        value(ns_string!("NSTextInsertionPointBlinkPeriodOn")),
        value(ns_string!("NSTextInsertionPointBlinkPeriodOff")),
    )
}

fn settings(reduced_motion: bool, on: Option<i64>, off: Option<i64>) -> Settings {
    let blink = match (on, off) {
        (None, None) | (Some(0), Some(0)) | (Some(..0), _) | (_, Some(..0)) => {
            BlinkSettings::default()
        }
        (Some(60_001..), _) | (Some(1..), Some(0)) => {
            BlinkSettings::from_desktop(Some(false), None, None)
        }
        (Some(a), Some(b)) => BlinkSettings::from_desktop(None, Some(a.saturating_add(b)), None),
        (Some(ms), None) | (None, Some(ms)) if ms > 0 => {
            BlinkSettings::from_desktop(None, Some(ms.saturating_mul(2)), None)
        }
        _ => BlinkSettings::default(),
    };
    Settings {
        reduced_motion,
        blink,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_caret_preferences_fall_back_for_missing_or_invalid_intervals() {
        for (on, off) in [
            (None, None),
            (Some(0), Some(0)),
            (Some(-1), Some(400)),
            (None, Some(-5)),
        ] {
            assert_eq!(settings(false, on, off), Settings::default());
        }
        let reduced = settings(true, Some(700), Some(300));
        assert!(reduced.reduced_motion && reduced.blink.enabled);
        assert_eq!(reduced.blink.period, 1.);
        assert_eq!(settings(false, None, Some(500)).blink.period, 1.);
        assert_eq!(settings(false, Some(450), None).blink.period, 0.9);
        assert_eq!(settings(false, Some(1), Some(1)).blink.period, 0.1);
        assert_eq!(settings(false, Some(1), Some(i64::MAX)).blink.period, 2.5);
        assert!(!settings(false, Some(500), Some(0)).blink.enabled);
        assert!(!settings(false, Some(i64::MAX), None).blink.enabled);
    }
}
