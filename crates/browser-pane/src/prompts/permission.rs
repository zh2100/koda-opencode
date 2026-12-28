use super::*;

/// How the user answered a permission prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionDecision {
    AllowOnce,
    AllowAlways,
    BlockOnce,
    BlockAlways,
    /// Dismissed via "Not now" (`x`) or Escape: denies this request without recording anything in
    /// visit or kept decisions so the site can ask again (`prompts.tsx:468`, `page-prompts.ts:498`).
    Dismiss,
}

/// One queued site permission prompt; concurrent requests with the same `(origin, kinds, agent)`
/// coalesce into `extra_ids` so every held CEF callback settles when answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedPermission {
    pub key: String,
    pub request: PermissionPrompt,
    pub extra_ids: Vec<u64>,
    pub asked: u32,
    pub agent_driven: bool,
    pub input: InputGuard,
    pub expires_at: Option<Instant>,
}

impl QueuedPermission {
    fn all_ids(&self) -> Vec<u64> {
        let mut ids = Vec::with_capacity(1 + self.extra_ids.len());
        ids.push(self.request.id);
        ids.extend_from_slice(&self.extra_ids);
        ids
    }
}

/// A tab's queued site permission prompt state (`site-permissions.ts`, `prompt-machine.ts`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum PermissionGate {
    #[default]
    Idle,
    Prompting {
        queue: VecDeque<QueuedPermission>,
    },
}

fn permission_key(request: &PermissionPrompt, agent_driven: bool) -> String {
    let mut key = request.origin.clone();
    key.push('\n');
    for (i, kind) in request.kinds.iter().enumerate() {
        if i > 0 {
            key.push(',');
        }
        key.push_str(kind.as_str());
    }
    if agent_driven {
        key.push_str("\nagent");
    }
    key
}

impl PermissionGate {
    pub fn active(&self) -> Option<&QueuedPermission> {
        match self {
            Self::Prompting { queue } => queue.front(),
            Self::Idle => None,
        }
    }

    pub fn armed(&self) -> bool {
        self.active().is_some_and(|q| q.input.is_live())
    }

    pub fn waiting_count(&self) -> usize {
        match self {
            Self::Prompting { queue } => queue.len().saturating_sub(1),
            Self::Idle => 0,
        }
    }

    pub fn wake_at(&self) -> Option<Instant> {
        let Self::Prompting { queue } = self else { return None };
        let head_guard = queue.front().and_then(|q| q.input.wake_at());
        queue.iter().filter_map(|q| q.expires_at).chain(head_guard).min()
    }

    /// Evaluates an incoming permission request against scope-partitioned kept + visit decisions.
    /// Returns `Some((allow, dismiss, persist))` to answer immediately without showing a bar, else enqueues.
    pub fn evaluate(
        &mut self,
        request: PermissionPrompt,
        agent_driven: bool,
        scope: &PermissionScope,
        kept: &SitePermissions,
        visit: &HashMap<(String, PermissionKind), SiteSetting>,
        now: Instant,
    ) -> Option<(bool, bool, bool)> {
        if request.kinds.is_empty()
            || request.origin != request.top_origin
            || !store::trustworthy_origin(&request.origin)
        {
            return Some((false, true, false));
        }
        let is_profile = matches!(scope, PermissionScope::Profile);
        let mut all_allowed = true;
        let mut all_kept = true;
        for &kind in &request.kinds {
            let kept_val = kept.get_scoped(scope, &request.origin, kind);
            let visit_val = visit.get(&(request.origin.clone(), kind)).copied();
            if kept_val == Some(SiteSetting::Block) {
                return Some((false, !is_profile, is_profile));
            }
            if visit_val == Some(SiteSetting::Block) {
                return Some((false, true, false));
            }
            if kept_val != Some(SiteSetting::Allow) {
                all_kept = false;
            }
            let allowed = if agent_driven {
                // Agent tabs never inherit kept user permissions (`site-permissions.ts`).
                false
            } else {
                kept_val == Some(SiteSetting::Allow) || visit_val == Some(SiteSetting::Allow)
            };
            if !allowed {
                all_allowed = false;
            }
        }
        if all_allowed {
            return Some((true, false, all_kept && is_profile));
        }
        let key = permission_key(&request, agent_driven);
        let expires_at = agent_driven.then(|| now + Duration::from_millis(AGENT_PERMISSION_TIMEOUT_MS));
        match self {
            Self::Idle => {
                let mut queue = VecDeque::new();
                queue.push_back(QueuedPermission {
                    key,
                    request,
                    extra_ids: Vec::new(),
                    asked: 1,
                    agent_driven,
                    input: InputGuard::arm(now),
                    expires_at,
                });
                *self = Self::Prompting { queue };
            }
            Self::Prompting { queue } => {
                if let Some((_, item)) = queue.iter_mut().enumerate().find(|(_, q)| q.key == key) {
                    // Coalesce duplicate requests without resetting `InputGuard` so a spamming page
                    // cannot keep buttons permanently locked or flicker an active prompt.
                    item.extra_ids.push(request.id);
                    item.asked = item.asked.saturating_add(1);
                } else {
                    queue.push_back(QueuedPermission {
                        key,
                        request,
                        extra_ids: Vec::new(),
                        asked: 1,
                        agent_driven,
                        input: InputGuard::arm(now),
                        expires_at,
                    });
                }
            }
        }
        None
    }

    pub fn take_active(&mut self, id: u64, now: Instant) -> Option<(QueuedPermission, Vec<u64>)> {
        let Self::Prompting { queue } = self else { return None };
        if queue.front().is_none_or(|q| q.request.id != id) {
            return None;
        }
        let item = queue.pop_front()?;
        let ids = item.all_ids();
        if let Some(next) = queue.front_mut() {
            next.input = InputGuard::arm(now);
        } else {
            *self = Self::Idle;
        }
        Some((item, ids))
    }

    pub fn dismiss_by_id(&mut self, id: u64, now: Instant) -> bool {
        let Self::Prompting { queue } = self else { return false };
        let mut changed = false;
        let mut remove_idx = None;
        for (idx, item) in queue.iter_mut().enumerate() {
            if item.request.id == id {
                changed = true;
                if let Some(next_id) = item.extra_ids.first().copied() {
                    item.extra_ids.remove(0);
                    item.request.id = next_id;
                } else {
                    remove_idx = Some(idx);
                }
                break;
            }
            if let Some(pos) = item.extra_ids.iter().position(|&eid| eid == id) {
                item.extra_ids.remove(pos);
                changed = true;
                break;
            }
        }
        if let Some(idx) = remove_idx {
            queue.remove(idx);
            if queue.is_empty() {
                *self = Self::Idle;
            } else if idx == 0
                && let Some(next) = queue.front_mut()
            {
                next.input = InputGuard::arm(now);
            }
        }
        changed
    }

    pub fn drain_all_ids(&mut self) -> Vec<u64> {
        let Self::Prompting { queue } = std::mem::take(self) else { return Vec::new() };
        queue.into_iter().flat_map(|q| q.all_ids()).collect()
    }

    pub fn rearm(&mut self, now: Instant) {
        if let Self::Prompting { queue } = self
            && let Some(head) = queue.front_mut()
        {
            head.input = InputGuard::arm(now);
        }
    }

    pub fn tick(&mut self, now: Instant) -> (bool, Vec<u64>) {
        let Self::Prompting { queue } = self else { return (false, Vec::new()) };
        let mut expired = Vec::new();
        let mut head_changed = false;
        let mut idx = 0;
        while idx < queue.len() {
            if queue[idx].expires_at.is_some_and(|exp| now >= exp) {
                if let Some(item) = queue.remove(idx) {
                    if idx == 0 {
                        head_changed = true;
                    }
                    expired.extend(item.all_ids());
                }
            } else {
                idx += 1;
            }
        }
        if queue.is_empty() {
            *self = Self::Idle;
            return (!expired.is_empty(), expired);
        }
        let mut changed = !expired.is_empty();
        if let Some(head) = queue.front_mut() {
            if head_changed {
                head.input = InputGuard::arm(now);
            } else {
                changed |= head.input.tick(now);
            }
        }
        (changed, expired)
    }
}
