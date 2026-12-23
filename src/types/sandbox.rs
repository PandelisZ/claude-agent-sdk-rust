//! Sandbox settings (Python `SandboxSettings` and the types nested in it).
//!
//! They limit what sandboxed Bash commands may read, write and reach. Claude
//! Code's own tools (Read, Edit, WebFetch) follow permission rules instead.

use serde::{Deserialize, Serialize};

/// TLS termination for the sandbox's network proxy. Omit both paths to have
/// the sandbox generate a certificate for the session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxTlsTerminateConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ca_cert_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ca_key_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxNetworkConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_domains: Option<Vec<String>>,
    /// Always blocked, even if matched by `allowed_domains`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub denied_domains: Option<Vec<String>>,
    /// Deny hosts not in `allowed_domains` instead of prompting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strict_allowlist: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_managed_domains_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_unix_sockets: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_all_unix_sockets: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_local_binding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_mach_lookup: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_proxy_port: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub socks_proxy_port: Option<i32>,
    /// Experimental. Lets the sandbox's proxy see HTTPS request bodies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_terminate: Option<SandboxTlsTerminateConfig>,
}

/// Filesystem access for sandboxed commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxFilesystemConfig {
    /// Extra writable paths, combined with paths from Edit allow rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_write: Option<Vec<String>>,
    /// Combined with paths from Edit deny rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deny_write: Option<Vec<String>>,
    /// Combined with paths from Read deny rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deny_read: Option<Vec<String>>,
    /// Paths inside `deny_read` that may be read again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_read: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_managed_read_paths_only: Option<bool>,
    /// macOS and Linux only: turn off filesystem isolation (and with it
    /// `deny_read` and credential file denies) but keep network isolation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
}

/// How a credential is protected from sandboxed commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxCredentialMode {
    /// Block reads of the file, or unset the variable.
    Deny,
    /// Show a placeholder that the proxy swaps for the real value on the way
    /// out. For files on macOS and Windows this works like `Deny`.
    Mask,
}

/// What to do when `extract` matches nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxExtractNoMatch {
    /// Leave the credential as it is (the default).
    Warn,
    Deny,
    /// Stop at sandbox setup.
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxCredentialDecode {
    /// Mask JSON Web Tokens.
    Jwt,
}

/// A credential file or directory to protect. Every field after `mode`
/// applies to [`SandboxCredentialMode::Mask`] only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxCredentialFileEntry {
    pub path: String,
    pub mode: SandboxCredentialMode,
    /// Regex whose first group marks each value to mask, instead of masking
    /// the whole file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extract: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_extract_no_match: Option<SandboxExtractNoMatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode: Option<SandboxCredentialDecode>,
    /// Token claims to mask instead of the whole token. Requires `decode`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask_claims: Option<Vec<String>>,
    /// Also mask copies of each value found elsewhere in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask_duplicates: Option<bool>,
    /// Hosts the real value is sent to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inject_hosts: Option<Vec<String>>,
}

impl SandboxCredentialFileEntry {
    pub fn new(path: impl Into<String>, mode: SandboxCredentialMode) -> Self {
        Self {
            path: path.into(),
            mode,
            extract: None,
            on_extract_no_match: None,
            decode: None,
            mask_claims: None,
            mask_duplicates: None,
            inject_hosts: None,
        }
    }
}

/// An environment variable to protect. Every field after `mode` applies to
/// [`SandboxCredentialMode::Mask`] only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxCredentialEnvVarEntry {
    pub name: String,
    pub mode: SandboxCredentialMode,
    /// Regex whose first group marks each value to mask, instead of masking
    /// the whole value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extract: Option<String>,
    /// With `decode`, only `Warn` is accepted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_extract_no_match: Option<SandboxExtractNoMatch>,
    /// Cannot be combined with `extract`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode: Option<SandboxCredentialDecode>,
    /// Token claims to mask instead of the whole token. Requires `decode`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask_claims: Option<Vec<String>>,
    /// Hosts the real value is sent to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inject_hosts: Option<Vec<String>>,
}

impl SandboxCredentialEnvVarEntry {
    pub fn new(name: impl Into<String>, mode: SandboxCredentialMode) -> Self {
        Self {
            name: name.into(),
            mode,
            extract: None,
            on_extract_no_match: None,
            decode: None,
            mask_claims: None,
            inject_hosts: None,
        }
    }
}

/// Masked environment variables that together hold one AWS credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxAwsPair {
    pub access_key_id_var: String,
    pub secret_access_key_var: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_token_var: Option<String>,
}

/// What to do with an AWS request the proxy cannot re-sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxSigv4Policy {
    /// Refuse the request (the default).
    Deny,
    /// Forward it without re-signing.
    Passthrough,
}

/// How to handle AWS requests the proxy cannot re-sign.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxSigv4Config {
    /// Streaming uploads with per-chunk signatures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub streaming: Option<SandboxSigv4Policy>,
    /// Presigned URLs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presigned: Option<SandboxSigv4Policy>,
    /// SigV4A asymmetric signatures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sigv4a: Option<SandboxSigv4Policy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxCredentialsPreset {
    /// Keep sandboxed commands from reading well-known credential stores,
    /// such as `~/.ssh` and `~/.aws` (the default).
    Standard,
    None,
}

/// Credentials to hide from sandboxed commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxCredentialsConfig {
    /// Needs Claude Code 2.1.341 or later.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<SandboxCredentialsPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<SandboxCredentialFileEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env_vars: Option<Vec<SandboxCredentialEnvVarEntry>>,
    /// Allow the real value to be sent over plain HTTP.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_plaintext_inject: Option<bool>,
    /// For AWS credentials in variables other than the standard ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aws_pairs: Option<Vec<SandboxAwsPair>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sigv4: Option<SandboxSigv4Config>,
}

/// A custom ripgrep command.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxRipgrepConfig {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
}

/// Sandbox violations to leave unreported (Python `SandboxIgnoreViolations`,
/// `dict[str, list[str]]`).
///
/// Maps a command pattern to a list of strings. A violation is left
/// unreported when the command's text contains the pattern and the
/// violation's text contains one of the strings. The pattern `"*"` matches
/// every command. Both checks are plain substring matches, not globs.
///
/// Example: `{"*": ["/etc/hosts"]}` leaves violations that mention
/// `/etc/hosts` unreported for every command. This only affects which
/// violations are reported, not what the sandbox blocks.
pub type SandboxIgnoreViolations = std::collections::BTreeMap<String, Vec<String>>;

/// The sandbox Claude Code runs Bash commands in. When the settings also have
/// a `sandbox` block the two are combined; see
/// [`crate::ClaudeAgentOptions::sandbox`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Exit with an error at startup when the sandbox is enabled but cannot
    /// start, instead of running commands unsandboxed with a warning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fail_if_unavailable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_allow_bash_if_sandboxed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_commands: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_unsandboxed_commands: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<SandboxNetworkConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filesystem: Option<SandboxFilesystemConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credentials: Option<SandboxCredentialsConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_violations: Option<SandboxIgnoreViolations>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_weaker_nested_sandbox: Option<bool>,
    /// macOS only: allow access to the trustd service, which some tools need
    /// to check TLS certificates through a custom proxy. Reduces security.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_weaker_network_isolation: Option<bool>,
    /// macOS only: allow sending Apple Events, which lets commands launch
    /// other applications outside the sandbox.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_apple_events: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ripgrep: Option<SandboxRipgrepConfig>,
}
