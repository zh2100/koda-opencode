//! Local estimate above packages/app/src/session/composer/session-composer-region.tsx's
//! editor. No network calls, send hooks, compaction events or writes to measured usage.
use crate::{App, Route, palette::Pal, pickers::PickerHost as _};
use opencode_kit::model::{Message, NoticeKind, Part};
use rune::{El, Tracked, Tx, text};
use session_view::{
    TimelineHost,
    node_navigation::usage::{Kind, tr},
};

pub(crate) static DRAFT: opencode_kernel::Slot<Draft> = opencode_kernel::Slot::new();
#[derive(Default)]
pub(crate) enum Draft {
    #[default]
    Empty,
    Editing {
        version: u64,
        due: f64,
    },
    Ready {
        version: u64,
        added: u64,
    },
}
enum Event {
    Clear,
    Edit(u64, f64),
    Due(u64, u64),
}
fn step(state: &mut Draft, event: Event) {
    *state = match event {
        Event::Clear => Draft::Empty,
        Event::Edit(version, due) => Draft::Editing { version, due },
        Event::Due(version, added) => Draft::Ready { version, added },
    }
}

fn estimate_text(text: &str) -> u64 {
    text.chars()
        .map(|c| if c.is_ascii() { 1_u64 } else { 4 })
        .sum::<u64>()
        .div_ceil(4)
}

pub(crate) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let draft = s.kernel.slots.untracked(&DRAFT);
    let version = Tracked::version(&s.composer);
    let body = &Tracked::untracked(&s.composer).text;
    let event = if (body.is_empty() && s.composer_ext.attach.files.is_empty())
        || !s.settings.input_alerts.forecast
        || !matches!(&*s.route, Route::Session { .. })
    {
        if matches!(draft, Draft::Empty) {
            return false;
        }
        Event::Clear
    } else {
        match draft {
            Draft::Ready { version: v, .. } if *v == version => return false,
            Draft::Editing { version: v, due } if *v == version => {
                if tx.clock() < *due {
                    tx.wake_at(*due);
                    return false;
                }
                Event::Due(version, estimate_text(body))
            }
            _ => {
                let due = tx.clock() + 0.08;
                tx.wake_at(due);
                Event::Edit(version, due)
            }
        }
    };
    step(s.kernel.slots.get_mut(&DRAFT), event);
    true
}

pub(crate) fn view(s: &App, p: &Pal) -> Option<El> {
    let Route::Session { id, .. } = &*s.route else {
        return None;
    };
    let Draft::Ready { version, added } = s.kernel.slots.get(&DRAFT) else {
        return None;
    };
    let prefs = &s.settings.input_alerts;
    let a = &s.composer_ext.attach;
    if *version != Tracked::version(&s.composer)
        || !prefs.forecast
        || s.busy(id)
        || s.opening.is_some()
        || s.session_revert(id).is_some()
        || !a.paths.is_empty()
        || !a.context.is_empty()
        || !a.uploads.is_empty()
        || s.kernel.slots.get(&crate::quote::QUOTE).any()
        || s.kernel.slots.get(&crate::add_menu::ADD_MENU).shell()
        || (s.composer.text.trim().is_empty() && a.files.is_empty())
        || s.composer.text.trim_start().starts_with('/')
        || s.composer.text.contains('@')
    {
        return None;
    }
    let transcript = s.transcript(id)?;
    let last = transcript
        .messages
        .iter()
        .rev()
        .find(|m| !matches!(m,Message::Notice(n) if matches!(n.kind,NoticeKind::Idle)))?;
    let Message::Assistant(reply) = last else { return None };
    let selected = s.selection();
    let m = &selected.model;
    let prev = reply.model.as_ref()?;
    if prev.provider != m.provider
        || prev.id != m.id
        || reply.completed.is_none()
        || reply.error.is_some()
        || reply.failure.is_some()
        || reply.retry.is_some()
        || reply.parts.iter().any(|p| matches!(p, Part::Tool { .. }))
    {
        return None;
    }
    let tokens = reply.tokens.as_ref()?;
    // Only inline UTF-8 text has a known payload. Skip references, media and large blobs.
    let mut bytes = 0_usize;
    let mut extra = *added;
    for file in &a.files {
        bytes = bytes.checked_add(file.bytes.len())?;
        if !file.mime.starts_with("text/") || file.media.is_some() || file.bytes.is_empty() || bytes > 262_144 {
            return None;
        }
        extra = extra.checked_add(estimate_text(std::str::from_utf8(&file.bytes).ok()?))?;
    }
    let estimate = tokens.request_input()?.checked_add(tokens.output)?.checked_add(extra)?;
    let rule =
        super::request_rules::current(s, m, s.composer_ext.pickers.special_agents.contains(&selected.agent));
    let warning = rule.warning(estimate, prefs.personal(&m.provider));
    if estimate <= warning.limit {
        return None;
    }
    let label = match warning.kind {
        Kind::Price => tr("可能进入长上下文计费档", "May enter long-context pricing"),
        Kind::Personal => tr("可能超过个人提醒线", "May exceed personal limit"),
        Kind::Reference => return None,
    };
    Some(
        text(format!(
            "{} {estimate} Tokens · {label} ({})",
            tr("预计输入约", "Estimated input"),
            warning.limit
        ))
        .key("input-forecast")
        .font(session_view::style::UI)
        .color(p.danger)
        .wrap()
        .mb(6.),
    )
}
