use super::*;

impl EngineCdpLedger {
    pub(super) fn prune(&self, tree: &mut Value) {
        if let Some(children) = tree.get_mut("childFrames").and_then(Value::as_array_mut) {
            children.retain(|c| {
                c.get("frame").and_then(|f| f.get("id")).and_then(Value::as_str).is_some_and(|id| !self.excluded(id))
            });
            for c in children {
                self.prune(c);
            }
        }
    }

    pub(super) fn ingest_tree(&mut self, result: &Value, session: Option<&str>) {
        let Some(root) = result.get("frameTree") else { return };
        let all_excluded = session.is_some_and(|s| self.extension_targets.contains_key(s));
        let keep_parent = root
            .get("frame")
            .and_then(|f| f.get("id"))
            .and_then(Value::as_str)
            .and_then(|id| self.frames.get(id))
            .and_then(|f| f.parent.clone());
        self.frames.retain(|_, f| f.session.as_deref() != session);
        let mut stack = vec![(root, keep_parent)];
        while let Some((node, parent)) = stack.pop() {
            let Some(frame) = node.get("frame") else { continue };
            let Some(id) = frame.get("id").and_then(Value::as_str) else { continue };
            let parent = frame.get("parentId").and_then(Value::as_str).map(str::to_owned).or(parent);
            if session.is_none() && parent.is_none() {
                self.main_frame = Some(id.to_owned());
            }
            let url = frame.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()).map(str::to_owned);
            let origin = frame.get("securityOrigin").and_then(Value::as_str).unwrap_or("").to_owned();
            self.upsert(id, parent, session, url, origin, all_excluded);
            if let Some(children) = node.get("childFrames").and_then(Value::as_array) {
                stack.extend(children.iter().map(|c| (c, Some(id.to_owned()))));
            }
        }
    }

    fn upsert(
        &mut self,
        id: &str,
        parent: Option<String>,
        session: Option<&str>,
        url: Option<String>,
        origin: String,
        force_ext: bool,
    ) {
        let extension = force_ext || url.as_deref().is_some_and(extension_origin) || extension_origin(&origin);
        if let Some(f) = self.frames.get_mut(id) {
            let mut changed = false;
            if parent.is_some() && f.parent != parent {
                f.parent = parent;
                changed = true;
            }
            if url.is_some() && (f.url != url || f.origin != origin) {
                f.url = url;
                f.origin = origin;
                changed = true;
            }
            let newly_ext = extension && !f.extension;
            f.extension |= extension;
            if changed || newly_ext {
                f.rev = f.rev.wrapping_add(1);
            }
            if newly_ext {
                self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
            }
            return;
        }
        if self.frames.len() >= MAX_FRAMES {
            self.overflow = true;
            self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
            return;
        }
        if extension {
            self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
        }
        self.frames.insert(
            id.to_owned(),
            Frame { parent, session: session.map(str::to_owned), url, origin, extension, rev: 1 },
        );
    }

    /// Moves a web OOPIF whose document became an extension's into `extension_targets` (out of
    /// every agent path, diagnostics disabled, while staying attached so nested iframes inside it
    /// are still auto-attached and excluded, matching `chromium.ts:1146-1157`).
    fn exclude_web_session(&mut self, sid: &str, obs: &mut Observed) {
        if let Some(w) = self.web_sessions.remove(sid) {
            self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
            self.drop_session_state(sid);
            if let Some(f) = self.frames.get_mut(&w.target) {
                f.extension = true;
            }
            self.extension_targets.insert(sid.to_owned(), w.target.clone());
            obs.excluded.push((w.target, w.announced.then(|| sid.to_owned())));
            obs.send.push(self.msg("Runtime.disable", json!({}), Some(sid), None));
            obs.send.push(self.msg("Page.disable", json!({}), Some(sid), None));
            let tree = Some(Internal::Tree { session: Some(sid.to_owned()) });
            obs.send.push(self.msg("Page.getFrameTree", json!({}), Some(sid), tree));
        }
    }

    fn announce_web_session(&mut self, sid: &str, url: &str, obs: &mut Observed) {
        if url.is_empty() || extension_origin(url) {
            return;
        }
        if let Some(w) = self.web_sessions.get_mut(sid) {
            if let Some(info) = w.attach.get_mut("targetInfo").and_then(Value::as_object_mut) {
                info.insert("url".into(), json!(url));
            }
            if !w.announced {
                w.announced = true;
                obs.announce.push((w.attach.clone(), w.parent_session.clone()));
            }
        }
    }

    fn drop_session_state(&mut self, sid: &str) {
        self.contexts.retain(|(_, s), _| s.as_deref() != Some(sid));
        self.objects.retain(|_, (s, _)| s.as_deref() != Some(sid));
    }

    /// Updates the ledger from one event and returns what to send and whether to forward it. The
    /// resume of a paused child goes out here, before any filter, with no app round trip.
    pub fn observe_event(&mut self, method: &str, params: &Value, session: Option<&str>) -> Observed {
        let mut obs = Observed::default();
        let from_extension = session.is_some_and(|s| self.extension_targets.contains_key(s));
        let known = session.is_none_or(|s| self.web_sessions.get(s).is_some_and(|w| w.announced));
        match method {
            "Target.attachedToTarget" => {
                self.on_attached(params, session, &mut obs);
                return obs;
            }
            "Fetch.requestPaused" if session.is_some_and(|s| self.guarded_ext_frames.contains_key(s)) => {
                // Only `file:` requests match the guard's patterns: fail them, as the host does.
                if let Some(request) = params.get("requestId").and_then(Value::as_str) {
                    let fail = json!({ "requestId": request, "errorReason": "BlockedByClient" });
                    obs.send.push(self.msg("Fetch.failRequest", fail, session, None));
                }
                return obs;
            }
            "Target.detachedFromTarget" => {
                if let Some(sid) = params.get("sessionId").and_then(Value::as_str) {
                    self.guarded_ext_frames.remove(sid);
                    self.guard_waiters.remove(sid);
                    self.guard_waiters.values_mut().for_each(|waiting| waiting.retain(|w| w != sid));
                    if self.web_sessions.remove(sid).is_some_and(|w| w.announced) {
                        obs.forward = true;
                    }
                    if self.extension_targets.remove(sid).is_some() {
                        self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
                    }
                    self.frames.retain(|_, f| f.session.as_deref() != Some(sid));
                    self.drop_session_state(sid);
                }
                return obs;
            }
            "Target.targetInfoChanged" => {
                let info = &params["targetInfo"];
                let target = info.get("targetId").and_then(Value::as_str).unwrap_or("");
                let url = info.get("url").and_then(Value::as_str).unwrap_or("");
                let sid = self.web_sessions.iter().find(|(_, w)| w.target == target).map(|(s, _)| s.clone());
                if let Some(sid) = sid {
                    if extension_origin(url) {
                        self.exclude_web_session(&sid, &mut obs);
                    } else {
                        self.announce_web_session(&sid, url, &mut obs);
                        obs.forward = self.web_sessions.get(&sid).is_some_and(|w| w.announced);
                    }
                }
                return obs;
            }
            "Page.frameAttached" => {
                if let Some(id) = params.get("frameId").and_then(Value::as_str) {
                    let parent = params.get("parentFrameId").and_then(Value::as_str).map(str::to_owned);
                    self.upsert(id, parent, session, None, String::new(), from_extension);
                }
            }
            "Page.frameNavigated" => {
                if self.on_navigated(&params["frame"], session, from_extension, &mut obs) {
                    return obs;
                }
            }
            "Page.navigatedWithinDocument" => {
                if let (Some(id), Some(url)) = (params["frameId"].as_str(), params["url"].as_str())
                    && let Some(f) = self.frames.get_mut(id)
                {
                    f.url = Some(url.to_owned());
                    f.rev = f.rev.wrapping_add(1);
                    if extension_origin(url) {
                        f.extension = true;
                        self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
                    }
                }
            }
            "Page.frameDetached" => {
                if let Some(id) = params.get("frameId").and_then(Value::as_str) {
                    self.revision += 1;
                    // A swap moves the frame to another process; keep what is known (`chromium.ts:632-637`).
                    if params.get("reason").and_then(Value::as_str) != Some("swap") {
                        self.extension_contexts.remove(id);
                        if self.frames.get(id).is_some_and(|f| f.session.as_deref() == session) {
                            self.frames.remove(id);
                        }
                        self.contexts.retain(|_, f| f != id);
                        self.context_origins.remove(id);
                    }
                }
            }
            "Runtime.executionContextCreated" => {
                self.on_context(&params["context"], session, from_extension, &mut obs);
                return obs;
            }
            "Runtime.executionContextDestroyed" => {
                if let Some(cid) = params.get("executionContextId").and_then(Value::as_i64) {
                    self.contexts.remove(&(cid, session.map(str::to_owned)));
                }
            }
            "Runtime.executionContextsCleared" => {
                self.contexts.retain(|(_, s), _| s.as_deref() != session);
                self.objects.retain(|_, (s, _)| s.as_deref() != session);
            }
            "Runtime.consoleAPICalled" => {
                let cid = params.get("executionContextId").and_then(Value::as_i64);
                obs.forward = known
                    && !from_extension
                    && self.page_context(cid, session)
                    && !extension_stack(&params["stackTrace"]);
                return obs;
            }
            "Runtime.exceptionThrown" => {
                let details = &params["exceptionDetails"];
                let cid = details.get("executionContextId").and_then(Value::as_i64);
                obs.forward = known
                    && !from_extension
                    && self.page_context(cid, session)
                    && !details.get("url").and_then(Value::as_str).is_some_and(extension_origin)
                    && !extension_stack(&details["stackTrace"]);
                return obs;
            }
            "Log.entryAdded" => {
                let entry = &params["entry"];
                obs.forward = known
                    && !from_extension
                    && !entry.get("url").and_then(Value::as_str).is_some_and(extension_origin)
                    && !extension_stack(&entry["stackTrace"]);
                return obs;
            }
            _ if method.starts_with("Network.") => {
                let urls = [
                    &params["request"]["url"],
                    &params["response"]["url"],
                    &params["redirectResponse"]["url"],
                    &params["documentURL"],
                    &params["initiator"]["url"],
                ];
                obs.forward = known
                    && !from_extension
                    && !urls.iter().any(|u| u.as_str().is_some_and(extension_origin))
                    && !extension_stack(&params["initiator"]["stack"]);
                return obs;
            }
            _ => {}
        }
        obs.forward = known && !from_extension;
        obs
    }

    pub(super) fn page_context(&self, cid: Option<i64>, session: Option<&str>) -> bool {
        cid.and_then(|c| self.contexts.get(&(c, session.map(str::to_owned)))).is_some_and(|fid| !self.excluded(fid))
    }

    fn on_attached(&mut self, params: &Value, parent: Option<&str>, obs: &mut Observed) {
        let info = &params["targetInfo"];
        let Some(child) = params.get("sessionId").and_then(Value::as_str) else { return };
        let ty = info.get("type").and_then(Value::as_str).unwrap_or("");
        let target = info.get("targetId").and_then(Value::as_str).unwrap_or("").to_owned();
        let url = info.get("url").and_then(Value::as_str).unwrap_or("");
        if ty != "iframe" {
            // Extension workers/targets owned by `ExtensionHost` (`cdp.rs:766-768, 865-867`:
            // `extension_id_from_target_url(url)` + registered in `ExtensionHost`): detach only,
            // never resume. Web (`http(s)://`, `blob:https://`, `data:`), unowned component
            // workers, and non-owned target types (e.g. `worklet`) resume normally (`#695-F1`).
            let ext_owned_ty =
                matches!(ty, "worker" | "shared_worker" | "service_worker" | "page" | "other" | "background_page");
            let ext_worker = ext_owned_ty
                && crate::extensions::manifest::extension_id_from_target_url(url)
                    .is_some_and(|id| self.registered_ext_ids.lock().unwrap().contains(id));
            let detach = self.msg("Target.detachFromTarget", json!({ "sessionId": child }), None, None);
            if ext_worker
                && ty == "worker"
                && let Some(frame_session) = parent
            {
                // A dedicated worker of an extension frame inside this tab: `ExtensionHost` is attached
                // to neither, so nobody else would ever resume it. A worker target has no `Fetch`
                // domain; its requests go through its frame, so the `file:` guard (the host's own,
                // `cdp.rs` `fetch_enable_cmd`) goes on the frame's session and the worker runs only
                // once that guard confirmed.
                match self.guarded_ext_frames.get(frame_session).copied() {
                    Some(true) => {
                        let worker = Some(Internal::Resume { session: child.to_owned(), worker: true });
                        let resume = self.msg("Runtime.runIfWaitingForDebugger", json!({}), Some(child), worker);
                        obs.send.extend([resume, detach]);
                    }
                    Some(false) => {
                        self.guard_waiters.entry(frame_session.to_owned()).or_default().push(child.to_owned())
                    }
                    None => {
                        self.guarded_ext_frames.insert(frame_session.to_owned(), false);
                        self.guard_waiters.entry(frame_session.to_owned()).or_default().push(child.to_owned());
                        let guard = Some(Internal::Guard { session: frame_session.to_owned() });
                        obs.send.push(self.msg("Fetch.enable", file_guard_patterns(), Some(frame_session), guard));
                    }
                }
                return;
            }
            if ext_worker {
                obs.send.push(detach);
                return;
            }
            // A web worker opens no chooser and asks for no device: let it run and leave its session
            // (`child-targets.ts:22-29`). Its errors never matter.
            let worker = Some(Internal::Resume { session: child.to_owned(), worker: true });
            let resume = self.msg("Runtime.runIfWaitingForDebugger", json!({}), Some(child), worker);
            obs.send.extend([resume, detach]);
            return;
        }
        let parent_frame =
            info.get("parentFrameId").and_then(Value::as_str).map(str::to_owned).or_else(|| self.session_root(parent));
        let extension = extension_origin(url)
            || parent.is_some_and(|p| self.extension_targets.contains_key(p))
            || parent_frame.as_deref().is_some_and(|p| self.excluded(p));
        let page_url = (!url.is_empty()).then(|| url.to_owned());
        self.frames.remove(&target);
        self.upsert(&target, parent_frame, Some(child), page_url, String::new(), extension);
        self.contexts.retain(|_, f| *f != target);
        let prepare = Some(Internal::Prepare { session: Some(child.to_owned()) });
        obs.send.push(self.msg("Target.setAutoAttach", auto_attach(true), Some(child), prepare));
        if extension {
            // Stays attached and paused-free, out of every agent path (`chromium.ts:1146-1157`).
            // Fetch its frame tree too so same-process child frames under it are marked excluded.
            self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
            self.extension_targets.insert(child.to_owned(), target.clone());
            let tree = Some(Internal::Tree { session: Some(child.to_owned()) });
            obs.send.push(self.msg("Page.getFrameTree", json!({}), Some(child), tree));
            obs.excluded.push((target, None));
        } else {
            let announced = !url.is_empty();
            self.web_sessions.insert(
                child.to_owned(),
                WebTarget { target, parent_session: parent.map(str::to_owned), attach: params.clone(), announced },
            );
            obs.send.push(self.msg("Page.enable", json!({}), Some(child), None));
            obs.send.push(self.msg("Runtime.enable", json!({}), Some(child), None));
            let tree = Some(Internal::Tree { session: Some(child.to_owned()) });
            obs.send.push(self.msg("Page.getFrameTree", json!({}), Some(child), tree));
            obs.new_web_session = Some(child.to_owned());
            obs.forward = announced;
        }
        let resume = Some(Internal::Resume { session: child.to_owned(), worker: false });
        obs.send.push(self.msg("Runtime.runIfWaitingForDebugger", json!({}), Some(child), resume));
    }

    /// Returns `true` when the frame is excluded, so the event goes no further.
    fn on_navigated(&mut self, frame: &Value, session: Option<&str>, from_extension: bool, obs: &mut Observed) -> bool {
        let Some(id) = frame.get("id").and_then(Value::as_str) else { return false };
        let parent = frame.get("parentId").and_then(Value::as_str).map(str::to_owned);
        self.revision += 1;
        let url = frame.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()).map(str::to_owned);
        if session.is_none() && parent.is_none() {
            // The main frame committed: a fresh document, so drop stale root-owned frames and
            // root-owned extension contexts; re-arm if needed, refetch tree if the first fetch failed.
            self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
            self.extension_contexts.retain(|fid| self.frames.get(fid).is_some_and(|f| f.session.is_some()));
            self.frames.retain(|_, f| f.session.is_some());
            self.overflow = false;
            self.main_frame = Some(id.to_owned());
            let promote_ext = self.state == ArmState::ExtensionDeferred
                && url.as_deref().is_some_and(|u| u != "about:blank" && !extension_origin(u));
            if self.state == ArmState::Unprepared || promote_ext {
                obs.send.extend(self.arm());
            } else if std::mem::take(&mut self.tree_retry) {
                let tree = Some(Internal::Tree { session: None });
                obs.send.push(self.msg("Page.getFrameTree", json!({}), None, tree));
            }
        }
        let origin = frame.get("securityOrigin").and_then(Value::as_str).unwrap_or("").to_owned();
        // A document with its own origin replaces the last one's context origin; a blank or
        // `srcdoc` document keeps it until its own context reports (`on_context`).
        if url.as_deref().is_some_and(|u| !inherits_origin(u)) {
            self.context_origins.remove(id);
        }
        let was_excluded = self.excluded(id);
        self.upsert(id, parent, session, url.clone(), origin, from_extension);
        if self.excluded(id) && !was_excluded {
            match session.filter(|s| self.web_sessions.get(*s).is_some_and(|w| w.target == id)) {
                Some(sid) => {
                    let sid = sid.to_owned();
                    self.exclude_web_session(&sid, obs);
                }
                None => obs.excluded.push((id.to_owned(), session.map(str::to_owned))),
            }
        } else if !self.excluded(id)
            && let Some(u) = url.as_deref()
            && let Some(sid) = session.filter(|s| self.web_sessions.get(*s).is_some_and(|w| w.target == id))
        {
            self.announce_web_session(sid, u, obs);
        }
        self.excluded(id)
    }

    fn on_context(&mut self, ctx: &Value, session: Option<&str>, from_extension: bool, obs: &mut Observed) {
        let aux = &ctx["auxData"];
        let (Some(cid), Some(fid)) =
            (ctx.get("id").and_then(Value::as_i64), aux.get("frameId").and_then(Value::as_str))
        else {
            return;
        };
        if from_extension || aux.get("isDefault").and_then(Value::as_bool) != Some(true) {
            return;
        }
        if extension_origin(ctx.get("origin").and_then(Value::as_str).unwrap_or("")) {
            // A frame that becomes an extension's document is no target (`chromium.ts:1112-1126`).
            self.contexts.retain(|_, f| f != fid);
            if self.extension_contexts.insert(fid.to_owned()) {
                self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
            }
            match self.web_sessions.iter().find(|(_, w)| w.target == fid).map(|(s, _)| s.clone()) {
                Some(sid) => self.exclude_web_session(&sid, obs),
                None => obs.excluded.push((fid.to_owned(), session.map(str::to_owned))),
            }
            return;
        }
        self.extension_contexts.remove(fid);
        self.contexts.insert((cid, session.map(str::to_owned)), fid.to_owned());
        // The document's own origin, which a blank frame's `Page` events may not carry yet.
        if self.context_origins.len() >= 2 * MAX_FRAMES {
            let frames = &self.frames;
            self.context_origins.retain(|id, _| frames.contains_key(id));
        }
        match ctx
            .get("origin")
            .and_then(Value::as_str)
            .filter(|o| !o.is_empty() && *o != "null" && !o.starts_with("://"))
        {
            Some(origin) => self.context_origins.insert(fid.to_owned(), origin.to_owned()),
            None => self.context_origins.remove(fid),
        };
        obs.forward =
            session.is_none_or(|s| self.web_sessions.get(s).is_some_and(|w| w.announced)) && !self.excluded(fid);
    }

    /// Handles the reply to an engine-sent message. Returns `None` when the id isn't the engine's.
    /// A worker's errors, and errors for a target that is already gone, never matter; any other
    /// failure to prepare a live target refuses typed calls until the main frame commits again.
    pub fn on_internal_reply(&mut self, id: i32, ok: bool, body: Option<&Value>) -> Option<Vec<String>> {
        if id < INTERNAL_ID_BASE {
            return None;
        }
        let Some(kind) = self.internal.remove(&id) else { return Some(Vec::new()) };
        let message = body
            .and_then(|b| b.get("message").or_else(|| b.get("error").and_then(|e| e.get("message"))))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let gone = ["no session", "session with given id not found", "no target", "target closed", "not attached"]
            .iter()
            .any(|m| message.contains(m));
        let live = |s: &Option<String>| {
            s.as_deref().is_none_or(|s| self.web_sessions.contains_key(s) || self.extension_targets.contains_key(s))
        };
        match kind {
            Internal::Tree { session } => {
                if ok && let Some(b) = body {
                    self.ingest_tree(b, session.as_deref());
                } else if session.is_none() {
                    self.tree_retry = true;
                }
                Some(Vec::new())
            }
            Internal::Guard { session } => {
                let waiting = self.guard_waiters.remove(&session).unwrap_or_default();
                // A guard that did not go on leaves its workers paused: none runs unguarded.
                if !ok {
                    self.guarded_ext_frames.remove(&session);
                    return Some(Vec::new());
                }
                let Some(confirmed) = self.guarded_ext_frames.get_mut(&session) else { return Some(Vec::new()) };
                *confirmed = true;
                let mut out = Vec::new();
                for child in waiting {
                    let worker = Some(Internal::Resume { session: child.clone(), worker: true });
                    out.push(self.msg("Runtime.runIfWaitingForDebugger", json!({}), Some(&child), worker));
                    out.push(self.msg("Target.detachFromTarget", json!({ "sessionId": child }), None, None));
                }
                Some(out)
            }
            Internal::Resume { worker: true, .. } => Some(Vec::new()),
            Internal::Resume { session, worker: false } if !ok && !gone && live(&Some(session.clone())) => {
                Some(self.unprepare())
            }
            Internal::Prepare { session } if !ok && !gone && live(&session) => Some(self.unprepare()),
            _ => Some(Vec::new()),
        }
    }

    /// Disarms the tab (Chromium detaches the auto-attached sessions and releases their start
    /// throttles) and resumes every known child; re-armed on the next main-frame commit.
    pub(super) fn unprepare(&mut self) -> Vec<String> {
        self.state = ArmState::Unprepared;
        self.exclusion_revision = self.exclusion_revision.wrapping_add(1);
        self.internal.clear();
        self.guarded_ext_frames.clear();
        self.guard_waiters.clear();
        let sessions: Vec<String> = self.web_sessions.keys().chain(self.extension_targets.keys()).cloned().collect();
        let mut out: Vec<String> =
            sessions.iter().map(|s| self.msg("Runtime.runIfWaitingForDebugger", json!({}), Some(s), None)).collect();
        out.push(self.msg("Target.setAutoAttach", auto_attach(false), None, None));
        self.objects.clear();
        self.object_order.clear();
        out
    }

    /// An internal `Runtime.disable` on `session`, sent before the app's own `Runtime.enable`.
    pub fn runtime_disable(&mut self, session: Option<&str>) -> String {
        self.msg("Runtime.disable", json!({}), session, None)
    }

    /// Returns announced web OOPIFs ordered parents-before-children so nested clean OOPIFs attach
    /// under an already-known parent session in `TabFrameState`.
    pub(super) fn ordered_web_targets(&self) -> Vec<(Value, Option<String>)> {
        let mut emitted: HashSet<&str> = HashSet::new();
        let mut out: Vec<(Value, Option<String>)> = Vec::with_capacity(self.web_sessions.len());
        loop {
            let before = out.len();
            for (sid, w) in &self.web_sessions {
                if !w.announced || emitted.contains(sid.as_str()) {
                    continue;
                }
                let parent_ready = w.parent_session.as_deref().is_none_or(|p| emitted.contains(p));
                if parent_ready {
                    emitted.insert(sid.as_str());
                    out.push((w.attach.clone(), w.parent_session.clone()));
                }
            }
            if out.len() == before {
                break;
            }
        }
        for (sid, w) in &self.web_sessions {
            if w.announced && emitted.insert(sid.as_str()) {
                out.push((w.attach.clone(), w.parent_session.clone()));
            }
        }
        out
    }
}
