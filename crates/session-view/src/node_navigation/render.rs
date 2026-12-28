//! The same prompt IDs and projected targets as packages/app/src/pages/session/timeline/
//! message-timeline.tsx. Koda's dot rail is a sibling of the scroll view, never a timeline row.
use super::*;
use rail::{Aim, Event, Layout};
use rune::{Anim, Curve, Easing, Tx};
use usage::{Summary, tr};

pub(super) struct Node {
    pub id: String,
    pub target: TargetState,
    prompt: String,
    message: usize,
    attachments: usize,
    usage: Rc<Summary>,
}

pub(super) struct Nodes {
    pub items: Vec<Node>,
    pub by_id: HashMap<String, usize>,
    more: bool,
    loading: bool,
    delta: bool,
}

#[derive(PartialEq)]
struct CacheKey {
    scope: NavigationScope,
    version: Option<u64>,
    extras: u64,
    generation: u64,
    history: u64,
    more: bool,
    loading: bool,
    visible: usize,
    prefs: usage::Preferences,
    terms_ready: bool,
}

thread_local! {
    static CACHE: RefCell<Option<(CacheKey,Rc<Nodes>)>>=const{RefCell::new(None)};
}

fn node_data<S: TimelineHost>(
    s: &S,
    t: &Transcript,
    projection: &crate::timeline::Projection,
    scope: &NavigationScope,
) -> Rc<Nodes> {
    let session = &t.session;
    let key = CacheKey {
        scope: scope.clone(),
        version: s.transcript_version(session),
        extras: model::prompt_extras_generation(),
        generation: projection.generation,
        history: s.navigation_history_generation(session),
        more: s.more_above(session),
        loading: s.navigation_history_loading(session),
        visible: t.visible_len(s.session_revert(session)),
        prefs: s.navigation_preferences(),
        terms_ready: s.navigation_terms_ready(session),
    };
    let messages = &t.messages[..key.visible];
    let old = CACHE.with_borrow(|cache| {
        let (old, nodes) = cache.as_ref()?;
        if old.scope != key.scope || old.prefs != key.prefs || old.terms_ready != key.terms_ready {
            return None;
        }
        let same_history = old.history == key.history
            && old.more == key.more
            && old.loading == key.loading
            && old.extras == key.extras;
        Some((old.version?, old.generation, old.visible, nodes.clone(), same_history))
    });
    if key.version.is_some()
        && let Some((v, g, n, nodes, true)) = &old
    {
        if Some(*v) == key.version && *g == key.generation && *n == key.visible {
            return nodes.clone();
        }
        if *g == key.generation
            && let Some(last) = nodes.items.last()
            && s.transcript_changed_from(session, *v).is_some_and(|i| i > last.message)
            && let Some(tail) = messages.get(last.message + 1..)
            && !tail.iter().any(|m| matches!(m, Message::User { .. }))
            && usage::summarize(s, session, tail, &key.prefs) == *last.usage
        {
            CACHE.with_borrow_mut(|c| *c = Some((key, nodes.clone())));
            return nodes.clone();
        }
    }
    // A new projection or streamed tail need not re-read terms for every earlier turn.
    let reusable = old.as_ref().and_then(|(v, _, n, nodes, _)| {
        if let Some(shift) = s.navigation_prepend(*v, key.version?)
            && n.checked_add(shift) == Some(key.visible)
        {
            return Some((*n, shift, nodes));
        }
        let unchanged = if Some(*v) == key.version {
            *n
        } else {
            s.transcript_changed_from(session, *v)?
        };
        Some((unchanged.min(key.visible), 0, nodes))
    });
    let (first, targets) = crate::timeline::user_row_targets_from_projection(t, projection);
    let mut targets: HashMap<_, _> = targets.into_iter().collect();
    let mut items = Vec::with_capacity(targets.len());
    let mut by_id = HashMap::new();
    for (message, m) in messages.iter().enumerate() {
        let Message::User { id, text } = m else { continue };
        if by_id.contains_key(id) {
            continue;
        }
        let target = if let Some(row_key) = targets.remove(&message) {
            TargetState::Ready {
                row_key,
                projection_generation: key.generation,
            }
        } else if key.more && first.is_some_and(|f| message < f) {
            TargetState::WaitingForHistory {
                message_id: id.clone(),
                request: if key.loading {
                    HistoryRequest::InFlight
                } else {
                    HistoryRequest::Pending
                },
            }
        } else {
            TargetState::WaitingForProjection { message_id: id.clone() }
        };
        let previous = reusable.and_then(|(until, shift, nodes)| {
            let i = nodes.by_id.get(id).copied()?;
            (nodes.items[i].message + shift == message && (shift > 0 || nodes.items.get(i + 1)?.message < until))
                .then(|| nodes.items[i].usage.clone())
        });
        by_id.insert(id.clone(), items.len());
        items.push(Node {
            id: id.clone(),
            target,
            message,
            prompt: text.trim().chars().take(180).collect(),
            attachments: model::user_files(id).len(),
            usage: previous
                .unwrap_or_else(|| Rc::new(usage::summarize(s, session, &messages[message + 1..], &key.prefs))),
        });
    }
    let nodes = Rc::new(Nodes {
        items,
        by_id,
        more: key.more,
        loading: key.loading,
        delta: key.prefs.delta,
    });
    if key.version.is_some() {
        CACHE.with_borrow_mut(|c| *c = Some((key, nodes.clone())))
    }
    nodes
}

fn scope<S: TimelineHost>(s: &S, id: &str) -> NavigationScope {
    NavigationScope::new(s.transcript_source_id(), id, s.navigation_service_generation())
}

pub fn snapshot<S: TimelineHost>(s: &S, t: &Transcript) -> LayoutSnapshot {
    let projection = crate::timeline::rows(s, t);
    let node_count = node_data(s, t, &projection, &scope(s, &t.session)).items.len();
    LayoutSnapshot {
        mode: LayoutMode::EqualSpacing,
        generation: projection.generation,
        measured: false,
        node_count,
        visibility: if node_count == 0 {
            RailVisibility::Hidden {
                reason: RailHiddenReason::NoNodes,
            }
        } else {
            RailVisibility::Visible {
                density: if crate::style::narrow() {
                    RailDensity::Compact
                } else {
                    RailDensity::Normal
                },
            }
        },
    }
}

impl Nodes {
    fn color(&self, p: &Pal, i: usize) -> rune::Color {
        self.items[i]
            .usage
            .warning(i + 1 == self.items.len())
            .map_or(p.muted, |w| w.color(p))
    }
}

fn preview_effect(effect: PreviewEffect, tx: &mut Tx) {
    if let PreviewEffect::WakeAt(at) = effect {
        tx.wake_at(at)
    }
    tx.motion_curve(Curve::tween(0.08, Easing::EASE_OUT));
}

fn hover<S: TimelineHost>(
    s: &S,
    scope: &NavigationScope,
    data: &Nodes,
    layout: Layout,
    x: f32,
    y: f32,
    tx: &mut Tx,
) {
    let store = s.navigation_store();
    let (i, d) = layout.pick(data, &store.entry(scope).rail.aim, x, y);
    let id = &data.items[i].id;
    let same = matches!(&store.entry(scope).rail.aim,Aim::Pointer(old,prev) if old==id && (*prev-d).abs()<0.01);
    if same && !matches!(store.preview(scope), PreviewState::Closing { .. } | PreviewState::Away) {
        return;
    }
    if store.change(scope, Event::Hover(id.clone(), d)) {
        preview_effect(
            store.preview_enter(
                scope,
                id.clone(),
                id.clone(),
                PreviewSource::Hover,
                tx.clock(),
                PREVIEW_DELAY,
            ),
            tx,
        );
    }
}

fn jump<S: TimelineHost>(s: &mut S, scope: &NavigationScope, n: &Node, tx: &mut Tx) {
    let store = s.navigation_store();
    if !store.is_active(scope) {
        return;
    }
    store.clear_preview(scope);
    store.change(scope, Event::Jump(n.id.clone(), tx.clock()));
    let effect = store.request(scope, n.id.clone(), n.target.clone());
    tx.motion_curve(Curve::tween(0.16, Easing::EASE_OUT));
    apply_effect(s, scope, effect, tx);
}

fn keyboard<S: TimelineHost>(s: &S, scope: &NavigationScope, data: &Nodes, layout: Layout, i: usize, tx: &mut Tx) {
    let store = s.navigation_store();
    let id = data.items[i].id.clone();
    let y = i as f32 * PITCH + 7. - layout.offset;
    let margin = 16_f32.min(layout.height * 0.5);
    let shift = y - y.clamp(margin, layout.height - margin);
    if shift != 0. {
        store.change(scope, layout.browse(data, layout.offset + shift));
    }
    store.change(scope, Event::Key(id.clone()));
    preview_effect(
        store.preview_enter(scope, id.clone(), id, PreviewSource::Focus, tx.clock(), 0.),
        tx,
    );
}

fn rail_input<S: TimelineHost>(
    mut rail: El,
    scope: &NavigationScope,
    data: &Rc<Nodes>,
    layout: Layout,
    current: usize,
) -> El {
    let (a, b, c, d) = (scope.clone(), scope.clone(), scope.clone(), scope.clone());
    let (moves, press, wheel) = (data.clone(), data.clone(), data.clone());
    rail = rail
        .on_pointer_move_local(move |s: &mut S, p, tx| {
            if !p.pressing {
                hover(s, &a, &moves, layout, p.x, p.y, tx)
            }
        })
        .on_hover_change(move |s: &mut S, inside, tx| {
            if inside {
                return;
            }
            let store = s.navigation_store();
            let aim = store.entry(&b).rail.aim.clone();
            if let Some(id) = aim.id() {
                preview_effect(
                    store.preview_leave(&b, id.to_owned(), PreviewSource::Hover, tx.clock()),
                    tx,
                );
                if matches!(store.preview(&b), PreviewState::Away) {
                    store.change(&b, Event::Leave);
                }
            }
        })
        .on_press_tx(move |s: &mut S, tx| {
            let aim = s.navigation_store().entry(&c).rail.aim.clone();
            let i = tx
                .press_point()
                .map(|p| layout.pick(&press, &aim, p.x, p.y).0)
                .or_else(|| aim.id().and_then(|id| press.by_id.get(id).copied()))
                .unwrap_or(current);
            jump(s, &c, &press.items[i], tx);
        });
    if layout.max > 0. {
        rail = rail.on_wheel(move |s: &mut S, e, tx| {
            let offset = (layout.offset - e.dy).clamp(0., layout.max);
            s.navigation_store().change(&d, layout.browse(&wheel, offset));
            hover(s, &d, &wheel, Layout { offset, ..layout }, e.x, e.y, tx);
            tx.instant();
            true
        });
    } else {
        rail = rail.wheel_scrolls(format!("scroll-{}", scope.session_id))
    }
    let (focus, keys) = (scope.clone(), scope.clone());
    let (initial, nav) = (data.clone(), data.clone());
    rail.focusable(true)
        .tab_index(0)
        .role("button")
        .no_focus_ring()
        .on_focus_change(move |s: &mut S, inside, tx| {
            if inside && tx.focus_visible() {
                keyboard(s, &focus, &initial, layout, current, tx)
            } else if !inside
                && matches!(
                    s.navigation_store().entry(&focus).rail.aim,
                    Aim::Key(_) | Aim::Suppressed(_)
                )
            {
                s.navigation_store().clear_preview(&focus);
                s.navigation_store().change(&focus, Event::Blur);
            }
        })
        .on_key(move |s: &mut S, e, tx| {
            use rune::Key;
            if e.mods != rune::Mods::default() {
                return false;
            }
            let i = s
                .navigation_store()
                .entry(&keys)
                .rail
                .aim
                .id()
                .and_then(|id| nav.by_id.get(id).copied())
                .unwrap_or(current);
            let last = nav.items.len() - 1;
            let next = match e.key {
                Key::Up => i.saturating_sub(1),
                Key::Down => (i + 1).min(last),
                Key::Home => 0,
                Key::End => last,
                Key::Enter => {
                    jump(s, &keys, &nav.items[i], tx);
                    return true;
                }
                Key::Escape => return close_preview(s, tx),
                _ => return false,
            };
            keyboard(s, &keys, &nav, layout, next, tx);
            true
        })
}

fn card<S: TimelineHost>(
    p: &Pal,
    details: &card::Details<'_>,
    scope: &NavigationScope,
    layout: Layout,
    focus: f32,
    rail: &rail::Rail,
    reduced: bool,
) -> El {
    let (data, i) = (details.data, details.index);
    let size = layout.viewport;
    let id = data.items[i].id.clone();
    let (x, y, r) = layout.dot(i, Some(focus), data.items.len());
    let y = layout.top + y;
    let left = x + r * 0.5;
    let gap = if size[0] <= 470. { 14. } else { 24. };
    let width = (size[0] - left - gap - 8.).clamp(0., 346.);
    let height = size[1];
    let actual = if rail.card_height > 0. {
        rail.card_height.min(height)
    } else {
        height.min(details.initial_height())
    };
    let top = (y - actual * 0.5).clamp(0., (size[1] - actual).max(0.));
    let theme = card::Theme::new(p, size[0] <= 470. || width < 346.);
    let content = theme.content(details);
    let measure = scope.clone();
    let scope = scope.clone();
    let on_card = move |s: &mut S, inside: bool, tx: &mut Tx| {
        let store = s.navigation_store();
        if !matches!(store.preview(&scope),PreviewState::Open{node_id,..}|PreviewState::Closing{node_id,..} if node_id==id)
        {
            return;
        }
        let effect = if inside {
            store.preview_enter(&scope, id.clone(), id.clone(), PreviewSource::Card, tx.clock(), 0.)
        } else {
            store.preview_leave(&scope, id.clone(), PreviewSource::Card, tx.clock())
        };
        rune::Tracked::touch(&store.repaint);
        preview_effect(effect, tx);
    };
    let motion = |seconds| {
        if reduced {
            Anim::INSTANT
        } else {
            Anim::from(Curve::tween(seconds, Easing::EASE_OUT))
        }
    };
    let tween = motion(0.09);
    let bridge = el()
        .key("node-bridge")
        .absolute(left, y - 8.)
        .size(gap + 1., 16.)
        .frame_motion(tween)
        .on_hover_change(on_card.clone())
        .child(
            el().absolute(0., 7.5)
                .size(gap + 1., 1.)
                .fill(data.color(p, i).alpha(0.8)),
        );
    let panel = theme
        .panel()
        .key("conversation-node-preview-card")
        .role("group")
        .label(details.label())
        .absolute(left + gap, top)
        .w(width)
        .max_h(height)
        .on_layout_tx(move |s: &mut S, r, tx| {
            if !s.navigation_store().change(&measure, Event::MeasureCard(r[3])) {
                tx.live_only()
            }
        })
        .frame_motion(tween)
        .on_hover_change(on_card)
        .child(
            col()
                .key(format!("node-text-{}", data.items[i].id))
                .w_full()
                .max_h(height)
                .radius(13.)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(content),
        );
    el().key("node-preview-layer")
        .pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .animated_changes()
        .transition_motion(motion(0.12), motion(0.1))
        .child(bridge)
        .child(panel)
}

pub fn overlay<S: TimelineHost>(s: &S, p: &Pal, id: &str, t: Option<&Transcript>, body: El, header: f32) -> El {
    let store = s.navigation_store();
    let Some(t) = t else {
        store.deactivate();
        return body;
    };
    let scope = scope(s, id);
    let projection = crate::timeline::rows(s, t);
    let data = node_data(s, t, &projection, &scope);
    let nodes = &data.items;
    if nodes.is_empty() {
        store.deactivate();
        return body;
    }
    store.activate(&scope);
    let _ = &*store.repaint;
    let state = store.state(&scope);
    let requested = match &state {
        NavigationState::Idle => None,
        NavigationState::Requested { node_id, .. }
        | NavigationState::WaitingForProjection { node_id, .. }
        | NavigationState::WaitingForHistory { node_id, .. }
        | NavigationState::Scrolling { node_id, .. }
        | NavigationState::Settled { node_id, .. }
        | NavigationState::Unavailable { node_id, .. } => Some(node_id),
    };
    let index = requested.and_then(|id| data.by_id.get(id)).copied();
    if let Some(id) = requested
        && index.is_none()
    {
        store.target_unavailable(&scope, id.clone(), tr("记录已移除", "Prompt removed").into());
    } else {
        let n = &nodes[index.unwrap_or(0)];
        store.reconcile(
            &scope,
            n.id.clone(),
            n.target.clone(),
            projection.generation,
            s.navigation_history_generation(id),
        );
    }
    let marks = s.ends().recall.marks(id);
    let rail = store.entry(&scope).rail.clone();
    let last = nodes.len() - 1;
    let reading = rail
        .row
        .as_deref()
        .and_then(|row| crate::timeline::row_message_from_projection(t, &projection, row))
        .and_then(|m| nodes.partition_point(|n| n.message <= m).checked_sub(1));
    let current = if matches!(state, NavigationState::Settled { .. }) {
        index.unwrap_or(last)
    } else if s.ends().at_end(id) {
        last
    } else {
        reading
            .or_else(|| store.current(&scope).and_then(|id| data.by_id.get(&id).copied()))
            .unwrap_or(last)
    };
    store.set_current(&scope, marks.geometry_generation(), Some(nodes[current].id.clone()));
    let root = el()
        .key("timeline-node-navigation")
        .grow(1.)
        .shrink()
        .w_full()
        .child(body)
        .on_layout_tx(|s: &mut S, r, tx| {
            let store = s.navigation_store();
            let size = [r[2], r[3]];
            if store.viewport.replace(size) == size {
                tx.live_only()
            } else {
                rune::Tracked::touch(&store.repaint);
            }
        });
    let [w, h] = store.viewport.get();
    let layout = Layout::new(&rail, &data, current, s.content_width(), [w, (h - header).max(0.)]);
    if layout.height < 14. {
        return root;
    }
    // Pin the clip to the live layout, including during composer growth and resizing.
    let mut safe = el()
        .key("node-safe-area")
        .pin(Some(0.), Some(header + rail::SAFE), Some(0.), Some(rail::SAFE))
        .clip_soft(0.);
    let preview = store.preview(&scope);
    let target = match &preview {
        PreviewState::Open { node_id, .. }
        | PreviewState::Closing { node_id, .. }
        | PreviewState::Waiting { node_id, .. } => data.by_id.get(node_id).copied(),
        _ => None,
    };
    let focus = target.map(|i| {
        i as f32
            + match rail.aim {
                Aim::Pointer(_, d) => d,
                _ => 0.,
            }
    });
    let mut track = el()
        .key(format!("conversation-node-rail-{id}"))
        .absolute(0., layout.slot)
        .size(layout.width, layout.height)
        .clip_fade_linear(
            0.,
            if layout.offset > 0. { 10. } else { 0. },
            0.,
            if layout.offset < layout.max { 10. } else { 0. },
        );
    let first = ((layout.offset / PITCH) as usize).saturating_sub(2);
    let end = (((layout.offset + layout.height) / PITCH).ceil() as usize + 2).min(nodes.len());
    let anim = if s.reduced_motion() || matches!(rail.position, rail::Position::Sliding { .. }) {
        Anim::INSTANT
    } else {
        Anim::from(Curve::tween(
            match preview {
                PreviewState::Waiting { .. } => 0.18,
                PreviewState::Away if matches!(rail.aim, Aim::Suppressed(_)) => 0.16,
                PreviewState::Away => 0.22,
                _ => 0.08,
            },
            Easing::EASE_OUT,
        ))
    };
    for i in first..end {
        let (x, y, size) = layout.dot(i, focus, nodes.len());
        let color = data.color(p, i);
        if matches!(&rail.aim,Aim::Key(id) if id==&nodes[i].id) {
            track = track.child(
                el().key("node-focus")
                    .absolute(0., y - 4.)
                    .size(2., 8.)
                    .radius(1.)
                    .fill(p.accent),
            );
        }
        if i == current {
            let r = 5. + (size - DOT) * 0.5;
            track = track.child(
                el().key("reading-ring")
                    .absolute(x - r, y - r)
                    .size(r * 2., r * 2.)
                    .radius(r)
                    .border(1., color)
                    .frame_motion(anim),
            );
        }
        track = track.child(
            el().key(format!("conversation-node-{}", nodes[i].id))
                .absolute(x - size / 2., y - size / 2.)
                .size(size, size)
                .radius(6.)
                .fill(color)
                .frame_motion(anim),
        );
    }
    let details = card::Details::new(s, id, &data, target.unwrap_or(current));
    let track = rail_input::<S>(track, &scope, &data, layout, current).label(details.label());
    safe = safe.child(controls::wrap(s, p, &scope, &data, layout, track));
    if let (Some(i), Some(f)) = (target, focus)
        && matches!(preview, PreviewState::Open { .. } | PreviewState::Closing { .. })
        && (first..end).contains(&i)
    {
        safe = safe.child(card::<S>(p, &details, &scope, layout, f, &rail, s.reduced_motion()));
    }
    root.child(safe)
}

mod card;
mod controls;
