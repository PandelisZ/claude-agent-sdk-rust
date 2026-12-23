//! Ports `tests/test_transport_sandbox.py` and
//! `tests/test_transport_settings_file.py`.

use super::*;
use crate::types::{ClaudeAgentOptions, SandboxSettings};
use serde_json::json;

/// A fresh directory, removed on drop, with symlinks resolved.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("claude-rust-sandbox-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(std::fs::canonicalize(dir).unwrap())
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn option(value: Value) -> SandboxSettings {
    serde_json::from_value(value).expect("sandbox option")
}

fn build(options: ClaudeAgentOptions) -> Result<Option<String>> {
    build_settings_value(&TransportOptions::from(&options))
}

fn sent(options: ClaudeAgentOptions) -> Value {
    serde_json::from_str(&build(options).unwrap().unwrap()).unwrap()
}

/// The sandbox block sent when both settings and the option are set.
fn merged(inline: Value, sandbox: Value) -> Value {
    let options = ClaudeAgentOptions::builder()
        .settings(json!({ "sandbox": inline }).to_string())
        .sandbox(option(sandbox))
        .build();
    sent(options)["sandbox"].clone()
}

/// Write `content` to app.json in `dir` and return what is sent for it.
fn sent_file(dir: &TempDir, content: &Value, sandbox: Value) -> Value {
    sent_file_with(dir, content, sandbox, |options| options)
}

fn sent_file_with(
    dir: &TempDir,
    content: &Value,
    sandbox: Value,
    configure: impl Fn(ClaudeAgentOptions) -> ClaudeAgentOptions,
) -> Value {
    std::fs::write(dir.path("app.json"), content.to_string()).unwrap();
    let options = ClaudeAgentOptions::builder()
        .cwd(dir.0.to_string_lossy())
        .settings("app.json")
        .sandbox(option(sandbox))
        .build();
    sent(configure(options))
}

#[test]
fn option_merges_over_the_settings_block() {
    assert_eq!(
        merged(
            json!({
                "enabled": false,
                "allowUnsandboxedCommands": false,
                "excludedCommands": ["docker", "git"],
                "network": {"allowedDomains": ["a.example"], "allowLocalBinding": true},
                "filesystem": {"allowWrite": ["/a"]},
                "ignoreViolations": {"*": ["/x"], "npm": ["/old"]},
                "ripgrep": {"command": "/opt/rg", "args": ["--hidden"]},
            }),
            json!({
                "enabled": true,
                "excludedCommands": ["git"],
                "network": {"allowedDomains": ["b.example"]},
                "ignoreViolations": {"npm": ["/y"]},
                "ripgrep": {"command": "/usr/bin/rg"},
            }),
        ),
        json!({
            "enabled": true,
            "allowUnsandboxedCommands": false,
            "excludedCommands": ["git"],
            "network": {"allowedDomains": ["b.example"], "allowLocalBinding": true},
            "filesystem": {"allowWrite": ["/a"]},
            "ignoreViolations": {"*": ["/x"], "npm": ["/y"]},
            "ripgrep": {"command": "/usr/bin/rg"},
        })
    );
    let tls = merged(
        json!({"network": {"tlsTerminate": {"caCertPath": "/a.pem", "caKeyPath": "/a.key"}}}),
        json!({"network": {"tlsTerminate": {"caCertPath": "/b.pem"}}}),
    );
    assert_eq!(
        tls["network"]["tlsTerminate"],
        json!({"caCertPath": "/b.pem"})
    );
    for inline in [json!(null), json!("on"), json!(["enabled"]), json!(1)] {
        assert_eq!(
            merged(inline, json!({"enabled": true})),
            json!({"enabled": true})
        );
    }
}

#[test]
fn restriction_lists_are_combined() {
    let file = json!({"path": "~/.netrc", "mode": "deny"});
    let result = merged(
        json!({
            "filesystem": {"denyRead": ["~/.ssh", "~/.aws"], "denyWrite": ["/etc"]},
            "network": {"deniedDomains": ["bad.example", "old.example"]},
            "credentials": {"files": [file], "envVars": [{"name": "TOKEN", "mode": "deny"}]},
        }),
        json!({
            "filesystem": {"denyRead": ["~/.aws", "~/.gnupg"], "denyWrite": ["/usr"]},
            "network": {"deniedDomains": ["bad.example", "worse.example"]},
            "credentials": {"files": [file], "envVars": [{"name": "KEY", "mode": "mask"}]},
        }),
    );
    assert_eq!(
        result,
        json!({
            "filesystem": {
                "denyRead": ["~/.ssh", "~/.aws", "~/.gnupg"],
                "denyWrite": ["/etc", "/usr"],
            },
            "network": {"deniedDomains": ["bad.example", "old.example", "worse.example"]},
            "credentials": {
                "files": [file, file],
                "envVars": [{"name": "TOKEN", "mode": "deny"}, {"name": "KEY", "mode": "mask"}],
            },
        })
    );
    let not_a_list = merged(
        json!({"filesystem": {"denyRead": "~/.ssh"}}),
        json!({"filesystem": {"denyRead": ["~/.aws"]}}),
    );
    assert_eq!(not_a_list["filesystem"]["denyRead"], json!(["~/.aws"]));
}

#[test]
fn settings_cannot_turn_off_filesystem_isolation_the_option_configures() {
    let inline = json!({"filesystem": {"disabled": true, "allowWrite": ["/tmp"]}});
    for configures in [
        json!({"filesystem": {"denyRead": ["~/.ssh"]}}),
        json!({"filesystem": {}}),
        json!({"credentials": {"files": [{"path": "~/.netrc", "mode": "deny"}]}}),
        json!({"credentials": {"files": [{"path": "~/.aws", "mode": "mask"}]}}),
        json!({"credentials": {"preset": "standard"}}),
    ] {
        let filesystem = merged(inline.clone(), configures.clone())["filesystem"].clone();
        assert_eq!(filesystem.get("disabled"), None, "{configures}");
        assert_eq!(filesystem["allowWrite"], json!(["/tmp"]));
    }
    for leaves_alone in [
        json!({"enabled": true}),
        json!({"network": {"allowedDomains": ["example.com"]}}),
        json!({"credentials": {"files": []}}),
        json!({"credentials": {"preset": "none"}}),
        json!({"credentials": {"envVars": [{"name": "TOKEN", "mode": "deny"}]}}),
    ] {
        let result = merged(inline.clone(), leaves_alone.clone());
        assert_eq!(result["filesystem"]["disabled"], true, "{leaves_alone}");
    }
    for value in [true, false] {
        let result = merged(
            inline.clone(),
            json!({"filesystem": {"disabled": value, "denyRead": ["~/.ssh"]}}),
        );
        assert_eq!(result["filesystem"]["disabled"], value);
    }
}

#[test]
fn settings_allow_read_cannot_reopen_an_option_deny_read() {
    let home = dirs::home_dir().unwrap();
    let inside_home = home.join("p/x/a").to_string_lossy().into_owned();
    let cases: &[(&str, &str, bool)] = &[
        ("~/p/x", "~/p/x", false),
        ("~/p/x/", &inside_home, false),
        ("~/p/x/**", "~/p/x/a/**", false),
        ("/p/x", "/p/y/../x/a", false),
        ("/p/x", " /P/X/a", false),
        ("/p/x", "../../p/x/a", false),
        ("/p/x", "./a", false),
        #[cfg(unix)]
        ("/p/x", "//p/x/a", false),
        ("/p/x", "/p/*", false),
        ("/p/x", "/p/*/a", false),
        ("/p/x", "/p/x/*.md", false),
        ("/", "/p", false),
        ("~/p/x", "~/p", true),
        ("~/p/x", "~/p/**", true),
        ("~/p/x", "~/p/x-old", true),
        ("~/p/x", "~/q/*.md", true),
    ];
    for (deny, allow, kept) in cases {
        let result = merged(
            json!({"filesystem": {"allowRead": [allow]}}),
            json!({"filesystem": {"denyRead": [deny]}}),
        );
        let expected = if *kept { json!([allow]) } else { json!([]) };
        assert_eq!(
            result["filesystem"]["allowRead"], expected,
            "deny {deny}, allow {allow}"
        );
    }
    let own = merged(
        json!({"filesystem": {"allowRead": ["~/p/b"]}}),
        json!({"filesystem": {"denyRead": ["~/p"], "allowRead": ["~/p/a"]}}),
    );
    assert_eq!(own["filesystem"]["allowRead"], json!(["~/p/a"]));
}

#[test]
fn tilde_is_the_home_set_in_env() {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let allow = "/env-home/p/a";
    let options = ClaudeAgentOptions::builder()
        .settings(json!({"sandbox": {"filesystem": {"allowRead": [allow]}}}).to_string())
        .sandbox(option(json!({"filesystem": {"denyRead": ["~/p"]}})))
        .env_var(variable, "/env-home")
        .build();
    assert_eq!(
        sent(options)["sandbox"]["filesystem"]["allowRead"],
        json!([])
    );
}

#[test]
fn settings_proxy_ports_are_dropped_when_the_option_limits_domains() {
    let inline = json!({"network": {"httpProxyPort": 8080, "socksProxyPort": 1080}});
    for limits in [
        json!({"allowedDomains": []}),
        json!({"deniedDomains": ["bad.example"]}),
        json!({"strictAllowlist": true}),
    ] {
        let result = merged(inline.clone(), json!({"network": limits}));
        assert_eq!(result["network"], limits);
    }
    for other in [
        json!({"allowLocalBinding": true}),
        json!({"strictAllowlist": false}),
        json!({"deniedDomains": []}),
    ] {
        let result = merged(inline.clone(), json!({"network": other}));
        assert_eq!(result["network"]["httpProxyPort"], 8080, "{other}");
        assert_eq!(result["network"]["socksProxyPort"], 1080, "{other}");
    }
    let own = json!({"allowedDomains": ["example.com"], "httpProxyPort": 9090});
    let result = merged(inline, json!({"network": own}));
    assert_eq!(result["network"]["httpProxyPort"], 9090);
    assert_eq!(result["network"].get("socksProxyPort"), None);
}

#[test]
fn a_settings_file_is_protected() {
    let dir = TempDir::new();
    let file = dir.path("app.json");
    let result = sent_file(
        &dir,
        &json!({
            "permissions": {"ask": ["Bash"]},
            "sandbox": {"filesystem": {"denyWrite": ["/a"]}},
        }),
        json!({"filesystem": {"denyWrite": ["/b"]}}),
    );
    let rule = format!("Edit({})", path_rule(Path::new(&file)));
    assert_eq!(
        result,
        json!({
            "permissions": {"ask": ["Bash", rule]},
            "sandbox": {"filesystem": {"denyWrite": ["/a", "/b", file]}},
        })
    );
    // Null counts as missing; a value of another type is left for Claude
    // Code to report.
    let null = sent_file(&dir, &json!({"permissions": null}), json!({}));
    assert_eq!(null["permissions"]["ask"], json!([rule]));
    for (pointer, content) in [
        ("/permissions", json!({"permissions": ["Bash"]})),
        ("/permissions/ask", json!({"permissions": {"ask": "Bash"}})),
        ("/sandbox", json!({"sandbox": {"filesystem": []}})),
        (
            "/sandbox/filesystem",
            json!({"sandbox": {"filesystem": {"denyWrite": "/a"}}}),
        ),
    ] {
        let result = sent_file(&dir, &content, json!({}));
        assert_eq!(result.pointer(pointer), content.pointer(pointer));
    }
}

#[test]
fn bypass_mode_gets_no_ask_rule() {
    let dir = TempDir::new();
    let bypass = Some(PermissionMode::BypassPermissions);
    let extra = |flag: &str, value: Option<&str>| vec![(flag.into(), value.map(String::from))];
    let cases = [
        (json!({}), bypass, vec![], false),
        (
            json!({}),
            None,
            extra("dangerously-skip-permissions", None),
            false,
        ),
        (
            json!({}),
            None,
            extra("permission-mode", Some("bypassPermissions")),
            false,
        ),
        (
            json!({"defaultMode": "bypassPermissions"}),
            None,
            vec![],
            false,
        ),
        (
            json!({"defaultMode": "bypassPermissions"}),
            Some(PermissionMode::AcceptEdits),
            vec![],
            true,
        ),
        (
            json!({}),
            bypass,
            extra("permission-mode", Some("acceptEdits")),
            true,
        ),
    ];
    for (index, (permissions, mode, extra_args, asks)) in cases.into_iter().enumerate() {
        let result = sent_file_with(
            &dir,
            &json!({ "permissions": permissions }),
            json!({}),
            |mut options| {
                options.permission_mode = mode;
                options.extra_args = extra_args.clone();
                options
            },
        );
        let has_ask = result["permissions"].get("ask").is_some();
        assert_eq!(has_ask, asks, "case {index}");
        assert_eq!(
            result["sandbox"]["filesystem"]["denyWrite"],
            json!([dir.path("app.json")])
        );
    }
}

#[test]
fn rule_paths_are_escaped() {
    assert_eq!(rule_path("/a b/c.json", false), "//a b/c.json");
    assert_eq!(rule_path("/[a]/*/(b", false), r"//[[]a]/\\*/\(b");
    assert_eq!(
        rule_path(r"C:\a (x86)\b.json", true),
        r"C:/a \(x86\)/b.json"
    );
}

#[test]
fn relative_paths_start_from_the_settings_file() {
    let dir = TempDir::new();
    let sep = std::path::MAIN_SEPARATOR;
    let folder = dir.0.to_string_lossy();
    let base = path_rule(&dir.0);
    let kept_paths = json!(["/a", "//a", "~", " ~/a", folder, 1]);
    let kept_rules = json!([
        "Read(//a)",
        "Read(~/a)",
        "Read(./a)",
        "Read",
        "Bash(/ls)",
        1
    ]);
    let result = sent_file(
        &dir,
        &json!({
            "permissions": {"allow": ["Edit(/a/**)"], "ask": ["Read(/b)"], "deny": kept_rules},
            "sandbox": {
                "filesystem": {"allowRead": ["a"], "allowWrite": [".."], "denyRead": kept_paths},
                "credentials": {"files": [{"path": "c", "mode": "deny"}]},
            },
        }),
        json!({}),
    );
    assert_eq!(
        result["permissions"]["allow"],
        json!([format!("Edit({base}/a/**)")])
    );
    assert_eq!(
        result["permissions"]["ask"][0],
        json!(format!("Read({base}/b)"))
    );
    assert_eq!(result["permissions"]["deny"], kept_rules);
    let filesystem = &result["sandbox"]["filesystem"];
    assert_eq!(filesystem["allowRead"], json!([format!("{folder}{sep}a")]));
    assert_eq!(
        filesystem["allowWrite"],
        json!([format!("{folder}{sep}..")])
    );
    assert_eq!(filesystem["denyRead"], kept_paths);
    assert_eq!(
        result["sandbox"]["credentials"]["files"][0]["path"],
        json!(format!("{folder}{sep}c"))
    );
    assert_eq!(absolute_path(r"%APPDATA%\x", &dir.0, true), None);
    assert_eq!(absolute_path(r"~\a", &dir.0, true), None);
}

#[test]
fn relative_allows_are_dropped_when_the_option_denies_reads() {
    let dir = TempDir::new();
    let result = sent_file(
        &dir,
        &json!({
            "permissions": {"allow": ["Edit(/a)", "Bash"], "deny": ["Read(/b)"]},
            "sandbox": {"filesystem": {"allowRead": ["a"], "allowWrite": ["a", "/c"]}},
        }),
        json!({"filesystem": {"denyRead": ["/d"]}}),
    );
    assert_eq!(result["permissions"]["allow"], json!(["Bash"]));
    assert_eq!(
        result["permissions"]["deny"],
        json!([format!("Read({}/b)", path_rule(&dir.0))])
    );
    assert_eq!(result["sandbox"]["filesystem"]["allowRead"], json!([]));
    assert_eq!(result["sandbox"]["filesystem"]["allowWrite"], json!(["/c"]));
}

#[cfg(unix)]
#[test]
fn a_linked_settings_file_is_followed() {
    let dir = TempDir::new();
    let real = dir.0.join("real");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(real.join("b.json"), dir.path("app.json")).unwrap();
    let result = sent_file(
        &dir,
        &json!({"sandbox": {"filesystem": {"denyRead": ["a"]}}}),
        json!({}),
    );
    let filesystem = &result["sandbox"]["filesystem"];
    assert_eq!(filesystem["denyRead"], json!([dir.path("real/a")]));
    assert_eq!(filesystem["denyWrite"], json!([dir.path("real/b.json")]));
}

#[test]
fn extra_args_settings_stand_in_for_unset_settings() {
    let command = |options: ClaudeAgentOptions| {
        crate::internal::cli_args::build_cli_args(&TransportOptions::from(&options)).unwrap()
    };
    let settings = |args: &[String]| {
        assert_eq!(
            args.iter().filter(|a| a.starts_with("--settings")).count(),
            1
        );
        let at = args.iter().position(|a| a == "--settings").unwrap();
        serde_json::from_str::<Value>(&args[at + 1]).unwrap()
    };
    let enabled = || option(json!({"enabled": true}));
    let extra = r#"{"model": "b", "sandbox": {"enabled": false}}"#;

    let from_extra = || {
        ClaudeAgentOptions::builder()
            .extra_arg("settings", Some(extra.to_string()))
            .sandbox(enabled())
    };
    assert_eq!(
        settings(&command(from_extra().build())),
        json!({"model": "b", "sandbox": {"enabled": true}})
    );
    assert_eq!(
        settings(&command(from_extra().settings(r#"{"model": "a"}"#).build())),
        json!({"model": "a", "sandbox": {"enabled": true}})
    );
    let valueless = ClaudeAgentOptions::builder()
        .extra_arg("settings", None)
        .sandbox(enabled())
        .build();
    assert_eq!(
        settings(&command(valueless)),
        json!({"sandbox": {"enabled": true}})
    );
}

#[test]
fn settings_errors_fail_closed_without_quoting_inline_json() {
    let error = |settings: &str| {
        let options = ClaudeAgentOptions::builder()
            .settings(settings)
            .sandbox(option(json!({"enabled": true})))
            .build();
        build(options).unwrap_err().to_string()
    };
    let missing = error("/missing/settings.json");
    assert!(missing.contains("Failed to load settings: "), "{missing}");
    assert!(missing.contains("/missing/settings.json"), "{missing}");
    let malformed = error(r#"{"env": {"TOKEN": "hunter2"}"#.trim_end_matches('}'));
    assert!(malformed.contains("Failed to load settings: "));
    assert!(!malformed.contains("hunter2"), "{malformed}");

    let dir = TempDir::new();
    for content in ["[1, 2]", "\"text\"", "1", "null"] {
        std::fs::write(dir.path("app.json"), content).unwrap();
        let message = error(&dir.path("app.json"));
        assert!(
            message.contains("must contain a JSON object"),
            "{content}: {message}"
        );
    }
}
