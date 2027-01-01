//! What a host tells the pickers, and what they do with it: the selection, the lists, picking,
//! and the keys.

mod keyboard;
mod models;
use keyboard::picker_keys;
use models::model_items;
pub(super) use models::{newest_first, provider_rank};

use super::hover::ModelHover;
use super::{
    ADD_PROJECT_KEY, Choice, Effort, Item, Kind, ModelAction, Pickers, Selection, hover, menu,
    speed,
};
use crate::composer::ComposerHost;
use crate::palette::Pal;
use crate::popover::{self as pop, cycle};
use opencode_kit::model::{ModelRef, capitalize};
use rune::{El, KeyEvent, TextEdit, Tx};
/// Host hooks for the agent, model and effort pickers. The provided methods are the pickers'
/// behaviour; a host overrides only the hooks above them.
pub trait PickerHost: ComposerHost {
    /// The host's localized budget label and whether the model has reached its cap.
    fn model_budget(&self, _key: &str) -> Option<(String, bool)> {
        None
    }
    /// Remaining budget in US dollars for `key` (`provider:id`), for the composer model trigger badge (`opencode#66845`).
    fn model_budget_left(&self, _key: &str) -> Option<f64> {
        None
    }
    /// OpenCode workspace header data (active sign-in accounts, Go badge, Go usage meter) for the
    /// model picker (`opencode#66848`, `opencode#66849`).
    fn picker_workspace_header(&self) -> Option<super::WorkspaceHeaderInfo> {
        None
    }
    /// Switches the active OpenCode account from the model picker's account menu (`opencode#66848`).
    fn picker_activate_account(&mut self, _account_id: &str, _label: &str, _tx: &mut Tx) {}
    /// Opens Connect for OpenCode from the model picker (`accounts == false`: Add account;
    /// `accounts == true`: Manage accounts, `opencode#66848`).
    fn picker_connect_opencode(&mut self, _accounts: bool, _tx: &mut Tx) {}
    /// Opens the Usage dialog from the Go usage meter popover (`opencode#66849`).
    fn picker_view_usage(&mut self, _tx: &mut Tx) {}
    /// Current wall-clock timestamp in Unix milliseconds (for formatting Go usage reset countdowns).
    fn picker_now_ms(&self) -> i64 {
        super::wall_ms()
    }
    fn pickers(&self) -> &Pickers;
    fn pickers_mut(&mut self) -> &mut Pickers;
    /// Where picks are kept: the open session's id, a new session's draft's own id, or "draft".
    fn picker_scope(&self) -> String;
    /// A new session, which starts with what the toolbar shows.
    fn picker_draft(&self) -> bool {
        false
    }
    /// What the server last said the open session runs with (either part may be empty).
    fn picker_running(&self) -> Option<Selection>;
    /// Whether the open session has a staged revert (`packages/app/src/composer/submit.ts`
    /// `applySelection`: committing a revert can move the session's model, so it must be re-applied).
    fn picker_reverted(&self) -> bool {
        false
    }
    /// The model when neither the session nor its agent names one.
    fn picker_fallback_model(&self) -> Option<ModelRef> {
        None
    }
    /// On a subagent's page: its session id and what it runs with. A reply to it always names
    /// its agent and model, so it carries on as itself.
    fn picker_subagent(&self) -> Option<(String, Selection)> {
        None
    }
    /// The picks kept for `scope` changed: a host that keeps them across a relaunch writes
    /// them (`selection-machine.ts` `persist.write`).
    fn picker_changed(&mut self, _scope: &str) {}
    /// Only a host with a live, verified local service offers this menu entry.
    fn picker_ultra(&self, _agent: &str, _model: &ModelRef) -> bool { false }

    fn effort_notice(&self) -> Option<&'static str> {
        let pick = self.selection();
        if self.picker_ultra(&pick.agent, &pick.model) {
            return Some(opencode_i18n::t!("rune.effort.ultra"));
        }
        // Ultra is archived. Keep `ultra_compat` for silent migration of old
        // selections, but do not advertise an unavailable Ultra entry in the
        // ordinary effort menu.
        None
    }
    /// Whether the toolbar shows the agent's picker.
    fn picker_show_agent(&self) -> bool {
        true
    }
    /// A key the model search field doesn't use, for the host's own shortcuts.
    fn picker_search_key(&mut self, _ev: &KeyEvent, _tx: &mut Tx) -> bool {
        false
    }
    /// Lets a live host refresh a partial list or notify plugins without delaying the dialog or its input.
    fn picker_model_opening(&mut self, _tx: &mut Tx) {}
    /// Lets a live host sync or retry the active workspace's agent catalog before listing agents.
    fn picker_agent_opening(&mut self, _tx: &mut Tx) {}
    /// The buttons beside the model search, in order: Manage models opens here; a host that can
    /// connect a provider puts Connect first.
    fn picker_model_actions(&self) -> Vec<ModelAction> {
        vec![ModelAction::Manage]
    }
    /// Connect was pressed; the list has closed.
    fn picker_model_action(&mut self, _action: ModelAction, _tx: &mut Tx) {}
    /// Opens the unpaid free-model dialog (`DialogSelectModelUnpaid`, `#64927`) when no paid
    /// provider is connected; returns `true` when the host handled the open.
    fn picker_open_unpaid(&mut self, _tx: &mut Tx) -> bool {
        false
    }
    /// A provider's mark beside its name in the narrow window's model drawer.
    fn picker_provider_mark(&self, _p: &Pal, _provider: &str) -> Option<El> {
        None
    }
    /// The project picker's rows (a host without one lists none).
    fn picker_projects(&self) -> Vec<Item> {
        Vec::new()
    }
    fn picker_project_current(&self) -> String {
        String::new()
    }
    fn picker_choose_project(&mut self, _key: &str, _tx: &mut Tx) {}
    fn picker_project_lead(&self, _p: &Pal, _key: &str, _label: &str) -> Option<El> {
        None
    }
    /// What the session runs with now: the agent and model the server last said, or for a new
    /// session the first agent with its configured model. A model the server did not name
    /// runs with the effort it inherits (`selection-machine.ts` `selectVariant`).
    fn durable(&self) -> Selection {
        self.with_inherited(self.durable_selection())
    }
    /// The server's selection before matching its variant against the local catalog.
    fn durable_selection(&self) -> Selection {
        let pk = self.pickers();
        let info = self.picker_running();
        let agent = pk
            .effective_agent(
                info.as_ref().map_or("", |i| i.agent.as_str()),
                self.picker_show_agent(),
            )
            .to_owned();
        if let Some(model) = info.map(|i| i.model).filter(|m| !m.id.is_empty()) {
            return Selection {
                model,
                agent,
                effort: Effort::Chosen,
            };
        }
        let model = pk
            .agent_models
            .get(&agent)
            .cloned()
            .or_else(|| self.picker_fallback_model())
            .unwrap_or_default();
        Selection {
            model,
            agent,
            effort: Effort::Inherited,
        }
    }
    /// A legacy effort must be resolved against the current server before submission.
    fn pending_effort_model(&self) -> Option<ModelRef> {
        let pk = self.pickers();
        let pick = match self.picker_subagent() {
            Some((id, info)) => pk.selections.get(&id).cloned().unwrap_or(info),
            None => pk.selections.get(&self.picker_scope()).cloned().unwrap_or_else(|| self.durable_selection()),
        };
        let mut model = pick.model;
        if pick.effort == Effort::Inherited {
            model.variant = pk.preferred_effort(&pick.agent, &model.key(), self.picker_draft()).to_owned();
        }
        pk.needs_effort_catalog(&model).then_some(model)
    }
    fn selection(&self) -> Selection {
        match self.pickers().selections.get(&self.picker_scope()) {
            Some(pick) => self.with_inherited(pick.clone()),
            None => self.durable(),
        }
    }
    /// `pick` with the effort its model inherits now, when it chose none: the saved effort
    /// and the configured one may have changed since it was kept (`composer/selection.ts`
    /// `variant.current`).
    fn with_inherited(&self, pick: Selection) -> Selection {
        let pk = self.pickers();
        let draft = self.picker_draft();
        let key = pick.model.key();
        let standard = pk.standard_key(&key);
        let inherited = pick.effort == Effort::Inherited;
        let chosen = pk.ultra_choices.get(&self.picker_scope()) == Some(&standard);
        let requested = if inherited { pk.preferred_effort(&pick.agent, &key, draft) } else { &pick.model.variant };
        let managed = requested == "koda-ultra" && (chosen || (draft && inherited && pk.prefs.saved_ultra(&standard)));
        let mut result = pk.resolve_selection(pick, draft);
        if managed {
            result.model.variant = if self.picker_ultra(&result.agent, &result.model) {
                "koda-ultra".into()
            } else {
                pk.models.iter().find(|m| m.key == key).map(|m| pk.available_effort(m, "xhigh")).unwrap_or_default()
            };
        }
        result
    }
    /// What the next prompt switches the session to (`packages/app/src/composer/submit.ts`
    /// `applySelection`): compares the composer's displayed selection against what the server
    /// actually stores on the session (`picker_running`), never against client-side fallback
    /// defaults (`durable`). When the server session has no model pinned (`session.model = null`),
    /// differs from the composer, has a staged revert, or lags a recent switch from this client,
    /// the composer's selection goes out so the server pins and runs the exact model shown.
    fn picked_choice(&self) -> (Option<String>, Option<ModelRef>) {
        if let Some((id, info)) = self.picker_subagent() {
            let picked = self.pickers().selections.get(&id);
            let agent = picked.map(|p| p.agent.clone()).unwrap_or(info.agent);
            let mut model = picked.map(|p| p.model.clone()).unwrap_or(info.model);
            self.pickers().resolve_effort(&mut model);
            return (
                Some(agent).filter(|a| !a.is_empty()),
                Some(model).filter(|m| !m.id.is_empty()),
            );
        }
        let scope = self.picker_scope();
        let draft = self.picker_draft();
        let pk = self.pickers();
        let has_override = pk.selections.get(&scope).is_some();
        let picked = self.selection();
        if draft {
            // Omit the client fallback before `/api/agent` lands so the server applies its
            // configured `default_agent` instead of pinning `build`
            // (`packages/app/src/providers/models/agent.ts:5-7`).
            let agent = (!picked.agent.is_empty() && (has_override || !pk.agents.is_empty()))
                .then(|| picked.agent.clone());
            let model = (!picked.model.id.is_empty()).then(|| picked.model.clone());
            return (agent, model);
        }
        let running = self.picker_running();
        let running_agent = running
            .as_ref()
            .map(|i| i.agent.as_str())
            .filter(|a| !a.is_empty());
        let running_model = running
            .as_ref()
            .map(|i| &i.model)
            .filter(|m| !m.id.is_empty());
        let agent = match running_agent {
            Some(cur) => {
                (picked.agent != cur && !picked.agent.is_empty()).then(|| picked.agent.clone())
            }
            None => (!picked.agent.is_empty() && (has_override || !pk.agents.is_empty()))
                .then(|| picked.agent.clone()),
        };
        let model_matches = running_model.is_some_and(|cur| super::same_model(cur, &picked.model));
        let lag = pk
            .last_switched
            .get(&scope)
            .is_some_and(|last| !super::same_model(last, &picked.model));
        let model = (agent.is_some() || self.picker_reverted() || !model_matches || lag || self.picker_ultra(&picked.agent, &picked.model))
            .then(|| picked.model.clone())
            .filter(|m| !m.id.is_empty());
        (agent, model)
    }
    fn picker_items_for(&self, kind: Kind) -> Vec<Item> {
        let selection = self.selection();
        let pk = self.pickers();
        match kind {
            Kind::Model => model_items(pk),
            Kind::Agent => pk
                .agents
                .iter()
                .map(|a| Item::new(a.clone(), super::agent_label(a, super::AgentLabel::Menu)))
                .collect(),
            Kind::Effort => {
                let variants = pk
                    .models
                    .iter()
                    .find(|m| m.id == selection.model.id && m.provider == selection.model.provider);
                std::iter::once(Item::new("default", opencode_i18n::t!("common.default")))
                    .chain(
                        variants.into_iter().flat_map(|m| {
                            m.variants.iter().map(move |v| Item::new(v.clone(), pk.effort_label(&m.key, v)))
                        }),
                    )
                    .chain(self.picker_ultra(&selection.agent, &selection.model).then(|| Item::new("koda-ultra", "Ultra")))
                    .collect()
            }
            // Its speeds by name, as the efforts are (`composer/model.ts` `speed.options`).
            Kind::Speed => pk
                .speeds(&selection.model.key())
                .into_iter()
                .map(|(id, _)| {
                    if id == speed::STANDARD {
                        Item::new(id, capitalize(opencode_i18n::t!("composer.speed.standard")))
                    } else {
                        Item::new(id.clone(), capitalize(&id))
                    }
                })
                .collect(),
            Kind::Project => self.picker_projects(),
        }
    }
    fn picker_items(&self) -> Vec<Item> {
        self.pickers()
            .open()
            .map_or_else(Vec::new, |kind| self.picker_items_for(kind))
    }
    /// The effort the model `key` would run with if picked now: "" for its default, or none
    /// when it has no efforts to choose.
    fn model_effort(&self, key: &str) -> Option<String> {
        let pk = self.pickers();
        let m = pk
            .models
            .iter()
            .find(|m| m.key == key)
            .filter(|m| !m.variants.is_empty())?;
        let s = self.selection();
        // A model's speeds share its effort (`models.tsx` `getVariant`).
        let current = pk.standard_key(&s.model.key()) == key;
        let effort = pk
            .staged
            .get(key)
            .cloned()
            .or_else(|| current.then(|| s.model.variant.clone()))
            // Any other model's is the one it would inherit (`select-dialog.tsx` `variant`).
            .unwrap_or_else(|| pk.inherited_effort(&s.agent, &m.key, self.picker_draft()));
        // A session can say "default" for no choice, as the effort trigger reads it.
        Some(if effort == "default" {
            String::new()
        } else {
            effort
        })
    }
    /// Moves the model `key`'s staged effort `step` along Default and its efforts; false when it
    /// has none.
    fn step_effort(&mut self, key: &str, step: i64) -> bool {
        let Some(now) = self.model_effort(key) else {
            return false;
        };
        let Some(m) = self.pickers().models.iter().find(|m| m.key == key) else {
            return false;
        };
        let options: Vec<String> = std::iter::once(String::new())
            .chain(m.variants.iter().cloned())
            .collect();
        let at = options.iter().position(|v| *v == now);
        let next = options[cycle(options.len(), at, step)].clone();
        self.pickers_mut().stage_effort(key, &next);
        true
    }
    /// Stars or unstars a model (⌘F on the highlighted row, or Favorite in its flyout).
    fn toggle_favorite(&mut self, key: &str, by_pointer: bool) {
        let pk = self.pickers_mut();
        pk.prefs.toggle_favorite(key);
        // The row moves between groups; the highlight goes with it, and typing still searches.
        // From the keys the list follows the row to its new place; a press in the flyout
        // leaves the list where it is, as a row the pointer lit is not scrolled to when the
        // list reorders (official `search-list.tsx` `setActive(key, "pointer")`, opencode#65649).
        if by_pointer {
            pk.point(key.to_owned())
        } else {
            pk.activate(key.to_owned())
        }
        pk.search.focused = pk.open() == Some(Kind::Model);
    }
    /// Whether the selected model has an effort to choose: Desktop shows the picker (with
    /// "Default" for no choice) for any model that has variants.
    fn has_effort(&self) -> bool {
        let m = self.selection().model;
        self.pickers()
            .models
            .iter()
            .find(|x| x.id == m.id && x.provider == m.provider)
            .is_some_and(|x| !x.variants.is_empty())
    }
    /// Whether the selected model has other speeds: its speed command is offered only then, so
    /// nothing about speeds shows for the rest (`composer/commands.tsx`).
    fn has_speeds(&self) -> bool {
        !self
            .pickers()
            .speeds(&self.selection().model.key())
            .is_empty()
    }
    /// Whether the toolbar shows the speed's picker: not at the standard speed, so it adds nothing
    /// to the composer until the speed command chooses one (`editor.tsx`).
    fn speed_shown(&self) -> bool {
        self.has_speeds() && self.picker_current(Kind::Speed) != speed::STANDARD
    }
    fn picker_current(&self, kind: Kind) -> String {
        let s = self.selection();
        match kind {
            // The row that stands for the model at any of its speeds (`select-dialog.tsx` `current`).
            Kind::Model => self.pickers().standard_key(&s.model.key()),
            Kind::Speed => self.pickers().speed_of(&s.model.key()),
            Kind::Agent => s.agent,
            Kind::Effort => {
                if s.model.variant.is_empty() {
                    "default".into()
                } else {
                    s.model.variant
                }
            }
            Kind::Project => self.picker_project_current(),
        }
    }
    fn picker_active(&self) -> Option<String> {
        let items = self.picker_items();
        let pk = self.pickers();
        if pk.open() == Some(Kind::Model) {
            pk.active.resolve(items.iter().map(|i| i.key.as_str()))
        } else {
            pk.menu
                .menu_active()
                .filter(|k| items.iter().any(|i| i.key == *k))
                .map(str::to_owned)
        }
    }
    fn apply_menu_effect(&mut self, effect: menu::Effect, tx: &mut Tx) {
        match effect {
            menu::Effect::None => {}
            menu::Effect::FocusModelSearch => {
                self.pickers_mut().search.focused = true;
                self.composer_edit_mut().focused = false;
            }
            menu::Effect::Focus {
                key,
                ring,
                scroll_option,
            } => {
                self.composer_edit_mut().focused = false;
                if let Some(opt) = scroll_option {
                    tx.scroll_into_view_in("picker-scroll", format!("option-{opt}"));
                }
                tx.focus(key, ring);
            }
            menu::Effect::ReturnTrigger { key, ring } => {
                self.composer_edit_mut().focused = false;
                tx.return_focus(key, ring);
            }
            menu::Effect::FocusComposer => {
                self.composer_edit_mut().focused = true;
            }
            menu::Effect::LeaveFocus => {
                self.composer_edit_mut().focused = false;
            }
        }
    }
    fn open_picker_with(&mut self, kind: Kind, gesture: menu::Gesture, tx: &mut Tx) {
        let opening_model = kind == Kind::Model && self.pickers().open() != Some(Kind::Model);
        let opening_agent = kind == Kind::Agent && self.pickers().open() != Some(Kind::Agent);
        if opening_model
            && !self.pickers().has_paid_provider()
            && self.pickers().models.iter().any(|m| m.free)
            && self.picker_open_unpaid(tx)
        {
            return;
        }
        if opening_agent {
            self.picker_agent_opening(tx);
        }
        let item_keys: Vec<String> = self
            .picker_items_for(kind)
            .into_iter()
            .map(|i| i.key)
            .collect();
        let pk = self.pickers_mut();
        let eff = menu::step(
            &mut pk.menu,
            menu::Event::Open {
                kind,
                gesture,
                items: &item_keys,
            },
        );
        pk.search = TextEdit::new("");
        pk.search.focused = false;
        pk.staged.clear();
        pk.hover = hover::Hover::fresh();
        pk.header_menu.close();
        if pk.open() == Some(Kind::Model) {
            pk.active.clear();
        }
        self.apply_menu_effect(eff, tx);
        if opening_model {
            self.picker_model_opening(tx);
        }
        if self.pickers().open() == Some(Kind::Model)
            && let Some(key) = self.picker_active()
        {
            self.flyout_event(
                hover::machine::Event::Highlight {
                    id: &key,
                    option: None,
                },
                tx,
            );
        }
    }
    fn open_picker(&mut self, kind: Kind) {
        self.open_picker_with(
            kind,
            menu::Gesture::Keyboard(menu::EntryFocus::First),
            &mut Tx::default(),
        );
    }
    fn close_picker_with(&mut self, reason: menu::CloseReason, tx: &mut Tx) {
        let pk = self.pickers_mut();
        let eff = menu::step(&mut pk.menu, menu::Event::Close(reason));
        pk.hover = hover::Hover::fresh();
        pk.header_menu.close();
        pk.search.focused = false;
        pk.search.cancel_composition();
        pk.search.break_history_group();
        self.apply_menu_effect(eff, tx);
    }
    fn close_picker(&mut self, restore: bool) {
        let reason = if restore {
            menu::CloseReason::Escape
        } else {
            menu::CloseReason::Replaced
        };
        self.close_picker_with(reason, &mut Tx::default());
    }
    fn hover_picker_option(&mut self, key: String, tx: &mut Tx) {
        let eff = menu::step(&mut self.pickers_mut().menu, menu::Event::Hover(key));
        self.apply_menu_effect(eff, tx);
    }
    fn apply_selection_for(&mut self, kind: Kind, key: &str) -> bool {
        let mut selected = self.selection();
        let ultra = kind == Kind::Effort && key == "koda-ultra" && self.picker_ultra(&selected.agent, &selected.model);
        let session = self.picker_scope();
        let draft = self.picker_draft();
        // An open session's selection owns the effort it shows, whatever is saved or
        // configured later (`selection.tsx` `set`); a draft's goes on inheriting until one is
        // chosen (`composer/selection.ts` `set`).
        if !draft {
            selected.effort = Effort::Chosen;
        }
        // What an agent that names no model runs with (`composer/selection.ts` `key`).
        let fallback = (kind == Kind::Agent)
            .then(|| self.picker_fallback_model())
            .flatten();
        let pk = self.pickers_mut();
        match kind {
            Kind::Model => {
                // A model runs at the speed last used with it. Another speed of the same model
                // keeps what the selection holds; another model starts with no effort chosen
                // (`composer/selection.ts` `set`).
                let key = &pk.standard_key(key);
                let target = pk.remembered_speed(key);
                let Some(m) = pk.models.iter().find(|m| m.key == target).cloned() else {
                    return false;
                };
                pk.prefs.picked(key);
                let same = pk.standard_key(&selected.model.key()) == *key;
                selected.model.id = m.id.clone();
                selected.model.provider = m.provider.clone();
                let staged = pk.staged.get(key).cloned();
                if !same || staged.is_some() {
                    pk.ultra_choices.remove(&session);
                }
                match staged {
                    Some(staged) => {
                        pk.prefs.set_variant(key, &staged);
                        selected.model.variant = staged;
                        selected.effort = Effort::Chosen;
                    }
                    None if same => {}
                    None => selected.effort = Effort::Inherited,
                }
            }
            Kind::Agent => {
                // Picking the agent already shown changes nothing (`selection-machine.ts`
                // `editSelection`).
                if selected.agent == key {
                    return true;
                }
                pk.ultra_choices.remove(&session);
                // In an open session the agent it leaves keeps the model and effort it showed,
                // for when it is picked again (`selection-machine.ts` `editSelection`). A draft
                // keeps only a model that was picked for the agent, which the pick remembered
                // (`composer/selection.ts`: the agent's `prompt.model`, none when nothing was).
                if !draft {
                    let left = Choice {
                        model: selected.model.clone(),
                        effort: Effort::Chosen,
                    };
                    pk.choices
                        .entry(session.clone())
                        .or_default()
                        .insert(selected.agent.clone(), left);
                }
                match pk.choices.get(&session).and_then(|c| c.get(key)).cloned() {
                    // The model the agent last had here comes back as it was. One a draft
                    // remembered has no effort of its own, also in the session the draft
                    // started (`composer/selection.ts` `remembered`).
                    Some(c) => {
                        selected.model = c.model;
                        selected.effort = if draft { Effort::Inherited } else { c.effort };
                    }
                    // An agent new here runs with its own model, else with the one a session
                    // nobody chose a model for starts with: the config's, a recent one or the
                    // first (`composer/selection.ts` `key`, `selection.tsx` `key`). The model
                    // on screen was the other agent's, so it does not stay. No effort is chosen.
                    None => {
                        if let Some(m) = pk.agent_models.get(key).cloned().or(fallback) {
                            selected.model = m;
                            selected.effort = Effort::Inherited;
                        }
                    }
                }
                selected.agent = key.into();
            }
            Kind::Effort => {
                selected.model.variant = if key == "default" {
                    String::new()
                } else {
                    key.into()
                };
                selected.effort = Effort::Chosen;
                let standard = pk.standard_key(&selected.model.key());
                pk.prefs.save_effort(&standard, &selected.model.variant, ultra);
                if ultra {
                    pk.ultra_choices.insert(session.clone(), standard);
                } else {
                    pk.ultra_choices.remove(&session);
                }
            }
            // The same model at another speed, remembered for when it is picked again
            // (`composer/selection.ts` `speed.set`). A chosen effort goes with it; an inherited
            // one is asked again for the speed it moves to (opencode#66107).
            Kind::Speed => {
                let now = selected.model.key();
                let Some((_, target)) = pk.speeds(&now).into_iter().find(|(id, _)| id == key)
                else {
                    return false;
                };
                let Some(m) = pk.models.iter().find(|m| m.key == target) else {
                    return false;
                };
                selected.model.id = m.id.clone();
                pk.prefs.set_speed(
                    &pk.standard_key(&now),
                    Some(key).filter(|k| *k != speed::STANDARD),
                );
            }
            Kind::Project => return false,
        }
        selected = self.with_inherited(selected);
        // An open session keeps what that came to (`selection.tsx` `set`).
        if !draft {
            selected.effort = Effort::Chosen;
        }
        if draft && kind != Kind::Agent {
            self.pickers_mut().remember_draft_pick(&session, &selected);
        }
        let live = !self.picker_draft();
        let running = self.picker_running();
        let pk = self.pickers_mut();
        let matches_server =
            live && running.as_ref().is_some_and(|cur| {
                !cur.agent.is_empty()
                    && cur.agent == selected.agent
                    && !cur.model.id.is_empty()
                    && super::same_model(&cur.model, &selected.model)
            }) && !pk
                .last_switched
                .get(&session)
                .is_some_and(|last| !super::same_model(last, &selected.model));
        if matches_server {
            pk.selections.remove(&session);
        } else {
            pk.selections.insert(session.clone(), selected);
        }
        self.picker_changed(&session);
        true
    }
    fn choose_picker(&mut self, key: &str) {
        self.choose_picker_tx(key, &mut Tx::default());
    }
    fn choose_picker_tx(&mut self, key: &str, tx: &mut Tx) {
        let Some(kind) = self.pickers().open() else {
            return;
        };
        // Never accept a stale, filtered-out item or a non-option (including empty results).
        if !self.picker_items().iter().any(|i| i.key == key) {
            return;
        }
        if kind == Kind::Project {
            if key != ADD_PROJECT_KEY {
                self.close_picker_with(menu::CloseReason::Picked, tx);
            }
            self.picker_choose_project(key, tx);
            return;
        }
        if !self.apply_selection_for(kind, key) {
            return;
        }
        tx.color_motion(rune::Spring::NONE);
        self.close_picker_with(menu::CloseReason::Picked, tx);
    }
    /// A picker's keys. Opening it (unless it has an entrance to play) and moving in it land in
    /// the keystroke. (Not closing: an instant unmount of the focused search field drops the focus
    /// handed back to the composer.)
    fn picker_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let was = self.pickers().open();
        let used = picker_keys(self, ev, tx);
        if used && self.pickers().open().is_some() {
            let open = self.pickers().open();
            if open == was || open == Some(Kind::Model) {
                tx.instant();
            } else {
                pop::motion::opening(self.knobs(), tx);
            }
        } else if used && was.is_some() {
            // The trigger lets go of its open look at once, as Desktop's button-v2 has no transition.
            tx.color_motion(rune::Spring::NONE);
        }
        used
    }
    /// ⌘. and ⇧⌘D: the next (or previous) agent or variant, picked directly without opening the
    /// menu or moving keyboard focus (`composer/commands.tsx:152-160`).
    fn cycle_picker(&mut self, kind: Kind, backwards: bool, tx: &mut Tx) {
        if kind == Kind::Agent {
            self.picker_agent_opening(tx);
        }
        let items = self.picker_items_for(kind);
        if items.is_empty() {
            return;
        }
        let cur = self.picker_current(kind);
        let at = items.iter().position(|i| i.key == cur);
        let next = items[cycle(items.len(), at, if backwards { -1 } else { 1 })]
            .key
            .clone();
        self.apply_selection_for(kind, &next);
    }
}
