use slint::Window;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::window::Theme;

use crate::model::config::ThemeMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameLook {
    pub dark: Option<bool>,
    pub framed: bool,
}

pub fn effective_dark(theme: ThemeMode, system_dark: Option<bool>) -> Option<bool> {
    theme.forced_dark().or(system_dark)
}

pub fn frame_look(theme: ThemeMode, framed: bool, system_dark: Option<bool>) -> FrameLook {
    let dark = effective_dark(theme, system_dark);
    FrameLook {
        dark,
        framed: framed && dark.is_some(),
    }
}

pub fn system_dark(window: &Window) -> Option<bool> {
    window
        .with_winit_window(|native| native.theme().map(|theme| theme == Theme::Dark))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEMS: [Option<bool>; 3] = [None, Some(false), Some(true)];

    #[test]
    fn a_forced_theme_wins_over_the_system_and_the_system_theme_is_followed_otherwise() {
        for system in SYSTEMS {
            assert_eq!(effective_dark(ThemeMode::Light, system), Some(false));
            assert_eq!(effective_dark(ThemeMode::Dark, system), Some(true));
            assert_eq!(effective_dark(ThemeMode::System, system), system);
        }
    }

    #[test]
    fn an_unframed_dock_stays_unframed_in_every_theme() {
        for theme in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            for system in SYSTEMS {
                assert!(!frame_look(theme, false, system).framed);
            }
        }
    }

    #[test]
    fn the_frame_is_dark_in_the_dark_theme_and_light_in_the_light_theme() {
        for system in SYSTEMS {
            let light = frame_look(ThemeMode::Light, true, system);
            assert_eq!((light.framed, light.dark), (true, Some(false)));
            let dark = frame_look(ThemeMode::Dark, true, system);
            assert_eq!((dark.framed, dark.dark), (true, Some(true)));
        }
    }

    #[test]
    fn with_the_system_theme_the_frame_follows_windows_and_waits_until_it_is_known() {
        let look = |system| frame_look(ThemeMode::System, true, system);
        assert_eq!(look(Some(true)).dark, Some(true));
        assert!(look(Some(true)).framed);
        assert_eq!(look(Some(false)).dark, Some(false));
        assert!(look(Some(false)).framed);
        assert_eq!(
            look(None),
            FrameLook {
                dark: None,
                framed: false
            }
        );
    }
}
