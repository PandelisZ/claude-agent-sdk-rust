use crate::error::{ClaudeSDKError, Result};
use crate::types::{SettingSource, SkillsConfig};

use super::sandbox_settings::build_settings_value;
use super::transport::TransportOptions;

/// cmd.exe metacharacters, plus the quote character cmd.exe uses to toggle its
/// quoting state and "!", which expands like "%" under delayed expansion.
const CMD_EXE_METACHARACTERS: &str = "&|<>^%!\"";

fn serialize_cli_value<T: serde::Serialize>(value: &T) -> Result<String> {
    let value = serde_json::to_value(value)?;
    match value {
        serde_json::Value::String(s) => Ok(s),
        other => Ok(other.to_string()),
    }
}

fn serialize_setting_sources(sources: &[SettingSource]) -> Result<String> {
    sources
        .iter()
        .map(serialize_cli_value)
        .collect::<Result<Vec<_>>>()
        .map(|sources| sources.join(","))
}

/// Python `repr()` of a `str`, for error messages that quote values verbatim.
pub(crate) fn py_repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(value.len() + 2);
    out.push(quote);
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (0x7f..=0xa0).contains(&(c as u32)) => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python `str.isspace` (Rust's White_Space set plus the C0 separators).
fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn is_invalid_skill_char(c: char) -> bool {
    matches!(c, '(' | ')' | ',' | '\u{feff}')
        || (c as u32) <= 0x1f
        || (0x7f..=0x9f).contains(&(c as u32))
}

/// Reject skill names that cannot ride safely in a `Skill(name)` rule
/// (Python `_validate_skill_name`).
pub(crate) fn validate_skill_name(name: &str) -> Result<()> {
    let err = |message: String| Err(ClaudeSDKError::Other(message));
    let stripped = name.trim_matches(py_isspace);
    let repr = py_repr(name);
    if stripped.is_empty() {
        return err("Skill names must be non-empty strings".to_string());
    }
    if name != stripped {
        return err(format!(
            "Invalid skill name {repr}: leading or trailing whitespace can never match \u{2014} the Skill tool trims the invoked name."
        ));
    }
    if name.chars().any(is_invalid_skill_char) {
        return err(format!(
            "Invalid skill name {repr}: parentheses, commas, control characters, and byte-order marks are not allowed. Names match the skill's directory name, or 'plugin:skill' for plugin-qualified skills."
        ));
    }
    if name == "*" {
        return err(
            "Invalid skill name '*': use skills=\"all\" to enable every skill.".to_string(),
        );
    }
    if name.ends_with(":*") || name.ends_with(" *") {
        return err(format!(
            "Invalid skill name {repr}: wildcard-suffix names are not allowed; list each skill by its exact name."
        ));
    }
    if name.starts_with('/') {
        return err(format!(
            "Invalid skill name {repr}: skill names may not start with '/'. The skills option takes the canonical name, not the slash-command form."
        ));
    }
    if name.contains("\\\\") {
        return err(format!(
            "Invalid skill name {repr}: consecutive backslashes are not allowed \u{2014} the per-rule parser collapses them, so the rule would name a different skill."
        ));
    }
    if name.ends_with('\\') {
        return err(format!(
            "Invalid skill name {repr}: names may not end with an unpaired backslash."
        ));
    }
    Ok(())
}

/// Windows-only defense in depth: reject cmd.exe metacharacters in values
/// that commonly come from external input. `windows` is a parameter so the
/// logic is testable everywhere; callers pass `cfg!(windows)`.
pub(crate) fn reject_windows_cmd_metacharacters(
    option_name: &str,
    value: &str,
    windows: bool,
) -> Result<()> {
    if !windows {
        return Ok(());
    }
    let mut bad: Vec<char> = value
        .chars()
        .filter(|c| CMD_EXE_METACHARACTERS.contains(*c) || *c == '\r' || *c == '\n')
        .collect();
    bad.sort_unstable();
    bad.dedup();
    if bad.is_empty() {
        return Ok(());
    }
    let bad = bad
        .iter()
        .map(|c| py_repr(&c.to_string()))
        .collect::<Vec<_>>()
        .join(", ");
    Err(ClaudeSDKError::Other(format!(
        "{option_name} value {} contains characters that are unsafe to pass on a Windows command line: [{bad}]",
        py_repr(value)
    )))
}

fn effective_allowed_tools(options: &TransportOptions) -> Result<Vec<String>> {
    let mut allowed_tools = options.allowed_tools.clone();

    match &options.skills {
        Some(SkillsConfig::All) if !allowed_tools.iter().any(|tool| tool == "Skill") => {
            allowed_tools.push("Skill".to_string());
        }
        Some(SkillsConfig::Names(names)) => {
            for name in names {
                validate_skill_name(name)?;
                let pattern = format!("Skill({name})");
                if !allowed_tools.iter().any(|tool| tool == &pattern) {
                    allowed_tools.push(pattern);
                }
            }
        }
        Some(SkillsConfig::All) | None => {}
    }

    Ok(allowed_tools)
}

fn effective_setting_sources(options: &TransportOptions) -> Option<Vec<SettingSource>> {
    if let Some(sources) = &options.setting_sources {
        return Some(sources.clone());
    }

    options
        .skills
        .as_ref()
        .map(|_| vec![SettingSource::User, SettingSource::Project])
}

/// Python `str(float)`: integral values keep a trailing `.0`.
fn python_float_str(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e16 {
        format!("{value:.1}")
    } else {
        value.to_string()
    }
}

/// Push an option and its value as one `--flag=value` argument: everything
/// after the first `=` is the value, even when it is empty, begins with dashes
/// or looks like another option.
fn push_flag(args: &mut Vec<String>, flag: &str, value: impl AsRef<str>) {
    args.push(format!("{flag}={}", value.as_ref()));
}

/// Push an option and its value as two arguments, or as one if the value
/// begins with `-` and could be read as an option.
fn push_flag_and_value(args: &mut Vec<String>, flag: &str, value: impl Into<String>) {
    let value = value.into();
    if value.starts_with('-') {
        push_flag(args, flag, value);
    } else {
        args.push(flag.to_string());
        args.push(value);
    }
}

/// Build the CLI argv (without the executable), in the same order as the
/// Python SDK's `_build_command`.
///
/// Option values go out as one `--flag=value` argument, except the fixed
/// `stream-json` values and where a comment below says why not.
pub(crate) fn build_cli_args(options: &TransportOptions) -> Result<Vec<String>> {
    let windows = cfg!(windows);
    let mut args = vec![
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--verbose".to_string(),
    ];

    if let Some(ref file) = options.system_prompt_file {
        push_flag(&mut args, "--system-prompt-file", file.path.clone());
    } else if let Some(ref custom) = options.system_prompt_custom {
        push_flag(&mut args, "--system-prompt", custom.prompt.clone());
    } else if let Some(ref preset) = options.system_prompt_preset {
        if let Some(ref append) = preset.append {
            push_flag(&mut args, "--append-system-prompt", append.clone());
        }
    } else {
        let prompt = options.system_prompt.as_deref().unwrap_or("");
        push_flag(&mut args, "--system-prompt", prompt);
    }

    if options.tools_preset.is_some() {
        // Any preset object maps to the CLI's `default` tool set.
        push_flag(&mut args, "--tools", "default");
    } else if options.tools_set {
        push_flag(&mut args, "--tools", options.tools.join(","));
    }

    let allowed_tools = effective_allowed_tools(options)?;
    if !allowed_tools.is_empty() {
        push_flag(&mut args, "--allowedTools", allowed_tools.join(","));
    }

    if let Some(turns) = options.max_turns.filter(|turns| *turns != 0) {
        push_flag(&mut args, "--max-turns", turns.to_string());
    }

    if let Some(budget) = options.max_budget_usd {
        push_flag(&mut args, "--max-budget-usd", python_float_str(budget));
    }

    if !options.disallowed_tools.is_empty() {
        push_flag(
            &mut args,
            "--disallowedTools",
            options.disallowed_tools.join(","),
        );
    }

    if let Some(ref task_budget) = options.task_budget {
        push_flag(&mut args, "--task-budget", task_budget.total.to_string());
    }

    if let Some(model) = options.model.as_deref().filter(|v| !v.is_empty()) {
        push_flag(&mut args, "--model", model);
    }

    if let Some(fallback) = options.fallback_model.as_deref().filter(|v| !v.is_empty()) {
        push_flag(&mut args, "--fallback-model", fallback);
    }

    if !options.betas.is_empty() {
        let betas: Vec<String> = options
            .betas
            .iter()
            .map(serialize_cli_value)
            .collect::<Result<Vec<_>>>()?;
        push_flag(&mut args, "--betas", betas.join(","));
    }

    if let Some(name) = options
        .permission_prompt_tool_name
        .as_deref()
        .filter(|v| !v.is_empty())
    {
        push_flag(&mut args, "--permission-prompt-tool", name);
    }

    if let Some(mode) = options.permission_mode {
        push_flag(&mut args, "--permission-mode", serialize_cli_value(&mode)?);
    }

    // With a session store, the store decides what to continue: a session it
    // has was already rewritten to --resume. Otherwise start fresh, rather
    // than let the CLI continue a local transcript the store never saw.
    if options.continue_conversation && !options.session_store_enabled {
        args.push("--continue".to_string());
    }

    if let Some(resume) = options.resume.as_deref().filter(|v| !v.is_empty()) {
        reject_windows_cmd_metacharacters("resume", resume, windows)?;
        push_flag(&mut args, "--resume", resume);
    }

    if let Some(session_id) = options.session_id.as_deref().filter(|v| !v.is_empty()) {
        reject_windows_cmd_metacharacters("session_id", session_id, windows)?;
        push_flag(&mut args, "--session-id", session_id);
    }

    if let Some(settings) = build_settings_value(options)?.filter(|v| !v.is_empty()) {
        // Two arguments: Claude Code 2.0.69 and earlier ignore
        // "--settings=<value>". A value starting with "-" can only be a file
        // path, so "./" keeps the same file and stops it being read as an
        // option.
        args.push("--settings".to_string());
        args.push(if settings.starts_with('-') {
            format!("./{settings}")
        } else {
            settings
        });
    }

    for dir in &options.add_dirs {
        push_flag(&mut args, "--add-dir", dir.clone());
    }

    // In-process servers always reach the CLI, whichever way the external
    // servers were given: Python keeps both in one `mcp_servers` value, so
    // registering one never silently drops the other.
    let sdk_entries = || {
        options.sdk_mcp_servers.keys().map(|name| {
            (
                name.clone(),
                crate::types::MCPServerConfig::Sdk { name: name.clone() },
            )
        })
    };
    if let Some(config) = &options.mcp_servers_config {
        if !config.is_empty() {
            push_flag_and_value(&mut args, "--mcp-config", config.clone());
        }
        let sdk_map: std::collections::BTreeMap<_, _> = sdk_entries().collect();
        if !sdk_map.is_empty() {
            let mcp_config = serde_json::json!({ "mcpServers": sdk_map });
            push_flag_and_value(&mut args, "--mcp-config", mcp_config.to_string());
        }
    } else {
        let mut merged = options.mcp_servers.clone();
        for (name, config) in sdk_entries() {
            merged.entry(name).or_insert(config);
        }
        if !merged.is_empty() {
            let mcp_config = serde_json::json!({ "mcpServers": merged });
            push_flag_and_value(&mut args, "--mcp-config", mcp_config.to_string());
        }
    }

    if options.include_partial_messages {
        args.push("--include-partial-messages".to_string());
    }

    if options.include_hook_events {
        args.push("--include-hook-events".to_string());
    }

    if options.strict_mcp_config {
        args.push("--strict-mcp-config".to_string());
    }

    if options.fork_session {
        args.push("--fork-session".to_string());
    }

    if let Some(at) = options
        .resume_session_at
        .as_deref()
        .filter(|v| !v.is_empty())
    {
        reject_windows_cmd_metacharacters("resume_session_at", at, windows)?;
        push_flag(&mut args, "--resume-session-at", at);
    }

    // `is_some`, not truthiness: an empty string is forwarded so the CLI
    // rejects it instead of the SDK silently disarming the guard.
    if let Some(drops) = options.resume_drops_turn.as_deref() {
        reject_windows_cmd_metacharacters("resume_drops_turn", drops, windows)?;
        push_flag(&mut args, "--resume-drops-turn", drops);
    }

    if options.session_store_enabled {
        args.push("--session-mirror".to_string());
    }

    if let Some(setting_sources) = effective_setting_sources(options) {
        let setting_sources = serialize_setting_sources(&setting_sources)?;
        push_flag(&mut args, "--setting-sources", setting_sources);
    }

    for plugin in &options.plugins {
        if plugin.r#type != "local" {
            return Err(ClaudeSDKError::Other(format!(
                "Unsupported plugin type: {}",
                plugin.r#type
            )));
        }
        push_flag(&mut args, "--plugin-dir", plugin.path.clone());
    }

    for (flag, value) in &options.extra_args {
        if flag == "settings" && options.sandbox.is_some() {
            // Merged by build_settings_value; a second --settings flag would
            // replace its value.
            continue;
        }
        match value {
            None => args.push(format!("--{flag}")),
            // Two arguments unless dash-leading: extra_args may name a flag
            // declared without a value, and the CLI rejects "--flag=value"
            // for those.
            Some(value) => push_flag_and_value(&mut args, &format!("--{flag}"), value.clone()),
        }
    }

    if let Some(ref thinking) = options.thinking {
        match thinking.r#type {
            crate::types::ThinkingConfigType::Adaptive => {
                push_flag(&mut args, "--thinking", "adaptive");
            }
            crate::types::ThinkingConfigType::Enabled => {
                if let Some(tokens) = thinking.budget_tokens {
                    push_flag(&mut args, "--max-thinking-tokens", tokens.to_string());
                }
            }
            crate::types::ThinkingConfigType::Disabled => {
                push_flag(&mut args, "--thinking", "disabled");
            }
        }
        if thinking.r#type != crate::types::ThinkingConfigType::Disabled {
            if let Some(ref display) = thinking.display {
                push_flag(
                    &mut args,
                    "--thinking-display",
                    serialize_cli_value(display)?,
                );
            }
        }
    } else if let Some(tokens) = options.max_thinking_tokens {
        push_flag(&mut args, "--max-thinking-tokens", tokens.to_string());
    }

    if let Some(effort) = options.effort {
        push_flag(&mut args, "--effort", effort.as_cli());
    }

    if let Some(ref output_format) = options.output_format {
        if output_format.get("type").and_then(|v| v.as_str()) == Some("json_schema") {
            if let Some(schema) = output_format.get("schema") {
                push_flag(&mut args, "--json-schema", schema.to_string());
            }
        }
    }

    args.push("--input-format".to_string());
    args.push("stream-json".to_string());

    Ok(args)
}

/// Whether to pass `--await-initialize`: on a resume with a bundled CLI known
/// to accept it.
///
/// On a resume, the CLI can rerun a tool call that a hook deferred before it
/// reads `initialize`, which registers the hooks; the flag makes it read
/// `initialize` first. A CLI too old for the flag exits on it, so other CLIs
/// never get it (pass it through `extra_args` if yours supports it). It is
/// left off with `sdk-url`, which the CLI refuses to combine with it.
pub(crate) fn should_await_initialize(
    options: &TransportOptions,
    bundled_cli_supports_it: bool,
) -> bool {
    // A key can hold its value too, as in `sdk-url=<url>`.
    let has_extra = |names: &[&str]| {
        options
            .extra_args
            .iter()
            .any(|(flag, _)| names.contains(&flag.split('=').next().unwrap_or_default()))
    };
    let resumes = options.resume.as_deref().is_some_and(|v| !v.is_empty())
        || options.continue_conversation
        || has_extra(&["resume", "continue", "from-pr"]);
    bundled_cli_supports_it && resumes && !has_extra(&["sdk-url", "await-initialize"])
}
