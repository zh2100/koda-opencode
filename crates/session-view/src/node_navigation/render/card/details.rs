//! The rail's accessible description and the visible card use the same request values.
//! Keep latest vs. highest alert distinct, as in packages/app/src/components/session/session-dots.tsx.
use super::super::{Nodes, TargetState, TimelineHost, tr, usage};
use crate::run_state::SessionRunState;
use usage::{Crossings, Execution, ExecutionEvent, Kind, Peak, Thresholds, Warning};

pub(super) enum Fact {
    Tool,
    File,
    Attachment,
    Info,
}

pub(in crate::node_navigation::render) struct Details<'a> {
    pub(in crate::node_navigation::render) data: &'a Nodes,
    pub(in crate::node_navigation::render) index: usize,
    pub(super) heading: String,
    pub(super) status: Execution,
    pub(super) facts: Vec<(Fact, String)>,
    pub(super) usage: Usage,
}

pub(super) enum Usage {
    Empty(&'static str),
    Measured(Box<Meter>),
}

pub(super) struct Meter {
    pub input_label: &'static str,
    pub input: String,
    pub delta: Option<String>,
    pub percent: String,
    pub fraction: f32,
    pub basis: (&'static str, String),
    pub distance: (&'static str, String),
    pub peak: (&'static str, String),
    pub crossings: Crossings,
    pub alert: Option<String>,
    pub notes: Vec<String>,
}

fn grouped(n: u64) -> String {
    let mut digits = n.to_string();
    let mut pos = digits.len();
    while pos > 3 {
        pos -= 3;
        digits.insert(pos, ',');
    }
    digits
}

impl<'a> Details<'a> {
    pub(in crate::node_navigation::render) fn new<S: TimelineHost>(
        s: &S,
        id: &str,
        data: &'a Nodes,
        index: usize,
    ) -> Self {
        let node = &data.items[index];
        let stats = &node.usage;
        let count = data.items.len();
        let mut status = stats.execution;
        let run = if index + 1 == count {
            s.run_state(id)
        } else {
            SessionRunState::Idle
        };
        status.step(ExecutionEvent::Live(run));
        let heading = if data.more {
            format!("{} {count}{}", tr("已加载", "Loaded"), tr(" 条记录", " prompts"))
        } else {
            format!("{} {} / {count}{}", tr("第", "Prompt"), index + 1, tr(" 条记录", ""))
        };
        let mut facts = Vec::new();
        for (kind, n, label) in [
            (Fact::Tool, stats.tools, tr("次工具调用", "tool calls")),
            (Fact::File, stats.files, tr("个文件变更", "files changed")),
            (Fact::Attachment, node.attachments, tr("个附件", "attachments")),
        ] {
            if n > 0 {
                facts.push((kind, format!("{n} {label}")));
            }
        }
        match stats.peak {
            Peak::Partial(_) => facts.push((Fact::Info, tr("统计不完整", "Partial usage").into())),
            Peak::FinalOnly => facts.push((Fact::Info, tr("仅有结束值", "Final input only").into())),
            _ => {}
        }
        if !matches!(node.target, TargetState::Ready { .. }) {
            facts.push((Fact::Info, tr("等待定位", "Waiting for target").into()));
        }
        let usage = match &stats.last_warning {
            Some(last) => Usage::Measured(Box::new(Meter::new(data, index, last))),
            None if status == Execution::Running => Usage::Empty(tr("等待用量返回", "Waiting for usage")),
            None => Usage::Empty(tr("暂无统计数据", "Usage unavailable")),
        };
        Self {
            data,
            index,
            heading,
            status,
            facts,
            usage,
        }
    }

    pub(super) fn prompt(&self) -> &str {
        &self.data.items[self.index].prompt
    }

    pub(super) fn badge(&self) -> &'static str {
        match self.status {
            Execution::Complete => tr("已完成", "Completed"),
            Execution::Running => tr("执行中", "Running"),
            Execution::Failed => tr("执行出错", "Error"),
            Execution::Interrupted => tr("已中断", "Interrupted"),
            Execution::Unknown => tr("状态未知", "Unknown"),
        }
    }

    pub(in crate::node_navigation::render) fn initial_height(&self) -> f32 {
        // First layout only; subsequent frames use the actual wrapped and clipped size.
        match &self.usage {
            Usage::Empty(_) => 151.,
            Usage::Measured(m) if m.alert.is_some() => 300.,
            Usage::Measured(_) => 253.,
        }
    }

    pub(in crate::node_navigation::render) fn label(&self) -> String {
        let mut lines = vec![self.heading.clone(), self.badge().to_owned(), self.prompt().to_owned()];
        lines.extend(self.facts.iter().map(|(_, label)| label.clone()));
        match &self.usage {
            Usage::Empty(message) => lines.push((*message).into()),
            Usage::Measured(m) => {
                lines.push(format!("{} {} Tokens · {}", m.input_label, m.input, m.percent));
                if let Some(delta) = &m.delta {
                    lines.push(format!("{} {delta}", tr("较上轮", "Change")));
                }
                for (label, value) in [&m.basis, &m.distance, &m.peak] {
                    lines.push(format!("{label} {value}"));
                }
                lines.push(format!("{} {}", tr("计费越线", "Tier crossings"), m.crossing_count()));
                lines.extend(m.alert.iter().chain(&m.notes).cloned());
            }
        }
        lines.join("\n")
    }
}

impl Meter {
    pub(super) fn crossing_count(&self) -> String {
        let suffix = tr(" 次", "");
        match self.crossings {
            Crossings::Unknown => "—".into(),
            Crossings::AtLeast(count) => format!("≥ {count}{suffix}"),
            Crossings::Exact(count) => format!("{count}{suffix}"),
        }
    }

    fn new(data: &Nodes, index: usize, last: &Warning) -> Self {
        let stats = &data.items[index].usage;
        let input_label = if index + 1 < data.items.len() && stats.end.is_some() {
            tr("结束输入", "Final input")
        } else {
            tr("最近输入", "Latest input")
        };
        let delta = data.delta.then(|| {
            let previous = index.checked_sub(1).and_then(|i| data.items[i].usage.end);
            match previous.zip(stats.end) {
                None => "—".into(),
                Some((a, b)) if a == b => "0".into(),
                Some((a, b)) => format!("{}{}", if b > a { "+" } else { "−" }, grouped(b.abs_diff(a))),
            }
        });
        // Capacity belongs to the request supplying the large number, even if an earlier
        // request used a different model and determines the historical dot's colour.
        let (basis, limit, remaining) = match last.capacity {
            Some(n) => (tr("容量参考", "Capacity"), n, tr("剩余", "Remaining")),
            None => (
                tr("默认参考线", "Default reference"),
                Thresholds::default().limit,
                tr("距参考线", "To reference"),
            ),
        };
        let n = last.input;
        let distance = if n > limit { tr("超出", "Over by") } else { remaining };
        // Integer half-up rounding, including the design's 285,000 / 400,000 → 71.3%.
        let tenths = (u128::from(n) * 1000 + u128::from(limit / 2)) / u128::from(limit);
        let peak = match stats.peak {
            Peak::Partial(p) => (tr("已知峰值", "Known peak"), grouped(p)),
            Peak::Complete(p) => (tr("本轮峰值", "Peak"), grouped(p)),
            _ => (tr("本轮峰值", "Peak"), "—".into()),
        };
        let mut notes = Vec::new();
        let worst = stats.worst.as_ref().unwrap_or(last);
        let alert = worst.ratios.as_ref().map(|(input, output)| {
            let mut line = String::new();
            if worst != last {
                line.push_str(&format!(
                    "{} {} Tokens\n",
                    tr("最高预警输入", "Highest alert input"),
                    grouped(worst.input)
                ));
            }
            line.push_str(&format!(
                "{} {} · {} {} Tokens\n{} {input} / {} {output}",
                tr("超过计费分界", "Above pricing tier"),
                grouped(worst.limit),
                tr("超出", "by"),
                grouped(worst.input - worst.limit),
                tr("高价档 · 输入", "High tier · input"),
                tr("输出", "output")
            ));
            line
        });
        // The ratio already shows the reference and excess when no capacity is known.
        let reference_excess = last.kind == Kind::Reference && last.capacity.is_none() && n > last.limit;
        if last.ratios.is_none() && !reference_excess && (last.score >= 5000 || last.kind == Kind::Personal) {
            notes.push(warning_note(last));
        }
        if worst != last && alert.is_none() && worst.score >= 5000 {
            notes.push(format!(
                "{} {} · {}",
                tr("最高预警输入", "Highest alert input"),
                grouped(worst.input),
                warning_note(worst)
            ));
        }
        if stats.missing_pricing {
            notes.push(
                if index + 1 < data.items.len() {
                    tr("历史计费规则未知", "Historical pricing unknown")
                } else {
                    tr("计费规则未知", "Pricing unknown")
                }
                .into(),
            );
        }
        Self {
            input_label,
            input: grouped(n),
            delta,
            percent: format!("{}.{}%", tenths / 10, tenths % 10),
            fraction: tenths.min(1000) as f32 / 1000.,
            basis: (basis, grouped(limit)),
            distance: (distance, grouped(n.abs_diff(limit))),
            peak,
            crossings: stats.crossings,
            alert,
            notes,
        }
    }
}

fn warning_note(w: &Warning) -> String {
    let name = match w.kind {
        Kind::Price => tr("计费分界", "Pricing tier"),
        Kind::Personal => tr("个人提醒", "Personal limit"),
        Kind::Reference => tr("默认参考线", "Default reference"),
    };
    let message = if w.input > w.limit {
        format!("{} {}", tr("超出", "Over by"), grouped(w.input - w.limit))
    } else if w.input == w.limit {
        tr("已达，尚未超过", "Reached, not exceeded").into()
    } else {
        let level = match w.score {
            6000.. => tr("高度预警 · ", "High · "),
            5000.. => tr("提前预警 · ", "Early · "),
            _ => "",
        };
        format!("{level}{} {}", tr("还差", "Remaining"), grouped(w.limit - w.input))
    };
    format!("{name} {} · {message}", grouped(w.limit))
}
