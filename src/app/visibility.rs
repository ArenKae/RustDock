use crate::model::config::Behavior;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockVisibilityState {
    Hidden,
    Background,
    Raised,
    LowerPending,
    Pinned,
    Suppressed,
}

impl DockVisibilityState {
    pub fn resting(behavior: Behavior) -> Self {
        match behavior {
            Behavior::RaiseOnHover => Self::Background,
            Behavior::AutoHide => Self::Hidden,
            Behavior::AlwaysOnTop => Self::Raised,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisibilityEvent {
    PointerEntered,
    PointerLeft,
    LowerTimerElapsed { pointer_inside: bool },
    PopupOpened,
    PopupClosed { pointer_inside: bool },
    FullscreenEntered,
    FullscreenExited,
    BehaviorChanged(Behavior),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisibilityEffect {
    CancelLowerTimer,
    ClosePopups,
    Show,
    RaiseTopmost,
    Lower,
    Hide,
    StartLowerTimer,
    ArmTrigger,
    DisarmTrigger,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub state: DockVisibilityState,
    pub behavior: Behavior,
    pub effects: Vec<VisibilityEffect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presentation {
    Hidden,
    Lowered,
    Raised,
}

pub fn startup(behavior: Behavior) -> Transition {
    let state = DockVisibilityState::resting(behavior);
    let mut effects = presentation_effects(Presentation::Hidden, presentation(state, behavior));
    if trigger_armed(state, behavior) {
        effects.push(VisibilityEffect::ArmTrigger);
    }
    Transition {
        state,
        behavior,
        effects,
    }
}

pub fn transition(
    state: DockVisibilityState,
    event: VisibilityEvent,
    behavior: Behavior,
) -> Transition {
    use DockVisibilityState::{LowerPending, Pinned};
    use VisibilityEffect::{
        ArmTrigger, CancelLowerTimer, ClosePopups, DisarmTrigger, StartLowerTimer,
    };

    let Some(next) = next_state(state, event, behavior) else {
        return Transition {
            state,
            behavior,
            effects: Vec::new(),
        };
    };
    let next_behavior = match event {
        VisibilityEvent::BehaviorChanged(changed) => changed,
        _ => behavior,
    };

    let timer_running =
        state == LowerPending && !matches!(event, VisibilityEvent::LowerTimerElapsed { .. });
    let popups_open = (state == Pinned || event == VisibilityEvent::PopupOpened)
        && !matches!(event, VisibilityEvent::PopupClosed { .. });

    let mut effects = Vec::new();
    if timer_running && next != LowerPending {
        effects.push(CancelLowerTimer);
    }
    if popups_open && next != Pinned {
        effects.push(ClosePopups);
    }
    effects.extend(presentation_effects(
        presentation(state, behavior),
        presentation(next, next_behavior),
    ));
    if !timer_running && next == LowerPending {
        effects.push(StartLowerTimer);
    }
    match (
        trigger_armed(state, behavior),
        trigger_armed(next, next_behavior),
    ) {
        (false, true) => effects.push(ArmTrigger),
        (true, false) => effects.push(DisarmTrigger),
        _ => {}
    }
    Transition {
        state: next,
        behavior: next_behavior,
        effects,
    }
}

fn next_state(
    state: DockVisibilityState,
    event: VisibilityEvent,
    behavior: Behavior,
) -> Option<DockVisibilityState> {
    use DockVisibilityState::*;
    use VisibilityEvent::*;

    let pointer_driven = behavior != Behavior::AlwaysOnTop;
    match (state, event) {
        (Suppressed, FullscreenExited) => Some(DockVisibilityState::resting(behavior)),
        (Suppressed, BehaviorChanged(changed)) if changed != behavior => Some(Suppressed),
        (Suppressed, PopupOpened) => Some(Suppressed),
        (Suppressed, _) => None,
        (_, FullscreenEntered) => Some(Suppressed),
        (_, BehaviorChanged(changed)) if changed != behavior => {
            Some(DockVisibilityState::resting(changed))
        }
        (Background | Hidden | LowerPending, PointerEntered) if pointer_driven => Some(Raised),
        (Raised, PointerLeft) if pointer_driven => Some(LowerPending),
        (LowerPending, LowerTimerElapsed { pointer_inside }) => Some(if pointer_inside {
            Raised
        } else {
            DockVisibilityState::resting(behavior)
        }),
        (Background | Hidden | Raised | LowerPending, PopupOpened) => Some(Pinned),
        (Pinned, PopupClosed { pointer_inside }) => Some(if pointer_inside || !pointer_driven {
            Raised
        } else {
            LowerPending
        }),
        _ => None,
    }
}

fn presentation(state: DockVisibilityState, behavior: Behavior) -> Presentation {
    match state {
        DockVisibilityState::Hidden => Presentation::Hidden,
        DockVisibilityState::Background => Presentation::Lowered,
        DockVisibilityState::Raised
        | DockVisibilityState::LowerPending
        | DockVisibilityState::Pinned => Presentation::Raised,
        DockVisibilityState::Suppressed if behavior == Behavior::AutoHide => Presentation::Hidden,
        DockVisibilityState::Suppressed => Presentation::Lowered,
    }
}

fn presentation_effects(from: Presentation, to: Presentation) -> Vec<VisibilityEffect> {
    use VisibilityEffect::{Hide, Lower, RaiseTopmost, Show};
    match (from, to) {
        (Presentation::Hidden, Presentation::Lowered) => vec![Show, Lower],
        (Presentation::Hidden, Presentation::Raised) => vec![Show, RaiseTopmost],
        (Presentation::Lowered, Presentation::Raised) => vec![RaiseTopmost],
        (Presentation::Raised, Presentation::Lowered) => vec![Lower],
        (Presentation::Lowered | Presentation::Raised, Presentation::Hidden) => vec![Hide],
        _ => Vec::new(),
    }
}

pub fn trigger_armed(state: DockVisibilityState, behavior: Behavior) -> bool {
    state != DockVisibilityState::Suppressed && behavior != Behavior::AlwaysOnTop
}

pub fn writes_deferred(shown_once: bool, surface_visible: Option<bool>) -> bool {
    shown_once && surface_visible == Some(false)
}

#[cfg(test)]
mod tests {
    use super::DockVisibilityState::*;
    use super::VisibilityEffect::*;
    use super::VisibilityEvent::*;
    use super::*;

    const STATES: [DockVisibilityState; 6] =
        [Hidden, Background, Raised, LowerPending, Pinned, Suppressed];
    const BEHAVIORS: [Behavior; 3] = [
        Behavior::RaiseOnHover,
        Behavior::AutoHide,
        Behavior::AlwaysOnTop,
    ];

    fn events() -> Vec<VisibilityEvent> {
        let mut events = vec![
            PointerEntered,
            PointerLeft,
            LowerTimerElapsed {
                pointer_inside: true,
            },
            LowerTimerElapsed {
                pointer_inside: false,
            },
            PopupOpened,
            PopupClosed {
                pointer_inside: true,
            },
            PopupClosed {
                pointer_inside: false,
            },
            FullscreenEntered,
            FullscreenExited,
        ];
        events.extend(BEHAVIORS.map(BehaviorChanged));
        events
    }

    fn step(
        state: DockVisibilityState,
        event: VisibilityEvent,
        behavior: Behavior,
    ) -> (DockVisibilityState, Vec<VisibilityEffect>) {
        let result = transition(state, event, behavior);
        (result.state, result.effects)
    }

    const HOVER: Behavior = Behavior::RaiseOnHover;
    const AUTO_HIDE: Behavior = Behavior::AutoHide;
    const ON_TOP: Behavior = Behavior::AlwaysOnTop;

    #[test]
    fn resting_state_follows_the_behavior() {
        assert_eq!(DockVisibilityState::resting(HOVER), Background);
        assert_eq!(DockVisibilityState::resting(AUTO_HIDE), Hidden);
        assert_eq!(DockVisibilityState::resting(ON_TOP), Raised);
    }

    #[test]
    fn startup_reaches_the_resting_presentation_from_a_hidden_window() {
        assert_eq!(startup(HOVER).effects, vec![Show, Lower, ArmTrigger]);
        assert_eq!(startup(AUTO_HIDE).effects, vec![ArmTrigger]);
        assert_eq!(startup(ON_TOP).effects, vec![Show, RaiseTopmost]);
    }

    #[test]
    fn writes_reach_a_dock_that_slint_has_never_shown() {
        for visible in [None, Some(false), Some(true)] {
            assert!(!writes_deferred(false, visible), "{visible:?}");
        }
    }

    #[test]
    fn writes_wait_while_a_shown_dock_is_hidden() {
        assert!(writes_deferred(true, Some(false)));
        assert!(!writes_deferred(true, Some(true)));
        assert!(!writes_deferred(true, None));
    }

    #[test]
    fn row_pointer_entered_raises_from_rest() {
        assert_eq!(
            step(Background, PointerEntered, HOVER),
            (Raised, vec![RaiseTopmost])
        );
        assert_eq!(
            step(Hidden, PointerEntered, AUTO_HIDE),
            (Raised, vec![Show, RaiseTopmost])
        );
    }

    #[test]
    fn row_pointer_left_starts_the_lower_timer() {
        assert_eq!(
            step(Raised, PointerLeft, HOVER),
            (LowerPending, vec![StartLowerTimer])
        );
    }

    #[test]
    fn row_pointer_returning_cancels_the_lower_timer() {
        assert_eq!(
            step(LowerPending, PointerEntered, HOVER),
            (Raised, vec![CancelLowerTimer])
        );
    }

    #[test]
    fn row_timer_with_pointer_inside_stays_raised() {
        let elapsed = LowerTimerElapsed {
            pointer_inside: true,
        };
        assert_eq!(step(LowerPending, elapsed, HOVER), (Raised, vec![]));
    }

    #[test]
    fn row_timer_with_pointer_outside_returns_to_rest() {
        let elapsed = LowerTimerElapsed {
            pointer_inside: false,
        };
        assert_eq!(
            step(LowerPending, elapsed, HOVER),
            (Background, vec![Lower])
        );
        assert_eq!(step(LowerPending, elapsed, AUTO_HIDE), (Hidden, vec![Hide]));
    }

    #[test]
    fn row_popup_opened_pins_the_dock() {
        assert_eq!(step(Raised, PopupOpened, HOVER), (Pinned, vec![]));
        assert_eq!(
            step(LowerPending, PopupOpened, HOVER),
            (Pinned, vec![CancelLowerTimer])
        );
        assert_eq!(
            step(Background, PopupOpened, HOVER),
            (Pinned, vec![RaiseTopmost])
        );
        assert_eq!(
            step(Hidden, PopupOpened, AUTO_HIDE),
            (Pinned, vec![Show, RaiseTopmost])
        );
        assert_eq!(step(Raised, PopupOpened, ON_TOP), (Pinned, vec![]));
    }

    #[test]
    fn row_popup_closed_unpins_the_dock() {
        let inside = PopupClosed {
            pointer_inside: true,
        };
        let outside = PopupClosed {
            pointer_inside: false,
        };
        assert_eq!(step(Pinned, inside, HOVER), (Raised, vec![]));
        assert_eq!(
            step(Pinned, outside, HOVER),
            (LowerPending, vec![StartLowerTimer])
        );
        assert_eq!(step(Pinned, outside, ON_TOP), (Raised, vec![]));
    }

    #[test]
    fn row_fullscreen_suppresses_the_dock() {
        assert_eq!(
            step(Background, FullscreenEntered, HOVER),
            (Suppressed, vec![DisarmTrigger])
        );
        assert_eq!(
            step(LowerPending, FullscreenEntered, HOVER),
            (Suppressed, vec![CancelLowerTimer, Lower, DisarmTrigger])
        );
        assert_eq!(
            step(Pinned, FullscreenEntered, HOVER),
            (Suppressed, vec![ClosePopups, Lower, DisarmTrigger])
        );
        assert_eq!(
            step(Raised, FullscreenEntered, AUTO_HIDE),
            (Suppressed, vec![Hide, DisarmTrigger])
        );
        assert_eq!(
            step(Raised, FullscreenEntered, ON_TOP),
            (Suppressed, vec![Lower])
        );
    }

    #[test]
    fn row_fullscreen_exit_returns_to_rest() {
        assert_eq!(
            step(Suppressed, FullscreenExited, HOVER),
            (Background, vec![ArmTrigger])
        );
        assert_eq!(
            step(Suppressed, FullscreenExited, AUTO_HIDE),
            (Hidden, vec![ArmTrigger])
        );
        assert_eq!(
            step(Suppressed, FullscreenExited, ON_TOP),
            (Raised, vec![RaiseTopmost])
        );
    }

    #[test]
    fn row_behavior_change_moves_to_the_new_rest() {
        assert_eq!(
            step(Background, BehaviorChanged(AUTO_HIDE), HOVER),
            (Hidden, vec![Hide])
        );
        assert_eq!(
            step(Hidden, BehaviorChanged(ON_TOP), AUTO_HIDE),
            (Raised, vec![Show, RaiseTopmost, DisarmTrigger])
        );
        assert_eq!(
            step(Raised, BehaviorChanged(HOVER), ON_TOP),
            (Background, vec![Lower, ArmTrigger])
        );
        assert_eq!(
            step(Pinned, BehaviorChanged(AUTO_HIDE), HOVER),
            (Hidden, vec![ClosePopups, Hide])
        );
        assert_eq!(
            step(Suppressed, BehaviorChanged(AUTO_HIDE), HOVER),
            (Suppressed, vec![Hide])
        );
    }

    #[test]
    fn always_on_top_ignores_pointer_and_timer_events() {
        for event in [
            PointerEntered,
            PointerLeft,
            LowerTimerElapsed {
                pointer_inside: false,
            },
        ] {
            assert_eq!(step(Raised, event, ON_TOP), (Raised, vec![]));
        }
    }

    #[test]
    fn nothing_changes_means_no_effects() {
        for behavior in BEHAVIORS {
            for state in STATES {
                for event in events() {
                    let result = transition(state, event, behavior);
                    let mut world = FakeDock::matching(state, behavior);
                    world.receive(event);
                    let unchanged = result.state == state
                        && result.behavior == behavior
                        && world == FakeDock::matching(state, behavior);
                    if unchanged {
                        assert!(
                            result.effects.is_empty(),
                            "{state:?} + {event:?} under {behavior:?} emitted {:?}",
                            result.effects
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_popup_opened_while_suppressed_is_closed_again() {
        assert_eq!(
            step(Suppressed, PopupOpened, HOVER),
            (Suppressed, vec![ClosePopups])
        );
    }

    #[derive(Debug, PartialEq, Eq)]
    struct FakeDock {
        visible: bool,
        topmost: bool,
        timer_running: bool,
        popups_open: bool,
        trigger_armed: bool,
    }

    impl FakeDock {
        fn matching(state: DockVisibilityState, behavior: Behavior) -> Self {
            let shown = presentation(state, behavior);
            Self {
                visible: shown != Presentation::Hidden,
                topmost: shown == Presentation::Raised,
                timer_running: state == LowerPending,
                popups_open: state == Pinned,
                trigger_armed: trigger_armed(state, behavior),
            }
        }

        fn presentation(&self) -> Presentation {
            match (self.visible, self.topmost) {
                (false, _) => Presentation::Hidden,
                (true, true) => Presentation::Raised,
                (true, false) => Presentation::Lowered,
            }
        }

        fn receive(&mut self, event: VisibilityEvent) {
            match event {
                LowerTimerElapsed { .. } => self.timer_running = false,
                PopupOpened => self.popups_open = true,
                PopupClosed { .. } => self.popups_open = false,
                _ => {}
            }
        }

        fn apply(&mut self, effect: VisibilityEffect, context: &str) {
            match effect {
                Show => {
                    assert!(!self.visible, "{context}: Show while visible");
                    self.visible = true;
                }
                Hide => {
                    assert!(self.visible, "{context}: Hide while hidden");
                    self.visible = false;
                }
                RaiseTopmost => {
                    assert!(self.visible, "{context}: RaiseTopmost while hidden");
                    self.topmost = true;
                }
                Lower => {
                    assert!(self.visible, "{context}: Lower while hidden");
                    self.topmost = false;
                }
                StartLowerTimer => {
                    assert!(!self.timer_running, "{context}: timer started twice");
                    self.timer_running = true;
                }
                CancelLowerTimer => {
                    assert!(self.timer_running, "{context}: idle timer cancelled");
                    self.timer_running = false;
                }
                ClosePopups => {
                    assert!(self.popups_open, "{context}: no popup to close");
                    self.popups_open = false;
                }
                ArmTrigger => {
                    assert!(!self.trigger_armed, "{context}: trigger armed twice");
                    self.trigger_armed = true;
                }
                DisarmTrigger => {
                    assert!(self.trigger_armed, "{context}: trigger disarmed twice");
                    self.trigger_armed = false;
                }
            }
        }
    }

    #[test]
    fn effects_always_bring_the_window_to_the_new_state() {
        for behavior in BEHAVIORS {
            for state in STATES {
                for event in events() {
                    let context = format!("{state:?} + {event:?} under {behavior:?}");
                    let result = transition(state, event, behavior);
                    let mut dock = FakeDock::matching(state, behavior);
                    dock.receive(event);
                    for effect in &result.effects {
                        dock.apply(*effect, &context);
                    }
                    let expected = FakeDock::matching(result.state, result.behavior);
                    assert_eq!(dock.presentation(), expected.presentation(), "{context}");
                    assert_eq!(dock.timer_running, expected.timer_running, "{context}");
                    assert_eq!(dock.popups_open, expected.popups_open, "{context}");
                    assert_eq!(dock.trigger_armed, expected.trigger_armed, "{context}");
                }
            }
        }
    }

    #[test]
    fn startup_effects_reach_the_resting_state() {
        for behavior in BEHAVIORS {
            let context = format!("startup under {behavior:?}");
            let result = startup(behavior);
            let mut dock = FakeDock {
                visible: false,
                topmost: false,
                timer_running: false,
                popups_open: false,
                trigger_armed: false,
            };
            for effect in &result.effects {
                dock.apply(*effect, &context);
            }
            assert_eq!(
                dock,
                FakeDock::matching(result.state, behavior),
                "{context}"
            );
        }
    }

    #[test]
    fn a_hover_cycle_returns_to_background() {
        let mut state = Background;
        let mut all_effects = Vec::new();
        for event in [
            PointerEntered,
            PointerLeft,
            PointerEntered,
            PointerLeft,
            LowerTimerElapsed {
                pointer_inside: false,
            },
        ] {
            let result = transition(state, event, HOVER);
            state = result.state;
            all_effects.extend(result.effects);
        }
        assert_eq!(state, Background);
        assert_eq!(
            all_effects,
            vec![
                RaiseTopmost,
                StartLowerTimer,
                CancelLowerTimer,
                StartLowerTimer,
                Lower
            ]
        );
    }
}
