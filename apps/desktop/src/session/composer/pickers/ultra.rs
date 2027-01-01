//! Koda-specific addition to packages/app/src/composer/submit.ts. A receipt
//! authenticates one selection at admission. The service checks it again at
//! delivery; a model ref, cached catalog or message history grants nothing.
use crate::App;
use crate::pickers::PickerHost;
use opencode_kit::{client::{Prompt, Server}, model::ModelRef};

#[cfg(not(target_arch = "wasm32"))]
fn capability(app: &App, agent: &str, model: &ModelRef) -> Option<String> {
    use crate::servers::{runtime, sidecar};
    let crate::Source::Live { server, allow_send: true, .. } = &*app.source else { return None };
    if agent != "build" || !runtime::active(app).is_sidecar() || !sidecar::ultra_preview(server)
        || app.picker_subagent().is_some() || app.picker_reverted() { return None; }
    match &*app.route {
        crate::Route::Draft(_) => (),
        crate::Route::Session { id, .. } => {
            // packages/app/src/session/fork.ts opens a copied history as a new
            // root. It must not inherit the original's authority.
            let s = app.session(id)?;
            if s.parent.is_some() || s.fork_from.is_some() || s.workspace_id.is_some()
                || !s.metadata["automation"].is_null() || !s.metadata["side"].is_null() {
                return None;
            }
        }
        _ => return None,
    }
    let live = crate::connect::picker_reads::active_models(app)?.iter()
        .find(|m| m["providerID"] == model.provider && m["id"] == model.id)?;
    let token = live["experimental"]["kodaUltra"].as_str()?;
    token.strip_prefix("koda.ultra.v1:").filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_owned)
}

#[cfg(target_arch = "wasm32")]
fn capability(_: &App, _: &str, _: &ModelRef) -> Option<String> { None }

pub(crate) fn queue_server(server: &Server) -> Server {
    #[cfg(not(target_arch = "wasm32"))]
    if crate::servers::sidecar::ultra_preview(server) {
        return server.clone().with_rewrite_metadata(|srv, session, old, new, body| {
            if !crate::servers::sidecar::ultra_preview(srv) || !body["metadata"]["kodaQueuedEffort"].is_string() { return; }
            let Some(delivery) = body["delivery"].as_str() else { return };
            if let Some(proof) = receipt(|now| serde_json::to_vec(&("move", session, old, new, delivery, now))) {
                body["metadata"]["kodaMove"] = serde_json::json!([old, proof]);
            }
        });
    }
    server.clone()
}

#[cfg(not(target_arch = "wasm32"))]
fn receipt(bytes: impl FnOnce(u64) -> serde_json::Result<Vec<u8>>) -> Option<String> {
    use ring::hmac;
    let key = std::fs::read(crate::dirs::data()?.join("service/ultra-v1/key")).ok()?;
    if key.len() != 32 { return None; }
    let now = rune::time::SystemTime::now().duration_since(rune::time::UNIX_EPOCH).ok()?.as_secs();
    let mac = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &key), &bytes(now).ok()?);
    let hex = mac.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>();
    Some(format!("{now}:{hex}"))
}

impl App {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sign_choice(&self, session: &str, prompt: &Prompt) -> Option<String> {
        let model = prompt.model.as_ref()?;
        let picked = self.selection();
        if prompt.command.is_some() || picked.model != *model || matches!(&*self.route, crate::Route::Session { id, .. } if id != session) { return None; }
        let token = capability(self, &picked.agent, model)?;
        let id = prompt.id.as_deref()?;
        let directory = self.composer_directory().replace('\\', "/");
        let variant = if model.variant == "default" { "" } else { model.variant.as_str() };
        receipt(|now| serde_json::to_vec(&(token, session, id, directory.trim_end_matches('/'),
            &model.provider, &model.id, variant, now)))
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn sign_choice(&self, _: &str, _: &Prompt) -> Option<String> { None }
}
