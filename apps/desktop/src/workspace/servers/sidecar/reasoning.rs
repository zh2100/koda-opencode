//! Koda's local service discovers and watches `<config>/plugins` even when reusing
//! a running service (packages/core/src/config/plugin/source.ts). Keep model rules
//! out of user configuration, including credentials and commented JSONC files.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};

const SOURCE: &str = include_str!("reasoning.js");

pub(super) fn sync() -> io::Result<()> {
    let Some(data) = crate::dirs::data() else { return Ok(()) };
    let dir = data.join("service/config/plugins");
    let path = dir.join("koda-reasoning.js");
    fs::create_dir_all(&dir)?;
    match fs::read(&path) {
        Ok(old) if old == SOURCE.as_bytes() => return Ok(()),
        Ok(old) if !old.starts_with(b"// Managed by Koda Desktop.") => {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "unmanaged koda-reasoning.js"));
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }

    // Only .js and .ts files are discovered. Publish the completed module in one rename.
    let temp = dir.join(format!("koda-reasoning.{}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
    let written = file.write_all(SOURCE.as_bytes());
    drop(file);
    if let Err(error) = written.and_then(|()| fs::rename(&temp, path)) {
        let _ = fs::remove_file(temp);
        return Err(error);
    }
    Ok(())
}
