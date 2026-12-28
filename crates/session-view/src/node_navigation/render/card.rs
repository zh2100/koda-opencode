//! Native version of koda-node-preview.html. Navigation, focus and scrolling stay in render.rs.
mod details;
mod icons;

use super::{
    Pal, tr,
    usage::{Crossings, Execution},
};
use crate::style::readable;
pub(super) use details::Details;
use details::{Fact, Meter, Usage};
use rune::{Color, El, Family, Shadow, TextStyle, col, el, icon, row, text};

const fn font(size: f32, weight: f32, line: f32) -> TextStyle {
    TextStyle::new(size, weight)
        .lh(line)
        .family(Family::Named("Segoe UI, Microsoft YaHei UI, PingFang SC"))
        .features("'tnum' 1")
}

const BODY: TextStyle = font(12., 400., 16.);
const STRONG: TextStyle = font(12., 550., 16.);
const NUMBER: TextStyle = font(23., 600., 28.)
    .tracking(-0.6)
    .family(Family::Named("Segoe UI, Arial"));

pub(super) struct Theme<'a> {
    p: &'a Pal,
    compact: bool,
    panel: Color,
    ink: Color,
    sub: Color,
    label: Color,
    line: Color,
    blue: Color,
    percent: Color,
    track: Color,
    tint: Color,
    red: Color,
    error_bg: Color,
    good: Color,
    good_bg: Color,
}

fn between() -> El {
    row().w_full().items_center().justify_between().flex_wrap().gap(6.)
}

impl<'a> Theme<'a> {
    pub(super) fn new(p: &'a Pal, compact: bool) -> Self {
        let color = |light, dark, forced| {
            if p.forced {
                forced
            } else {
                rune::color::hex(if p.dark { dark } else { light }).unwrap_or(forced)
            }
        };
        Self {
            p,
            compact,
            panel: color("#ffffff", "#242629", p.bg_base),
            ink: color("#191d25", "#f2f3f5", p.text),
            sub: color("#626975", "#b4bac4", p.text),
            label: color("#626975", "#aeb5c0", p.text),
            line: color("#e8eaee", "#3b3e43", p.border),
            blue: color("#3972e5", "#80aaff", p.accent),
            percent: color("#285ec4", "#98bbff", p.accent),
            track: color("#e8ecf3", "#414651", p.border),
            tint: color("#f5f7fa", "#2d3035", p.layer1),
            red: color("#bb3534", "#ffaaa3", p.danger),
            error_bg: color("#fff0ef", "#482e2e", p.bg_base),
            good: color("#157653", "#87d9b2", p.success),
            good_bg: color("#e6f6ee", "#203e35", p.bg_base),
        }
    }

    pub(super) fn panel(&self) -> El {
        let panel = col().radius(13.).fill(self.panel);
        let shadow = |y, blur, spread, color: &str, inset| Shadow {
            y,
            blur,
            spread,
            inset,
            color: rune::color::hex(color).unwrap_or(self.line),
            ..Shadow::default()
        };
        if self.p.forced {
            panel.border(1., self.line)
        } else if self.p.dark {
            panel
                .box_shadow(shadow(12., 28., -5., "#00000077", false))
                .box_shadow(shadow(1., 0., 0., "#ffffff08", true))
                .box_shadow(shadow(0., 0., 1., "#ffffff20", false))
        } else {
            panel
                .box_shadow(shadow(10., 25., -6., "#1c284025", false))
                .box_shadow(shadow(2., 5., 0., "#1c284009", false))
                .box_shadow(shadow(0., 0., 1., "#17203012", false))
        }
    }

    fn words(&self, value: &str, style: TextStyle, color: Color) -> El {
        readable(self.p, text(value).font(style).color(color))
    }

    fn header(&self, details: &Details<'_>) -> El {
        let (glyph, ink, fill) = match details.status {
            Execution::Complete => (&icons::OK, self.good, self.good_bg),
            Execution::Failed => (&icons::ERROR, self.red, self.error_bg),
            Execution::Running => (&icons::WAIT, self.label, self.tint),
            Execution::Interrupted | Execution::Unknown => (&icons::INFO, self.label, self.tint),
        };
        let heading = row()
            .items_center()
            .gap(6.)
            .child(icon(&icons::LAYERS, 15.).color(self.sub))
            .child(self.words(&details.heading, BODY, self.sub).wrap());
        let badge = row()
            .items_center()
            .gap(4.)
            .px(7.)
            .radius(6.)
            .fill(fill)
            .child(icon(glyph, 13.).color(ink))
            .child(self.words(details.badge(), font(11.5, 500., 20.), ink));
        between().child(heading).child(badge)
    }

    fn facts(&self, details: &Details<'_>) -> El {
        let mut meta = row().w_full().items_center().flex_wrap().gap(10.);
        for (i, (kind, value)) in details.facts.iter().enumerate() {
            let glyph = match kind {
                Fact::Tool => &icons::TOOL,
                Fact::File => &icons::FILE,
                Fact::Attachment => &icons::ATTACHMENT,
                Fact::Info => &icons::INFO,
            };
            let mut fact = row().items_center().gap(6.);
            if i > 0 {
                fact = fact.child(el().size(1., 11.).fill(self.line).mr(4.));
            }
            meta = meta.child(
                fact.child(icon(glyph, 14.).color(self.sub))
                    .child(self.words(value, BODY, self.sub).wrap()),
            );
        }
        meta
    }

    pub(super) fn content(&self, details: &Details<'_>) -> El {
        let mut content = col()
            .w_full()
            .px(if self.compact { 12. } else { 16. })
            .pt(14.)
            .pb(15.)
            .child(self.header(details));
        if !details.prompt().is_empty() {
            let title = self
                .words(details.prompt(), font(15., 650., 21.).tracking(0.08), self.ink)
                .w_full()
                .wrap_anywhere()
                .max_lines(2)
                .mt(7.)
                .mb(6.);
            content = content.child(title);
        }
        if !details.facts.is_empty() {
            content = content.child(self.facts(details));
        }
        content.child(match &details.usage {
            Usage::Empty(message) => row()
                .w_full()
                .center()
                .mt(12.)
                .padding(12.)
                .radius(8.)
                .fill(self.tint)
                .child(self.words(message, BODY, self.sub).wrap()),
            Usage::Measured(m) => self.usage(m),
        })
    }

    fn pair(&self, label: &str, value: &str) -> El {
        row()
            .items_center()
            .gap(4.)
            .flex_wrap()
            .child(self.words(label, BODY, self.sub))
            .child(self.words(value, STRONG, self.ink).wrap())
    }

    fn stats(&self, m: &Meter) -> El {
        let cell = |label: &str, value: &str, color| {
            let cell = if self.compact {
                col().gap(2.)
            } else {
                row().flex_wrap().gaps(2., 7.)
            };
            cell.w(0.)
                .grow(1.)
                .min_w(0.)
                .center()
                .child(self.words(label, BODY, self.label).wrap())
                .child(self.words(value, font(13., 550., 16.), color).wrap_anywhere())
        };
        let color = match m.crossings {
            Crossings::Unknown | Crossings::Exact(0) => self.ink,
            Crossings::Exact(_) | Crossings::AtLeast(_) => self.red,
        };
        row()
            .w_full()
            .items_stretch()
            .radius(7.)
            .fill(self.tint)
            .py(9.)
            .child(cell(m.peak.0, &m.peak.1, self.ink))
            .child(el().w(1.).fill(self.line))
            .child(cell(tr("计费越线", "Tier crossings"), &m.crossing_count(), color))
    }

    fn usage(&self, m: &Meter) -> El {
        let mut labels = between().mt(12.).child(self.words(m.input_label, BODY, self.sub));
        if let Some(delta) = &m.delta {
            labels = labels.child(self.pair(tr("较上轮", "Change"), delta));
        }
        // Align the smaller unit and percentage to the 23px numeral's baseline.
        let number = row()
            .items_end()
            .flex_wrap()
            .gap(5.)
            .child(self.words(&m.input, NUMBER, self.ink).wrap())
            .child(self.words("Tokens", BODY, self.sub).mb(2.));
        let number = between()
            .items_end()
            .mt(3.)
            .mb(8.)
            .child(number)
            .child(self.words(&m.percent, font(13., 600., 16.), self.percent).mb(2.));
        let bar = el()
            .w_full()
            .h(5.)
            .radius(6.)
            .fill(self.track)
            .child(el().w_frac(m.fraction).h(5.).radius(6.).fill(self.blue));
        let ratio = between()
            .mt(7.)
            .mb(12.)
            .child(self.pair(m.basis.0, &m.basis.1))
            .child(self.pair(m.distance.0, &m.distance.1));
        let mut section = col()
            .w_full()
            .mt(12.)
            .child(el().w_full().h(1.).fill(self.line))
            .child(labels)
            .child(number)
            .child(bar)
            .child(ratio)
            .child(self.stats(m));
        if let Some(alert) = &m.alert {
            section = section.child(self.words(alert, BODY.lh(19.), self.red).w_full().wrap().mt(9.));
        }
        for note in &m.notes {
            section = section.child(self.words(note, BODY, self.sub).w_full().wrap().mt(6.));
        }
        section
    }
}
