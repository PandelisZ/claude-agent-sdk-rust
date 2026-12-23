use claude_code_sdk_rust::{
    create_sdk_mcp_server, create_sdk_mcp_server_with_version, delete_session,
    delete_session_via_store, fork_session, fork_session_via_store, get_session_info,
    get_session_info_from_store, get_session_messages, get_session_messages_from_store,
    get_subagent_messages, get_subagent_messages_from_store, initialize_server, list_sessions,
    list_sessions_from_store, list_subagents, list_subagents_from_store, query_messages,
    rename_session, rename_session_via_store, tag_session, tag_session_via_store,
    tool_with_annotations, ClaudeSDKClient, ContextUsageCategory, ContextUsageResponse,
    ForkSessionResult, ListSessionsOptions, LocalForkSessionResult, MCPToolAnnotations,
    McpServerInfo, McpServerStatus, McpStatusResponse, McpToolAnnotations, McpToolInfo,
    SDKSessionInfo, SDKSessionMessage, SdkMcpTool, SessionInfo, SessionMessage,
    SessionMutationOptions, SessionQueryOptions, SimpleMCPServer, StderrCallback, VERSION,
};

#[test]
fn session_helpers_are_exported_at_crate_root() {
    let _ = list_sessions;
    let _ = get_session_info;
    let _ = get_session_messages;
    let _ = list_subagents;
    let _ = get_subagent_messages;
    let _ = rename_session;
    let _ = tag_session;
    let _ = delete_session;
    let _ = fork_session;
    let _query_messages_future = query_messages("hello", None);
    let _server = initialize_server("server");
    let _annotated_tool = tool_with_annotations(
        "tool",
        "description",
        serde_json::json!({"type": "object"}),
        MCPToolAnnotations {
            title: None,
            read_only_hint: Some(true),
            destructive_hint: Some(false),
            idempotent_hint: Some(true),
            open_world_hint: Some(false),
            max_result_size_chars: None,
        },
        |_| Ok(Vec::<claude_code_sdk_rust::MCPContent>::new()),
    );
    let _sdk_server = create_sdk_mcp_server("sdk-server", Vec::new());
    let _versioned_sdk_server =
        create_sdk_mcp_server_with_version("sdk-server", "2.0.0", Vec::new());
    let http_config = claude_code_sdk_rust::mcp::MCPServerConfig::Http {
        url: "https://example.com/mcp".to_string(),
        headers: std::collections::HashMap::new(),
    };
    assert_eq!(serde_json::to_value(&http_config).unwrap()["type"], "http");
    let _ = list_sessions_from_store;
    let _ = get_session_info_from_store;
    let _ = get_session_messages_from_store;
    let _ = list_subagents_from_store;
    let _ = get_subagent_messages_from_store;
    let _ = rename_session_via_store;
    let _ = tag_session_via_store;
    let _ = delete_session_via_store;
    let _ = fork_session_via_store;
    let _ = std::mem::size_of::<ListSessionsOptions>();
    let _ = std::mem::size_of::<SessionQueryOptions>();
    let _ = std::mem::size_of::<SessionMutationOptions>();
    let _ = std::mem::size_of::<SessionInfo>();
    let _ = std::mem::size_of::<SessionMessage>();
    let _ = std::mem::size_of::<LocalForkSessionResult>();
    let _ = std::mem::size_of::<ForkSessionResult>();
    let _ = std::mem::size_of::<SDKSessionInfo>();
    let _ = std::mem::size_of::<SDKSessionMessage>();
    let _ = std::mem::size_of::<SimpleMCPServer>();
    let _ = std::mem::size_of::<SdkMcpTool>();
    let _ = std::mem::size_of::<StderrCallback>();
    let _ = std::mem::size_of::<ClaudeSDKClient>();
    let _ = std::mem::size_of::<McpServerStatus>();
    let _ = std::mem::size_of::<McpServerInfo>();
    let _ = std::mem::size_of::<McpStatusResponse>();
    let _ = std::mem::size_of::<McpToolInfo>();
    let status_annotations = McpToolAnnotations {
        read_only: Some(true),
        destructive: Some(false),
        open_world: Some(false),
    };
    let status_payload = serde_json::to_value(&status_annotations).unwrap();
    assert_eq!(status_payload["readOnly"], true);
    assert!(status_payload.get("read_only").is_none());
    let usage = ContextUsageResponse {
        categories: vec![ContextUsageCategory {
            name: "messages".to_string(),
            tokens: 12,
            color: "blue".to_string(),
            is_deferred: Some(false),
        }],
        total_tokens: 12,
        max_tokens: 200_000,
        raw_max_tokens: 200_000,
        percentage: 0.01,
        model: "claude-sonnet-4-5".to_string(),
        is_auto_compact_enabled: true,
        memory_files: Vec::new(),
        mcp_tools: Vec::new(),
        agents: Vec::new(),
        grid_rows: Vec::new(),
        auto_compact_threshold: Some(160_000),
        deferred_builtin_tools: Some(Vec::new()),
        system_tools: Some(Vec::new()),
        system_prompt_sections: Some(Vec::new()),
        slash_commands: Some(serde_json::json!({})),
        skills: Some(serde_json::json!({})),
    };
    assert_eq!(usage.categories[0].name, "messages");
    let payload = serde_json::to_value(&usage).unwrap();
    assert_eq!(payload["isAutoCompactEnabled"], true);
    assert_eq!(payload["deferredBuiltinTools"], serde_json::json!([]));
    assert!(!VERSION.is_empty());

    // task_updated lifecycle exports (upstream parity).
    let _ = std::mem::size_of::<claude_code_sdk_rust::TaskUpdatedMessage>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::TaskUpdatedStatus>();
    assert!(claude_code_sdk_rust::is_terminal_task_status("completed"));
    assert!(!claude_code_sdk_rust::is_terminal_task_status("running"));
    assert!(claude_code_sdk_rust::TERMINAL_TASK_STATUSES.contains(&"killed"));
}

#[test]
fn messages_workstream_types_are_exported_at_crate_root() {
    let _ = std::mem::size_of::<claude_code_sdk_rust::ConversationResetMessage>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::MessageOrigin>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::MessageOriginKind>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::TaskNotificationOriginSubkind>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SystemInitData>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SystemInitMcpServer>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SystemInitPlugin>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SystemInitPluginError>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::FastModeState>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::FastModeDisabledReason>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::ModelUsage>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::AssistantMessageError>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::ResultError>();
}

#[test]
fn hook_and_permission_types_are_exported_at_crate_root() {
    use claude_code_sdk_rust as sdk;
    let _ = std::any::type_name::<sdk::HookEffort>();
    let _ = std::any::type_name::<sdk::BackgroundTaskSummary>();
    let _ = std::any::type_name::<sdk::SessionCronSummary>();
    let _ = std::any::type_name::<sdk::HookEvent>();
    let _ = std::any::type_name::<sdk::HookOnFailure>();
    let _ = std::any::type_name::<sdk::HookSpecificOutput>();
    let _ = std::any::type_name::<sdk::PreToolUseHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::PostToolUseHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::PostToolUseFailureHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::UserPromptSubmitHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::UserPromptExpansionHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::SessionStartHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::NotificationHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::SubagentStartHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::PermissionRequestHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::PostToolBatchHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::StopHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::SubagentStopHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::PermissionDeniedHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::PreModelSwitchHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::PostModelSwitchHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::ElicitationHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::ElicitationResultHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::CwdChangedHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::FileChangedHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::WorktreeCreateHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::MessageDisplayHookSpecificOutput>();
    let _ = std::any::type_name::<sdk::HookJSONOutput>();
    let _ = std::any::type_name::<sdk::SyncHookJSONOutput>();
    let _ = std::any::type_name::<sdk::AsyncHookJSONOutput>();
    let _ = std::any::type_name::<sdk::PermissionBehavior>();
    let _ = std::any::type_name::<sdk::PermissionUpdateDestination>();
    let _ = std::any::type_name::<sdk::PermissionUpdateType>();
    let _ = std::any::type_name::<sdk::CanUseToolShadowedWarning>();
    let _ = sdk::can_use_tool_shadowed_warning;
}

#[test]
fn options_workstream_exports_are_at_crate_root() {
    let _ = std::mem::size_of::<claude_code_sdk_rust::SystemPromptCustom>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SystemPrompt>();
}

#[test]
fn fold_session_summary_is_exported_at_crate_root() {
    let _ = claude_code_sdk_rust::fold_session_summary;
}

#[test]
fn sdk_mcp_async_exports_are_present() {
    let _ = std::mem::size_of::<claude_code_sdk_rust::SdkMcpToolResult>();
    let _ = std::mem::size_of::<Option<std::sync::Arc<dyn claude_code_sdk_rust::SdkMcpServer>>>();
    let _ = claude_code_sdk_rust::async_tool("t", "d", serde_json::json!({}), |_| async {
        claude_code_sdk_rust::SdkMcpToolResult::text("ok")
    });
    let _ = claude_code_sdk_rust::async_tool_with_annotations(
        "t",
        "d",
        serde_json::json!({}),
        claude_code_sdk_rust::MCPToolAnnotations::new(),
        |_| async { claude_code_sdk_rust::SdkMcpToolResult::text("ok") },
    );
}

#[test]
fn types_workstream_exports_are_at_crate_root() {
    let _ = std::mem::size_of::<claude_code_sdk_rust::ThinkingDisplay>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::AgentEffort>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::PermissionUpdateMode>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxIgnoreViolations>();
    let _ = claude_code_sdk_rust::MirrorErrorMessage::SUBTYPE;
}

#[test]
fn upstream_v0_2_203_exports_are_at_crate_root() {
    let _ = std::mem::size_of::<claude_code_sdk_rust::SDKControlSetPermissionModeResponse>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxTlsTerminateConfig>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxFilesystemConfig>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxCredentialsConfig>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxCredentialFileEntry>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxCredentialEnvVarEntry>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxAwsPair>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxSigv4Config>();
    let _ = std::mem::size_of::<claude_code_sdk_rust::SandboxRipgrepConfig>();
}
