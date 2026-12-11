pub(crate) mod duration;
pub(crate) mod selection;
pub(crate) mod settings;
pub(crate) mod statistics;
mod timesheet_cache;
pub(crate) mod timesheets;

use std::path::PathBuf;

pub(crate) fn config_path() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("KIMAIER_CONFIG") {
        return Ok(path.into());
    }
    dirs::data_dir()
        .map(|dir| dir.join("kimaier/kimaier.dat"))
        .ok_or_else(|| "Could not locate the application data directory.".into())
}

pub(crate) fn cache_dir() -> Result<PathBuf, String> {
    if std::env::var_os("KIMAIER_CONFIG").is_some() {
        return Ok(config_path()?
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .into());
    }
    dirs::data_local_dir()
        .map(|dir| dir.join("kimaier"))
        .ok_or_else(|| "Could not locate the local data directory.".into())
}
