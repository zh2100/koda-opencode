//! The engine's authority over a tab's frames and child targets for typed agent CDP. The engine
//! arms auto-attach itself, prepares and resumes every child target in the observer callback, and
//! decides every frame, session, context and object rule; the app keeps only a routing cache.
//! Official: `child-targets.ts:8-29`, `chromium.ts:617-637, 1106-1188, 1391-1398, 1612-1625,
//! 2167-2198`, `policy.ts:216-336`, `diagnostics.ts:103-134` (opencode `b9a60d9d`).

mod observe;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use browser_policy::extension_origin;
use serde_json::{Value, json};

/// Past this many tracked frames every frame is unavailable until the main frame commits again.
const MAX_FRAMES: usize = 1024;
/// Remote objects from the engine's own verified `DOM.resolveNode` replies.
const MAX_OBJECTS: usize = 512;
/// Engine-sent message ids start here, far above the app's ids (CEF refuses negative ids).
pub const INTERNAL_ID_BASE: i32 = 1_600_000_000;

pub(crate) const EXTENSION_FRAME: &str = "Agent browser tools cannot use extension frames: the frame shows an extension's document, which runs with that extension's privileges. Omit frameID to use the page around it, or use another frame from browser.frames({tabID}).";
pub(crate) const UNAVAILABLE_FRAME: &str = "Frame is unavailable. Call browser.frames({tabID}) and use a current frameID from this tab; omit frameID for the main frame.";
pub(crate) const UNPREPARED: &str =
    "This page's frames could not be prepared for agent browser tools. Reload the page and retry.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Frame,
    Extension,
    Unavailable,
}

/// What a typed call's reply still needs once Chromium answers.
pub enum Post {
    None,
    /// The frame must still be usable when the reply arrives (`chromium.ts:1623-1625`).
    Frame(String),
    /// As `Frame`, and the returned `objectId` becomes usable on this session.
    Resolve(String),
    /// `DOM.getNodeForLocation`: the hit frame must be usable.
    Hit,
    /// `Page.getFrameTree`: ingest, then remove excluded subtrees before the app sees it.
    Tree,
}

/// How the engine handles a verified typed call.
pub enum Dispatch {
    Send(Post),
    /// `Page.enable` on root: replay already-attached web OOPIFs to a late-attaching app without
    /// letting the app drive `Target.setAutoAttach`.
    ReplayWebTargets {
        replay: Vec<(Value, Option<String>)>,
    },
    /// `Runtime.enable` the engine already sent at arm time: disable first so Chromium reports
    /// the existing contexts again to the app.
    ReEnable,
}

/// What an agent call can act in (`EngineCdpLedger::reach`), checked against inherited grants
/// when it is sent and again when its reply comes back.
#[derive(Clone, Debug)]
pub enum Reach {
    Frames(Vec<String>),
    /// These frames and every frame of `session` when checked, so a same-process frame attached
    /// while the call is in flight is still checked at reply time.
    Session {
        session: Option<String>,
        frames: Vec<String>,
    },
    WholeTab,
}

enum Internal {
    Resume {
        session: String,
        worker: bool,
    },
    /// `Fetch.enable` on an extension frame's session, for the dedicated workers waiting on it.
    Guard {
        session: String,
    },
    Prepare {
        session: Option<String>,
    },
    Tree {
        session: Option<String>,
    },
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum ArmState {
    #[default]
    Armed,
    /// Extension page or popup: `Page.enable` + `Runtime.enable` active for per-tab gates
    /// (`media_gate`, `clipboard_gate`), without `Target.setAutoAttach` (owned by `ExtensionHost`).
    /// Transitions to `Armed` via `self.arm()` if the root frame later commits a non-extension URL.
    ExtensionDeferred,
    Unprepared,
}

struct Frame {
    parent: Option<String>,
    session: Option<String>,
    url: Option<String>,
    origin: String,
    extension: bool,
    rev: u64,
}

struct WebTarget {
    target: String,
    parent_session: Option<String>,
    attach: Value,
    /// Held `false` while `waitForDebuggerOnStart` delivered an empty pre-commit `targetInfo.url`,
    /// so an extension iframe is never announced before its URL commits.
    announced: bool,
}

/// What the observer does with one event after the ledger saw it.
#[derive(Default)]
pub struct Observed {
    pub send: Vec<String>,
    pub forward: bool,
    /// Deferred `Target.attachedToTarget` events released once a clean web OOPIF commits its URL.
    pub announce: Vec<(Value, Option<String>)>,
    /// URL-free `(frameId, sessionId)` pairs that just left the agent's reach.
    pub excluded: Vec<(String, Option<String>)>,
    /// Newly attached non-extension OOPIF session awaiting `Runtime.runIfWaitingForDebugger`
    /// (last message in `send`), so per-tab gates can attach before the iframe executes script.
    pub new_web_session: Option<String>,
}

#[derive(Default)]
pub struct EngineCdpLedger {
    state: ArmState,
    frames: HashMap<String, Frame>,
    overflow: bool,
    main_frame: Option<String>,
    web_sessions: HashMap<String, WebTarget>,
    extension_targets: HashMap<String, String>,
    extension_contexts: HashSet<String>,
    contexts: HashMap<(i64, Option<String>), String>,
    /// Each frame's main-world context origin as V8 reported it, by frame id (`on_context`).
    context_origins: HashMap<String, String>,
    objects: HashMap<String, (Option<String>, String)>,
    object_order: VecDeque<String>,
    internal: HashMap<i32, Internal>,
    next_internal: u32,
    tree_retry: bool,
    /// Engine-sent messages queued inside an observer callback, where CEF forbids sending; the
    /// engine sends them right after the same `do_message_loop_work` turn.
    pub outbox: Vec<String>,
    /// The app has spoken CDP to this tab; events are forwarded only from then on.
    pub app_attached: bool,
    pub revision: u64,
    /// Mirror of `ExtensionHost`'s registered extension IDs (`self.extensions.keys()`), used so
    /// `on_attached` detaches-without-resuming ONLY workers owned by `ExtensionHost` (`#695-F1`).
    registered_ext_ids: Arc<Mutex<HashSet<String>>>,
    /// Extension frames inside this tab whose session carries the `file:` guard for their dedicated
    /// workers (`ExtensionHost` is attached to neither): `false` while `Fetch.enable` is in flight.
    guarded_ext_frames: HashMap<String, bool>,
    /// Paused worker sessions waiting for their frame's guard to confirm, by frame session.
    guard_waiters: HashMap<String, Vec<String>>,
    /// Bumped only on security-relevant frame-tree transitions (main-frame commit, extension target/
    /// frame/context change, overflow, or `Unprepared`) so unrelated background ad/analytics
    /// subframes reloading do not cause false `InputGuard` refusals.
    pub exclusion_revision: u64,
}

impl EngineCdpLedger {
    pub fn with_registered_exts(registered_ext_ids: Arc<Mutex<HashSet<String>>>) -> Self {
        Self { registered_ext_ids, ..Self::default() }
    }
    /// Messages that arm a tab: auto-attach with every child paused at start, `Page` and `Runtime`
    /// on the root session, and the frame tree (`chromium.ts:1391-1398`, `child-targets.ts:8-19`).
    pub fn arm(&mut self) -> Vec<String> {
        self.state = ArmState::Armed;
        let prepare = Some(Internal::Prepare { session: None });
        let tree = Some(Internal::Tree { session: None });
        vec![
            self.msg("Target.setAutoAttach", auto_attach(true), None, prepare),
            self.msg("Page.enable", json!({}), None, None),
            self.msg("Runtime.enable", json!({}), None, None),
            self.msg("Page.getFrameTree", json!({}), None, tree),
        ]
    }

    /// Arms an extension page or popup with ONLY `Page.enable` and `Runtime.enable` (no
    /// `Target.setAutoAttach`, so `TabCdpObserver` never races `ExtensionHost`'s `Fetch.enable`
    /// pause while `media_gate` / `clipboard_gate` still observe root contexts and navigations;
    /// READER-7 `#695-B1`). Stays fail-closed (`ExtensionDeferred`) until a non-extension commit
    /// promotes it via `self.arm()`.
    pub fn arm_extension_tab(&mut self) -> Vec<String> {
        self.state = ArmState::ExtensionDeferred;
        vec![self.msg("Page.enable", json!({}), None, None), self.msg("Runtime.enable", json!({}), None, None)]
    }

    pub fn has_excluded(&self) -> bool {
        !self.extension_targets.is_empty()
            || !self.extension_contexts.is_empty()
            || self.frames.values().any(|f| f.extension)
    }

    /// The tab's main frame id, once the arm's frame tree or a main-frame commit named it.
    pub fn main_frame_id(&self) -> Option<String> {
        self.main_frame.clone()
    }

    /// Whether `frame_id` is a frame the engine knows on the tab's own (root) session.
    pub fn is_root_session_frame(&self, frame_id: &str) -> bool {
        self.frames.get(frame_id).is_some_and(|f| f.session.is_none())
    }

    /// Returns currently attached web OOPIF session IDs so per-tab renderer gates (e.g.
    /// `Page.setInterceptFileChooserDialog`) can update every live child target.
    pub fn web_session_ids(&self) -> Vec<String> {
        self.web_sessions.keys().cloned().collect()
    }

    /// Every frame an agent call can act in, so a controlled `Default` tab refuses calls into a
    /// frame whose origin holds an inherited grant (READER-9 #411 C3): the app's ref frame, a
    /// `frameId` parameter, the frames of `contextId` / `executionContextId`, of `objectId` and of
    /// each `arguments[*].objectId`, and the session's own root. Input lands wherever the pointer
    /// or focus is, and a context or object the engine cannot place could be in any frame, so
    /// those reach the whole tab.
    ///
    /// Same-site frames share one renderer process and so one session, and node ids
    /// (`backendNodeId`, `nodeId`) are that process's, not a frame's: a call carrying one, or
    /// reading the renderer as a whole (`DOM.getDocument`, the heap and CPU profilers, tracing),
    /// reaches every frame of its session (READER-12 #451 critical 1).
    pub fn reach(&self, method: &str, session: Option<&str>, frame_id: Option<&str>, params: &Value) -> Reach {
        // A screenshot captures every frame's pixels, out-of-process ones included.
        if method.starts_with("Input.") || method == "Page.captureScreenshot" || params.get("uniqueContextId").is_some()
        {
            return Reach::WholeTab;
        }
        let sess = session.map(str::to_owned);
        let mut frames: Vec<String> = frame_id.map(str::to_owned).into_iter().collect();
        frames.extend(params.get("frameId").and_then(Value::as_str).map(str::to_owned));
        for key in ["contextId", "executionContextId"] {
            if let Some(cid) = params.get(key).and_then(Value::as_i64) {
                let Some(fid) = self.contexts.get(&(cid, sess.clone())) else { return Reach::WholeTab };
                frames.push(fid.clone());
            }
        }
        let args = params.get("arguments").and_then(Value::as_array).into_iter().flatten();
        let object_ids = params.get("objectId").into_iter().chain(args.filter_map(|a| a.get("objectId")));
        for oid in object_ids {
            let Some(oid) = oid.as_str() else { return Reach::WholeTab };
            // The object's own context decides, whatever frame the engine tagged it with.
            let Some(fid) = self.object_context_frame(oid, session) else { return Reach::WholeTab };
            frames.push(fid);
            frames.extend(self.objects.get(oid).map(|(_, f)| f.clone()));
        }
        // A network request id names any request of the session's process, like a node id.
        let renderer_wide = [
            "DOM.getDocument",
            "DOM.getFlattenedDocument",
            "HeapProfiler.",
            "Profiler.",
            "Tracing.",
            "Network.getResponseBody",
            "Network.getRequestPostData",
        ]
        .iter()
        .any(|m| method.starts_with(m));
        let node_ids = ["backendNodeId", "nodeId", "nodeIds", "backendNodeIds"].iter().any(|k| params.get(k).is_some());
        frames.extend(self.session_root(session));
        if renderer_wide || node_ids {
            return Reach::Session { session: sess, frames };
        }
        Reach::Frames(frames)
    }

    /// The frame of the context a V8 remote object id names (`<isolate>.<context>.<id>`).
    fn object_context_frame(&self, object_id: &str, session: Option<&str>) -> Option<String> {
        let cid = object_id.split('.').nth(1)?.parse::<i64>().ok()?;
        self.contexts.get(&(cid, session.map(str::to_owned))).cloned()
    }

    /// The first origin in `reach` that `granted` says holds an inherited grant (`Some(None)` when
    /// the engine cannot tell: the frame table overflowed, or a frame's origin cannot be worked
    /// out). An empty reach, or a frame the engine does not know, widens the check to the whole tab.
    pub fn granted_origin(&self, reach: &Reach, granted: &dyn Fn(&str) -> bool) -> Option<Option<String>> {
        if self.overflow {
            return Some(None);
        }
        let known = |ids: &Vec<String>| !ids.is_empty() && ids.iter().all(|id| self.frames.contains_key(id));
        let ids: Vec<&String> = match reach {
            Reach::Frames(ids) if known(ids) => ids.iter().collect(),
            Reach::Session { session, frames } if known(frames) => frames
                .iter()
                .chain(self.frames.iter().filter(|(_, f)| f.session == *session).map(|(id, _)| id))
                .collect(),
            _ => self.frames.keys().collect(),
        };
        ids.into_iter().find_map(|id| match self.frame_origins(id) {
            None => Some(None),
            Some(origins) => origins.into_iter().find(|o| granted(o)).map(Some),
        })
    }

    /// The origins a frame's document can run as: the origin Chromium reports for it and for its
    /// main-world context, its own URL, and for a document that inherits its creator's origin
    /// (`about:blank`, `about:srcdoc`, or not yet committed) every ancestor's too, so a blank or
    /// `srcdoc` child of a granted frame is decided as the granted frame. `None` (unknown: refuse)
    /// when the walk meets a parent the engine does not know, runs in a cycle, or ends on a
    /// sub-frame with no origin at all (READER-12 #451 critical 2). A top-level document with none
    /// is opaque and holds no grant.
    fn frame_origins(&self, frame_id: &str) -> Option<Vec<String>> {
        let usable = |o: &str| !o.is_empty() && o != "null" && !o.starts_with("://");
        let mut out = Vec::new();
        let mut id = frame_id;
        for _ in 0..=self.frames.len() {
            let f = self.frames.get(id)?;
            out.extend(
                [f.origin.as_str()]
                    .into_iter()
                    .chain(self.context_origins.get(id).map(String::as_str))
                    .filter(|o| usable(o))
                    .map(str::to_owned),
            );
            match f.url.as_deref() {
                Some(u) if !inherits_origin(u) => {
                    out.push(u.to_owned());
                    return Some(out);
                }
                _ => {}
            }
            match &f.parent {
                Some(p) => id = p,
                // Only the tab's own main frame may end the walk with no origin (an opaque
                // top-level document); any other parentless frame is one the engine has not
                // placed yet, such as an out-of-process frame attached before its tree arrived.
                None if out.is_empty() && (f.session.is_some() || Some(id) != self.main_frame.as_deref()) => {
                    return None;
                }
                None => return Some(out),
            }
        }
        None
    }

    pub fn is_unprepared(&self) -> bool {
        self.state != ArmState::Armed
    }

    pub fn session_for_frame(&self, frame_id: &str) -> Option<String> {
        self.frames.get(frame_id).and_then(|f| f.session.clone())
    }

    /// Scoped revision hash across `frame_id` and its ancestors up to the root; returns `None` if
    /// any frame in the chain is missing or excluded.
    pub fn frame_chain_rev(&self, frame_id: &str) -> Option<u64> {
        if self.access(frame_id) != Access::Frame {
            return None;
        }
        let mut acc = 1u64;
        let mut cur = Some(frame_id);
        let mut seen = HashSet::new();
        for _ in 0..64 {
            let Some(id) = cur else { break };
            if !seen.insert(id) {
                return None;
            }
            let f = self.frames.get(id)?;
            acc = acc.wrapping_mul(31).wrapping_add(f.rev);
            cur = f.parent.as_deref();
        }
        Some(acc)
    }

    /// Verifies that the main frame in `EngineCdpLedger` is prepared, non-excluded, and its tracked
    /// `(url, origin)` satisfies `input_document` (catching `about:blank`/`about:srcdoc` inheriting
    /// a `chrome-extension://` origin; READER-12 #444 Blocker #4).
    pub fn main_frame_input_ok(&self) -> bool {
        if self.state != ArmState::Armed || self.overflow {
            return false;
        }
        let Some(mf) = self.main_frame.as_deref() else {
            return !self.has_excluded();
        };
        if self.access(mf) != Access::Frame || self.extension_contexts.contains(mf) {
            return false;
        }
        self.frames.get(mf).is_some_and(|f| input_document(f.url.as_deref().unwrap_or(""), &f.origin))
    }

    fn msg(&mut self, method: &str, params: Value, session: Option<&str>, track: Option<Internal>) -> String {
        self.next_internal = (self.next_internal + 1) % 500_000_000;
        let id = INTERNAL_ID_BASE + self.next_internal as i32;
        if let Some(t) = track {
            self.internal.insert(id, t);
        }
        let mut m = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            m["sessionId"] = json!(s);
        }
        m.to_string()
    }

    /// Official's ancestor walk, bounded by the number of frames (`policy.ts:279-293`).
    pub fn access(&self, frame_id: &str) -> Access {
        if self.overflow {
            return Access::Unavailable;
        }
        let mut id = frame_id;
        for _ in 0..=self.frames.len() {
            if self.extension_contexts.contains(id) {
                return Access::Extension;
            }
            let Some(f) = self.frames.get(id) else { return Access::Unavailable };
            if f.extension {
                return Access::Extension;
            }
            if !f.url.as_deref().is_some_and(|u| input_document(u, &f.origin)) {
                return Access::Unavailable;
            }
            match &f.parent {
                None => return Access::Frame,
                Some(p) => id = p,
            }
        }
        Access::Unavailable
    }

    fn excluded(&self, frame_id: &str) -> bool {
        self.access(frame_id) == Access::Extension
    }

    fn session_root(&self, session: Option<&str>) -> Option<String> {
        match session {
            None => self.main_frame.clone(),
            Some(s) => self.web_sessions.get(s).map(|w| w.target.clone()),
        }
    }

    fn check_frame(&self, frame_id: &str, session: Option<&str>) -> Result<(), String> {
        if self.frames.get(frame_id).is_none_or(|f| f.session.as_deref() != session) && !self.excluded(frame_id) {
            return Err(UNAVAILABLE_FRAME.into());
        }
        match self.access(frame_id) {
            Access::Frame => Ok(()),
            Access::Extension => Err(EXTENSION_FRAME.into()),
            Access::Unavailable => Err(UNAVAILABLE_FRAME.into()),
        }
    }

    /// Verifies an OOPIF or frame target before `DOM.setFileInputFiles` (`UploadFiles`).
    pub fn check_upload_target(&self, session: Option<&str>, frame_id: Option<&str>) -> Result<(), String> {
        if let Some(sid) = session
            && !self.web_sessions.contains_key(sid)
        {
            return Err("UploadFiles sessionId is not an engine-verified web iframe session.".into());
        }
        let target_frame = frame_id.map(str::to_owned).or_else(|| self.session_root(session));
        if let Some(fid) = target_frame {
            self.check_frame(&fid, session)?;
        }
        Ok(())
    }

    fn post_check(&self, frame_id: &str) -> Result<(), String> {
        match self.access(frame_id) {
            Access::Frame => Ok(()),
            Access::Extension => Err(EXTENSION_FRAME.into()),
            Access::Unavailable => Err(UNAVAILABLE_FRAME.into()),
        }
    }

    /// Verifies one typed call. `frame_id` is the app's claim for a ref's frame; it must belong to
    /// the call's session. Without it, a node call names the session's own root frame.
    pub fn verify_typed_call(
        &mut self,
        method: &str,
        params: &mut Value,
        session: Option<&str>,
        frame_id: Option<&str>,
    ) -> Result<Dispatch, String> {
        self.app_attached = true;
        if self.state != ArmState::Armed {
            return Err(UNPREPARED.into());
        }
        if let Some(s) = session
            && !self.web_sessions.contains_key(s)
        {
            return Err("TypedCdpCall sessionId is not an engine-verified non-extension iframe session.".into());
        }
        let node_frame = || frame_id.map(str::to_owned).or_else(|| self.session_root(session));
        match method {
            "Target.setAutoAttach"
            | "Target.attachToTarget"
            | "Target.detachFromTarget"
            | "Target.setDiscoverTargets"
            | "Runtime.runIfWaitingForDebugger" => {
                Err(format!("DevTools method '{method}' is owned by the browser engine."))
            }
            "Page.enable" if session.is_none() => Ok(Dispatch::ReplayWebTargets { replay: self.ordered_web_targets() }),
            "Runtime.enable" => Ok(Dispatch::ReEnable),
            "Accessibility.getFullAXTree" => {
                let fid = params
                    .get("frameId")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(node_frame)
                    .ok_or(UNAVAILABLE_FRAME)?;
                self.check_frame(&fid, session)?;
                params["frameId"] = json!(fid);
                Ok(Dispatch::Send(Post::Frame(fid)))
            }
            "DOM.getFrameOwner" => {
                let fid = params.get("frameId").and_then(Value::as_str).ok_or(UNAVAILABLE_FRAME)?;
                self.post_check(fid)?;
                Ok(Dispatch::Send(Post::None))
            }
            "DOM.resolveNode"
            | "DOM.describeNode"
            | "DOM.getBoxModel"
            | "DOM.getContentQuads"
            | "DOM.scrollIntoViewIfNeeded"
            | "DOM.focus"
            | "DOM.querySelector"
            | "DOM.querySelectorAll"
            | "Accessibility.getPartialAXTree" => {
                let fid = if let Some(oid) = params.get("objectId").and_then(Value::as_str) {
                    let Some((osid, ofid)) = self.objects.get(oid).cloned() else {
                        return Err(
                            "TypedCdpCall objectId was not produced by an engine-verified DOM.resolveNode.".into()
                        );
                    };
                    if osid.as_deref() != session {
                        return Err("TypedCdpCall objectId belongs to another session.".into());
                    }
                    if frame_id.is_some_and(|claimed| claimed != ofid) {
                        return Err(UNAVAILABLE_FRAME.into());
                    }
                    ofid
                } else {
                    node_frame().ok_or(UNAVAILABLE_FRAME)?
                };
                self.check_frame(&fid, session)?;
                Ok(Dispatch::Send(if method == "DOM.resolveNode" { Post::Resolve(fid) } else { Post::Frame(fid) }))
            }
            "Runtime.callFunctionOn" | "Runtime.releaseObject" => {
                let oid = params.get("objectId").and_then(Value::as_str).unwrap_or("");
                let Some((osid, fid)) = self.objects.get(oid).cloned() else {
                    return Err("TypedCdpCall objectId was not produced by an engine-verified DOM.resolveNode.".into());
                };
                if osid.as_deref() != session {
                    return Err("TypedCdpCall objectId belongs to another session.".into());
                }
                if method == "Runtime.releaseObject" {
                    self.objects.remove(oid);
                    return Ok(Dispatch::Send(Post::None));
                }
                let foreign = params["arguments"].as_array().is_some_and(|args| {
                    args.iter().filter_map(|a| a.get("objectId").and_then(Value::as_str)).any(|a| {
                        self.objects.get(a).is_none_or(|(s, f)| s.as_deref() != session || self.post_check(f).is_err())
                    })
                });
                if foreign {
                    return Err(
                        "TypedCdpCall argument objectId was not produced by an engine-verified DOM.resolveNode.".into(),
                    );
                }
                self.post_check(&fid)?;
                Ok(Dispatch::Send(Post::Frame(fid)))
            }
            "Runtime.evaluate" => {
                let Some(cid) = params.get("contextId").and_then(Value::as_i64) else {
                    return Err("TypedCdpCall Runtime.evaluate requires a verified integer contextId.".into());
                };
                let Some(fid) = self.contexts.get(&(cid, session.map(str::to_owned))).cloned() else {
                    return Err("TypedCdpCall contextId is not an engine-verified main-world execution context.".into());
                };
                self.post_check(&fid)?;
                Ok(Dispatch::Send(Post::Frame(fid)))
            }
            "DOM.getNodeForLocation" => Ok(Dispatch::Send(Post::Hit)),
            "Page.getFrameTree" => Ok(Dispatch::Send(Post::Tree)),
            _ => Ok(Dispatch::Send(Post::None)),
        }
    }

    /// Checks a successful typed reply again and rewrites what the app may see.
    pub fn finish_typed(&mut self, post: &Post, session: Option<&str>, result: &mut Value) -> Result<(), String> {
        match post {
            Post::None => Ok(()),
            Post::Frame(fid) => self.post_check(fid),
            Post::Resolve(fid) => {
                let oid = result.get("object").and_then(|o| o.get("objectId")).and_then(Value::as_str);
                if let Err(err) = self.post_check(fid) {
                    if let Some(oid) = oid {
                        let release = self.msg("Runtime.releaseObject", json!({ "objectId": oid }), session, None);
                        self.outbox.push(release);
                    }
                    return Err(err);
                }
                if let Some(oid) = oid {
                    if self.objects.len() >= MAX_OBJECTS
                        && let Some(old) = self.object_order.pop_front()
                    {
                        self.objects.remove(&old);
                    }
                    // Tagged with the frame of the context the object really lives in: a node id is
                    // the renderer's, so the resolved node can be in another same-process frame.
                    let tag = self.object_context_frame(oid, session).unwrap_or_else(|| fid.clone());
                    self.objects.insert(oid.to_owned(), (session.map(str::to_owned), tag));
                    self.object_order.push_back(oid.to_owned());
                }
                Ok(())
            }
            Post::Hit => match result.get("frameId").and_then(Value::as_str) {
                Some(fid) => self.post_check(fid),
                None => Err(UNAVAILABLE_FRAME.into()),
            },
            Post::Tree => {
                self.ingest_tree(result, session);
                if let Some(root) = result.get_mut("frameTree") {
                    self.prune(root);
                }
                Ok(())
            }
        }
    }
}

/// The `file:` guard `ExtensionHost` puts on its own extension targets (`cdp.rs`, `fetch_enable_cmd`).
fn file_guard_patterns() -> Value {
    json!({
        "patterns": [
            { "urlPattern": "file://*" },
            { "urlPattern": "blob:file://*" },
            { "urlPattern": "filesystem:file://*" }
        ]
    })
}

fn auto_attach(on: bool) -> Value {
    json!({
        "autoAttach": on,
        "waitForDebuggerOnStart": on,
        "flatten": true,
        "filter": [{ "type": "iframe", "exclude": false }, { "type": "worker", "exclude": false }, { "exclude": true }],
    })
}

/// Documents that run as the origin of the frame that created them (HTML "about:blank" and
/// `srcdoc` origin inheritance), plus a frame with nothing committed yet.
fn inherits_origin(url: &str) -> bool {
    let l = url.trim().to_ascii_lowercase();
    l.is_empty()
        || ["about:blank", "about:srcdoc"]
            .iter()
            .any(|p| l.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#'])))
}

/// Documents that may receive agent input (`policy.ts:216-222`), without `file://` (`#303` bans it).
pub(crate) fn input_document(url: &str, origin: &str) -> bool {
    if extension_origin(origin) || extension_origin(url) {
        return false;
    }
    let l = url.to_ascii_lowercase();
    [
        "http://",
        "https://",
        "oc-preview://",
        "data:",
        "blob:http://",
        "blob:https://",
        "blob:null/",
        "blob:oc-preview://",
    ]
    .iter()
    .any(|p| l.starts_with(p))
        || ["about:blank", "about:srcdoc"]
            .iter()
            .any(|p| l.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#'])))
}

/// Direct or async caller attributed to an extension (`diagnostics-machine.ts:344-349`).
/// Walks `stack["parent"]` up to 64 hops, failing closed if a deeper/cyclic chain appears.
fn extension_stack(stack: &Value) -> bool {
    let mut cur = stack;
    for _ in 0..64 {
        if cur.get("callFrames").and_then(Value::as_array).is_some_and(|frames| {
            frames.iter().any(|f| f.get("url").and_then(Value::as_str).is_some_and(extension_origin))
        }) {
            return true;
        }
        let Some(parent) = cur.get("parent").filter(|p| p.is_object()) else {
            return false;
        };
        cur = parent;
    }
    true
}
