//! Koda extensions to packages/app/src/pages/session/timeline/message-timeline.tsx.
//! Count individual requests, never the session total or the compaction meter.
use super::*;
use model::ModelRef;
pub use model::input_alerts::{Preferences, Thresholds};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Rule {
    pub capacity: Option<u64>,
    tiers: Vec<Tier>,
    // Catalog-only metadata. Snapshots contain the terms for one resolved request.
    #[serde(skip)]
    special_variants: Vec<String>,
    pub ambiguous: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Tier {
    limit: u64,
    input: f64,
    output: f64,
}

pub fn custom_service(v: &Value) -> bool {
    // packages/schema/src/{model,provider}.ts: V2 nests the provider/model body under request.
    [
        v,
        &v["options"],
        &v["body"],
        &v["options"]["body"],
        &v["request"]["body"],
        &v["api"]["settings"],
    ]
    .iter()
    .any(|v| {
        ["serviceTier", "service_tier"]
            .iter()
            .any(|k| v.get(k).is_some_and(|n| n.as_str() != Some("default")))
    })
}

impl Rule {
    pub fn catalog(m: &Value) -> Self {
        let capacity = ["input", "context"]
            .into_iter()
            .find_map(|k| m["limit"][k].as_u64().filter(|n| *n > 0));
        let mut rule = Self {
            capacity,
            ..Self::default()
        };
        let cost = &m["cost"];
        let list = cost.as_array().or_else(|| cost["tiers"].as_array());
        let base = cost
            .as_array()
            .and_then(|a| a.iter().find(|t| t["tier"].is_null()))
            .unwrap_or(cost);
        let price = |n: &Value| n.as_f64().filter(|p| *p > 0.0 && p.is_finite());
        let (Some(input), Some(output)) = (price(&base["input"]), price(&base["output"])) else {
            return rule;
        };
        if custom_service(m) {
            return rule;
        }
        for variant in m["variants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| custom_service(v))
        {
            let Some(id) = variant["id"].as_str() else { return rule };
            rule.special_variants.push(id.to_owned());
        }
        for (id, variant) in m["variants"].as_object().into_iter().flatten() {
            if custom_service(variant) {
                rule.special_variants.push(id.clone())
            }
        }
        if m["request"]["variant"]
            .as_str()
            .is_some_and(|v| rule.special_variants.iter().any(|id| id == v))
        {
            rule.special_variants.push(String::new());
        }
        let mut add = |v: &Value, limit: u64| {
            if let (Some(i), Some(o)) = (price(&v["input"]), price(&v["output"]))
                && limit > 0
                && (i > input || o > output)
                && (i / input).is_finite()
                && (o / output).is_finite()
            {
                rule.tiers.push(Tier {
                    limit,
                    input: i / input,
                    output: o / output,
                });
            }
        };
        for v in list.into_iter().flatten() {
            if v["tier"]["type"] == "context"
                && let Some(size) = v["tier"]["size"].as_u64()
            {
                add(v, size)
            }
        }
        if list.is_none_or(Vec::is_empty) {
            add(&cost["experimentalOver200K"], 200_000)
        }
        rule.tiers.sort_by_key(|t| t.limit);
        rule
    }

    pub fn for_model(mut self, model: &ModelRef, other_service: bool) -> Self {
        if other_service
            || self.special_variants.contains(&model.variant)
            || matches!(model.variant.as_str(), "priority" | "flex" | "fast")
        {
            self.tiers.clear()
        }
        self.special_variants.clear();
        self
    }

    // packages/opencode/src/session/session.ts: the boundary is strictly greater than.
    pub fn warning(&self, input: u64, personal: Option<Thresholds>) -> Warning {
        let exceeded = self.tiers.iter().rev().find(|t| input > t.limit);
        let (kind, limit, levels) = if let Some(t) = exceeded {
            (Kind::Price, t.limit, None)
        } else if let Some(p) = personal.filter(Thresholds::valid) {
            (Kind::Personal, p.limit, Some(p))
        } else if let Some(t) = self.tiers.first() {
            (Kind::Price, t.limit, None)
        } else {
            // A known token count is useful even on pre-upgrade turns. A model's
            // context window is independent of both this scale and actual pricing.
            let reference = Thresholds::default();
            (Kind::Reference, reference.limit, Some(reference))
        };
        let early = levels.map_or(limit as f64 * 250.0 / 272.0, |p| p.early as f64);
        let high = levels.map_or(limit as f64 * 265.0 / 272.0, |p| p.high as f64);
        let stops = [
            0.,
            early * 0.4,
            early * 0.6,
            early * 0.76,
            early * 0.92,
            early,
            high,
            limit as f64,
        ];
        let n = input as f64;
        let score = if input > limit {
            7000
        } else {
            let band = stops.partition_point(|v| *v <= n).saturating_sub(1).min(6);
            let f = (n - stops[band]) / (stops[band + 1] - stops[band]).max(1.);
            // Keep a distinct step between a high warning and a confirmed crossing.
            (band * 1000) as u16 + (f * if band == 6 { 280. } else { 999. }) as u16
        };
        Warning {
            input,
            limit,
            kind,
            capacity: self.capacity.filter(|n| *n > 0),
            score,
            ratios: exceeded.map(|t| (format!("{:.2}×", t.input), format!("{:.2}×", t.output))),
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Kind {
    Price,
    Personal,
    Reference,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Warning {
    pub input: u64,
    pub limit: u64,
    pub kind: Kind,
    pub(super) capacity: Option<u64>,
    pub(super) score: u16,
    pub(super) ratios: Option<(String, String)>,
}

impl Warning {
    fn priority(&self) -> (bool, u16, u64) {
        (self.ratios.is_some(), self.score, self.input)
    }
    pub fn color(&self, p: &Pal) -> rune::Color {
        let colors = [
            if p.dark { "#16A34A" } else { "#128443" },
            if p.dark { "#65A30D" } else { "#59870C" },
            if p.dark { "#CA9805" } else { "#A37A04" },
            if p.dark { "#EA730C" } else { "#C45F09" },
            if p.dark { "#EA501B" } else { "#D44412" },
            if p.dark { "#FF6A58" } else { "#E13131" },
            if p.dark { "#FF5252" } else { "#DC1414" },
            if p.dark { "#E33141" } else { "#8B1010" },
        ];
        let color = |i: usize| rune::color::hex(colors[i.min(7)]).unwrap_or(p.muted);
        let i = usize::from(self.score / 1000);
        color(i).mix(color(i + 1), f32::from(self.score % 1000) / 1000.)
    }
    pub fn describe(&self) -> String {
        let name = match self.kind {
            Kind::Price => tr("计费分界", "Pricing tier"),
            Kind::Personal => tr("个人提醒", "Personal limit"),
            Kind::Reference => tr("默认参考线", "Default reference"),
        };
        let (n, l) = (self.input, self.limit);
        let mut msg = if n > l {
            format!("{name} {l} · {} {}", tr("已超过", "over by"), n - l)
        } else if n == l {
            format!("{name} {l} · {}", tr("已达，尚未超过", "reached, not exceeded"))
        } else {
            format!("{name} {l} · {} {}", tr("还差", "remaining"), l - n)
        };
        if let Some((input, output)) = &self.ratios {
            msg.push_str(&format!(
                "\n{} {input} / {output}",
                tr("高价档 · 输入 / 输出", "High tier · in / out")
            ))
        } else if self.score >= 6000 {
            msg.push_str(tr(" · 高度预警", " · High"))
        } else if self.score >= 5000 {
            msg.push_str(tr(" · 提前预警", " · Early"))
        }
        if self.kind == Kind::Reference {
            msg.push_str(tr("\n计费规则未知", "\nPricing unknown"));
            if let Some(capacity) = self.capacity {
                msg.push_str(&format!(" · {} {capacity}", tr("容量参考", "Capacity")));
            }
        }
        msg
    }
}

pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if opencode_i18n::locale().id().starts_with("zh") {
        zh
    } else {
        en
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub(super) enum Execution {
    #[default]
    Unknown,
    Running,
    Complete,
    Failed,
    Interrupted,
}

impl Execution {
    // Fold the deduplicated transcript, then overlay live state only for the active turn.
    // A failed tool remains relevant even if a later request succeeds.
    pub(super) fn step(&mut self, event: ExecutionEvent) {
        use crate::run_state::SessionRunState;
        use ExecutionEvent::*;
        *self = match event {
            Live(SessionRunState::Running(_)) => Self::Running,
            Live(SessionRunState::Stopping | SessionRunState::Interrupted) | Stop => Self::Interrupted,
            // A step without a completion timestamp is not proof that an idle or
            // historical turn is still running (apps/desktop/src/app.rs::session_busy).
            Live(SessionRunState::Idle) if *self == Self::Running => Self::Unknown,
            Live(SessionRunState::Idle) => *self,
            Error => Self::Failed,
            Start | Finish if *self == Self::Failed => Self::Failed,
            Start => Self::Running,
            Finish => Self::Complete,
        };
    }
}

pub(super) enum ExecutionEvent {
    Start,
    Finish,
    Error,
    Stop,
    Live(crate::run_state::SessionRunState),
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub(super) enum Peak {
    #[default]
    Unavailable,
    FinalOnly,
    Partial(u64),
    Complete(u64),
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub(super) enum Crossings {
    #[default]
    Unknown,
    AtLeast(usize),
    Exact(usize),
}

#[derive(Default, Debug, PartialEq, Eq, Hash)]
pub(super) struct Summary {
    pub tools: usize,
    pub files: usize,
    pub execution: Execution,
    pub end: Option<u64>,
    pub peak: Peak,
    pub last_warning: Option<Warning>,
    pub worst: Option<Warning>,
    pub crossings: Crossings,
    pub missing_pricing: bool,
}

impl Summary {
    pub fn warning(&self, latest: bool) -> Option<&Warning> {
        if latest {
            self.last_warning.as_ref()
        } else {
            self.worst.as_ref()
        }
    }
}

pub(super) fn summarize<S: TimelineHost>(
    s: &S,
    session: &str,
    messages: &[Message],
    prefs: &Preferences,
) -> Summary {
    let mut out = Summary::default();
    let mut files = HashSet::new();
    let mut requests = HashMap::new();
    for (i, m) in messages.iter().enumerate() {
        match m {
            Message::User { .. } => break,
            Message::Assistant(a) => {
                requests.insert(&a.id, (i, a));
            }
            Message::Note { failed: true, .. } => out.execution.step(ExecutionEvent::Error),
            _ => {}
        }
    }
    let mut requests: Vec<_> = requests.into_values().collect();
    requests.sort_unstable_by_key(|(i, _)| *i);
    let mut known = 0;
    let mut partial = false;
    let mut peak = 0;
    let mut crossings = 0;
    for (_, a) in &requests {
        files.extend(&a.changed);
        for part in &a.parts {
            if let Part::Tool { status, .. } = part {
                out.tools += 1;
                if *status == ToolStatus::Error {
                    out.execution.step(ExecutionEvent::Error);
                }
            }
        }
        let failed = a.error.is_some() || a.failure.is_some();
        let event = if a.retry.is_some() {
            ExecutionEvent::Start
        } else if a
            .failure
            .as_ref()
            .is_some_and(|f| crate::timeline::interrupted(&f.kind))
        {
            ExecutionEvent::Stop
        } else if failed {
            ExecutionEvent::Error
        } else if a.completed.is_none() {
            ExecutionEvent::Start
        } else {
            ExecutionEvent::Finish
        };
        let input = a.tokens.as_ref().and_then(model::Tokens::request_input);
        out.end = input.filter(|_| matches!(event, ExecutionEvent::Finish));
        out.execution.step(event);
        partial |= out.end.is_none();
        let Some(n) = input else { continue };
        known += 1;
        let rule = s.navigation_rule(session, a);
        partial |= rule.ambiguous;
        out.missing_pricing |= rule.tiers.is_empty();
        let personal = prefs.personal(a.model.as_ref().map_or("", |m| &m.provider));
        peak = peak.max(n);
        let w = rule.warning(n, personal);
        crossings += usize::from(w.ratios.is_some());
        if out.worst.as_ref().is_none_or(|old| w.priority() >= old.priority()) {
            out.worst = Some(w.clone())
        }
        out.last_warning = Some(w);
    }
    out.files = files.len();
    out.peak = match known {
        0 => Peak::Unavailable,
        1 if requests.len() > 1 && out.end.is_some() => Peak::FinalOnly,
        _ if partial => Peak::Partial(peak),
        _ => Peak::Complete(peak),
    };
    out.crossings = match out.peak {
        Peak::Unavailable | Peak::FinalOnly => Crossings::Unknown,
        Peak::Complete(_) if !out.missing_pricing => Crossings::Exact(crossings),
        _ if crossings > 0 => Crossings::AtLeast(crossings),
        _ => Crossings::Unknown,
    };
    out
}
