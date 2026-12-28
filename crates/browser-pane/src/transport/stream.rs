use super::*;

/// Whether the engine answers `msg` with a message of its own soon: a page it loads says it's
/// loading, a tab it opens reports itself, a DevTools call returns.
fn expects_answer(msg: &HostMsg) -> bool {
    matches!(
        msg,
        HostMsg::Hello { .. }
            | HostMsg::OpenTab { .. }
            | HostMsg::Navigate { .. }
            | HostMsg::Reload { .. }
            | HostMsg::CdpCall { .. }
            | HostMsg::SiteCookies { .. }
            | HostMsg::ClearSite { .. }
            | HostMsg::ListExtensions { .. }
            | HostMsg::UninstallExtension { .. }
            | HostMsg::ReloadExtension { .. }
            | HostMsg::ClickExtension { .. }
    )
}

/// Pending-answer deadline state for one sidecar socket connection.
#[derive(Clone, Copy, Default)]
enum AskState {
    /// Socket attached; `Hello` has not yet been written. The first request uses `CONNECT_DEADLINE`
    /// so `CefRuntime::initialize()` gets the full startup budget instead of the 5 s command limit.
    #[default]
    BeforeHello,
    /// Waiting for the engine's first message (`Ready`) since `since` (`CONNECT_DEADLINE`).
    Connecting { since: Instant },
    /// Engine has answered at least once and has no pending request.
    Idle,
    /// Waiting for any engine message since `since` (`ANSWER_DEADLINE`).
    Waiting { since: Instant },
    /// Deadline passed and `SharedEngine` moved to `LiveStage::Hung`.
    Hung,
    /// Connection ended; watcher thread exits.
    Over,
}

enum AskEvent {
    Asked(Instant),
    Heard,
    DeadlinePassed,
    Ended,
}

enum AskEffect {
    None,
    Notify,
    RecoverAndNotify,
    MarkHung { startup: bool },
}

impl AskState {
    fn step(&mut self, event: AskEvent) -> AskEffect {
        match (*self, event) {
            (Self::BeforeHello, AskEvent::Asked(since)) => {
                *self = Self::Connecting { since };
                AskEffect::Notify
            }
            (Self::Connecting { .. }, AskEvent::Heard) | (Self::BeforeHello, AskEvent::Heard) => {
                *self = Self::Idle;
                AskEffect::Notify
            }
            (Self::Connecting { .. }, AskEvent::DeadlinePassed) => {
                *self = Self::Hung;
                AskEffect::MarkHung { startup: true }
            }
            (Self::Idle, AskEvent::Asked(since)) => {
                *self = Self::Waiting { since };
                AskEffect::Notify
            }
            (Self::Waiting { .. }, AskEvent::Heard) => {
                *self = Self::Idle;
                AskEffect::Notify
            }
            (Self::Hung, AskEvent::Heard) => {
                *self = Self::Idle;
                AskEffect::RecoverAndNotify
            }
            (Self::Waiting { .. }, AskEvent::DeadlinePassed) => {
                *self = Self::Hung;
                AskEffect::MarkHung { startup: false }
            }
            (_, AskEvent::Ended) => {
                *self = Self::Over;
                AskEffect::Notify
            }
            _ => AskEffect::None,
        }
    }
}

#[derive(Default)]
struct Answers {
    state: Mutex<AskState>,
    changed: Condvar,
}

impl Answers {
    fn ask(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(state.step(AskEvent::Asked(Instant::now())), AskEffect::Notify) {
            self.changed.notify_all();
        }
    }

    /// Any message answers; one after the pane said the engine isn't responding takes that back.
    fn heard(&self, link: &Link) {
        let effect = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let effect = state.step(AskEvent::Heard);
            if matches!(effect, AskEffect::Notify | AskEffect::RecoverAndNotify) {
                self.changed.notify_all();
            }
            effect
        };
        // Release `Answers::state` before disk I/O or acquiring `SharedEngine`.
        if matches!(effect, AskEffect::RecoverAndNotify) {
            engine_log::log(link.profile.as_deref(), &format!("gen={} recovered-from-hung", link.generation));
            link.recover_hung();
        }
    }

    fn end(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.step(AskEvent::Ended);
        self.changed.notify_all();
    }

    /// Sleeps until a request is asked, then until it's answered or its deadline passes: the
    /// thread only runs while the app waits on the engine.
    fn watch(&self, link: &Link) {
        loop {
            let hung = {
                let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    let (since, deadline) = match *state {
                        AskState::Over => return,
                        AskState::BeforeHello | AskState::Idle | AskState::Hung => {
                            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
                            continue;
                        }
                        AskState::Connecting { since } => (since, CONNECT_DEADLINE),
                        AskState::Waiting { since } => (since, ANSWER_DEADLINE),
                    };
                    let left = deadline.saturating_sub(since.elapsed());
                    if !left.is_zero() {
                        state = self.changed.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
                        continue;
                    }
                    if let AskEffect::MarkHung { startup } = state.step(AskEvent::DeadlinePassed) {
                        break (startup, deadline);
                    }
                }
            };
            // Release `Answers::state` before disk I/O or acquiring `SharedEngine`.
            let (startup, deadline) = hung;
            let tail = link.stderr.as_ref().and_then(engine_log::StderrTail::snapshot).unwrap_or_default();
            engine_log::log(
                link.profile.as_deref(),
                &format!(
                    "gen={} hung stage={} deadline={}s{}",
                    link.generation,
                    if startup { "connecting" } else { "ready" },
                    deadline.as_secs(),
                    if tail.is_empty() { String::new() } else { format!(" stderr={tail}") },
                ),
            );
            rune::marks::mark("browser.engine.hung");
            link.mark_hung();
        }
    }
}

/// Outcome of attaching a connected `UnixStream` to [`SharedEngine`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WireResult {
    /// Attached to the current generation and started the framing threads.
    Attached,
    /// `link.generation` was superseded before attach; caller must not touch the socket or child.
    Stale,
    /// `stream.try_clone()` failed for the current generation; reported via `lost` so Retry works.
    Failed,
}

pub(crate) fn wire_stream(
    stream: UnixStream,
    mach_service: Option<String>,
    link: &Link,
    origin: ConnectOrigin,
) -> WireResult {
    let Ok(reader_stream) = stream.try_clone() else {
        drop(stream);
        return if lost(link, None) { WireResult::Failed } else { WireResult::Stale };
    };
    let (tx, rx) = mpsc::channel::<HostMsg>();
    tx.send(HostMsg::Hello {
        mach_service,
        pid: std::process::id(),
        prompts: true,
        extensions: true,
        download_save: true,
        tab_lifecycle: true,
    })
    .ok();
    let mut early = EarlyOpensMap::new();
    for (id, open) in &link.opens {
        let is_agent = matches!(open, HostMsg::OpenTab { agent_driven: true, .. });
        if let HostMsg::OpenTab { url, width_pt, height_pt, scale, .. } = open {
            early.insert(*id, (url.clone(), (*width_pt, *height_pt, *scale)));
        }
        tx.send(open.clone()).ok();
        if is_agent {
            tx.send(HostMsg::SetAgentDriven { tab_id: *id, agent_driven: true }).ok();
        }
    }
    // Linux: frame reads and failures go to this connection only, never to a later engine's.
    #[cfg(target_os = "linux")]
    let frames_tx = tx.clone();
    let attached = link.shared.lock().unwrap_or_else(PoisonError::into_inner).step(EngineEvent::Attach {
        generation: link.generation,
        origin,
        sock: link.sock.clone(),
        outbox: tx,
        early,
    });
    if matches!(attached, EngineEffect::Rejected) {
        return WireResult::Stale;
    }
    // Connected: the app's next turn sends the tabs that wait (`flush_pending_opens`).
    link.wake();

    let answers = Arc::new(Answers::default());
    let (watched, watcher) = (answers.clone(), link.clone());
    std::thread::Builder::new().name("rune-browser-answers".into()).spawn(move || watched.watch(&watcher)).ok();

    let asked = answers.clone();
    let chunk_budget = link.preview_chunk_budget.clone();
    std::thread::Builder::new()
        .name("rune-browser-tx".into())
        .spawn(move || {
            let mut writer = stream;
            while let Ok(msg) = rx.recv() {
                let is_shutdown = matches!(msg, HostMsg::Shutdown);
                if let Ok(mut line) = serde_json::to_string(&msg) {
                    line.push('\n');
                    if writer.write_all(line.as_bytes()).is_err() {
                        break;
                    }
                    writer.flush().ok();
                    if expects_answer(&msg) {
                        asked.ask();
                    }
                }
                if is_shutdown {
                    break;
                }
            }
            // Release any waiting preview workers when the engine disconnects or shuts down.
            chunk_budget.reset();
            // The app let the engine go (or it went): nothing more is waited for.
            asked.end();
        })
        .ok();

    let link = link.clone();
    std::thread::Builder::new()
        .name("rune-browser-rx".into())
        .spawn(move || {
            #[cfg(target_os = "linux")]
            let mut reader = crate::fd_lines::FdLines::new(reader_stream);
            #[cfg(not(target_os = "linux"))]
            let mut reader = BufReader::new(reader_stream);
            #[cfg(target_os = "linux")]
            let (pools, mut frames) =
                (Arc::new(Mutex::new(crate::dmabuf::Pools::new(frames_tx))), crate::dmabuf::Frames::None);
            #[cfg(target_os = "linux")]
            {
                *link.dmabuf_pools.lock().unwrap_or_else(PoisonError::into_inner) = Some(pools.clone());
            }
            let mut line = String::new();
            #[cfg(not(target_os = "linux"))]
            let mut raw_buf: Vec<u8> = Vec::new();
            loop {
                let shrink_line = line.len() <= 64 * 1024 && line.capacity() > 256 * 1024;
                line.clear();
                if shrink_line {
                    line.shrink_to(64 * 1024);
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let shrink_raw = raw_buf.len() <= 64 * 1024 && raw_buf.capacity() > 256 * 1024;
                    raw_buf.clear();
                    if shrink_raw {
                        raw_buf.shrink_to(64 * 1024);
                    }
                }
                #[cfg(target_os = "linux")]
                let Ok((1.., line_at)) = reader.read_line(&mut line) else { break };
                #[cfg(target_os = "linux")]
                if !link.current() {
                    break;
                }
                #[cfg(not(target_os = "linux"))]
                {
                    match read_bounded_wire_line(&mut reader, &mut raw_buf, &mut line) {
                        BoundedLine::Line => {
                            if !link.current() {
                                break;
                            }
                        }
                        BoundedLine::Oversized => {
                            if !link.current() {
                                break;
                            }
                            continue;
                        }
                        BoundedLine::Eof => break,
                    }
                }
                // The sidecar writes the type tag first. Borrow the large base64 field directly
                // from the reusable line buffer. Other layouts still go through the wire enum.
                if line.starts_with("{\"type\":\"cpu_frame\",")
                    && let Ok(paint) = serde_json::from_str::<WirePaint>(&line)
                {
                    answers.heard(&link);
                    #[cfg(target_os = "linux")]
                    {
                        frames.step(crate::dmabuf::Frames::Bgra);
                        pools.lock().unwrap_or_else(PoisonError::into_inner).forget(paint.tab_id);
                    }
                    paint.push(&link.surfaces);
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<EngineMsg>(&line) else { continue };
                answers.heard(&link);
                // Straight to the tab's surface, which wakes the app itself.
                if let EngineMsg::SharedFrame { tab_id, frame_id, width, height, texture, release_fence } = msg {
                    paint_event(PaintEvent::Frame);
                    push_shared(&link.surfaces, tab_id, frame_id, width, height, texture, release_fence);
                    continue;
                }
                #[cfg(target_os = "linux")]
                match msg {
                    EngineMsg::DmabufPool { tab_id, pool, buffers, width, height, stride, offset, modifier } => {
                        let info = crate::dmabuf::PoolInfo {
                            tab_id,
                            pool,
                            buffers,
                            size: [width, height],
                            stride,
                            offset,
                            modifier,
                        };
                        pools.lock().unwrap_or_else(PoisonError::into_inner).add(info, reader.take_fds(line_at));
                        continue;
                    }
                    EngineMsg::DmabufFrame { tab_id, frame_id, pool, slot } => {
                        frames.step(crate::dmabuf::Frames::Dmabuf);
                        paint_event(PaintEvent::Frame);
                        let surface =
                            link.surfaces.lock().unwrap_or_else(PoisonError::into_inner).get(&tab_id).cloned();
                        pools.lock().unwrap_or_else(PoisonError::into_inner).show(
                            surface.as_ref(),
                            tab_id,
                            frame_id,
                            pool,
                            slot,
                        );
                        continue;
                    }
                    EngineMsg::TabClosed { tab_id } => {
                        pools.lock().unwrap_or_else(PoisonError::into_inner).close(tab_id)
                    }
                    _ => {}
                }
                if let EngineMsg::CpuFrame { tab_id, frame_id, width, height, bgra_b64 } = msg {
                    #[cfg(target_os = "linux")]
                    {
                        frames.step(crate::dmabuf::Frames::Bgra);
                        pools.lock().unwrap_or_else(PoisonError::into_inner).forget(tab_id);
                    }
                    WirePaint { tab_id, frame_id, width, height, bgra_b64: &bgra_b64 }.push(&link.surfaces);
                    continue;
                }
                // Track whether this engine speaks `EngineMsg::PreviewCredit` before any `PreviewFetch`.
                if let EngineMsg::Ready { preview_credit, .. } = &msg {
                    engine_log::log(link.profile.as_deref(), &format!("gen={} ready", link.generation));
                    link.preview_chunk_budget.set_credit_enabled(*preview_credit);
                }
                // Handle per-proxy preview credit/cancel directly on the rx thread so streaming
                // workers wake immediately without waiting for a UI frame.
                if let EngineMsg::PreviewCredit { req_id, bytes, cancel } = msg {
                    link.preview_chunk_budget.on_credit(req_id, bytes as usize, cancel);
                    continue;
                }
                if let EngineMsg::PreviewFetch { req_id, tab_id, .. } = &msg {
                    link.preview_chunk_budget.on_fetch(*req_id, *tab_id);
                }
                if let EngineMsg::TabClosed { tab_id } = &msg {
                    link.preview_chunk_budget.cancel_tab(*tab_id);
                }
                // On reconnect the engine repaints immediately after TabList. Give those paints
                // their destination before the UI thread has a chance to adopt the restored tabs.
                if let EngineMsg::TabList { tabs } = &msg {
                    let mut surfaces = link.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
                    for tab in tabs {
                        surfaces.entry(tab.tab_id).or_default();
                    }
                }
                link.inbox_tx.send(msg).ok();
                link.wake();
            }
            #[cfg(target_os = "linux")]
            {
                let mut slot = link.dmabuf_pools.lock().unwrap_or_else(PoisonError::into_inner);
                if slot.as_ref().is_some_and(|p| Arc::ptr_eq(p, &pools)) {
                    *slot = None;
                }
            }
            link.preview_chunk_budget.reset();
            answers.end();
            lost(&link, None);
        })
        .ok();
    WireResult::Attached
}

#[derive(serde::Deserialize)]
struct WirePaint<'a> {
    tab_id: u64,
    frame_id: u64,
    width: u32,
    height: u32,
    bgra_b64: &'a str,
}

impl WirePaint<'_> {
    fn push(self, surfaces: &Surfaces) {
        let surface = surfaces.lock().unwrap_or_else(PoisonError::into_inner).get(&self.tab_id).cloned();
        if let Some(surface) = surface
            && let Some(bytes) = decode_frame(self.width, self.height, self.bgra_b64)
        {
            frame::push_bgra(&surface, self.width, self.height, bytes, self.frame_id);
            paint_event(PaintEvent::Frame);
        }
    }
}

pub(crate) enum PaintEvent {
    Navigate,
    Frame,
}

#[derive(Clone, Copy)]
enum PaintTrace {
    Start,
    NavigatedBeforeFirst,
    AwaitNavigation,
    AwaitPaint,
    Complete,
}

impl PaintTrace {
    fn step(&mut self, event: PaintEvent) -> &'static [&'static str] {
        use PaintTrace::*;
        let (next, marks): (_, &[_]) = match (*self, event) {
            (Start, PaintEvent::Navigate) => (NavigatedBeforeFirst, &[]),
            (Start, PaintEvent::Frame) => (AwaitNavigation, &["browser.page.first_frame"]),
            (NavigatedBeforeFirst, PaintEvent::Frame) => {
                (Complete, &["browser.page.first_frame", "browser.page.painted"])
            }
            (AwaitNavigation, PaintEvent::Navigate) => (AwaitPaint, &[]),
            (AwaitPaint, PaintEvent::Frame) => (Complete, &["browser.page.painted"]),
            _ => return &[],
        };
        *self = next;
        marks
    }
}

pub(crate) fn paint_event(event: PaintEvent) {
    static TRACE: Mutex<PaintTrace> = Mutex::new(PaintTrace::Start);
    let mut trace = TRACE.lock().unwrap_or_else(PoisonError::into_inner);
    for mark in trace.step(event) {
        rune::marks::mark(mark);
    }
}

/// `on_paint` sends one tightly packed, top-down BGRA plane with standard padded base64.
fn decode_frame(width: u32, height: u32, encoded: &str) -> Option<Vec<u8>> {
    let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if len == 0 || base64::encoded_len(len, true)? != encoded.len() {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
    if bytes.len() != len {
        return None;
    }
    Some(bytes)
}

#[cfg(windows)]
fn push_shared(
    surfaces: &Surfaces,
    tab_id: u64,
    frame_id: u64,
    width: u32,
    height: u32,
    texture: String,
    release_fence: String,
) {
    let surface = surfaces.lock().unwrap_or_else(PoisonError::into_inner).get(&tab_id).cloned();
    if let Some(surface) = surface {
        let frame = rune::native_surface::windows::SharedTexture::named(texture, width, height)
            .release_fence(release_fence, frame_id);
        surface.push_shared(frame, frame_id).ok();
    }
}

#[cfg(not(target_os = "linux"))]
enum BoundedLine {
    Line,
    Oversized,
    Eof,
}

#[cfg(not(target_os = "linux"))]
fn read_bounded_wire_line<R: BufRead>(reader: &mut R, raw: &mut Vec<u8>, out: &mut String) -> BoundedLine {
    const MAX_WIRE_LINE_BYTES: usize = 32 * 1024 * 1024;
    raw.clear();
    let mut oversized = false;
    loop {
        let Ok(avail) = reader.fill_buf() else { return BoundedLine::Eof };
        if avail.is_empty() {
            if raw.is_empty() && !oversized {
                return BoundedLine::Eof;
            }
            break;
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            if !oversized && raw.len() + pos <= MAX_WIRE_LINE_BYTES {
                raw.extend_from_slice(&avail[..pos]);
            } else {
                oversized = true;
            }
            reader.consume(pos + 1);
            break;
        }
        let n = avail.len();
        if !oversized && raw.len() + n <= MAX_WIRE_LINE_BYTES {
            raw.extend_from_slice(avail);
        } else {
            oversized = true;
            raw.clear();
        }
        reader.consume(n);
    }
    if oversized {
        return BoundedLine::Oversized;
    }
    match std::str::from_utf8(raw) {
        Ok(s) => {
            out.push_str(s);
            BoundedLine::Line
        }
        Err(_) => BoundedLine::Oversized,
    }
}

/// Only a Windows engine sends shared textures.
#[cfg(not(windows))]
fn push_shared(_: &Surfaces, _: u64, _: u64, _: u32, _: u32, _: String, _: String) {}
