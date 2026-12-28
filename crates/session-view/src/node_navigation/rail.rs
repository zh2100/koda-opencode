use super::*;
use render::Nodes;
use rune::{Tracked, Tx};

pub(super) const SAFE: f32 = 16.;
pub(super) const ARROW: f32 = 24.;

#[derive(Clone)]
pub(super) struct Anchor {
    first: String,
    inset: f32,
}

#[derive(Clone, Default)]
pub(super) enum Position {
    #[default]
    Follow,
    Browse(Anchor),
    Sliding {
        target: Anchor,
        distance: f32,
        start: f64,
        remaining: f32,
    },
}

#[derive(Clone, Default)]
pub(super) enum Aim {
    #[default]
    Rest,
    Pointer(String, f32),
    Key(String),
    Suppressed(String),
}

impl Aim {
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Rest => None,
            Self::Pointer(id, _) | Self::Key(id) | Self::Suppressed(id) => Some(id),
        }
    }
}

#[derive(Default, Clone)]
enum Delivery {
    #[default]
    Idle,
    Awaiting {
        deadline: f64,
    },
}

#[derive(Default, Clone)]
pub(super) struct Rail {
    delivery: Delivery,
    pub position: Position,
    pub aim: Aim,
    pub card_height: f32,
    pub row: Option<String>,
}

pub(super) enum Event {
    MeasureCard(f32),
    Browse(Anchor),
    Slide(Anchor, f32, f64),
    Tick(f64),
    Suspend,
    Hover(String, f32),
    Leave,
    Dismiss,
    Key(String),
    Blur,
    Jump(String, f64),
    Delivered,
    Body,
    Read(Option<String>),
}

pub(super) fn step(rail: &mut Rail, event: Event) -> bool {
    match event {
        Event::MeasureCard(height) => {
            if (rail.card_height - height).abs() < 0.5 {
                return false;
            }
            rail.card_height = height;
        }
        Event::Read(row) => {
            if row == rail.row {
                return false;
            }
            rail.row = row;
        }
        Event::Hover(id, d) => {
            if matches!(&rail.aim,Aim::Suppressed(old) if old==&id) {
                return false;
            }
            rail.aim = Aim::Pointer(id, d);
        }
        Event::Leave => {
            if matches!(rail.aim, Aim::Key(_)) {
                return false;
            }
            rail.aim = Aim::Rest;
        }
        Event::Key(id) => rail.aim = Aim::Key(id),
        Event::Blur => rail.aim = Aim::Rest,
        Event::Dismiss => {
            if let Some(id) = rail.aim.id() {
                rail.aim = Aim::Suppressed(id.to_owned())
            }
        }
        Event::Jump(id, now) => {
            rail.delivery = Delivery::Awaiting { deadline: now + 10. };
            rail.position = Position::Follow;
            rail.aim = Aim::Suppressed(id);
        }
        Event::Delivered => rail.delivery = Delivery::Idle,
        Event::Browse(anchor) => rail.position = Position::Browse(anchor),
        Event::Slide(target, distance, start) => {
            rail.position = Position::Sliding {
                target,
                distance,
                start,
                remaining: distance,
            };
        }
        Event::Tick(now) => {
            let Position::Sliding {
                target,
                distance,
                start,
                remaining,
            } = &mut rail.position
            else {
                return false;
            };
            let t = ((now - *start) / 0.16).clamp(0., 1.) as f32;
            if t >= 1. {
                rail.position = Position::Browse(target.clone());
            } else {
                *remaining = *distance * (1. - t).powi(3);
            }
        }
        Event::Suspend => {
            rail.aim = Aim::Rest;
            rail.delivery = Delivery::Idle;
            if let Position::Sliding { target, .. } = &rail.position {
                rail.position = Position::Browse(target.clone());
            }
        }
        Event::Body => {
            rail.delivery = Delivery::Idle;
            rail.position = Position::Follow;
            rail.aim = Aim::Rest;
        }
    }
    true
}

#[derive(Default, Clone, Copy)]
pub(super) struct Scroll {
    pub offset: f32,
    source: rune::ScrollSource,
}

#[derive(Default)]
pub(super) enum Highlight {
    #[default]
    Off,
    Showing {
        scope: NavigationScope,
        row: String,
        until: f64,
    },
}
enum Flash {
    Show(NavigationScope, String, f64),
    Tick(NavigationScope, f64),
    Cancel,
}
fn flash(state: &mut Highlight, event: Flash) -> bool {
    match event {
        Flash::Show(scope, row, now) => {
            *state = Highlight::Showing {
                scope,
                row,
                until: now + 1.,
            }
        }
        Flash::Tick(active, now) => match state {
            Highlight::Showing { scope, until, .. } if *scope != active || now >= *until => {
                *state = Highlight::Off
            }
            _ => return false,
        },
        Flash::Cancel => *state = Highlight::Off,
    }
    true
}

impl NavigationStore {
    fn expired_jump(&self, scope: &NavigationScope, now: f64, tx: &mut Tx) -> Option<String> {
        let Delivery::Awaiting { deadline } = self.entry(scope).rail.delivery else {
            return None;
        };
        let id = match self.state(scope) {
            NavigationState::WaitingForHistory { node_id, .. }
            | NavigationState::WaitingForProjection { node_id, .. }
            | NavigationState::Scrolling { node_id, .. } => Some(node_id),
            _ => None,
        };
        if now < deadline && id.is_some() {
            tx.wake_at(deadline);
            return None;
        }
        self.change(scope, Event::Delivered);
        id
    }
    pub(crate) fn watch_scroll(&self) -> impl Fn(rune::ScrollPos) + use<> {
        let scroll = self.scroll.clone();
        move |p| {
            scroll.set(Scroll {
                offset: p.offset[1],
                source: p.source,
            })
        }
    }
    pub(crate) fn highlighted(&self, session: &str, key: &str) -> bool {
        matches!(&*self.highlight,Highlight::Showing{scope,row,..} if scope.session_id==session && row==key)
    }
    pub(crate) fn highlight_version(&self) -> u64 {
        let _ = &*self.highlight;
        Tracked::version(&self.highlight)
    }
    pub(super) fn change(&self, scope: &NavigationScope, event: Event) -> bool {
        if self.is_active(scope) && step(&mut self.entry(scope).rail, event) {
            Tracked::touch(&self.repaint);
            true
        } else {
            false
        }
    }
}

pub(super) fn poll<S: TimelineHost>(s: &mut S, scope: &NavigationScope, tx: &mut Tx) -> bool {
    let now = tx.clock();
    let store = s.navigation_store();
    let marks = s.ends().recall.marks(&scope.session_id);
    let mut changed = store.change(scope, Event::Read(marks.reading_row()));
    if store.change(scope, Event::Tick(now)) {
        changed = true;
        tx.instant();
        tx.wake_at(now + 1. / 120.);
    }
    let scroll = store.scroll.get();
    let mut effect = Flash::Tick(scope.clone(), now);
    if scroll.source == rune::ScrollSource::Direct {
        store.scroll.set(Scroll {
            offset: scroll.offset,
            ..Default::default()
        });
        store.close(scope);
        changed |= store.change(scope, Event::Body);
        effect = Flash::Cancel;
    } else if let NavigationState::Scrolling { row_key, .. } = store.state(scope)
        && marks.drawn_offset(&row_key).is_some()
    {
        store.observe_geometry(scope, marks.geometry_generation(), &row_key);
        effect = Flash::Show(scope.clone(), row_key, now);
        tx.wake_at(now + 1.);
        changed = true;
    }
    if let Some(id) = store.expired_jump(scope, now, tx) {
        store.target_unavailable(
            scope,
            id,
            usage::tr("无法定位该记录，请重试", "Could not locate the prompt. Try again.").into(),
        );
        changed = true;
    }
    match store.poll_preview(scope, now) {
        PreviewEffect::Changed => {
            if matches!(store.preview(scope), PreviewState::Away) {
                store.change(scope, Event::Leave);
            }
            Tracked::touch(&store.repaint);
            tx.motion_curve(rune::Curve::tween(0.12, rune::Easing::EASE_OUT));
            changed = true;
        }
        PreviewEffect::WakeAt(at) => tx.wake_at(at),
        _ => {}
    }
    if !matches!(
        (&*store.highlight, &effect),
        (Highlight::Off, Flash::Tick(..) | Flash::Cancel)
    ) {
        if let (
            Highlight::Showing {
                scope: shown, until, ..
            },
            Flash::Tick(active, t),
        ) = (&*store.highlight, &effect)
            && shown == active
            && t < until
        {
            tx.wake_at(*until)
        } else {
            changed |= flash(&mut s.navigation_store_mut().highlight, effect);
        }
    }
    changed
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub viewport: [f32; 2],
    pub height: f32,
    pub top: f32,
    pub width: f32,
    pub x: f32,
    pub space: f32,
    pub offset: f32,
    pub max: f32,
    pub slot: f32,
}

impl Layout {
    pub fn new(rail: &Rail, data: &Nodes, current: usize, content: f32, viewport: [f32; 2]) -> Self {
        let [w, h] = viewport;
        // The viewport excludes the sticky header (packages/app/src/pages/session/timeline/
        // message-timeline.tsx) and composer. Keep the ring inside the clip at both extremes.
        let total = (data.items.len() - 1) as f32 * PITCH + 14.;
        let safe = (h - 2. * SAFE).max(0.);
        let available = (h * 0.8).floor().min(safe);
        let slot = if total > available && safe >= 2. * ARROW + 14. {
            ARROW
        } else {
            0.
        };
        let height = total.min(available).min(safe - 2. * slot);
        let max = total - height;
        let gutter = ((w - content) * 0.5).max(crate::style::sides() * 0.5).min(w).max(10.);
        let x = (gutter * 0.5).clamp(5., 12.);
        let space = (gutter - x - 6.).clamp(0., 24.);
        let width = if matches!(rail.aim, Aim::Pointer(..) | Aim::Key(_)) {
            gutter.min(x + space + 14.)
        } else {
            gutter.min(24.)
        };
        let locate = |a: &Anchor| data.by_id.get(&a.first).map(|i| *i as f32 * PITCH + a.inset);
        let offset = match &rail.position {
            Position::Browse(anchor) => locate(anchor),
            Position::Sliding { target, remaining, .. } => locate(target).map(|o| o - remaining),
            Position::Follow => None,
        }
        .unwrap_or(current as f32 * PITCH + 7. - height * 0.5)
        .clamp(0., max);
        Self {
            viewport: [w, safe],
            height,
            top: (safe - height) * 0.5,
            slot,
            width,
            x,
            space,
            offset,
            max,
        }
    }
    pub fn anchor(self, data: &Nodes, offset: f32) -> Anchor {
        let off = offset.clamp(0., self.max);
        let i = ((off / PITCH) as usize).min(data.items.len() - 1);
        Anchor {
            first: data.items[i].id.clone(),
            inset: off - i as f32 * PITCH,
        }
    }
    pub fn browse(self, data: &Nodes, offset: f32) -> Event {
        Event::Browse(self.anchor(data, offset))
    }
    pub fn pick(self, data: &Nodes, aim: &Aim, x: f32, y: f32) -> (usize, f32) {
        let last = data.items.len() - 1;
        let f = ((y + self.offset - 7.) / PITCH).clamp(0., last as f32);
        let prev = aim.id().and_then(|id| data.by_id.get(id)).copied();
        let mut i = prev
            .filter(|i| (f - *i as f32).abs() * PITCH <= PITCH * 0.5 + 1.5)
            .unwrap_or_else(|| (f - 0.5).ceil() as usize);
        if x > self.x + 4.
            && let Some(at) = prev
        {
            let focus = at as f32
                + match aim {
                    Aim::Pointer(_, d) => *d,
                    _ => 0.,
                };
            for j in i.saturating_sub(2)..=(i + 2).min(last) {
                let (cx, cy, size) = self.dot(j, Some(focus), last + 1);
                if (cx - x).hypot(cy - y) <= size * 0.5 {
                    i = j;
                    break;
                }
            }
        }
        (i, f - i as f32)
    }
    pub fn dot(self, i: usize, focus: Option<f32>, count: usize) -> (f32, f32, f32) {
        let y = i as f32 * PITCH + 7. - self.offset;
        let Some(f) = focus else { return (self.x, y, DOT) };
        let d = i as f32 - f;
        let radius = ((count - 1) as f32).clamp(2., 7.);
        let phase = (d.abs() / radius).min(1.) * std::f32::consts::PI;
        let scale = (count as f32 / 5.).min(1.);
        let weight = (1. + phase.cos()) * 0.5 * scale;
        let room = if d > 0. { count - 1 - i } else { i };
        let edge = if d > 0. { self.height - y } else { y };
        let spread = (phase.sin().max(0.).powi(2) * 5. * scale)
            .min(room as f32 * 1.5)
            .min((edge - 7.).max(0.) * 0.25);
        (self.x + self.space * weight, y + spread * d.signum(), DOT + 4. * weight)
    }
}
