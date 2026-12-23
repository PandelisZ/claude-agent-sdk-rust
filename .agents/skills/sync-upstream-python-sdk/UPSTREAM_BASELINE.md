# Upstream Sync Baseline

State file for the `sync-upstream-python-sdk` skill. Records the last upstream
commit of `anthropics/claude-agent-sdk-python` that this Rust crate was synced
to. Update both fields after each successful sync pass.

version: v0.2.203
commit: 8ef4c7ce82db1ae0b3dd26178c5fcdc32a01a57b

## Sync log

<!-- Newest first. One line per sync: date - upstream version (commit) - notes. -->
- 2026-12-23 - v0.2.203 (8ef4c7c) - wait_for_background_agents,
  ask_when_auto_mode_cannot_check, sandbox types and settings merge, equals-form
  argv, set_permission_mode result, store-resume credential entry, deferred-tool
  resume, long-path session matching, fork compactMetadata. Skipped as
  Python-only: TypedDict schema markers, asyncio cancellation shielding, bundled
  CLI bumps. Difference: --await-initialize also needs a `claude.version` file
  beside the bundled CLI (2.1.337+). Crate v0.6.0 (breaking). Audit: 0 NEW.
- 2026-11-26 - v0.2.189 (6c1b03f) - Full-surface parity pass (119 audited gaps
  across messages/errors, hooks/permissions, options/argv/transport, control
  protocol/client/query, sessions/store, SDK MCP). Background runtime router,
  streaming receive API, ResultError, ConversationResetMessage, MessageOrigin,
  SystemInitData, typed hook outputs, on_failure, client_app, verbatim_prompts,
  forward_subagent_text, resume_session_at, async SDK MCP tools, Python-shaped
  session helpers. Released as crate v0.5.0 (breaking). Audit: 0 NEW / 0 deferred.
- 2026-06-22 - v0.2.106 (a56450b) - Burned down deferred backlog: ported typed
  `EffortLevel`, `ServerToolName` (forward-compatible `Other` fallback), and the
  full typed hook input/output surface (`HookInput` + per-event inputs and
  hook-specific outputs). Breaking: `effort` and `ServerToolUse.name` are now
  typed enums. Released as crate v0.3.0. Audit clean: 0 NEW / 0 deferred.
- 2026-06-22 - v0.2.106 (a56450b) - Initial parity audit. Ported `task_updated`
  lifecycle message: `TaskUpdatedMessage`, `TaskUpdatedStatus`,
  `TERMINAL_TASK_STATUSES`, `is_terminal_task_status`, parser dispatch + wire
  tests. Deferred candidate gaps (represented generically today, not yet typed):
  `EffortLevel` int form; typed `ServerToolName` discriminator and generic
  `ServerToolResultBlock` tag; typed `ThinkingDisplay`; per-event typed hook
  inputs (`PreToolUseHookInput`, etc.); `McpSdkServerConfig` alias.
