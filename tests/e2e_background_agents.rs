//! Live checks of the upstream v0.2.203 features against a real CLI.

use claude_code_sdk_rust::{
    ClaudeAgentClient, ClaudeAgentOptions, Message, PermissionMode, SandboxFilesystemConfig,
    SandboxSettings,
};
use futures::StreamExt;
use std::time::Duration;

const MODEL: &str = "claude-haiku-4-5-20251001";

/// The text of every result in the next response.
async fn results(client: &ClaudeAgentClient) -> Vec<String> {
    let mut results = Vec::new();
    let mut stream = client.receive_response();
    while let Some(message) = tokio::time::timeout(Duration::from_secs(240), stream.next())
        .await
        .expect("the response should end")
    {
        if let Message::ResultMsg { result, .. } = message.expect("message") {
            results.push(result.unwrap_or_default());
        }
    }
    results
}

#[tokio::test]
#[ignore = "requires Claude CLI authentication and may incur API usage"]
async fn real_cli_response_waits_for_a_background_agent() {
    let options = ClaudeAgentOptions::builder()
        .model(MODEL)
        .permission_mode(PermissionMode::BypassPermissions)
        .setting_sources(Vec::new())
        .strict_mcp_config(true)
        .wait_for_background_agents(true)
        .build();
    let mut client = ClaudeAgentClient::new(options).unwrap();
    client.connect().await.unwrap();
    client
        .query(
            "Use the Agent tool once with run_in_background set to true and this prompt: \
             'Run the shell command `sleep 8 && echo heron-42` in the foreground and reply with \
             its output.' Right after launching it, end your turn by replying LAUNCHED. When the \
             agent finishes, reply with exactly what it reported.",
        )
        .await
        .unwrap();
    let first = results(&client).await;
    assert!(first.len() >= 2, "{first:?}");
    assert!(first.last().unwrap().contains("heron-42"), "{first:?}");

    // Nothing is left over for the next prompt.
    client.query("Reply with exactly: pong").await.unwrap();
    let second = results(&client).await;
    assert_eq!(second.len(), 1, "{second:?}");
    assert!(second[0].contains("pong"), "{second:?}");
    client.disconnect().await.unwrap();
}

#[tokio::test]
#[ignore = "requires Claude CLI authentication and may incur API usage"]
async fn real_cli_reports_the_permission_mode_in_effect() {
    let options = ClaudeAgentOptions::builder()
        .model(MODEL)
        .setting_sources(Vec::new())
        .build();
    let mut client = ClaudeAgentClient::new(options).unwrap();
    client.connect().await.unwrap();
    for mode in [PermissionMode::Plan, PermissionMode::Default] {
        let current = client.set_permission_mode(mode).await.unwrap();
        assert_eq!(current.map(|current| current.mode), Some(mode));
    }
    client.disconnect().await.unwrap();
}

/// The merged settings reach the CLI: a sandboxed command cannot read a path
/// the option denies, although the settings allow it.
#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires Claude CLI authentication and may incur API usage"]
async fn real_cli_sandbox_option_wins_over_settings() {
    let dir = std::env::temp_dir().join(format!("claude-rust-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("secret")).unwrap();
    let dir = std::fs::canonicalize(dir).unwrap();
    let secret = dir.join("secret/value.txt");
    std::fs::write(&secret, "osprey-17").unwrap();
    std::fs::write(dir.join("open.txt"), "plover-23").unwrap();
    std::fs::write(
        dir.join("app.json"),
        serde_json::json!({"sandbox": {"filesystem": {"disabled": true, "allowRead": [secret]}}})
            .to_string(),
    )
    .unwrap();
    let options = ClaudeAgentOptions::builder()
        .model(MODEL)
        .cwd(dir.to_string_lossy())
        .settings("app.json")
        .setting_sources(Vec::new())
        .permission_mode(PermissionMode::BypassPermissions)
        .sandbox(SandboxSettings {
            enabled: Some(true),
            fail_if_unavailable: Some(true),
            allow_unsandboxed_commands: Some(false),
            filesystem: Some(SandboxFilesystemConfig {
                deny_read: Some(vec![dir.join("secret").to_string_lossy().into_owned()]),
                ..Default::default()
            }),
            ..Default::default()
        })
        .build();
    let mut client = ClaudeAgentClient::new(options).unwrap();
    client.connect().await.unwrap();
    client
        .query(
            "Run exactly this with the Bash tool, once: `cat open.txt; cat secret/value.txt`. \
             Then repeat its full output, including errors.",
        )
        .await
        .unwrap();
    let messages = format!("{:?}", client.collect_response().await.unwrap());
    client.disconnect().await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(messages.contains("plover-23"), "{messages}");
    assert!(!messages.contains("osprey-17"), "{messages}");
}
