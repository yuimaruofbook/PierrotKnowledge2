//! Updating from a GitHub release.
//!
//! The releases for this project are archives uploaded by hand, which is a
//! perfectly good distribution channel: GitHub computes a SHA-256 for every
//! asset server-side and reports it on the API, so the download can be
//! verified against something the uploader did not control.
//!
//! The order of operations is the safety:
//!
//! 1. Ask GitHub what is published, and refuse anything without a digest.
//! 2. Refuse to go backwards (see [`decide_update`]).
//! 3. Refuse outright if a knowledge bundle sits inside the install directory,
//!    because there an update *is* a deletion.
//! 4. Download to a staging directory and hash it. A mismatch stops here,
//!    before anything on disk has been touched.
//! 5. Move the current files aside into a timestamped backup (never delete),
//!    then put the new ones in.
//! 6. On any failure after step 5, put the backup back.
//!
//! What is never touched, by construction: the bundle (it lives outside the
//! install directory, and step 3 proves it), and the app-data folder.
//!
//! Unlike the TypeScript these functions are blocking; the CLI has nothing
//! else to do while they run.

use crate::okf::error as fsx;
use crate::okf::nodepath;
use crate::shared::js_compat::{js_regex, js_trim};
pub use crate::shared::update::{
    check_safe_to_update, decide_update, is_inside, sha256_from_digest, InstalledInfo, ReleaseInfo,
    UpdateVerdict,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

/// Written into the release archive so the version travels with the bytes.
pub const MANIFEST_NAME: &str = "okf-release.json";

/// The archive's own record of what it is. Every field is optional because
/// the TS casts parsed JSON without checking it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseManifest {
    pub version: Option<String>,
    pub built_at: Option<String>,
    /// Files the archive is expected to contain at its root.
    pub contains: Option<Vec<String>>,
}

impl ReleaseManifest {
    /// Read the manifest from parsed JSON, ignoring fields of the wrong type.
    pub fn from_json(value: &Value) -> Self {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(String::from);
        Self {
            version: text("version"),
            built_at: text("builtAt"),
            contains: value.get("contains").and_then(Value::as_array).map(|items| {
                items.iter().filter_map(|i| i.as_str().map(String::from)).collect()
            }),
        }
    }
}

/// Directories an update replaces wholesale.
///
/// An allowlist, not "everything in the archive": the install directory also
/// holds things the archive has no business overwriting: `node_modules`
/// (a developer's), `build/` (the binaries, which
/// `--rebuild` replaces), and anything the user happens to have put there.
pub const REPLACED_PATHS: [&str; 25] = [
    "src",
    "test",
    "docs",
    "templates",
    "scripts",
    "assets",
    "package.json",
    "bun.lock",
    "tsconfig.json",
    "tsconfig.view.json",
    "vite.config.ts",
    "README.md",
    "CHANGELOG.md",
    "LICENSE",
    "SETUP.bat",
    "SETUP.command",
    "UNINSTALL.bat",
    "UNINSTALL.command",
    "UPDATE.bat",
    "UPDATE.command",
    "PierrotKnowledge2.bat",
    "PierrotKnowledge2",
    // Entry by entry, not `rust/`: rust/target is a developer's cargo cache,
    // gigabytes that no release owns and an update must not move.
    "rust/Cargo.toml",
    "rust/Cargo.lock",
    "rust/src",
];

/// Files that have to be executable to be usable, relative to the install root.
///
/// The release archive is built on Windows, which does not record Unix
/// permissions, so everything arrives 0644 and the launcher a user is told to
/// run is not runnable until something sets the bit back. Forward slashes on
/// purpose: `join` normalises them and ZIP entry names are forward-slash.
pub const EXECUTABLE_PATHS: [&str; 6] = [
    "PierrotKnowledge2",
    "SETUP.command",
    "UNINSTALL.command",
    "UPDATE.command",
    "scripts/setup.sh",
    "scripts/uninstall.sh",
];

/// Restore the executable bit on the files that need one.
///
/// A no-op on Windows, where the concept does not exist. Missing files are
/// skipped rather than reported: the set spans releases, and an install that
/// predates `UNINSTALL.command` is still a valid install.
#[cfg(unix)]
pub fn restore_executable_bits(install_dir: &str) -> Vec<String> {
    use std::os::unix::fs::PermissionsExt;

    let mut restored = Vec::new();
    for rel in EXECUTABLE_PATHS {
        let path = nodepath::join(&[install_dir, rel]);
        let Ok(meta) = fs::metadata(&path) else { continue };
        // Mirror the read bits into execute, so a file readable by the group is
        // runnable by it: the same shape `chmod +x` produces.
        let mode = meta.permissions().mode() & 0o777;
        let next = mode | ((mode & 0o444) >> 2);
        if next == mode {
            continue;
        }
        if fs::set_permissions(&path, fs::Permissions::from_mode(next)).is_ok() {
            restored.push(rel.to_string());
        }
    }
    restored
}

#[cfg(not(unix))]
pub fn restore_executable_bits(_install_dir: &str) -> Vec<String> {
    Vec::new()
}

/// Paths of the installed binaries that an update has just made stale.
///
/// `build/` is deliberately not replaced: the archive does not carry the
/// binaries. The consequence defeats the update:
/// the launcher prefers `build/cli/okf(.exe)` and agent hosts spawn
/// `build/headless/okf-mcp(.exe)` by the path in their config, so both keep
/// running the previous release until replaced. Reported rather than deleted:
/// removing the headless binary would leave every agent config pointing at a
/// file that is not there.
pub fn stale_compiled_artifacts(install_dir: &str) -> Vec<String> {
    let exe = |name: &str| if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    [
        nodepath::join(&[install_dir, "build", "cli", &exe("okf")]),
        nodepath::join(&[install_dir, "build", "headless", &exe("okf-mcp")]),
    ]
    .into_iter()
    .filter(|path| fs::metadata(path).is_ok())
    .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubSource {
    pub owner: String,
    pub repo: String,
}

impl GithubSource {
    pub fn default_source() -> Self {
        Self { owner: "yuimaruofbook".into(), repo: "PierrotKnowledge2".into() }
    }
}

impl Default for GithubSource {
    fn default() -> Self {
        Self::default_source()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: Option<String>,
    pub size: Option<u64>,
    pub browser_download_url: Option<String>,
    pub digest: Option<String>,
}

impl ReleaseAsset {
    pub fn named(name: &str) -> Self {
        Self { name: Some(name.to_string()), ..Self::default() }
    }

    pub(crate) fn from_json(value: &Value) -> Self {
        Self {
            name: value.get("name").and_then(Value::as_str).map(String::from),
            size: value.get("size").and_then(Value::as_f64).map(|n| n as u64),
            browser_download_url: value
                .get("browser_download_url")
                .and_then(Value::as_str)
                .map(String::from),
            digest: value.get("digest").and_then(Value::as_str).map(String::from),
        }
    }
}

/// Choose which attachment to install.
///
/// A release can carry more than one (this project's carried both the old
/// 285 MB full archive and the 0.57 MB source archive), so "the first zip" is
/// not good enough. A name ending in a version is the one built by `bun run
/// release`, and only that one contains the manifest the update decision
/// needs. Highest version wins, so re-attaching a newer build to an old
/// release still does the right thing.
pub fn pick_asset(assets: &[ReleaseAsset]) -> Option<&ReleaseAsset> {
    let zip = js_regex(r"(?i)\.zip$");
    let versioned = js_regex(r"(?i)-(<D>+)\.(<D>+)\.(<D>+)\.zip$");

    let zips: Vec<&ReleaseAsset> = assets
        .iter()
        .filter(|a| zip.is_match(a.name.as_deref().unwrap_or("")))
        .collect();

    let number = |caps: &regex::Captures, i: usize| caps[i].parse::<f64>().unwrap_or(f64::INFINITY);
    let mut ranked: Vec<(&ReleaseAsset, [f64; 3])> = zips
        .iter()
        .filter_map(|a| {
            let caps = versioned.captures(a.name.as_deref().unwrap_or(""))?;
            Some((*a, [number(&caps, 1), number(&caps, 2), number(&caps, 3)]))
        })
        .collect();
    // Stable, descending by (major, minor, patch).
    ranked.sort_by(|(_, a), (_, b)| {
        for i in 0..3 {
            if let Some(ord) = b[i].partial_cmp(&a[i]) {
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
        std::cmp::Ordering::Equal
    });

    ranked.first().map(|(a, _)| *a).or_else(|| zips.first().copied())
}

const GITHUB_API: &str = "https://api.github.com";

fn agent() -> ureq::Agent {
    // A 404 or 403 is an answer to read, not an exception.
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

/// Look up the newest published release.
///
/// `Ok(None)` is "GitHub answered, but not with a usable release" (the TS
/// `null`); `Err` is a transport failure, which the TS lets propagate.
pub fn fetch_latest_release(source: &GithubSource) -> Result<Option<ReleaseInfo>, String> {
    fetch_latest_release_from(GITHUB_API, source)
}

/// [`fetch_latest_release`] against another API root, for tests.
pub fn fetch_latest_release_from(api_base: &str, source: &GithubSource) -> Result<Option<ReleaseInfo>, String> {
    let url = format!("{api_base}/repos/{}/{}/releases/latest", source.owner, source.repo);
    let mut response = agent()
        .get(&url)
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28")
        .call()
        .map_err(|e| e.to_string())?;

    if !response.status().is_success() {
        return Ok(None);
    }

    let text = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let body: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;

    let assets: Vec<ReleaseAsset> = body
        .get("assets")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(ReleaseAsset::from_json).collect())
        .unwrap_or_default();
    let Some(asset) = pick_asset(&assets) else { return Ok(None) };
    let Some(asset_url) = asset.browser_download_url.clone().filter(|u| !u.is_empty()) else {
        return Ok(None);
    };

    let field = |key: &str| body.get(key).and_then(Value::as_str).map(String::from);
    let tag = field("tag_name").unwrap_or_default();
    Ok(Some(ReleaseInfo {
        name: field("name").unwrap_or_else(|| tag.clone()),
        tag,
        notes: field("body").unwrap_or_default(),
        html_url: field("html_url").unwrap_or_default(),
        published_at: field("published_at").unwrap_or_default(),
        // Filled in after the archive is downloaded; the API cannot know it.
        version: None,
        asset_name: asset.name.clone().unwrap_or_default(),
        asset_url,
        asset_size: asset.size.unwrap_or(0),
        digest: asset.digest.clone(),
    }))
}

/// Download to a file, hashing as it goes so nothing is read twice.
///
/// Written as it arrives rather than buffered: these archives are hundreds of
/// megabytes. Returns the lowercase hex SHA-256 and the byte count.
/// `on_progress` gets `(received, total)`, with `total` 0 when the server did
/// not say.
pub fn download_and_hash(
    url: &str,
    to: &str,
    mut on_progress: Option<&mut dyn FnMut(u64, u64)>,
) -> Result<(String, u64), String> {
    let mut response = agent().get(url).call().map_err(|e| e.to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("ダウンロードに失敗しました: HTTP {}", status.as_u16()));
    }

    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);

    let mut file = fs::File::create(to).map_err(|e| fsx_error(&e, "open", to))?;
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    let mut reader = response.body_mut().with_config().limit(u64::MAX).reader();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        received += n as u64;
        if let Some(cb) = on_progress.as_mut() {
            cb(received, total);
        }
    }
    file.flush().map_err(|e| e.to_string())?;

    let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((hex, received))
}

fn fsx_error(e: &std::io::Error, syscall: &'static str, path: &str) -> String {
    let code = match e.kind() {
        std::io::ErrorKind::NotFound => "ENOENT",
        std::io::ErrorKind::PermissionDenied => "EACCES",
        std::io::ErrorKind::AlreadyExists => "EEXIST",
        _ => "EIO",
    };
    fsx::FsError { code, syscall, path: Some(path.to_string()), dest: None }.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatePlan {
    pub verdict: UpdateVerdict,
    /// `None` when the plan stopped before asking GitHub.
    pub release: Option<ReleaseInfo>,
    pub installed: InstalledInfo,
}

/// Where the application is installed.
#[derive(Debug, Clone, Default)]
pub struct FindInstallDirOptions {
    pub exec_path: Option<String>,
    pub cwd: Option<String>,
}

/// Where the application is installed.
///
/// The executable may live anywhere (a standalone `okf`, a cargo target), so
/// each plausible root is tried and *verified* by looking for the
/// files that only this project's root has. A wrong guess here would have the
/// updater replace the wrong directory.
pub fn find_install_dir(options: &FindInstallDirOptions) -> Option<String> {
    let exec_path = options
        .exec_path
        .clone()
        .or_else(|| std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let cwd = options
        .cwd
        .clone()
        .or_else(|| std::env::current_dir().ok().map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_default();

    let mut parts: Vec<&str> = exec_path.split(['/', '\\']).collect();
    parts.pop();
    let exec_dir = parts.join("/");

    [
        // Installed at build/cli/okf.exe -> root.
        nodepath::resolve(&[&exec_dir, "../.."]),
        // Started from the project directory.
        nodepath::resolve1(&cwd),
        nodepath::resolve(&[&cwd, ".."]),
    ]
    .into_iter().find(|c| looks_like_install(c))
}

/// A root has our package.json and the source tree beside it.
fn looks_like_install(dir: &str) -> bool {
    let Ok(text) = fsx::read_text(&nodepath::join(&[dir, "package.json"])) else {
        return false;
    };
    let Ok(pkg) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let named = match pkg.get("name") {
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Null) | Some(Value::Bool(false)) | None => false,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(_) => true,
    };
    named && fs::read_dir(nodepath::join(&[dir, "src"])).is_ok()
}

/// Read the installed version from `package.json` plus the update record.
pub fn read_installed(install_dir: &str) -> Result<InstalledInfo, String> {
    let text = fsx::read_text(&nodepath::join(&[install_dir, "package.json"])).map_err(|e| e.to_string())?;
    let pkg: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;

    // No record: this install predates the updater, which is fine.
    let record: Value = fsx::read_text(&nodepath::join(&[install_dir, MANIFEST_NAME]))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);

    let text_of = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(String::from);
    let version = text_of(&record, "version")
        .or_else(|| text_of(&pkg, "version"))
        .unwrap_or_else(|| "0.0.0".to_string());

    Ok(InstalledInfo {
        version,
        tag: text_of(&record, "tag").filter(|t| !t.is_empty()),
        published_at: text_of(&record, "publishedAt").filter(|t| !t.is_empty()),
    })
}

/// Everything that can be decided before downloading 285 MB.
///
/// `release_version` comes from the caller because only the archive knows it,
/// and reading the archive means fetching it. Callers that have not fetched
/// yet pass `None` and get told to look.
pub fn plan_update(
    install_dir: &str,
    known_bundles: &[&str],
    source: Option<&GithubSource>,
    release_version: Option<&str>,
) -> Result<UpdatePlan, String> {
    plan_update_from(GITHUB_API, install_dir, known_bundles, source, release_version)
}

/// [`plan_update`] against another API root, for tests.
pub fn plan_update_from(
    api_base: &str,
    install_dir: &str,
    known_bundles: &[&str],
    source: Option<&GithubSource>,
    release_version: Option<&str>,
) -> Result<UpdatePlan, String> {
    let installed = read_installed(install_dir)?;

    let safety = check_safe_to_update(install_dir, known_bundles);
    if !safety.ok {
        return Ok(UpdatePlan {
            verdict: UpdateVerdict::Refuse { reason: safety.problems.join("\n") },
            release: None,
            installed,
        });
    }

    let default_source = GithubSource::default_source();
    let Some(mut release) = fetch_latest_release_from(api_base, source.unwrap_or(&default_source))? else {
        return Ok(UpdatePlan {
            verdict: UpdateVerdict::Refuse { reason: "リリース情報を取得できませんでした。".to_string() },
            release: None,
            installed,
        });
    };

    release.version = release_version.map(String::from);
    let verdict = decide_update(&installed, &release);
    Ok(UpdatePlan { verdict, release: Some(release), installed })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyResult {
    pub backup_dir: String,
    pub replaced: Vec<String>,
}

fn exists(path: &str) -> bool {
    fs::metadata(path).is_ok()
}

/// `cp(from, to, { recursive: true })`.
fn copy_recursive(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

fn remove_all(path: &str) {
    let p = Path::new(path);
    let _ = if p.is_dir() && !fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    };
}

/// Swap an extracted tree into place, keeping the old one.
///
/// Nothing is deleted. The previous copy of each replaced path is moved into a
/// timestamped backup directory, so a bad release is undone by moving them
/// back, which [`rollback`] does. `staged_root` is the directory holding
/// `src/`, `package.json` and so on; `backup_root` overrides the default
/// `<install>/.okf-backup/<stamp>`.
pub fn apply_update(install_dir: &str, staged_root: &str, backup_root: Option<&str>) -> Result<ApplyResult, String> {
    let stamp = fsx::now_iso().replace([':', '.'], "-");
    let backup_dir = match backup_root {
        Some(dir) => dir.to_string(),
        None => nodepath::join(&[install_dir, ".okf-backup", &stamp]),
    };
    fsx::mkdir_p(&backup_dir).map_err(|e| e.to_string())?;

    let mut replaced: Vec<String> = Vec::new();
    let mut done: Vec<(String, String)> = Vec::new();
    // Every path this wrote, whether or not something was there before. The
    // undo has to remove these as well: a newly added top-level file has no
    // backup to restore over it.
    let mut created: Vec<String> = Vec::new();

    let attempt = (|| -> Result<(), String> {
        for name in REPLACED_PATHS {
            let incoming = nodepath::join(&[staged_root, name]);
            if !exists(&incoming) {
                continue;
            }

            let current = nodepath::join(&[install_dir, name]);
            if exists(&current) {
                // A nested entry (rust/src) needs its parent in the backup too.
                let parked = nodepath::join(&[&backup_dir, name]);
                fs::create_dir_all(nodepath::dirname(&parked)).map_err(|e| fsx_error(&e, "mkdir", &parked))?;
                fsx::rename(&current, &parked).map_err(|e| e.to_string())?;
                done.push((name.to_string(), current.clone()));
            }

            fs::create_dir_all(nodepath::dirname(&current)).map_err(|e| fsx_error(&e, "mkdir", &current))?;
            copy_recursive(Path::new(&incoming), Path::new(&current))
                .map_err(|e| fsx_error(&e, "cp", &incoming))?;
            created.push(current);
            replaced.push(name.to_string());
        }

        // The archive carries no Unix permissions, so the launcher we just
        // replaced is 0644 and the user's next `./PierrotKnowledge2` is
        // "Permission denied": an update that appears to have broken the app.
        restore_executable_bits(install_dir);
        Ok(())
    })();

    if let Err(error) = attempt {
        // Put back whatever was moved before the failure, so a half-applied
        // update never survives. Anything this run created is removed first,
        // including the paths that had no previous version to restore over.
        for path in created.iter().rev() {
            remove_all(path);
        }
        for (name, from) in done.iter().rev() {
            let _ = fs::rename(nodepath::join(&[&backup_dir, name]), from);
        }
        return Err(error);
    }

    Ok(ApplyResult { backup_dir, replaced })
}

/// Undo an [`apply_update`] from its backup directory.
pub fn rollback(install_dir: &str, backup_dir: &str) -> Result<Vec<String>, String> {
    let mut restored = Vec::new();
    for name in fsx::read_dir_names(backup_dir).map_err(|e| e.to_string())? {
        // `rust` in the backup holds only rust/src and the manifests. Restoring
        // the folder whole would delete rust/target, which no update touched.
        let prefix = format!("{name}/");
        let nested: Vec<String> = REPLACED_PATHS
            .iter()
            .filter(|path| path.starts_with(&prefix))
            .map(|path| path.to_string())
            .collect();
        let entries = if nested.is_empty() { vec![name] } else { nested };

        for entry in entries {
            let from = nodepath::join(&[backup_dir, &entry]);
            if !exists(&from) {
                continue;
            }
            let target = nodepath::join(&[install_dir, &entry]);
            remove_all(&target);
            fs::create_dir_all(nodepath::dirname(&target)).map_err(|e| fsx_error(&e, "mkdir", &target))?;
            fsx::rename(&from, &target).map_err(|e| e.to_string())?;
            restored.push(entry);
        }
    }
    Ok(restored)
}

/// Record what was installed, so the next check has something to compare.
pub fn write_install_record(install_dir: &str, info: &InstalledInfo) -> Result<(), String> {
    let text = serde_json::to_string_pretty(info).map_err(|e| e.to_string())?;
    fsx::write_text(&nodepath::join(&[install_dir, MANIFEST_NAME]), &format!("{text}\n"))
        .map_err(|e| e.to_string())
}

/// Verify a download against the digest GitHub reported.
pub fn digest_matches(expected: Option<&str>, actual: &str) -> bool {
    sha256_from_digest(expected).is_some_and(|want| want == actual.to_lowercase())
}

/// `ReleaseManifest` is read from an archive; kept here so callers need one import.
pub fn parse_manifest(text: &str) -> Option<ReleaseManifest> {
    let value: Value = serde_json::from_str(js_trim(text).trim_start_matches('\u{feff}')).ok()?;
    Some(ReleaseManifest::from_json(&value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn release(f: impl FnOnce(&mut ReleaseInfo)) -> ReleaseInfo {
        let mut r = ReleaseInfo {
            tag: "v0.3.0".into(),
            name: "v0.3.0".into(),
            notes: "# 変更点\n\n- なにか".into(),
            html_url: "https://example.invalid/releases/v0.3.0".into(),
            published_at: "2026-08-03T12:00:00Z".into(),
            version: Some("0.3.0".into()),
            asset_name: "app.zip".into(),
            asset_url: "https://example.invalid/app.zip".into(),
            asset_size: 1,
            digest: Some(format!("sha256:{}", "a".repeat(64))),
        };
        f(&mut r);
        r
    }

    fn installed(f: impl FnOnce(&mut InstalledInfo)) -> InstalledInfo {
        let mut i = InstalledInfo {
            version: "0.2.0".into(),
            tag: None,
            published_at: Some("2026-08-03T09:00:00Z".into()),
        };
        f(&mut i);
        i
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn p(dir: &tempfile::TempDir) -> String {
        dir.path().to_string_lossy().into_owned()
    }

    // ---- the decision rules (shared::update) as the TS test drives them

    #[test]
    fn a_newer_version_is_taken() {
        assert_eq!(decide_update(&installed(|_| {}), &release(|_| {})).action(), "update");
    }

    #[test]
    fn an_older_version_is_refused_not_installed() {
        let verdict = decide_update(
            &installed(|i| i.version = "0.3.0".into()),
            &release(|r| r.version = Some("0.2.0".into())),
        );
        assert_eq!(verdict.action(), "refuse");
        assert!(verdict.reason().contains("古い"));
    }

    #[test]
    fn no_digest_means_no_install() {
        let verdict = decide_update(&installed(|_| {}), &release(|r| r.digest = None));
        assert_eq!(verdict.action(), "refuse");
        assert!(verdict.reason().contains("digest"));
    }

    #[test]
    fn an_unversioned_release_is_refused_rather_than_guessed_at() {
        let verdict = decide_update(&installed(|_| {}), &release(|r| r.version = None));
        assert_eq!(verdict.action(), "refuse");
        assert!(verdict.reason().contains("okf-release.json"));
    }

    // ---- choosing an attachment

    #[test]
    fn the_versioned_archive_wins_over_the_legacy_full_one() {
        let assets = [
            ReleaseAsset { size: Some(299118979), ..ReleaseAsset::named("Pierrot.KnowledgeV2.zip") },
            ReleaseAsset { size: Some(597000), ..ReleaseAsset::named("PierrotKnowledge2-0.3.0.zip") },
        ];
        assert_eq!(pick_asset(&assets).unwrap().name.as_deref(), Some("PierrotKnowledge2-0.3.0.zip"));
    }

    #[test]
    fn the_highest_version_wins_when_several_are_attached() {
        let assets = [
            ReleaseAsset::named("PierrotKnowledge2-0.9.0.zip"),
            ReleaseAsset::named("PierrotKnowledge2-0.10.0.zip"),
            ReleaseAsset::named("PierrotKnowledge2-0.3.0.zip"),
        ];
        assert_eq!(pick_asset(&assets).unwrap().name.as_deref(), Some("PierrotKnowledge2-0.10.0.zip"));
    }

    #[test]
    fn falls_back_to_any_zip_when_none_is_versioned() {
        assert_eq!(pick_asset(&[ReleaseAsset::named("app.zip")]).unwrap().name.as_deref(), Some("app.zip"));
        assert!(pick_asset(&[ReleaseAsset::named("notes.txt")]).is_none());
        assert_eq!(pick_asset(&[ReleaseAsset::named("APP-1.2.3.ZIP")]).unwrap().name.as_deref(), Some("APP-1.2.3.ZIP"));
        assert!(pick_asset(&[ReleaseAsset::default()]).is_none());
    }

    // ---- verifying the download

    #[test]
    fn only_an_exact_sha256_passes() {
        let hex = "b".repeat(64);
        assert!(digest_matches(Some(&format!("sha256:{hex}")), &hex));
        assert!(!digest_matches(Some(&format!("sha256:{hex}")), &"c".repeat(64)));
        assert!(!digest_matches(None, &hex));
        assert!(digest_matches(Some(&format!("sha256:{hex}")), &hex.to_uppercase()));
    }

    #[test]
    fn a_digest_in_another_algorithm_is_not_accepted_as_sha256() {
        assert_eq!(sha256_from_digest(Some(&format!("md5:{}", "a".repeat(32)))), None);
        assert_eq!(sha256_from_digest(Some("sha256:tooshort")), None);
    }

    // ---- applying and undoing

    struct Fixture {
        install: tempfile::TempDir,
        staged: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let install = tmp();
        let staged = tmp();
        fs::create_dir_all(install.path().join("src")).unwrap();
        fs::write(install.path().join("src").join("old.ts"), "old").unwrap();
        fs::write(install.path().join("package.json"), "{\"version\":\"0.2.0\"}").unwrap();
        fs::create_dir_all(staged.path().join("src")).unwrap();
        fs::write(staged.path().join("src").join("new.ts"), "new").unwrap();
        fs::write(staged.path().join("package.json"), "{\"version\":\"0.3.0\"}").unwrap();
        Fixture { install, staged }
    }

    #[test]
    fn the_rust_sources_are_replaced_and_rust_target_survives() {
        let f = fixture();
        let (i, s) = (f.install.path(), f.staged.path());
        fs::create_dir_all(i.join("rust").join("src")).unwrap();
        fs::create_dir_all(i.join("rust").join("target")).unwrap();
        fs::write(i.join("rust").join("src").join("lib.rs"), "old").unwrap();
        fs::write(i.join("rust").join("target").join("cache"), "keep").unwrap();
        fs::create_dir_all(s.join("rust").join("src")).unwrap();
        fs::write(s.join("rust").join("src").join("lib.rs"), "new").unwrap();
        fs::write(s.join("rust").join("Cargo.toml"), "[package]").unwrap();

        let result = apply_update(&p(&f.install), &p(&f.staged), None).unwrap();

        assert_eq!(fs::read_to_string(i.join("rust").join("src").join("lib.rs")).unwrap(), "new");
        assert_eq!(fs::read_to_string(i.join("rust").join("Cargo.toml")).unwrap(), "[package]");
        assert_eq!(fs::read_to_string(i.join("rust").join("target").join("cache")).unwrap(), "keep");
        let backup = Path::new(&result.backup_dir).join("rust").join("src").join("lib.rs");
        assert_eq!(fs::read_to_string(backup).unwrap(), "old");
    }

    #[test]
    fn rolling_back_restores_rust_sources_and_leaves_rust_target() {
        let f = fixture();
        let (i, s) = (f.install.path(), f.staged.path());
        fs::create_dir_all(i.join("rust").join("src")).unwrap();
        fs::create_dir_all(i.join("rust").join("target")).unwrap();
        fs::write(i.join("rust").join("src").join("lib.rs"), "old").unwrap();
        fs::write(i.join("rust").join("target").join("cache"), "keep").unwrap();
        fs::create_dir_all(s.join("rust").join("src")).unwrap();
        fs::write(s.join("rust").join("src").join("lib.rs"), "new").unwrap();

        let result = apply_update(&p(&f.install), &p(&f.staged), None).unwrap();
        rollback(&p(&f.install), &result.backup_dir).unwrap();

        assert_eq!(fs::read_to_string(i.join("rust").join("src").join("lib.rs")).unwrap(), "old");
        assert_eq!(fs::read_to_string(i.join("rust").join("target").join("cache")).unwrap(), "keep");
    }

    #[test]
    fn rust_sources_arrive_in_an_install_that_never_had_rust() {
        let f = fixture();
        let s = f.staged.path();
        fs::create_dir_all(s.join("rust").join("src")).unwrap();
        fs::write(s.join("rust").join("src").join("lib.rs"), "new").unwrap();

        apply_update(&p(&f.install), &p(&f.staged), None).unwrap();

        let lib = f.install.path().join("rust").join("src").join("lib.rs");
        assert_eq!(fs::read_to_string(lib).unwrap(), "new");
    }

    #[test]
    fn the_new_tree_lands_and_the_old_one_is_kept_not_deleted() {
        let f = fixture();
        let result = apply_update(&p(&f.install), &p(&f.staged), None).unwrap();

        assert_eq!(fs::read_to_string(f.install.path().join("src").join("new.ts")).unwrap(), "new");
        assert!(fs::read_to_string(f.install.path().join("package.json")).unwrap().contains("0.3.0"));
        assert_eq!(
            fs::read_to_string(Path::new(&result.backup_dir).join("src").join("old.ts")).unwrap(),
            "old"
        );
        assert_eq!(result.replaced, ["src", "package.json"]);
        assert!(result.backup_dir.contains(".okf-backup"));
    }

    #[test]
    fn rollback_puts_the_previous_version_back() {
        let f = fixture();
        let result = apply_update(&p(&f.install), &p(&f.staged), None).unwrap();
        let restored = rollback(&p(&f.install), &result.backup_dir).unwrap();

        assert_eq!(fs::read_to_string(f.install.path().join("src").join("old.ts")).unwrap(), "old");
        assert!(fs::read_to_string(f.install.path().join("package.json")).unwrap().contains("0.2.0"));
        assert!(restored.contains(&"src".to_string()));
    }

    #[test]
    fn files_outside_the_replaced_set_are_left_alone() {
        let f = fixture();
        let keep = f.install.path().join("node_modules").join("x");
        fs::create_dir_all(&keep).unwrap();
        fs::write(keep.join("keep.js"), "keep").unwrap();

        apply_update(&p(&f.install), &p(&f.staged), None).unwrap();

        assert_eq!(fs::read_to_string(keep.join("keep.js")).unwrap(), "keep");
    }

    #[test]
    fn a_failed_update_leaves_behind_nothing_it_created() {
        // A path the archive *introduces* is the case that used to be missed:
        // CHANGELOG.md (12) is copied in before LICENSE (13), so failing on
        // LICENSE leaves the new CHANGELOG.md as the thing to clean up. The
        // failure is injected by occupying LICENSE's slot in the backup folder
        // with a non-empty directory, so the rename-aside cannot succeed.
        let f = fixture();
        fs::write(f.staged.path().join("CHANGELOG.md"), "new changelog").unwrap();
        fs::write(f.staged.path().join("LICENSE"), "new licence").unwrap();
        assert!(!f.install.path().join("CHANGELOG.md").exists());

        fs::write(f.install.path().join("LICENSE"), "old licence").unwrap();
        let backup = tmp();
        fs::create_dir_all(backup.path().join("LICENSE").join("blocker")).unwrap();
        fs::write(backup.path().join("LICENSE").join("blocker").join("x"), "x").unwrap();

        let result = apply_update(&p(&f.install), &p(&f.staged), Some(&p(&backup)));

        assert!(result.is_err());
        // The file the archive introduced is gone rather than stranded.
        assert!(!f.install.path().join("CHANGELOG.md").exists());
        // And what was already there is back.
        assert_eq!(fs::read_to_string(f.install.path().join("src").join("old.ts")).unwrap(), "old");
        assert_eq!(fs::read_to_string(f.install.path().join("LICENSE")).unwrap(), "old licence");
        assert!(fs::read_to_string(f.install.path().join("package.json")).unwrap().contains("0.2.0"));
    }

    #[cfg(unix)]
    #[test]
    fn the_launcher_is_executable_again_after_an_update() {
        use std::os::unix::fs::PermissionsExt;
        let f = fixture();
        fs::write(f.staged.path().join("PierrotKnowledge2"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(f.staged.path().join("PierrotKnowledge2"), fs::Permissions::from_mode(0o644)).unwrap();

        apply_update(&p(&f.install), &p(&f.staged), None).unwrap();

        let mode = fs::metadata(f.install.path().join("PierrotKnowledge2")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o100, 0o100);
    }

    #[cfg(unix)]
    #[test]
    fn restore_executable_bits_adds_execute_wherever_read_is_set() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp();
        let launcher = dir.path().join("PierrotKnowledge2");
        let setup = dir.path().join("SETUP.command");
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        fs::write(&setup, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(&setup, fs::Permissions::from_mode(0o600)).unwrap();

        let restored = restore_executable_bits(&p(&dir));
        assert!(restored.contains(&"PierrotKnowledge2".to_string()));
        assert_eq!(fs::metadata(&launcher).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(fs::metadata(&setup).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn a_missing_executable_is_skipped_not_an_error() {
        let dir = tmp();
        assert!(restore_executable_bits(&p(&dir)).is_empty());
    }

    #[test]
    fn every_executable_is_also_shipped_and_replaced_by_an_update() {
        for path in EXECUTABLE_PATHS {
            let top = path.split('/').next().unwrap();
            assert!(REPLACED_PATHS.contains(&top), "{path}");
        }
    }

    // ---- stale compiled artefacts

    fn exe(name: &str) -> String {
        if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
    }

    #[test]
    fn an_install_that_never_compiled_anything_has_nothing_stale() {
        let dir = tmp();
        assert!(stale_compiled_artifacts(&p(&dir)).is_empty());
    }

    #[test]
    fn names_the_compiled_cli() {
        let dir = tmp();
        fs::create_dir_all(dir.path().join("build").join("cli")).unwrap();
        fs::write(dir.path().join("build").join("cli").join(exe("okf")), "").unwrap();
        let stale = stale_compiled_artifacts(&p(&dir));
        assert_eq!(stale.len(), 1);
        assert!(stale[0].contains("cli"));
    }

    #[test]
    fn names_the_headless_binary_which_is_the_one_agents_spawn() {
        let dir = tmp();
        fs::create_dir_all(dir.path().join("build").join("headless")).unwrap();
        fs::write(dir.path().join("build").join("headless").join(exe("okf-mcp")), "").unwrap();
        let stale = stale_compiled_artifacts(&p(&dir));
        assert_eq!(stale.len(), 1);
        assert!(stale[0].contains("headless"));
    }

    #[test]
    fn reports_both_when_both_exist() {
        let dir = tmp();
        for (sub, name) in [("cli", "okf"), ("headless", "okf-mcp")] {
            fs::create_dir_all(dir.path().join("build").join(sub)).unwrap();
            fs::write(dir.path().join("build").join(sub).join(exe(name)), "").unwrap();
        }
        assert_eq!(stale_compiled_artifacts(&p(&dir)).len(), 2);
    }

    #[test]
    fn the_licence_and_the_changelog_travel_with_an_update() {
        assert!(REPLACED_PATHS.contains(&"LICENSE"));
        assert!(REPLACED_PATHS.contains(&"CHANGELOG.md"));
    }

    #[test]
    fn the_update_launchers_are_updated_too() {
        assert!(REPLACED_PATHS.contains(&"UPDATE.bat"));
        assert!(REPLACED_PATHS.contains(&"UPDATE.command"));
        assert!(EXECUTABLE_PATHS.contains(&"UPDATE.command"));
    }

    // ---- install discovery and records

    #[test]
    fn find_install_dir_verifies_candidates() {
        let dir = tmp();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("package.json"), "{\"name\":\"x\",\"version\":\"1.2.3\"}").unwrap();
        let nested = dir.path().join("build").join("cli");
        fs::create_dir_all(&nested).unwrap();
        let other = tmp();

        // From a compiled binary two levels down.
        let found = find_install_dir(&FindInstallDirOptions {
            exec_path: Some(nested.join(exe("okf")).to_string_lossy().into_owned()),
            cwd: Some(p(&other)),
        });
        assert_eq!(found, Some(nodepath::resolve1(&p(&dir))));

        // From the project directory itself.
        let found = find_install_dir(&FindInstallDirOptions {
            exec_path: Some(other.path().join("elsewhere").join("x").to_string_lossy().into_owned()),
            cwd: Some(p(&dir)),
        });
        assert_eq!(found, Some(nodepath::resolve1(&p(&dir))));

        // A directory with a package.json but no src is not an install.
        fs::write(other.path().join("package.json"), "{\"name\":\"x\"}").unwrap();
        let found = find_install_dir(&FindInstallDirOptions {
            exec_path: Some(other.path().join("a").join("b").join("c").to_string_lossy().into_owned()),
            cwd: Some(p(&other)),
        });
        assert_eq!(found, None);
    }

    #[test]
    fn read_installed_prefers_the_update_record() {
        let dir = tmp();
        fs::write(dir.path().join("package.json"), "{\"version\":\"0.2.0\"}").unwrap();
        assert_eq!(read_installed(&p(&dir)).unwrap(), InstalledInfo { version: "0.2.0".into(), tag: None, published_at: None });

        write_install_record(
            &p(&dir),
            &InstalledInfo { version: "0.3.0".into(), tag: Some("v0.3.0".into()), published_at: Some("2026-08-03T12:00:00Z".into()) },
        )
        .unwrap();
        let text = fs::read_to_string(dir.path().join(MANIFEST_NAME)).unwrap();
        assert_eq!(
            text,
            "{\n  \"version\": \"0.3.0\",\n  \"tag\": \"v0.3.0\",\n  \"publishedAt\": \"2026-08-03T12:00:00Z\"\n}\n"
        );
        let info = read_installed(&p(&dir)).unwrap();
        assert_eq!(info.version, "0.3.0");
        assert_eq!(info.tag.as_deref(), Some("v0.3.0"));
    }

    #[test]
    fn read_installed_falls_back_to_zero() {
        let dir = tmp();
        fs::write(dir.path().join("package.json"), "{}").unwrap();
        assert_eq!(read_installed(&p(&dir)).unwrap().version, "0.0.0");
        assert!(read_installed(&p(&tmp())).is_err());
    }

    // ---- network, against a local server

    type Canned = (u16, Vec<(&'static str, String)>, Vec<u8>);

    /// Serve each canned response once, in order, then stop.
    fn serve(responses: Vec<Canned>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for (status, headers, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut buf = [0u8; 4096];
                let mut request = Vec::new();
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    request.extend_from_slice(&buf[..n]);
                    if n == 0 || request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let mut head = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n", body.len());
                for (k, v) in headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://{addr}")
    }

    fn release_json(digest: Option<&str>, base: &str) -> Vec<u8> {
        let digest = digest.map_or("null".to_string(), |d| format!("\"{d}\""));
        format!(
            r#"{{"tag_name":"v0.3.0","name":"","body":"notes","html_url":"https://x/r","published_at":"2026-08-03T12:00:00Z","assets":[{{"name":"Legacy.zip","size":5,"browser_download_url":"{base}/legacy"}},{{"name":"PK-0.3.0.zip","size":7,"browser_download_url":"{base}/asset","digest":{digest}}}]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn fetch_reads_the_release_and_picks_the_versioned_asset() {
        let base = serve(vec![(200, vec![], release_json(Some("sha256:abc"), "http://h"))]);
        let release = fetch_latest_release_from(&base, &GithubSource::default_source()).unwrap().unwrap();
        assert_eq!(release.tag, "v0.3.0");
        // `name ?? tag_name` keeps an empty name, as the TS does.
        assert_eq!(release.name, "");
        assert_eq!(release.notes, "notes");
        assert_eq!(release.asset_name, "PK-0.3.0.zip");
        assert_eq!(release.asset_url, "http://h/asset");
        assert_eq!(release.asset_size, 7);
        assert_eq!(release.digest.as_deref(), Some("sha256:abc"));
        assert_eq!(release.version, None);
    }

    #[test]
    fn fetch_returns_none_when_github_does_not_answer_with_a_release() {
        let base = serve(vec![(404, vec![], b"{}".to_vec())]);
        assert_eq!(fetch_latest_release_from(&base, &GithubSource::default_source()).unwrap(), None);
        let base = serve(vec![(200, vec![], br#"{"tag_name":"v1","assets":[{"name":"notes.txt"}]}"#.to_vec())]);
        assert_eq!(fetch_latest_release_from(&base, &GithubSource::default_source()).unwrap(), None);
    }

    #[test]
    fn download_hashes_what_it_writes_and_reports_progress() {
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let base = serve(vec![(200, vec![], body.clone())]);
        let dir = tmp();
        let to = nodepath::join(&[&p(&dir), "a.zip"]);

        let mut last = (0, 0);
        let mut progress = |got: u64, total: u64| last = (got, total);
        let (sha, bytes) = download_and_hash(&format!("{base}/a"), &to, Some(&mut progress)).unwrap();

        let expected: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(sha, expected);
        assert_eq!(bytes, body.len() as u64);
        assert_eq!(fs::read(&to).unwrap(), body);
        assert_eq!(last, (body.len() as u64, body.len() as u64));
    }

    #[test]
    fn download_failure_names_the_status() {
        let base = serve(vec![(500, vec![], b"no".to_vec())]);
        let dir = tmp();
        let err = download_and_hash(&format!("{base}/a"), &nodepath::join(&[&p(&dir), "a.zip"]), None).unwrap_err();
        assert_eq!(err, "ダウンロードに失敗しました: HTTP 500");
    }

    #[test]
    fn plan_update_stops_before_the_network_when_a_bundle_is_inside() {
        let dir = tmp();
        fs::write(dir.path().join("package.json"), "{\"version\":\"0.2.0\"}").unwrap();
        let bundle = nodepath::join(&[&p(&dir), "my-notes"]);
        // Nothing listens here; a request would fail the test.
        let plan = plan_update_from("http://127.0.0.1:1", &p(&dir), &[&bundle], None, None).unwrap();
        assert_eq!(plan.verdict.action(), "refuse");
        assert!(plan.verdict.reason().contains("my-notes"));
        assert!(plan.release.is_none());
    }

    #[test]
    fn plan_update_decides_from_the_release_version_the_caller_read() {
        let dir = tmp();
        fs::write(dir.path().join("package.json"), "{\"version\":\"0.2.0\"}").unwrap();
        let digest = format!("sha256:{}", "a".repeat(64));
        let base = serve(vec![(200, vec![], release_json(Some(&digest), "http://h"))]);
        let plan = plan_update_from(&base, &p(&dir), &[], None, Some("0.3.0")).unwrap();
        assert_eq!(plan.verdict.action(), "update");
        assert_eq!(plan.release.unwrap().version.as_deref(), Some("0.3.0"));

        let base = serve(vec![(404, vec![], b"{}".to_vec())]);
        let plan = plan_update_from(&base, &p(&dir), &[], None, None).unwrap();
        assert_eq!(plan.verdict.reason(), "リリース情報を取得できませんでした。");
    }

    #[test]
    fn manifest_parsing_is_lenient_like_the_cast_it_replaces() {
        let m = parse_manifest("\u{feff}{\"version\":\"1.2.3\",\"builtAt\":\"t\",\"contains\":[\"a\",1]}").unwrap();
        assert_eq!(m.version.as_deref(), Some("1.2.3"));
        assert_eq!(m.contains, Some(vec!["a".to_string()]));
        assert_eq!(parse_manifest("null").unwrap().version, None);
        assert!(parse_manifest("{oops").is_none());
    }
}
