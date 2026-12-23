//! The `--settings` value when the `sandbox` option is set: the caller's
//! settings with the option merged into their `sandbox` block (Python
//! `_build_settings_value` and its helpers in `subprocess_cli.py`).
//!
//! The rules here are security relevant: a value from the settings must never
//! undo a limit the option sets.

use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::error::{CLIConnectionError, Result};
use crate::internal::cli_args::py_repr;
use crate::internal::transport::TransportOptions;
use crate::sessions::paths::realpath;
use crate::sessions::sanitize::py_strip;
use crate::types::PermissionMode;

type JsonMap = Map<String, Value>;

/// Lists the option adds to instead of replacing. Combining any other list
/// (an allow-list, `excludedCommands`) would allow, exempt or hide more than
/// the option chose.
const COMBINED_LISTS: [&str; 5] = [
    "filesystem.denyRead",
    "filesystem.denyWrite",
    "network.deniedDomains",
    "credentials.files",
    "credentials.envVars",
];

/// Objects the option replaces whole: mixing halves from two places would run
/// one side's command with the other's arguments, or pair one side's
/// certificate with the other's key.
const REPLACED_WHOLE: [&str; 2] = ["ripgrep", "network.tlsTerminate"];

/// `base` followed by `option`, dropping repeated strings.
fn combine_lists(base: &[Value], option: &[Value]) -> Vec<Value> {
    let mut combined: Vec<Value> = Vec::with_capacity(base.len() + option.len());
    for entry in base.iter().chain(option) {
        if entry.is_string() && combined.contains(entry) {
            continue;
        }
        combined.push(entry.clone());
    }
    combined
}

fn merge_block(base: Option<&Value>, option: &JsonMap, path: &str) -> JsonMap {
    let mut merged = base.and_then(Value::as_object).cloned().unwrap_or_default();
    for (key, value) in option {
        let key_path = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let new_value = match (merged.get(key), value) {
            (Some(Value::Array(existing)), Value::Array(added))
                if COMBINED_LISTS.contains(&key_path.as_str()) =>
            {
                Value::Array(combine_lists(existing, added))
            }
            (Some(existing @ Value::Object(_)), Value::Object(added))
                if !REPLACED_WHOLE.contains(&key_path.as_str()) =>
            {
                Value::Object(merge_block(Some(existing), added, &key_path))
            }
            _ => value.clone(),
        };
        merged.insert(key.clone(), new_value);
    }
    merged
}

/// Lexical `os.path.normpath`, with leading slashes collapsed to one.
fn normalize(path: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) => {}
                _ => out.push(".."),
            },
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// A sandbox path made normal and lowercase, without `~` or a last `/**`.
fn comparable_path(path: &str, home: &str) -> String {
    let path = py_strip(path);
    let is_sep = |c: char| c == '/' || c == '\\';
    let expanded = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(is_sep) => format!("{home}{rest}"),
        _ => path.to_string(),
    };
    let folder = match expanded.strip_suffix("**") {
        Some(rest) if rest.ends_with(is_sep) => format!("{}/", &rest[..rest.len() - 1]),
        _ => expanded,
    };
    normalize(&folder).to_string_lossy().to_lowercase()
}

/// Whether Claude Code would let `allowed` re-open one of `denied_paths`: a
/// path at or inside a denied one, or a wildcard that may match something
/// there. A relative path counts too, because Claude Code reads it from a
/// temporary folder.
fn reopens_any(allowed: &str, denied_paths: &[String]) -> bool {
    let folder = match allowed.find(['*', '?', '[']) {
        Some(wildcard) => {
            let end = allowed[..wildcard].rfind(['/', '\\']).map_or(0, |i| i + 1);
            &allowed[..end]
        }
        None => allowed,
    };
    denied_paths.iter().any(|denied| {
        !Path::new(allowed).has_root()
            || Path::new(folder).starts_with(denied)
            || (folder != allowed && Path::new(denied).starts_with(folder))
    })
}

/// Combine the settings' `sandbox` block with the option. `home` is what `~`
/// stands for.
fn merge_sandbox(base: Option<&Value>, option: &JsonMap, home: &str) -> JsonMap {
    let mut merged = merge_block(base, option, "");

    let option_filesystem = option.get("filesystem").and_then(Value::as_object);
    let credentials = option.get("credentials");
    // Entries with mode "mask" count too: Claude Code denies reads instead
    // when it can't mask the path.
    let configures_filesystem = option.contains_key("filesystem")
        || credentials.is_some_and(|c| {
            c.get("preset").and_then(Value::as_str) == Some("standard")
                || c.get("files")
                    .and_then(Value::as_array)
                    .is_some_and(|files| !files.is_empty())
        });
    if let Some(filesystem) = merged.get_mut("filesystem").and_then(Value::as_object_mut) {
        // Claude Code would otherwise turn off filesystem isolation.
        if configures_filesystem
            && !option_filesystem.is_some_and(|f| f.contains_key("disabled"))
            && filesystem.get("disabled") == Some(&Value::Bool(true))
        {
            filesystem.shift_remove("disabled");
        }
        if let Some(option_filesystem) = option_filesystem {
            if let (false, Some(deny_read), Some(Value::Array(allow_read))) = (
                option_filesystem.contains_key("allowRead"),
                option_filesystem.get("denyRead").and_then(Value::as_array),
                filesystem.get_mut("allowRead"),
            ) {
                let denied: Vec<String> = deny_read
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|path| comparable_path(path, home))
                    .collect();
                allow_read.retain(|entry| {
                    entry
                        .as_str()
                        .is_none_or(|path| !reopens_any(&comparable_path(path, home), &denied))
                });
            }
        }
    }

    if let (Some(option_network), Some(network)) = (
        option.get("network").and_then(Value::as_object),
        merged.get_mut("network").and_then(Value::as_object_mut),
    ) {
        // Traffic to the settings' own proxy would otherwise skip these lists.
        let limits_domains = option_network.contains_key("allowedDomains")
            || option_network
                .get("deniedDomains")
                .and_then(Value::as_array)
                .is_some_and(|denied| !denied.is_empty())
            || option_network.get("strictAllowlist") == Some(&Value::Bool(true));
        if limits_domains {
            for port in ["httpProxyPort", "socksProxyPort"] {
                if !option_network.contains_key(port) {
                    network.shift_remove(port);
                }
            }
        }
    }
    merged
}

/// Spell an absolute path as permission rules do: `//home/a`, or `C:/a` on
/// Windows.
fn rule_path(path: &str, windows: bool) -> String {
    let posix = if windows {
        path.replace('\\', "/")
    } else {
        path.to_string()
    };
    let posix = match posix.trim_start_matches('/') {
        rest if rest.len() < posix.len() => format!("//{rest}"),
        _ => posix,
    };
    // Escaped once for the gitignore-style pattern, then for the Tool(...)
    // around it.
    let mut out = String::with_capacity(posix.len());
    for c in posix.chars() {
        match c {
            '\\' => out.push_str(r"\\\\"),
            '*' => out.push_str(r"\\*"),
            '[' => out.push_str("[[]"),
            '(' => out.push_str(r"\("),
            ')' => out.push_str(r"\)"),
            c => out.push(c),
        }
    }
    out
}

fn path_rule(path: &Path) -> String {
    rule_path(&path.to_string_lossy(), cfg!(windows))
}

/// Append to the list at `parents` + `key`, creating what is missing or null.
/// Adds nothing if a value on the way has another type: Claude Code reports
/// that.
fn append_setting(settings: &mut JsonMap, parents: &[&str], key: &str, entry: String) {
    let mut node = settings;
    for parent in parents {
        let child = node.entry(*parent).or_insert(Value::Null);
        if child.is_null() {
            *child = Value::Object(Map::new());
        }
        let Some(child) = child.as_object_mut() else {
            return;
        };
        node = child;
    }
    let list = node.entry(key).or_insert(Value::Null);
    if list.is_null() {
        *list = Value::Array(Vec::new());
    }
    if let Some(list) = list.as_array_mut() {
        list.push(Value::String(entry));
    }
}

fn starts_in_bypass_mode(settings: &JsonMap, options: &TransportOptions) -> bool {
    let flag = |name: &str| options.extra_args.iter().find(|(flag, _)| flag == name);
    if flag("dangerously-skip-permissions").is_some() {
        return true;
    }
    let bypass = PermissionMode::BypassPermissions.as_str();
    if let Some((_, Some(mode))) = flag("permission-mode") {
        if !mode.is_empty() {
            return mode == bypass;
        }
    }
    if let Some(mode) = options.permission_mode {
        return mode == PermissionMode::BypassPermissions;
    }
    settings
        .get("permissions")
        .and_then(|permissions| permissions.get("defaultMode"))
        .and_then(Value::as_str)
        == Some(bypass)
}

/// Keep sandboxed commands from writing the settings file, and require
/// approval to edit it. Claude Code does this itself only when it is given
/// the file's path.
fn protect_settings_file(settings: &mut JsonMap, file: &Path, options: &TransportOptions) {
    append_setting(
        settings,
        &["sandbox", "filesystem"],
        "denyWrite",
        file.to_string_lossy().into_owned(),
    );
    // An ask rule would also apply in bypassPermissions mode, where Claude
    // Code doesn't require approval.
    if !starts_in_bypass_mode(settings, options) {
        let rule = format!("Edit({})", path_rule(file));
        append_setting(settings, &["permissions"], "ask", rule);
    }
}

/// `path` from `folder`, or `None` if it does not start from there.
fn absolute_path(path: &str, folder: &Path, windows: bool) -> Option<String> {
    static WINDOWS_VARIABLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^%\w+%").expect("valid regex"));
    let stripped = py_strip(path);
    let anchored = matches!(
        Path::new(stripped).components().next(),
        Some(Component::Prefix(_) | Component::RootDir)
    );
    // Claude Code expands a leading ~, and on Windows variables like %APPDATA%.
    let expanded = stripped.strip_prefix('~').is_some_and(|rest| {
        rest.is_empty() || rest.starts_with('/') || (windows && rest.starts_with('\\'))
    }) || (windows && WINDOWS_VARIABLE.is_match(stripped));
    if anchored || expanded {
        return None;
    }
    Some(format!(
        "{}{}{stripped}",
        folder.to_string_lossy(),
        std::path::MAIN_SEPARATOR
    ))
}

/// In a rule, `/a` starts from the settings file's folder, and `//a` is
/// absolute.
fn absolute_rule(rule: &str, folder: &Path) -> Option<String> {
    ["Read(", "Edit("].iter().find_map(|tool| {
        let rest = rule.strip_prefix(tool)?;
        (rest.starts_with('/') && !rest.starts_with("//"))
            .then(|| format!("{tool}{}{rest}", path_rule(folder)))
    })
}

/// Rewrite the paths that are relative to a settings file's folder: in
/// settings sent as JSON text, Claude Code resolves them from a temporary
/// folder. Those that allow access are dropped when the option denies reads:
/// made absolute, one could reach a denied path through a link unseen.
fn make_paths_absolute(settings: &mut JsonMap, folder: &Path, option: &JsonMap) {
    let drop_allows = option
        .get("filesystem")
        .and_then(|filesystem| filesystem.get("denyRead"))
        .and_then(Value::as_array)
        .is_some_and(|deny_read| !deny_read.is_empty());
    let rewrite =
        |list: Option<&mut Value>, allows: bool, absolute: &dyn Fn(&str) -> Option<String>| {
            let Some(list) = list.and_then(Value::as_array_mut) else {
                return;
            };
            if drop_allows && allows {
                list.retain(|entry| entry.as_str().and_then(absolute).is_none());
                return;
            }
            for entry in list {
                if let Some(path) = entry.as_str().and_then(absolute) {
                    *entry = Value::String(path);
                }
            }
        };
    let path = |entry: &str| absolute_path(entry, folder, cfg!(windows));
    let rule = |entry: &str| absolute_rule(entry, folder);

    if let Some(sandbox) = settings.get_mut("sandbox") {
        if let Some(filesystem) = sandbox.get_mut("filesystem") {
            for key in ["allowRead", "allowWrite", "denyRead", "denyWrite"] {
                rewrite(filesystem.get_mut(key), key.starts_with("allow"), &path);
            }
        }
        let files = sandbox
            .get_mut("credentials")
            .and_then(|credentials| credentials.get_mut("files"))
            .and_then(Value::as_array_mut);
        for file in files.into_iter().flatten() {
            if let Some(entry) = file.get_mut("path") {
                if let Some(absolute) = entry.as_str().and_then(path) {
                    *entry = Value::String(absolute);
                }
            }
        }
    }
    if let Some(permissions) = settings.get_mut("permissions") {
        for key in ["allow", "ask", "deny"] {
            rewrite(permissions.get_mut(key), key == "allow", &rule);
        }
    }
}

/// Parse the caller's settings. A path is read as the CLI reads it: relative
/// to `cwd`, with or without a BOM; its resolved location is returned too.
fn load_settings(
    settings: &str,
    cwd: Option<&str>,
) -> std::result::Result<(JsonMap, Option<PathBuf>), String> {
    let settings = py_strip(settings);
    if settings.starts_with('{') && settings.ends_with('}') {
        return serde_json::from_str(settings)
            .map(|parsed| (parsed, None))
            .map_err(|e| e.to_string());
    }
    let path = Path::new(cwd.unwrap_or("")).join(settings);
    let quoted = py_repr(&path.to_string_lossy());
    let text = std::fs::read_to_string(&path).map_err(|e| {
        if settings.contains('{') {
            // Probably malformed inline JSON, which can hold secrets: don't
            // quote it as the file name.
            e.to_string()
        } else {
            format!("{e}: {quoted}")
        }
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match serde_json::from_str(text).map_err(|e| e.to_string())? {
        Value::Object(parsed) => Ok((parsed, Some(realpath(&path)))),
        _ => Err(format!("{quoted} must contain a JSON object")),
    }
}

fn home_folder(options: &TransportOptions) -> String {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    options
        .env
        .get(variable)
        .filter(|home| !home.is_empty())
        .cloned()
        .or_else(|| dirs::home_dir().map(|home| home.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "~".to_string())
}

/// Build the `--settings` value, merging the sandbox option in if set.
///
/// Settings that can't be loaded fail closed: launching without them would
/// drop the caller's permission rules and hooks. With `sandbox` set, the
/// `settings` extra arg stands in for an unset `settings`; it must not be
/// sent as well, since Claude Code reads only the last `--settings` flag.
pub(crate) fn build_settings_value(options: &TransportOptions) -> Result<Option<String>> {
    let Some(sandbox) = &options.sandbox else {
        return Ok(options.settings.clone());
    };
    let Value::Object(option) = serde_json::to_value(sandbox)? else {
        unreachable!("SandboxSettings serializes to an object");
    };
    let source = options.settings.as_deref().or_else(|| {
        options
            .extra_args
            .iter()
            .find(|(flag, _)| flag == "settings")
            .and_then(|(_, value)| value.as_deref())
    });
    let (mut settings, file) = match source {
        Some(source) => load_settings(source, options.cwd.as_deref())
            .map_err(|e| CLIConnectionError::new(format!("Failed to load settings: {e}")))?,
        None => (Map::new(), None),
    };
    if let Some(folder) = file.as_deref().and_then(Path::parent) {
        make_paths_absolute(&mut settings, folder, &option);
    }
    let merged = merge_sandbox(settings.get("sandbox"), &option, &home_folder(options));
    settings.insert("sandbox".to_string(), Value::Object(merged));
    if let Some(file) = &file {
        protect_settings_file(&mut settings, file, options);
    }
    Ok(Some(Value::Object(settings).to_string()))
}

#[cfg(test)]
#[path = "sandbox_settings_tests.rs"]
mod tests;
