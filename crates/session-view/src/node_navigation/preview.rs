pub(crate) const PREVIEW_DELAY: f64 = 0.10;
pub(crate) const PREVIEW_CLOSE_DELAY: f64 = 0.08;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewSource {
    Hover,
    Focus,
    Card,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewPresence {
    Hovered,
    Focused,
    HoveredFocused,
    Card,
    HoveredCard,
    FocusedCard,
    All,
}

impl PreviewPresence {
    fn add(self, source: PreviewSource) -> Self {
        match (self, source) {
            (Self::Hovered, PreviewSource::Focus) | (Self::Focused, PreviewSource::Hover) => Self::HoveredFocused,
            (Self::Hovered, PreviewSource::Card) | (Self::Card, PreviewSource::Hover) => Self::HoveredCard,
            (Self::Focused, PreviewSource::Card) | (Self::Card, PreviewSource::Focus) => Self::FocusedCard,
            (Self::HoveredFocused, PreviewSource::Card)
            | (Self::HoveredCard, PreviewSource::Focus)
            | (Self::FocusedCard, PreviewSource::Hover) => Self::All,
            (presence, _) => presence,
        }
    }

    fn remove(self, source: PreviewSource) -> Option<Self> {
        match (self, source) {
            (Self::Hovered, PreviewSource::Hover) | (Self::Focused, PreviewSource::Focus) => None,
            (Self::Card, PreviewSource::Card) => None,
            (Self::HoveredFocused, PreviewSource::Hover) => Some(Self::Focused),
            (Self::HoveredFocused, PreviewSource::Focus) => Some(Self::Hovered),
            (Self::HoveredCard, PreviewSource::Hover) => Some(Self::Card),
            (Self::HoveredCard, PreviewSource::Card) => Some(Self::Hovered),
            (Self::FocusedCard, PreviewSource::Focus) => Some(Self::Card),
            (Self::FocusedCard, PreviewSource::Card) => Some(Self::Focused),
            (Self::All, PreviewSource::Hover) => Some(Self::FocusedCard),
            (Self::All, PreviewSource::Focus) => Some(Self::HoveredCard),
            (Self::All, PreviewSource::Card) => Some(Self::HoveredFocused),
            (presence, _) => Some(presence),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewState {
    Away,
    Waiting {
        node_id: String,
        anchor: String,
        presence: PreviewPresence,
        due: f64,
    },
    Open {
        node_id: String,
        anchor: String,
        presence: PreviewPresence,
    },
    Closing {
        node_id: String,
        anchor: String,
        due: f64,
    },
}

impl Default for PreviewState {
    fn default() -> Self {
        Self::Away
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewEvent {
    Enter {
        node_id: String,
        anchor: String,
        source: PreviewSource,
        now: f64,
        delay: f64,
    },
    Leave {
        node_id: String,
        source: PreviewSource,
        now: f64,
    },
    Due {
        node_id: String,
        anchor: String,
        now: f64,
    },
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PreviewEffect {
    None,
    WakeAt(f64),
    Changed,
}

pub fn step_preview(state: &mut PreviewState, event: PreviewEvent) -> PreviewEffect {
    match event {
        PreviewEvent::Enter {
            node_id,
            anchor,
            source,
            now,
            delay,
        } => {
            let presence = match state {
                PreviewState::Waiting {
                    node_id: current,
                    presence,
                    ..
                }
                | PreviewState::Open {
                    node_id: current,
                    presence,
                    ..
                } if current == &node_id => presence.add(source),
                PreviewState::Closing { node_id: current, .. } if current == &node_id => match source {
                    PreviewSource::Hover => PreviewPresence::Hovered,
                    PreviewSource::Focus => PreviewPresence::Focused,
                    PreviewSource::Card => PreviewPresence::Card,
                },
                _ => match source {
                    PreviewSource::Hover => PreviewPresence::Hovered,
                    PreviewSource::Focus => PreviewPresence::Focused,
                    PreviewSource::Card => PreviewPresence::Card,
                },
            };
            let immediate = matches!(source, PreviewSource::Focus | PreviewSource::Card)
                || matches!(state, PreviewState::Open { .. } | PreviewState::Closing { .. });
            if immediate || delay <= 0.0 {
                *state = PreviewState::Open {
                    node_id,
                    anchor,
                    presence,
                };
                PreviewEffect::Changed
            } else {
                let due = match state {
                    PreviewState::Waiting { due, .. } => *due,
                    _ => now + delay,
                };
                *state = PreviewState::Waiting {
                    node_id,
                    anchor,
                    presence,
                    due,
                };
                PreviewEffect::WakeAt(due)
            }
        }
        PreviewEvent::Leave { node_id, source, now } => {
            let (current, presence) = match state {
                PreviewState::Waiting {
                    node_id: current,
                    presence,
                    ..
                }
                | PreviewState::Open {
                    node_id: current,
                    presence,
                    ..
                } if current == &node_id => (current.clone(), *presence),
                _ => return PreviewEffect::None,
            };
            match presence.remove(source) {
                Some(presence) => match state {
                    PreviewState::Waiting { anchor, due, .. } => {
                        *state = PreviewState::Waiting {
                            node_id: current,
                            anchor: anchor.clone(),
                            presence,
                            due: *due,
                        };
                        PreviewEffect::None
                    }
                    PreviewState::Open { anchor, .. } => {
                        *state = PreviewState::Open {
                            node_id: current,
                            anchor: anchor.clone(),
                            presence,
                        };
                        PreviewEffect::Changed
                    }
                    PreviewState::Closing { .. } => PreviewEffect::None,
                    PreviewState::Away => PreviewEffect::None,
                },
                None => {
                    if matches!(state, PreviewState::Open { .. }) {
                        let anchor = match state {
                            PreviewState::Open { anchor, .. } => anchor.clone(),
                            _ => unreachable!(),
                        };
                        *state = PreviewState::Closing {
                            node_id: current,
                            anchor,
                            due: now + PREVIEW_CLOSE_DELAY,
                        };
                        PreviewEffect::WakeAt(now + PREVIEW_CLOSE_DELAY)
                    } else {
                        *state = PreviewState::Away;
                        PreviewEffect::Changed
                    }
                }
            }
        }
        PreviewEvent::Due { node_id, anchor, now } => {
            if let PreviewState::Waiting {
                node_id: current,
                anchor: current_anchor,
                presence,
                due,
            } = state
                && current == &node_id
                && current_anchor == &anchor
                && now >= *due
            {
                *state = PreviewState::Open {
                    node_id,
                    anchor,
                    presence: *presence,
                };
                PreviewEffect::Changed
            } else if let PreviewState::Closing {
                node_id: current, due, ..
            } = state
                && current == &node_id
                && now >= *due
            {
                *state = PreviewState::Away;
                PreviewEffect::Changed
            } else {
                PreviewEffect::None
            }
        }
        PreviewEvent::Close => {
            if matches!(state, PreviewState::Away) {
                PreviewEffect::None
            } else {
                *state = PreviewState::Away;
                PreviewEffect::Changed
            }
        }
    }
}
