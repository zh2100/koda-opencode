//! UI transitions run exclusively on the message-loop thread. The worker cannot swap
//! until this machine grants Commit, even while a modal confirmation pumps messages.
use crate::install::{Permit, Update};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    Unchecked,
    Accepted,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Preparation {
    Checking,
    Closing,
    Extracting(Option<u32>),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Commit {
    Swap,
    Register,
    Flush,
    Restore,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Notice(Consent),
    Location,
    Preparing(Preparation),
    ConfirmClose,
    Returning,
    ConfirmCancel(Preparation),
    Cleaning,
    Committing(Commit),
    Failed,
    Done,
    Launching,
    Exit(i32),
}

pub enum Event {
    Accept(bool),
    Next,
    Back,
    Cancel,
    Confirm(bool),
    Worker(Update),
    Launch(bool),
    Started(bool),
}
pub enum Effect {
    None,
    Render,
    Start,
    AskClose,
    AskCancel,
    Send(Permit),
    Error(String),
    Launch,
    LaunchError,
    Exit(i32),
}

pub fn step(state: &mut State, event: Event) -> Effect {
    use Preparation::*;
    use State::*;
    let (next, effect) = match (*state, event) {
        (Notice(_), Event::Accept(yes)) => (Notice(if yes { Consent::Accepted } else { Consent::Unchecked }), Effect::Render),
        (Notice(Consent::Accepted), Event::Next) | (Failed, Event::Back) => (Location, Effect::Render),
        (Location, Event::Back) => (Notice(Consent::Accepted), Effect::Render),
        (Location | Failed, Event::Next) => (Preparing(Checking), Effect::Start),
        (Location | Notice(_), Event::Cancel) => (Exit(2), Effect::Exit(2)),
        (Failed, Event::Cancel) => (Exit(1), Effect::Exit(1)),
        (Preparing(p), Event::Cancel) => (ConfirmCancel(p), Effect::AskCancel),
        (ConfirmCancel(p), Event::Confirm(false)) => (Preparing(p), Effect::Render),
        (ConfirmCancel(_), Event::Confirm(true)) => (Cleaning, Effect::Send(Permit::Cancel)),
        (Preparing(_), Event::Worker(Update::Running)) => (ConfirmClose, Effect::AskClose),
        (ConfirmClose, Event::Confirm(true)) => (Preparing(Closing), Effect::Send(Permit::Close)),
        (ConfirmClose, Event::Confirm(false)) => (Returning, Effect::Send(Permit::Cancel)),
        (Returning, Event::Worker(Update::Finished(_))) => (Location, Effect::Render),
        (Preparing(_), Event::Worker(Update::Extract(n))) => (Preparing(Extracting(n)), Effect::Render),
        (Preparing(_), Event::Worker(Update::Ready)) => (Committing(Commit::Swap), Effect::Send(Permit::Commit)),
        (Committing(_), Event::Worker(Update::Register)) => (Committing(Commit::Register), Effect::Render),
        (Committing(_), Event::Worker(Update::Flush)) => (Committing(Commit::Flush), Effect::Render),
        (Committing(_), Event::Worker(Update::Restore)) => (Committing(Commit::Restore), Effect::Render),
        (Cleaning, Event::Worker(Update::Finished(_))) => (Exit(2), Effect::Exit(2)),
        (Committing(_), Event::Worker(Update::Finished(Ok(())))) => (Done, Effect::Render),
        (Committing(_) | Preparing(_), Event::Worker(Update::Finished(Err(e)))) => (Failed, Effect::Error(e)),
        (Done, Event::Cancel | Event::Launch(false)) | (Launching, Event::Started(true)) => (Exit(0), Effect::Exit(0)),
        (Done, Event::Launch(true)) => (Launching, Effect::Launch),
        (Launching, Event::Started(false)) => (Done, Effect::LaunchError),
        _ => return Effect::None,
    };
    *state = next;
    effect
}

impl State {
    pub fn status(self) -> (&'static str, Option<u32>) {
        match self {
            Self::Preparing(p) | Self::ConfirmCancel(p) => match p {
                Preparation::Checking => ("正在检查安装位置…", None),
                Preparation::Closing => ("正在等待 Koda 退出…", None),
                Preparation::Extracting(n) => ("正在解压应用文件…", n),
            },
            Self::Cleaning => ("正在清理临时文件…", None),
            Self::Committing(Commit::Swap) => ("正在更新应用文件…", Some(85)),
            Self::Committing(Commit::Register) => ("正在登记应用信息…", Some(90)),
            Self::Committing(Commit::Flush) => ("正在完成安装…", Some(96)),
            Self::Committing(Commit::Restore) => ("正在恢复原有安装…", None),
            _ => ("请稍候…", None),
        }
    }
}
