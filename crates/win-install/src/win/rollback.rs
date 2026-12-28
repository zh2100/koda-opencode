//! Snapshot only the values and links that setup's `register` may change.
use std::{fs, io, path::PathBuf};
use windows_registry::{CURRENT_USER, Value};

use super::{folders, link_name, registry};
use crate::Product;

pub fn desktop_shortcut_exists(p: &Product) -> bool {
    folders::desktop().is_some_and(|d| d.join(link_name(p)).is_file())
}

struct KeyBackup {
    path: String,
    values: Option<Vec<(&'static str, Option<Value>)>>,
}

fn optional<T>(result: windows::core::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.code() == windows::core::HRESULT::from_win32(2) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

impl KeyBackup {
    fn capture(path: String, names: &[&'static str]) -> Result<Self, String> {
        let values = if let Some(key) = optional(CURRENT_USER.open(&path))? {
            let mut values = Vec::new();
            for &name in names {
                values.push((name, optional(key.get_value(name))?));
            }
            Some(values)
        } else {
            None
        };
        Ok(Self { path, values })
    }

    fn restore(self) -> Result<(), String> {
        let Some(values) = self.values else {
            if let Some(key) = optional(CURRENT_USER.open(&self.path))? {
                // Children are restored first. Never recursively remove unrelated subkeys.
                if key.keys().map_err(|e| e.to_string())?.next().is_none() {
                    CURRENT_USER.remove_tree(self.path).map_err(|e| e.to_string())?;
                }
            }
            return Ok(());
        };
        let key = CURRENT_USER.create(self.path).map_err(|e| e.to_string())?;
        for (name, old) in values {
            if let Some(value) = old {
                key.set_value(name, &value).map_err(|e| e.to_string())?;
            } else {
                optional(key.remove_value(name))?;
            }
        }
        Ok(())
    }
}

pub struct RegistrationBackup {
    keys: Vec<KeyBackup>,
    links: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl RegistrationBackup {
    pub fn capture(p: &Product, desktop: bool) -> Result<Self, String> {
        let mut links = Vec::new();
        let mut dirs = vec![folders::programs().ok_or("找不到开始菜单目录")?];
        if desktop {
            dirs.push(folders::desktop().ok_or("找不到桌面目录")?);
        }
        for dir in dirs {
            let file = dir.join(link_name(p));
            let old = match fs::read(&file) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.to_string()),
            };
            links.push((file, old));
        }
        let scheme = format!(r"Software\Classes\{}", p.scheme());
        let keys = vec![
            KeyBackup::capture(
                registry::entry_key(p),
                &[
                    "DisplayName",
                    "DisplayVersion",
                    "DisplayIcon",
                    "Publisher",
                    "InstallLocation",
                    "UninstallString",
                    "QuietUninstallString",
                    "URLInfoAbout",
                    "NoModify",
                    "NoRepair",
                    "EstimatedSize",
                ],
            )?,
            KeyBackup::capture(scheme.clone(), &["", "URL Protocol"])?,
            KeyBackup::capture(format!(r"{scheme}\DefaultIcon"), &[""])?,
            KeyBackup::capture(format!(r"{scheme}\shell"), &[])?,
            KeyBackup::capture(format!(r"{scheme}\shell\open"), &[])?,
            KeyBackup::capture(format!(r"{scheme}\shell\open\command"), &[""])?,
            KeyBackup::capture(registry::identity_key(p), &["DisplayName", "IconUri"])?,
        ];
        Ok(Self { keys, links })
    }

    pub fn restore(self) -> Result<(), String> {
        let mut errors = Vec::new();
        for key in self.keys.into_iter().rev() {
            if let Err(e) = key.restore() {
                errors.push(e);
            }
        }
        for (path, old) in self.links {
            let result = match old {
                Some(data) => fs::write(path, data),
                None if path.exists() => fs::remove_file(path),
                None => continue,
            };
            if let Err(e) = result {
                errors.push(e.to_string());
            }
        }
        folders::associations_changed();
        if errors.is_empty() { Ok(()) } else { Err(errors.join("；")) }
    }
}
