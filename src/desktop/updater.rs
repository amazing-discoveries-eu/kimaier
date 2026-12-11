use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use reqwest::blocking::Client;
use semver::Version;
use serde::Deserialize;
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

const RELEASES: &str = "https://github.com/amazing-discoveries-eu/kimaier/releases";
const MANIFEST: &str = "latest-gpui.json";
const PUBLIC_KEY: &str = "RWS20F+iXSqAkhF4zh0AhHvLh0iaVispwFWsLSPNRxxJC5nMEi62Nbuk";
const MARKER: &str = "kimaier-portable";
const MAX_MANIFEST: u64 = 64 * 1024;
const MAX_PAYLOAD: u64 = 256 * 1024 * 1024;

const STARTUP_CONFIRMATION: &str = "KIMAIER_UPDATE_READY";
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

pub struct PreparedUpdate {
    installation: Installation,
    staging: tempfile::TempDir,
    replacement: PathBuf,
    _lock: fs::File,
}

impl PreparedUpdate {
    pub fn install(self) -> Result<(), String> {
        self.installation.install(self.staging, &self.replacement)
    }
}

/// The replacement acknowledges only after its main window has opened.
pub fn confirm_startup() -> io::Result<bool> {
    let Some(path) = env::var_os(STARTUP_CONFIRMATION) else {
        return Ok(false);
    };
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    Ok(true)
}

#[derive(Deserialize)]
struct Manifest {
    version: Version,
    platforms: HashMap<String, Artifact>,
}

#[derive(Deserialize)]
struct Artifact {
    signature: String,
}

struct Installation {
    executable: PathBuf,
    target: PathBuf,
}

impl Installation {
    fn locate() -> Option<Self> {
        let executable = env::current_exe().ok()?;
        let directory = executable.parent()?;
        #[cfg(target_os = "macos")]
        let target = {
            let contents = directory.parent()?;
            let bundle = contents.parent()?;
            if bundle.extension()?.to_str()? != "app"
                || !contents.join("Resources").join(MARKER).is_file()
            {
                return None;
            }
            bundle.to_owned()
        };
        #[cfg(not(target_os = "macos"))]
        let target = {
            if !directory.join(MARKER).is_file() {
                return None;
            }
            executable.clone()
        };

        Some(Self { executable, target })
    }

    fn install(&self, staging: tempfile::TempDir, replacement: &Path) -> Result<(), String> {
        let confirmation = staging.path().join("startup-confirmed");
        let rollback = self
            .replace(replacement, staging.path())
            .map_err(|error| error.to_string())?;
        let startup = Command::new(&self.executable)
            .args(env::args_os().skip(1))
            .env(STARTUP_CONFIRMATION, &confirmation)
            .spawn()
            .map_err(|error| error.to_string())
            .and_then(|mut child| {
                if let Err(start_error) =
                    wait_for_startup(&mut child, &confirmation, STARTUP_TIMEOUT)
                {
                    return match stop_replacement(&mut child) {
                        Ok(()) => Err(start_error),
                        Err(error) => {
                            Err(format!("{start_error} Could not stop replacement: {error}"))
                        }
                    };
                }
                Ok(())
            });

        if let Err(error) = startup {
            if let Err(restore_error) = self.restore(&rollback, staging.path()) {
                let rescue = self.target.with_file_name(".kimaier-recovery");
                let location = if fs::rename(&rollback, &rescue).is_ok() {
                    rescue
                } else {
                    let _ = staging.keep();
                    rollback
                };
                return Err(format!(
                    "Could not start update ({error}) or restore previous version ({restore_error}). Backup at {}.",
                    location.display()
                ));
            }
            return Err(format!("{error} Restored the previous version."));
        }
        #[cfg(target_os = "windows")]
        let _ = fs::remove_file(rollback);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn replace(&self, replacement: &Path, _staging: &Path) -> io::Result<PathBuf> {
        swap(replacement, &self.target)?;
        Ok(replacement.to_owned())
    }

    #[cfg(target_os = "macos")]
    fn restore(&self, backup: &Path, _staging: &Path) -> io::Result<()> {
        swap(backup, &self.target)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn replace(&self, replacement: &Path, staging: &Path) -> io::Result<PathBuf> {
        let backup = staging.join("previous");
        fs::hard_link(&self.target, &backup)?;
        fs::rename(replacement, &self.target)?;
        Ok(backup)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn restore(&self, backup: &Path, _staging: &Path) -> io::Result<()> {
        fs::rename(backup, &self.target)
    }

    #[cfg(target_os = "windows")]
    fn replace(&self, replacement: &Path, _staging: &Path) -> io::Result<PathBuf> {
        let backup = self.target.with_file_name(".kimaier-previous.exe");
        if backup.exists() {
            fs::remove_file(&backup)?;
        }
        fs::rename(&self.target, &backup)?;
        if let Err(error) = fs::rename(replacement, &self.target) {
            fs::rename(&backup, &self.target)?;
            return Err(error);
        }
        Ok(backup)
    }

    #[cfg(target_os = "windows")]
    fn restore(&self, backup: &Path, staging: &Path) -> io::Result<()> {
        fs::rename(&self.target, staging.join("failed.exe"))?;
        fs::rename(backup, &self.target)
    }

    #[cfg(target_os = "macos")]
    fn prepare_payload(&self, staging: &Path, payload: &Path) -> Result<PathBuf, String> {
        run(Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(payload)
            .arg(staging))?;
        let bundle = staging.join("Kimaier.app");
        let binary = self
            .executable
            .strip_prefix(&self.target)
            .map_err(|error| error.to_string())?;
        if !bundle.join(binary).is_file()
            || !bundle.join("Contents/Resources").join(MARKER).is_file()
        {
            return Err("Update archive does not contain Kimaier.app.".into());
        }
        run(Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&bundle))?;
        Ok(bundle)
    }

    #[cfg(not(target_os = "macos"))]
    fn prepare_payload(&self, _staging: &Path, payload: &Path) -> Result<PathBuf, String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(payload, fs::Permissions::from_mode(0o755))
                .map_err(|error| error.to_string())?;
        }
        Ok(payload.to_owned())
    }
}

fn wait_for_startup(
    child: &mut Child,
    confirmation: &Path,
    timeout: Duration,
) -> Result<(), String> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Err(format!(
                "The new version exited before confirming startup ({status})."
            ));
        }
        if confirmation.is_file() {
            return Ok(());
        }
        if start.elapsed() >= timeout {
            return Err("The new version did not confirm startup in time.".into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn stop_replacement(child: &mut Child) -> io::Result<()> {
    if child.try_wait()?.is_none() {
        child.kill()?;
        child.wait()?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn swap(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // The paths are nul-terminated and remain alive for the duration of the call.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn run(command: &mut Command) -> Result<(), String> {
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

fn decode_signature(encoded: &[u8]) -> Result<Signature, String> {
    let encoded = std::str::from_utf8(encoded).map_err(|error| error.to_string())?;
    let signature = STANDARD
        .decode(encoded.trim())
        .map_err(|error| error.to_string())?;
    let signature = std::str::from_utf8(&signature).map_err(|error| error.to_string())?;
    Signature::decode(signature).map_err(|error| error.to_string())
}

fn download(client: &Client, url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    response
        .take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > max_bytes {
        return Err("Update download exceeded the size limit.".into());
    }
    Ok(bytes)
}

pub fn prepare_available_update() -> Result<Option<PreparedUpdate>, String> {
    let Some(installation) = Installation::locate() else {
        return Ok(None);
    };
    let client = Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|error| error.to_string())?;
    let base = format!("{RELEASES}/latest/download");
    let manifest = download(&client, &format!("{base}/{MANIFEST}"), MAX_MANIFEST)?;
    let signature = download(&client, &format!("{base}/{MANIFEST}.sig"), MAX_MANIFEST)?;
    let key = PublicKey::from_base64(PUBLIC_KEY).map_err(|error| error.to_string())?;
    key.verify(&manifest, &decode_signature(&signature)?, false)
        .map_err(|error| error.to_string())?;
    let manifest: Manifest =
        serde_json::from_slice(&manifest).map_err(|error| error.to_string())?;
    let installed = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|error| error.to_string())?;
    let platform = format!("{}-{}", env::consts::OS, env::consts::ARCH);
    let Some(artifact) = manifest
        .platforms
        .get(&platform)
        .filter(|_| manifest.version > installed)
    else {
        return Ok(None);
    };

    let directory = installation
        .target
        .parent()
        .ok_or("Installation directory missing.")?;
    // Serialize updates to this installation while leaving unrelated copies independent.
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join(".kimaier-update.lock"))
        .map_err(|error| error.to_string())?;
    if lock.try_lock().is_err() {
        return Ok(None);
    }

    let suffix = if cfg!(target_os = "macos") {
        ".zip"
    } else {
        env::consts::EXE_SUFFIX
    };
    let name = format!("kimaier-update-{platform}{suffix}");
    let payload = download(
        &client,
        &format!("{RELEASES}/download/v{}/{name}", manifest.version),
        MAX_PAYLOAD,
    )?;
    key.verify(
        &payload,
        &decode_signature(artifact.signature.as_bytes())?,
        false,
    )
    .map_err(|error| error.to_string())?;
    let staging = tempfile::Builder::new()
        .prefix(".kimaier-update-")
        .tempdir_in(directory)
        .map_err(|error| error.to_string())?;
    let payload_path = staging.path().join(name);
    let mut file = fs::File::create(&payload_path).map_err(|error| error.to_string())?;
    file.write_all(&payload)
        .and_then(|_| file.sync_all())
        .map_err(|error| error.to_string())?;
    drop(file);
    drop(payload);
    let replacement = installation.prepare_payload(staging.path(), &payload_path)?;
    Ok(Some(PreparedUpdate {
        installation,
        staging,
        replacement,
        _lock: lock,
    }))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn restores_previous_version_when_replacement_exits_during_startup() {
        let directory = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir_in(directory.path()).unwrap();
        let target = directory.path().join("Kimaier.app");
        let replacement = staging.path().join("Kimaier.app");
        let binary = Path::new("Contents/MacOS/kimaier");
        let (target_exe, replacement_exe) = if cfg!(target_os = "macos") {
            (target.join(binary), replacement.join(binary))
        } else {
            (target.clone(), replacement.clone())
        };
        fs::create_dir_all(target_exe.parent().unwrap()).unwrap();
        fs::create_dir_all(replacement_exe.parent().unwrap()).unwrap();
        fs::write(&target_exe, "previous version").unwrap();
        fs::write(&replacement_exe, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&replacement_exe, fs::Permissions::from_mode(0o755)).unwrap();

        let installation = Installation {
            executable: target_exe.clone(),
            target,
        };
        let error = installation.install(staging, &replacement).unwrap_err();

        assert!(
            error.contains("exited before confirming startup"),
            "{error}"
        );
        assert_eq!(fs::read_to_string(target_exe).unwrap(), "previous version");
    }

    #[test]
    fn confirmation_requires_a_running_process_and_startup_marker() {
        let directory = tempfile::tempdir().unwrap();
        let marker = directory.path().join("confirmed");
        let mut child = Command::new("/bin/sh")
            .args(["-c", r#": > "$1"; exec sleep 10"#, "test"])
            .arg(&marker)
            .spawn()
            .unwrap();
        let result = wait_for_startup(&mut child, &marker, Duration::from_secs(2));
        stop_replacement(&mut child).unwrap();
        assert!(result.is_ok(), "{result:?}");
    }
}
