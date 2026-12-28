#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub(crate) fn place(screen: (i32, i32), panel: (i32, i32)) -> Place {
    let screen = (screen.0.max(1), screen.1.max(1));
    let (width, height) = (panel.0.clamp(1, screen.0), panel.1.clamp(1, screen.1));
    Place {
        x: (screen.0 - width) / 2,
        y: (screen.1 / 5).min((screen.1 - height) / 2),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_sits_in_the_upper_middle_and_always_fits() {
        let at = |x, y, width, height| Place {
            x,
            y,
            width,
            height,
        };
        assert_eq!(place((2560, 1440), (600, 460)), at(980, 288, 600, 460));
        assert_eq!(place((1280, 720), (600, 460)), at(340, 130, 600, 460));
        assert_eq!(place((1080, 1920), (600, 460)), at(240, 384, 600, 460));
        assert_eq!(place((400, 300), (600, 460)), at(0, 0, 400, 300));
        assert_eq!(place((0, -4), (600, 460)), at(0, 0, 1, 1));
        assert_eq!(place((1280, 720), (0, 0)), at(639, 144, 1, 1));
    }
}
