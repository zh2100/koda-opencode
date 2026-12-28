//! Pointer-only controls for the loaded prompt list. Keep the timeline's own paging
//! path (packages/app/src/pages/session/timeline/message-timeline.tsx, onHistoryScroll)
//! available even when every currently loaded dot fits.
use super::*;
use rune::icon;
use rune_theme_opencode::icons::CHEVRON_DOWN;

#[derive(Clone, Copy)]
enum Action {
    Up,
    Down,
    Older,
    Loading,
    Retry,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Up => tr("向上滚动节点", "Scroll prompts up"),
            Self::Down => tr("向下滚动节点", "Scroll prompts down"),
            Self::Older => tr("加载更早记录", "Load earlier prompts"),
            Self::Loading => tr("加载中…", "Loading…"),
            Self::Retry => tr("加载失败，点击重试", "Load failed. Retry"),
        }
    }

    fn glyph(self, p: &Pal) -> El {
        match self {
            Self::Loading => text("…").font(crate::style::UI).color(p.muted),
            Self::Retry => text("↻").font(crate::style::UI).color(p.muted),
            Self::Down => icon(&CHEVRON_DOWN, 14.).color(p.icon_muted),
            Self::Up | Self::Older => icon(&CHEVRON_DOWN, 14.)
                .color(p.icon_muted)
                .rotate(std::f32::consts::PI),
        }
    }
}

pub(super) fn wrap<S: TimelineHost>(
    s: &S,
    p: &Pal,
    scope: &NavigationScope,
    data: &Rc<Nodes>,
    layout: Layout,
    track: El,
) -> El {
    let mut group = el()
        .key("node-controls")
        .absolute(0., layout.top - layout.slot)
        .size(layout.width, layout.height + 2. * layout.slot)
        .child(track);
    if layout.slot == 0. {
        return group;
    }
    let fade = if s.reduced_motion() {
        Anim::INSTANT
    } else {
        Anim::from(Curve::tween(0.12, Easing::EASE_OUT))
    };
    group = group.hover_group_pointer().hover_motion(fade, fade);
    let up = if layout.offset > 0. {
        Some(Action::Up)
    } else if !data.more {
        None
    } else if data.loading {
        Some(Action::Loading)
    } else if s.navigation_history_failed(&scope.session_id) {
        Some(Action::Retry)
    } else {
        Some(Action::Older)
    };
    let down = (layout.offset < layout.max).then_some(Action::Down);
    for action in [up, down].into_iter().flatten() {
        let (key, y) = if matches!(action, Action::Down) {
            ("node-newer", layout.slot + layout.height)
        } else {
            ("node-older", 0.)
        };
        let scope = scope.clone();
        let data = data.clone();
        let button = el()
            .key(key)
            .absolute(0., y)
            .size((layout.x * 2.).min(rail::ARROW), layout.slot)
            .center()
            .role("button")
            .focusable(false)
            .tab_index(-1)
            .label_static(action.label())
            .help(action.label())
            .group_opacity(0., 1.)
            .child(action.glyph(p))
            .on_press_tx(move |s: &mut S, tx| {
                let session = &scope.session_id;
                let store = s.navigation_store();
                if !store.is_active(&scope) || matches!(action, Action::Loading) {
                    return;
                }
                store.clear_preview(&scope);
                store.change(&scope, Event::Blur);
                if matches!(action, Action::Older | Action::Retry) {
                    if !s.navigation_history_loading(session) {
                        store.change(&scope, layout.browse(&data, 0.));
                        if !s.request_navigation_history(session, tx) {
                            s.navigation_failed(
                                tr(
                                    "无法加载更早记录，请稍后重试",
                                    "Unable to load earlier prompts. Retry shortly.",
                                )
                                .into(),
                            );
                        }
                    }
                    return;
                }
                let delta = if matches!(action, Action::Up) { -5. } else { 5. } * PITCH;
                let target = (layout.offset + delta).clamp(0., layout.max);
                let event = if s.reduced_motion() {
                    layout.browse(&data, target)
                } else {
                    tx.request_poll();
                    Event::Slide(layout.anchor(&data, target), target - layout.offset, tx.clock())
                };
                store.change(&scope, event);
                tx.instant();
            });
        group = group.child(button);
    }
    group
}
