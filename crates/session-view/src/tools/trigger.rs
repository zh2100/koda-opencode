use std::borrow::Cow;

use rune::{El, el, row, text};

use super::{Call, Ctx, Display, codemode, default_open, details, execute, plain};
use crate::TimelineHost;
use crate::focus::FocusExt;
use crate::palette::Pal;
use crate::style::{HOVER_FADE, TOOL_CODE, UI, arrow, readable};

/// A trigger's words: Desktop's `TriggerTitle`.
#[derive(Default)]
pub struct Trigger {
    /// Shimmers while the call runs.
    pub title: Cow<'static, str>,
    /// Desktop's compact tools (shell, execute): a medium title, 6 pt gaps and a 16 pt arrow
    /// box. The rest set their title in the regular weight inside a group, 8 pt from the words
    /// after it.
    pub compact: bool,
    pub subtitle: Option<String>,
    pub args: Vec<String>,
    /// "(3 matches)" after a dot, from a search's count.
    pub matches: Option<String>,
    /// The subtitle in the code font (a shell's command).
    pub code: bool,
    /// A link in the subtitle's place (a fetch's URL).
    pub link: Option<El>,
    /// A tag at the end of the line, and whether it reads as a failure: how a command ended when
    /// it did not succeed (`timeline-next/tools/shell.tsx`'s `shellOutcome`).
    pub tag: Option<(String, bool)>,
}

/// What a trigger does when pressed.
pub enum Press {
    /// Nothing: the call has nothing more to show.
    None,
    /// Opens and closes the call (or part of it) kept open under this key.
    Toggle(String),
}

/// A call's trigger line: the trigger itself, keyed `tool-{id}` (its words, and the arrow when it
/// opens: on hover, or while open), and beside it, as siblings rather than inside the trigger's
/// button, the call's own `action` and the host's side-panel button, shown while the tool is
/// hovered (Desktop's `basic-tool-action`). Wrap it with [`disclosure`] or [`still`], which
/// make the tool the hover group those buttons follow.
// Public tool trigger builder kept stable for callers across apps and features.
#[allow(clippy::too_many_arguments)]
pub fn trigger<S: TimelineHost>(
    s: &S,
    p: &Pal,
    cx: Ctx,
    c: &Call,
    d: Display,
    t: Trigger,
    press: Press,
    action: Option<El>,
) -> El {
    let id = format!("tool-{}", c.id);
    let gap = if t.compact { 6.0 } else { 8.0 };
    // A row reads like a group's label (`timeline-next.css`, rows in an opened group): the tool
    // muted, what it worked on bright, counts muted, all at one weight.
    let mut words = row()
        .key("words")
        .gap(gap)
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(title(s, p, &t.title, UI, d));
    // Match official `basic-tool.css:107-110, 152-155` (`white-space: nowrap; overflow: hidden`)
    // by collapsing line breaks before `truncate_fade`, so multi-line inputs (such as MCP/plugin
    // tool args) cannot expand vertically out of this fixed 28 pt row and paint over neighbours.
    if let Some(sub) = t
        .subtitle
        .map(plain::one_line_owned)
        .filter(|x| !x.is_empty())
    {
        // `basic-tool.css:111` sets `font-variant-numeric: tabular-nums` (inherited under
        // `message-part.css:1438`), which in Inter widens digits and operators (`=`, `/`, `*`).
        let font = if t.code {
            TOOL_CODE.lh(16.0)
        } else {
            UI.features("\"tnum\"")
        };
        // A command reads left to right in any window; a path, a pattern or a task's words read
        // their own way, and fade at their own end.
        let dir = if t.code {
            rune::Direction::Ltr
        } else {
            rune::Direction::Auto
        };
        let sub_el = readable(
            p,
            text(sub)
                .key("subtitle")
                .dir(dir)
                .font(font)
                .color(p.text)
                .truncate_fade(),
        )
        .shrink()
        .min_w(0.0);
        // Intentionally align the monospace command onto the sans label's baseline (`basic-tool.css:79`,
        // `shell-submessage.css:5`) rather than copying `timeline-next.css:713-717`'s `vertical-align: top`
        // CSS line-box workaround, which leaves OpenMono sitting 1-2 px above Inter.
        words = words.child(if t.code {
            crate::style::align_baseline(sub_el, UI, font)
        } else {
            sub_el
        });
    }
    for (k, a) in t.args.into_iter().enumerate() {
        let a = plain::one_line_owned(a);
        if a.is_empty() {
            continue;
        }
        // `basic-tool.css:157`: `font-variant-numeric: tabular-nums` on tool arguments.
        words = words.child(
            readable(
                p,
                text(a)
                    .key(format!("arg-{k}"))
                    .dir(rune::Direction::Auto)
                    .font(UI.features("\"tnum\""))
                    .color(p.text)
                    .truncate_fade(),
            )
            .shrink()
            .min_w(0.0),
        );
    }
    if let Some(l) = t.link {
        words = words.child(l);
    }
    if let Some(m) = t.matches {
        let dot = el()
            .key("dot")
            .size(6.0, 6.0)
            .center()
            .child(el().size(2.25, 2.25).radius(1.125).fill(p.icon_muted));
        words = words
            .child(dot)
            .child(text(m).key("matches").font(UI).color(p.muted));
    }
    if let Some((label, danger)) = t.tag {
        words = words.child(crate::activity::tag(p, &label, danger));
    }
    if let Some(badge) =
        codemode::repeat_badge(p, crate::turns::codemode::repeat_count_of(c.metadata))
    {
        words = words.child(badge);
    }
    let mut button = row()
        .key(id.clone())
        .h(28.0)
        .gap(if t.compact { 6.0 } else { 0.0 })
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(words);
    if let Press::Toggle(k) = press {
        let a = el()
            .key("arrow")
            .w(if t.compact { 16.0 } else { 24.0 })
            .h(24.0)
            .center()
            .child(arrow(p, d.open()));
        button = button
            .child(if d.open() || crate::style::hover_none() {
                a
            } else {
                a.group_opacity(0.0, 1.0)
            })
            .role("button")
            .label(t.title.into_owned())
            .expanded(d.open())
            .radius(4.0)
            .focus_default(p)
            .hover_group_focus()
            // The arrow fades in under the pointer (`collapsible.css:26-29`).
            .hover_motion(HOVER_FADE, HOVER_FADE)
            .on_press_tx(crate::disclosure::set::<S>(k, default_open(s, c), id));
    }
    let code_act = source_execute_code_action(s, p, cx.session, c);
    let host = s.tool_row_action(p, cx.session, c);
    let actions: Vec<El> = action.into_iter().chain(code_act).chain(host).collect();
    // The subtitle a shell or execute drops while open fades out as the arrow and the buttons
    // beside it slide over.
    let line = row()
        .key("line")
        .w_full()
        .h(28.0)
        .gap(2.0)
        .center_y()
        .animate_layout();
    if actions.is_empty() {
        return line.child(button.grow(1.0));
    }
    // The buttons' glyphs rest hidden (`group_opacity`), the buttons themselves still pressable,
    // as Desktop's `basic-tool-action` is.
    line.child(button)
        .child(row().key("actions").gap(2.0).center_y().children(actions))
}

fn title<S: TimelineHost>(s: &S, p: &Pal, t: &str, font: rune::TextStyle, d: Display) -> El {
    if d.busy() {
        return crate::working::shimmer(s, p, t, font).key("title");
    }
    text(t.to_owned()).key("title").font(font).color(p.muted)
}

/// Hover-only `</>` button that opens `ExecuteDetails` for the parent `execute` script of a
/// flattened row when `flatten_code_mode` is enabled (`ExecuteCodeAction`,
/// `packages/session-ui/src/timeline-next/tools/script.tsx:52-97`, `opencode#67515`).
pub(in super::super) fn source_execute_code_action<S: TimelineHost>(
    s: &S,
    p: &Pal,
    session: &str,
    c: &Call,
) -> Option<El> {
    if !s.flatten_code_mode() {
        return None;
    }
    let script_error = c.name == "execute" && c.metadata["scriptError"].as_bool() == Some(true);
    if c.name == "execute" && !script_error {
        return None;
    }
    if c.metadata["fromExecute"].as_bool() != Some(true) {
        return None;
    }
    let source_id = c.metadata["sourceCallID"].as_str()?;
    let viewable = s
        .with_transcript(session, |t| details::can_view_code(t, source_id))
        .unwrap_or(false);
    viewable.then(|| execute::view_code_button::<S>(p, session, source_id).ml(4.0))
}
