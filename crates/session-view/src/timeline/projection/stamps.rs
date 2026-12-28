use std::hash::{BuildHasher, Hash, Hasher};
use std::ops::Range;

use opencode_kit::model::{self, Message, NoticeKind, Part, Transcript};

use super::{Inputs, Kept, rhythm, span};
use crate::TimelineHost;

pub(super) fn stamp_all(t: &Transcript, inp: &Inputs, spans: &mut [Kept]) {
    let ranges: Vec<Range<usize>> = spans.iter().map(|s| s.range.clone()).collect();
    let mut stamps = vec![0; ranges.len()];
    stamps_of(t, inp, &ranges, 0, &mut stamps);
    for (sp, stamp) in spans.iter_mut().zip(stamps) {
        sp.stamp = stamp;
    }
}

fn hasher() -> impl Hasher {
    std::hash::BuildHasherDefault::<rustc_hash::FxHasher>::default().build_hasher()
}

/// Each span's stamp: everything about its messages its rows show, the prompts that start the
/// next span, and the run under way where it starts.
pub(super) fn stamps_of(
    t: &Transcript,
    inp: &Inputs,
    ranges: &[Range<usize>],
    from: usize,
    out: &mut [u64],
) {
    let messages = &t.messages[..inp.shown];
    for (k, r) in ranges.iter().enumerate() {
        let end = if r.end < messages.len() {
            super::super::delivery::end(0..0, &[], messages, r.end, &inp.detail)
        } else {
            r.end
        };
        if end <= from {
            continue;
        }
        let mut h = hasher();
        (
            span::run_at(messages, r.start),
            (r.start == 0).then_some(inp.older),
        )
            .hash(&mut h);
        for m in &messages[r.start..end.min(messages.len())] {
            shape(m, &inp.detail, inp.full_codemode, inp.flatten_code_mode).hash(&mut h);
        }
        out[k] = h.finish();
    }
}

pub(super) fn refresh_shapes(
    t: &Transcript,
    inp: &Inputs,
    range: Range<usize>,
    from: usize,
    kept: &mut Vec<u64>,
) -> bool {
    let old_len = kept.len();
    let mut changed = old_len != range.len();
    kept.resize(range.len(), 0);
    let from = from
        .max(range.start)
        .min(range.start + old_len)
        .min(range.end);
    for i in from..range.end {
        let value = shape(
            &t.messages[i],
            &inp.detail,
            inp.full_codemode,
            inp.flatten_code_mode,
        );
        let slot = &mut kept[i - range.start];
        changed |= *slot != value;
        *slot = value;
    }
    changed
}

/// What a row shows of message `m`, hashed: its kind and id, what makes its parts show or not
/// and how they fold, and nothing of what the row draws from it as it builds.
fn shape(m: &Message, detail: &crate::detail::Detail, script_diffs: bool, flatten_cm: bool) -> u64 {
    let execute_block = script_diffs && !flatten_cm;
    let mut h = hasher();
    let step = |h: &mut _, a: &model::Assistant| {
        (
            &a.id,
            a.completed.is_some(),
            a.error.is_some(),
            a.retry.is_some(),
            a.failure
                .as_ref()
                .map(|f| super::super::interrupted(&f.kind)),
            &a.changed,
            a.parts.len(),
        )
            .hash(h);
        a.text_phases.hash(h);
        crate::sources_chip::hash_assistant_sources(a, h);
        for p in &a.parts {
            match p {
                Part::Text { text } => {
                    use super::super::parts::{ends_with_code, footer_offset};
                    let trim = rhythm::prose_bottom_trim(text);
                    let code = ends_with_code(text);
                    (
                        0u8,
                        text.trim().is_empty(),
                        rhythm::prose_top_inset(text).to_bits(),
                        trim.to_bits(),
                        footer_offset(code, trim, false).to_bits(),
                        footer_offset(code, trim, true).to_bits(),
                    )
                        .hash(h);
                    if memchr::memmem::find(text.as_bytes(), b"://").is_some() {
                        for tok in text.split_whitespace().filter(|w| w.contains("://")) {
                            tok.hash(h);
                        }
                    }
                }
                Part::Reasoning {
                    text,
                    started,
                    completed,
                } => (1u8, text.trim().is_empty(), started, completed).hash(h),
                Part::Tool {
                    id,
                    name,
                    status,
                    input,
                    metadata,
                    files,
                    ..
                } => {
                    (
                        2u8,
                        id,
                        name,
                        std::mem::discriminant(status),
                        crate::detail::failed(name, status, metadata),
                        metadata["jobID"].as_str(),
                        crate::images::shows(files),
                    )
                        .hash(h);
                    // Inner-call paths/inputs can change grouping without changing call count
                    // or status. Only dirty messages reach this hash in the active span.
                    crate::turns::codemode::hash_json(input, h);
                    crate::turns::codemode::hash_json(metadata, h);
                    // A script's flattened call structure and file changes place as steps of their own.
                    if name == "execute" {
                        crate::turns::codemode::execute_flattened_signature(
                            id,
                            status,
                            metadata,
                            files,
                            script_diffs,
                            execute_block,
                        )
                        .hash(h);
                    }
                    if script_diffs
                        && detail.placement(crate::detail::Category::Edit)
                            != crate::detail::Placement::Hidden
                    {
                        crate::activity::rules::script_changes(name, status, metadata)
                            .count()
                            .hash(h);
                    }
                    // How a call joins the calls beside it: a read's path, a skill's name.
                    (
                        crate::tools::path(input),
                        metadata["loaded"].as_array().map(Vec::len),
                        input["name"].as_str(),
                    )
                        .hash(h);
                }
            }
        }
    };
    match m {
        Message::User { id, text } => (0u8, id, text).hash(&mut h),
        Message::Assistant(a) => {
            1u8.hash(&mut h);
            step(&mut h, a);
        }
        Message::Note {
            id,
            text,
            failed,
            step: s,
        } => {
            (2u8, id, text, failed).hash(&mut h);
            step(&mut h, s);
        }
        Message::Notice(n) => {
            (
                3u8,
                &n.id,
                std::mem::discriminant(&n.kind),
                crate::detail::notice_placement(n, detail),
                crate::turn_errors::is_divider(n),
            )
                .hash(&mut h);
            match &n.kind {
                NoticeKind::Finished(f) => (
                    &f.agent,
                    f.subagent,
                    std::mem::discriminant(&f.outcome),
                    &f.shell,
                    &f.child,
                )
                    .hash(&mut h),
                NoticeKind::Job {
                    id,
                    script,
                    required,
                    ..
                } => (id, script.map(|s| std::mem::discriminant(&s)), required).hash(&mut h),
                _ => {}
            }
        }
        Message::Compaction(c) => (
            4u8,
            &c.id,
            crate::compaction::pieces(c)
                .iter()
                .map(|p| p.key(""))
                .collect::<Vec<_>>(),
        )
            .hash(&mut h),
    }
    h.finish()
}

pub(super) fn inbox_hash<S: TimelineHost>(s: &S, session: &str) -> u64 {
    let mut h = hasher();
    if let Some(i) = s.inbox_for(session) {
        for item in &i.items {
            (
                &item.id,
                &item.text,
                std::mem::discriminant(&item.delivery),
                item.files.len(),
            )
                .hash(&mut h);
        }
        i.compaction.hash(&mut h);
        for n in i.waiting_notices() {
            (&n.id, matches!(n.kind, NoticeKind::Job { .. })).hash(&mut h);
        }
    }
    h.finish()
}
