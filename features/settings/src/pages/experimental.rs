//! Settings › Experimental (`settings/experimental/experimental.tsx`).
//! Question UI, timeline preferences and the host's Developer section.

use opencode_i18n::t;
use opencode_ui::palette::Pal;
use opencode_ui::popup::PopupHost;
use rune::{El, col};

use super::{header, page};
use crate::host::SettingsHost;
use crate::{change_settings, list, setting, switch};

fn toggle_question_composer(s: &mut dyn SettingsHost) {
    change_settings(s, |x| x.question_composer = Some(!x.question_composer()));
}

fn toggle_smooth_timeline(s: &mut dyn SettingsHost) {
    change_settings(s, |x| x.smooth_timeline = Some(!x.smooth_timeline()));
}

fn toggle_readability(s: &mut dyn SettingsHost) {
    change_settings(s, |x| x.readability = Some(!x.readability()));
}

fn toggle_new_code_mode_timeline(s: &mut dyn SettingsHost) {
    change_settings(s, |x| {
        x.new_code_mode_timeline = Some(!x.new_code_mode_timeline())
    });
}

pub fn view<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal) -> El {
    let st = s.settings();
    let mut rows = Vec::new();
    rows.extend([
        (
            "settings-question-composer",
            setting(
                p,
                "settings-question-composer",
                t!("settings.experimental.row.questionComposer.title"),
                t!("settings.experimental.row.questionComposer.description"),
                switch(p, "question-composer-switch", st.question_composer())
                    .on_press(|s: &mut H| toggle_question_composer(s)),
            ),
        ),
        (
            "settings-new-code-mode-timeline",
            setting(
                p,
                "settings-new-code-mode-timeline",
                t!("settings.experimental.row.newCodeModeTimeline.title"),
                t!("settings.experimental.row.newCodeModeTimeline.description"),
                switch(
                    p,
                    "new-code-mode-timeline-switch",
                    st.new_code_mode_timeline(),
                )
                .on_press(|s: &mut H| toggle_new_code_mode_timeline(s)),
            ),
        ),
        (
            "settings-smooth-timeline",
            setting(
                p,
                "settings-smooth-timeline",
                t!("rune.settings.experimental.row.smoothTimeline.title"),
                t!("rune.settings.experimental.row.smoothTimeline.description"),
                switch(p, "smooth-timeline-switch", st.smooth_timeline())
                    .on_press(|s: &mut H| toggle_smooth_timeline(s)),
            ),
        ),
        (
            "settings-readability",
            setting(
                p,
                "settings-readability",
                t!("rune.settings.experimental.row.readability.title"),
                t!("rune.settings.experimental.row.readability.description"),
                switch(p, "readability-switch", st.readability())
                    .on_press(|s: &mut H| toggle_readability(s)),
            ),
        ),
    ]);
    if !crate::question_composer_available() {
        rows.retain(|(id, _)| *id != "settings-question-composer");
    }
    let developer = s
        .developer_section(p)
        .map(|section| super::revealable(s, p, "record-glitches", 0.0, section));
    let body = col()
        .w_full()
        .gap(32.0)
        .child(list(p, "experimental-list", super::rows(s, p, 20.0, rows)))
        .children(developer);
    page(
        p,
        "settings-experimental-page",
        header(
            p,
            t!("settings.tab.experimental"),
            t!("settings.experimental.description"),
        ),
        body,
    )
}
