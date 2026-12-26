//! Settings job execution and reply application.

use super::*;

pub fn execute_request(srv: &Server, request: SettingsRequest) -> SettingsReply {
    match request {
        SettingsRequest::LoadExtensions { server, active_dir } => {
            let plugins = load_plugins(srv, None);
            // 503 until the server's plugins load; a list that still fails keeps the last one.
            let skills = srv
                .list_skills(None)
                .ok()
                .map(|ep| ep.into_option().unwrap_or_default());
            let sources = load_console_sources(srv, active_dir.as_deref());
            SettingsReply::ExtensionsLoaded {
                server,
                plugins,
                skills,
                sources,
            }
        }
        SettingsRequest::ReloadPlugins { server } => {
            let plugins = load_plugins(srv, None);
            SettingsReply::PluginsReloaded { server, plugins }
        }
        SettingsRequest::ReloadSkills { server } => {
            let skills = srv
                .list_skills(None)
                .ok()
                .map(|ep| ep.into_option().unwrap_or_default());
            SettingsReply::SkillsReloaded { server, skills }
        }
        SettingsRequest::ReloadConsoleSources { server, active_dir } => {
            let sources = load_console_sources(srv, active_dir.as_deref());
            SettingsReply::ConsoleSourcesReloaded { server, sources }
        }
        SettingsRequest::CheckPluginUpdates { server, attempt } => {
            let result = match srv.check_plugin_updates(None) {
                Ok(PluginEndpoint::Supported(list)) => PluginCheckResult::Supported(list),
                Ok(PluginEndpoint::Unsupported) => PluginCheckResult::Unsupported,
                Err(e) => PluginCheckResult::Failed(format_wire_error(&e)),
            };
            SettingsReply::PluginCheckSettled {
                server,
                attempt,
                result,
            }
        }
        SettingsRequest::UpdatePlugin { server, id, target } => {
            let result = match srv.update_plugins(&[target]) {
                Ok(PluginEndpoint::Supported(())) => PluginUpdateResult::Succeeded,
                Ok(PluginEndpoint::Unsupported) => PluginUpdateResult::Unsupported,
                Err(e) => PluginUpdateResult::Failed(format_wire_error(&e)),
            };
            SettingsReply::PluginUpdateSettled { server, id, result }
        }
        SettingsRequest::LoadProjectExtensions { dir } => {
            let plugins = match (load_plugins(srv, None), load_plugins(srv, Some(&dir))) {
                (Ok(global), Ok(project)) => Ok((plugin_labels(&global), plugin_labels(&project))),
                _ => Err(()),
            };
            let global_skills = srv
                .list_skills(None)
                .ok()
                .map(|ep| ep.into_option().unwrap_or_default());
            let project_skills = srv
                .list_skills(Some(&dir))
                .ok()
                .map(|ep| ep.into_option().unwrap_or_default());
            let skills = global_skills.zip(project_skills);
            let global_cfg = srv.config_entries(None);
            let project_cfg = srv.config_entries(Some(&dir));
            let lsps = match &project_cfg {
                Ok(PluginEndpoint::Supported(entries)) => Ok(configured_lsps_entries(entries)),
                Ok(PluginEndpoint::Unsupported) => Ok((false, Vec::new())),
                Err(_) => Err(()),
            };
            let sources = match (global_cfg, project_cfg) {
                (Ok(PluginEndpoint::Unsupported), _) => Ok(Vec::new()),
                (Ok(PluginEndpoint::Supported(entries)), Ok(PluginEndpoint::Supported(active))) => {
                    Ok(console_mcps(&entries, Some(&active)))
                }
                (Ok(PluginEndpoint::Supported(entries)), Ok(PluginEndpoint::Unsupported)) => {
                    Ok(console_mcps(&entries, None))
                }
                _ => Err(()),
            };
            SettingsReply::ProjectExtensionsLoaded {
                dir,
                plugins,
                skills,
                sources,
                lsps,
            }
        }
        SettingsRequest::CheckProjectLocation { dir } => {
            let path = format!("/api/location{}", location_query(Some(&dir)));
            let missing = match srv.get(&path) {
                Ok(_) => Some(false),
                Err(WireError {
                    kind: WireKind::Status { tag: Some(tag), .. },
                    ..
                }) if tag == "LocationNotFoundError" => Some(true),
                // Generic errors / timeouts / offline do not prove the folder is missing (`location-machine.ts:86`).
                Err(_) => None,
            };
            SettingsReply::ProjectLocationChecked { dir, missing }
        }
        SettingsRequest::PatchProject { id, field, body } => {
            let path = format!("/api/project/{}", percent_encode(&id));
            let updated = srv
                .write("PATCH", &path, Some(body))
                .ok()
                .and_then(|v| parse_project(v.get("data").unwrap_or(&v)));
            SettingsReply::ProjectPatched { field, updated }
        }
        SettingsRequest::RenameProject { id, name } => {
            let path = format!("/api/project/{}", percent_encode(&id));
            let result = srv
                .write("PATCH", &path, Some(json!({ "name": name })))
                .map(|v| parse_project(v.get("data").unwrap_or(&v)));
            SettingsReply::ProjectRenamed { result }
        }
        SettingsRequest::DisconnectProvider { id, name } => {
            let result = srv.integration(&id, None).and_then(|i| {
                let creds: Vec<String> = i
                    .connections
                    .iter()
                    .filter(|c| c.credential)
                    .map(|c| c.id.clone())
                    .collect();
                if creds.is_empty() {
                    return Err(t!(
                        "provider.disconnect.toast.noCredentials.description",
                        provider = name
                    ));
                }
                creds.iter().try_for_each(|c| srv.credential_remove(c))
            });
            SettingsReply::ProviderDisconnected { name, result }
        }
        SettingsRequest::ActivateAccount {
            credential,
            provider,
            label,
        } => {
            let result = srv.credential_activate(&credential);
            SettingsReply::AccountWriteSettled {
                title: t!(
                    "settings.providers.account.switched.title",
                    provider = provider
                ),
                description: t!(
                    "settings.providers.account.switched.description",
                    account = label
                ),
                result,
            }
        }
        SettingsRequest::RemoveAccount {
            credential,
            provider,
            label,
        } => {
            let result = srv.credential_remove(&credential);
            SettingsReply::AccountWriteSettled {
                title: t!("settings.providers.account.removed.title", account = label),
                description: t!(
                    "settings.providers.account.removed.description",
                    provider = provider
                ),
                result,
            }
        }
        SettingsRequest::RenameAccount { credential, label } => {
            let result = srv.credential_rename(&credential, &label);
            SettingsReply::AccountWriteSettled {
                title: String::new(),
                description: String::new(),
                result,
            }
        }
        SettingsRequest::SaveCustomProvider {
            provider_id,
            name,
            base_url,
            api_key,
            models,
        } => {
            let result = provider_persistence::save_custom_provider(
                srv,
                &provider_id,
                &name,
                &base_url,
                &api_key,
                &models,
            );
            SettingsReply::CustomProviderSaved {
                provider_id,
                models: models.into_iter().map(|(id, _)| id).collect(),
                result,
            }
        }
        SettingsRequest::FetchCustomProviderModels {
            provider_id,
            base_url,
            api_key,
        } => {
            SettingsReply::CustomProviderModels {
                models: fetch_custom_provider_models(
                    srv,
                    provider_id.as_deref(),
                    &base_url,
                    &api_key,
                ),
            }
        }
        SettingsRequest::LoadServerShells { key } => {
            let shells = srv.get("/api/config/shell").ok();
            let config = srv.get("/api/config").ok();
            let list = shells.as_ref().and_then(Value::as_array).map(|arr| {
                arr.iter()
                    .filter_map(|v| {
                        Some((
                            v["path"].as_str()?.to_owned(),
                            v["name"].as_str()?.to_owned(),
                            v["acceptable"].as_bool().unwrap_or(true),
                        ))
                    })
                    .collect()
            });
            let current = config
                .as_ref()
                .and_then(Value::as_array)
                .map(|entries| global_shell(entries));
            SettingsReply::ServerShellsLoaded { key, list, current }
        }
        SettingsRequest::SetServerShell {
            key,
            value,
            previous,
        } => {
            let body = json!({ "shell": if value.is_empty() { Value::Null } else { Value::String(value) } });
            let failed = srv
                .write("PATCH", "/api/experimental/config", Some(body))
                .err();
            SettingsReply::ServerShellSaved {
                key,
                previous,
                failed,
            }
        }
        SettingsRequest::LoadTitleModel { key } => {
            let config = srv.get("/api/config").ok();
            let current = config
                .as_ref()
                .and_then(Value::as_array)
                .map(|entries| extract_global_title_model(entries));
            SettingsReply::TitleModelLoaded { key, current }
        }
        SettingsRequest::SetTitleModel {
            key,
            value,
            previous,
        } => {
            let model = if value.is_empty() {
                Value::Null
            } else {
                Value::String(value)
            };
            let body = json!({ "agents": { "title": { "model": model } } });
            let failed = srv
                .write("PATCH", "/api/experimental/config", Some(body))
                .err();
            SettingsReply::TitleModelSaved {
                key,
                previous,
                failed,
            }
        }
        SettingsRequest::LoadImageGeneration { key } => SettingsReply::ImageGenerationLoaded {
            key,
            config: provider_persistence::load_image_generation(srv),
        },
        SettingsRequest::SetImageGeneration { key, config } => SettingsReply::ImageGenerationSaved {
            key,
            result: provider_persistence::save_image_generation(srv, &config),
        },
        SettingsRequest::InspectWorktree {
            attempt,
            directory,
            project_worktree,
            active,
            linked,
        } => {
            let inspection = worktrees::inspect_on_server(
                srv,
                &directory,
                &project_worktree,
                active.as_deref(),
                linked,
            );
            SettingsReply::WorktreeInspected {
                attempt,
                inspection,
            }
        }
        SettingsRequest::DeleteWorktree {
            attempt,
            target,
            force,
            active,
            linked,
        } => {
            // A bulk delete checks each worktree first; a single one was checked in its
            // confirmation and deletes with force.
            let blocked = if force {
                None
            } else {
                match worktrees::inspect_on_server(
                    srv,
                    &target.directory,
                    &target.project_worktree,
                    active.as_deref(),
                    linked,
                ) {
                    Some(i) if i.active || i.linked || i.dirty || i.unchecked => {
                        Some(Skip::Blocked(i))
                    }
                    Some(_) => None,
                    None => Some(Skip::Failed(None)),
                }
            };
            let result = match blocked {
                Some(reason) => Err(reason),
                None => srv
                    .remove_worktree_force(&target.project, &target.directory, force)
                    .map_err(|e| Skip::Failed(Some(format_wire_error(&e)))),
            };
            SettingsReply::WorktreeDeleted {
                attempt,
                target,
                result,
            }
        }
    }
}

/// Applies a completed [`SettingsReply`] back onto `host` on the UI thread.
pub fn apply_reply(host: &mut dyn SettingsHost, reply: SettingsReply, tx: &mut Tx) {
    match reply {
        SettingsReply::ExtensionsLoaded {
            server,
            plugins,
            skills,
            sources,
        } => {
            tx.instant();
            if host.settings_pages().extensions.server != server {
                return;
            }
            let flags = plugins
                .as_ref()
                .ok()
                .map(|list| plugin_update::package_flags(list));
            {
                let ext = &mut host.settings_pages_mut().extensions;
                ext.plugins = Some(plugins);
                if skills.is_some() {
                    ext.skills = skills;
                }
                ext.sources.apply(sources);
            }
            if let Some(outdated) = flags {
                extensions::dispatch_update(
                    host,
                    plugin_update::Event::ListLoaded { outdated },
                    tx,
                );
            }
        }
        SettingsReply::PluginsReloaded { server, plugins } => {
            tx.instant();
            if host.settings_pages().extensions.server != server {
                return;
            }
            let flags = plugins
                .as_ref()
                .ok()
                .map(|list| plugin_update::package_flags(list));
            host.settings_pages_mut().extensions.plugins = Some(plugins);
            if let Some(outdated) = flags {
                extensions::dispatch_update(
                    host,
                    plugin_update::Event::ListLoaded { outdated },
                    tx,
                );
            }
        }
        SettingsReply::SkillsReloaded { server, skills } => {
            tx.instant();
            if host.settings_pages().extensions.server != server {
                return;
            }
            if skills.is_some() {
                host.settings_pages_mut().extensions.skills = skills;
            }
        }
        SettingsReply::ConsoleSourcesReloaded { server, sources } => {
            tx.instant();
            if host.settings_pages().extensions.server != server {
                return;
            }
            host.settings_pages_mut().extensions.sources.apply(sources);
        }
        SettingsReply::PluginCheckSettled {
            server,
            attempt,
            result,
        } => {
            tx.instant();
            if host.settings_pages().extensions.server != server {
                return;
            }
            let event = match result {
                PluginCheckResult::Supported(list) => plugin_update::Event::CheckSucceeded {
                    attempt,
                    outdated: plugin_update::package_flags(&list),
                },
                PluginCheckResult::Unsupported => {
                    plugin_update::Event::CheckUnsupported { attempt }
                }
                PluginCheckResult::Failed(message) => {
                    plugin_update::Event::CheckFailed { attempt, message }
                }
            };
            extensions::dispatch_update(host, event, tx);
        }
        SettingsReply::PluginUpdateSettled { server, id, result } => {
            tx.instant();
            if host.settings_pages().extensions.server != server {
                return;
            }
            let event = match result {
                PluginUpdateResult::Succeeded => plugin_update::Event::UpdateSucceeded { id },
                PluginUpdateResult::Unsupported => plugin_update::Event::UpdateUnsupported { id },
                PluginUpdateResult::Failed(message) => {
                    plugin_update::Event::UpdateFailed { id, message }
                }
            };
            extensions::dispatch_update(host, event, tx);
        }
        SettingsReply::ProjectExtensionsLoaded {
            dir,
            plugins,
            skills,
            sources,
            lsps,
        } => {
            tx.instant();
            let st = &mut host.settings_pages_mut().project.extensions;
            if st.dir != dir {
                return;
            }
            st.apply_loaded(plugins, skills, sources, lsps);
        }
        SettingsReply::ProjectLocationChecked { dir, missing } => {
            if host.settings_pages().project.dir != dir {
                return;
            }
            if let Some(missing) = missing {
                tx.instant();
                host.settings_pages_mut().project.missing = missing;
            }
        }
        SettingsReply::ProjectPatched { field, updated } => {
            tx.instant();
            match updated {
                Some(project) => host.apply_project(project),
                None => {
                    host.settings_pages_mut().project.failed.push(field);
                    host.toast_say(
                        t!("common.requestFailed").into(),
                        t!("rune.settings.project.saveFailed").into(),
                    );
                }
            }
        }
        SettingsReply::ProjectRenamed { result } => {
            tx.instant();
            match result {
                Ok(Some(updated)) => host.apply_project(updated),
                Ok(None) => {}
                Err(e) => host.toast_failed_wire(t!("rune.settings.project.saveFailed").into(), &e),
            }
        }
        SettingsReply::ProviderDisconnected { name, result } => {
            match result {
                Ok(()) => host.toast_succeed(
                    t!(
                        "provider.disconnect.toast.disconnected.title",
                        provider = name
                    ),
                    t!(
                        "provider.disconnect.toast.disconnected.description",
                        provider = name
                    ),
                ),
                Err(e) => host.toast_fail(t!("common.requestFailed").into(), e),
            }
            host.sync_catalogs(None);
        }
        SettingsReply::AccountWriteSettled {
            title,
            description,
            result,
        } => {
            match result {
                Ok(()) if !title.is_empty() => host.toast_succeed(title, description),
                Ok(()) => {}
                Err(e) => host.toast_fail(t!("common.requestFailed").into(), e),
            }
            host.sync_catalogs(None);
        }
        SettingsReply::CustomProviderSaved {
            provider_id,
            models,
            result,
        } => {
            tx.instant();
            match result {
                Ok(()) => {
                    host.settings_pages_mut().custom_provider =
                        crate::pages::providers::CustomProviderState::default();
                    for model_id in models {
                        host.set_model_visibility(&format!("{provider_id}:{model_id}"), true);
                    }
                    host.toast_succeed(
                        t!(
                            "settings.providers.custom.saved.title",
                            provider = provider_id
                        ),
                        t!("settings.providers.custom.saved.description").to_owned(),
                    );
                    host.sync_catalogs(None);
                }
                Err(message) => {
                    host.settings_pages_mut()
                        .custom_provider
                        .reopen_after_failure();
                    host.toast_fail(t!("common.requestFailed").into(), message);
                }
            }
        }
        SettingsReply::CustomProviderModels { models } => {
            tx.instant();
            match models {
                Ok(models) => host.settings_pages_mut().custom_provider.set_models(
                    models
                        .into_iter()
                        .map(|(id, name)| crate::pages::providers::CustomProviderModel {
                            id,
                            name,
                            selected: false,
                        })
                        .collect(),
                ),
                Err(message) => host
                    .settings_pages_mut()
                    .custom_provider
                    .fetch_failed(message),
            }
        }
        SettingsReply::ServerShellsLoaded { key, list, current } => {
            tx.instant();
            let st = host
                .settings_pages_mut()
                .servers
                .shells
                .entry(key)
                .or_default();
            if let Some(list) = list {
                st.list = list;
            }
            if let Some(current) = current {
                st.current = current;
            }
        }
        SettingsReply::ServerShellSaved {
            key,
            previous,
            failed,
        } => {
            if let Some(e) = failed {
                tx.instant();
                host.settings_pages_mut()
                    .servers
                    .shells
                    .entry(key)
                    .or_default()
                    .current = previous;
                host.toast_failed_wire(t!("common.requestFailed").into(), &e);
            } else {
                host.on_server_shell_changed(&key);
            }
        }
        SettingsReply::TitleModelLoaded { key, current } => {
            if let Some(current) = current {
                tx.instant();
                host.settings_pages_mut()
                    .title_model
                    .values
                    .insert(key, current);
            }
        }
        SettingsReply::TitleModelSaved {
            key,
            previous,
            failed,
        } => {
            if let Some(e) = failed {
                tx.instant();
                host.settings_pages_mut()
                    .title_model
                    .values
                    .insert(key, previous);
                host.toast_failed_wire(t!("common.requestFailed").into(), &e);
            }
        }
        SettingsReply::ImageGenerationLoaded { key, config } => {
            if host.settings_pages().server.key == key {
                host.settings_pages_mut().image_generation.loaded(key, config);
            }
        }
        SettingsReply::ImageGenerationSaved { key, result } => {
            if host.settings_pages().server.key == key {
                let failed = result.as_ref().err().cloned();
                host.settings_pages_mut().image_generation.saved(key, result);
                match failed {
                    Some(message) => host.toast_fail(t!("common.requestFailed").into(), message),
                    None => host.toast_succeed(
                        t!("settings.models.image.saved.title").to_owned(),
                        t!("settings.models.image.saved.description").to_owned(),
                    ),
                }
            }
        }
        SettingsReply::WorktreeInspected {
            attempt,
            inspection,
        } => {
            tx.instant();
            worktrees::dispatch(
                host,
                match inspection {
                    Some(inspection) => worktrees::Event::InspectSucceeded {
                        attempt,
                        inspection,
                    },
                    None => worktrees::Event::InspectFailed { attempt },
                },
            );
        }
        SettingsReply::WorktreeDeleted {
            attempt,
            target,
            result,
        } => {
            tx.instant();
            let key = target.key.clone();
            worktrees::dispatch(
                host,
                match result {
                    Ok(()) => worktrees::Event::DeleteSucceeded { attempt, target },
                    Err(reason) => worktrees::Event::DeleteSkipped { attempt, reason },
                },
            );
            // The deleted row closes up on its own curve (`.settings-workspaces-row-motion`).
            if host.settings_pages().worktrees.delete.row(&key).1 {
                tx.animated();
                tx.motion_curve(worktrees::COLLAPSE);
            }
        }
    }
}

