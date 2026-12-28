use rune::{Color, El};

use crate::TimelineHost;
use crate::palette::Pal;
use crate::style::{markdown_style, markdown_tinted};

pub fn markdown_view<S: TimelineHost>(p: &Pal, src: &str, fade: f32, streaming: bool) -> El {
    markdown_tinted::<S>(p, src, fade, streaming, p.text, crate::style::content_w())
}

/// A reply's markdown, `message` being the reply it is: a right-click on it (or on one of its
/// images) opens the reply's menu.
/// `prompt` is the direction of the prompt the reply answers, which it reads in until its own
/// words arrive.
// Public markdown row helper kept stable for callers across apps and features.
#[allow(clippy::too_many_arguments)]
pub fn markdown_view_find<S: TimelineHost>(
    s: &S,
    p: &Pal,
    row_key: &str,
    src: &str,
    fade: f32,
    streaming: bool,
    message: Option<&str>,
    prompt: Option<rune::Direction>,
) -> El {
    // Session ids read as chips, except while Find marks the text as written.
    let hits = s.find_row_hits(row_key);
    let chips = if hits.is_none() {
        crate::session_chips::chips(s, src)
    } else {
        None
    };
    let tips = if chips.is_some() {
        crate::session_chips::tips(s, src)
    } else {
        Vec::new()
    };
    let src = chips.as_deref().unwrap_or(src);
    let links = s.code_links(src, streaming);
    // A reply with a ```ui outline in it draws it as parts (`genui`); any other takes this path.
    let media = crate::images::markdown::MdMedia {
        message: message.map(std::rc::Rc::from),
        scope: Some(std::rc::Rc::from(row_key)),
        ..crate::images::md_media(s)
    };
    let render = |body: &str, section_hits, highlights| {
        crate::genui::reply(
            s,
            p,
            row_key,
            body,
            fade,
            streaming,
            section_hits,
            &tips,
            links.clone(),
        )
        .unwrap_or_else(|| {
            crate::style::markdown_styled_wrap::<S, _>(
                p,
                body,
                fade,
                streaming,
                markdown_style(p, p.text, crate::genui::width(s)),
                highlights,
                crate::copied::current(s),
                Some(media.clone()),
                &tips,
                prompt,
                links.clone(),
                crate::style::CodeWrap::of(s, row_key),
            )
        })
    };
    let el = crate::video::reply(s, p, row_key, src, streaming, |range, suffix| {
        let marks = crate::genui::hits_in(hits, &range);
        let active = marks.iter().position(|(_, _, on)| *on);
        let ranges: Vec<_> = marks.iter().map(|(_, m, _)| m.clone()).collect();
        let highlights = marks
            .iter()
            .map(|(i, m, on)| (m.as_slice(), crate::style::markdown_mark(p, *i, *on)))
            .collect();
        let owned;
        let segment = if suffix.is_empty() {
            &src[range.clone()]
        } else {
            owned = format!("{}{suffix}", &src[range.clone()]);
            owned.as_str()
        };
        let seg_scope = format!("{row_key}-v-{}", range.start);
        // Only segments with a generated UI block need its own Find ranges.
        if let Some(view) = crate::genui::reply(
            s,
            p,
            &seg_scope,
            segment,
            fade,
            streaming,
            hits.map(|_| (ranges.as_slice(), active)),
            &tips,
            links.clone(),
        ) {
            return view;
        }
        crate::style::markdown_styled_wrap::<S, _>(
            p,
            segment,
            fade,
            streaming,
            markdown_style(p, p.text, crate::genui::width(s)),
            highlights,
            crate::copied::current(s),
            Some(media.clone()),
            &tips,
            prompt,
            links.clone(),
            crate::style::CodeWrap::of(s, &seg_scope),
        )
    })
    .unwrap_or_else(|| render(src, hits, s.find_markdown_highlights(p, row_key)));
    match message {
        Some(id) => crate::images::menu::on_message::<S>(el, "", id),
        None => el,
    }
}

/// Convenience wrapper with explicit body colour and diagram max width.
pub fn markdown_colored<S: TimelineHost>(
    p: &Pal,
    src: &str,
    fade: f32,
    streaming: bool,
    color: Color,
    width: f32,
) -> El {
    markdown_tinted::<S>(p, src, fade, streaming, color, width)
}
