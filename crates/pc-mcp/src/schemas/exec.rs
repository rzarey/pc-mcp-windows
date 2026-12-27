//! Compact JSON schemas for local Linux PC command, Python, Git, and job-management tools.

use pc_core::{ComputerScope, SecurityProfile};
use serde_json::json;

use super::{ToolAnnotations, ToolDescriptor, ToolPolicy, ToolSpec, host_desc};

macro_rules! shell_run_desc {
    () => {{
        #[cfg(windows)]
        {
            concat!(
                "Run a PowerShell shell command inside a workspace on the user's local Windows PC",
                " with optional working directory, timeout, and background execution."
            )
        }
        #[cfg(not(windows))]
        {
            concat!(
                "Run a bash shell command inside a workspace on the user's local Linux PC",
                " with optional working directory, timeout, and background execution."
            )
        }
    }};
}

/// Returns execution, Python, Git, and background job management tool specifications.
#[must_use]
pub fn specs(enable_all_tools: bool) -> Vec<ToolSpec> {
    let exec_ann = ToolAnnotations {
        read_only_hint: false,
        destructive_hint: true,
        idempotent_hint: false,
        open_world_hint: true,
    };

    let mut tools = vec![
        ToolSpec {
            policy: ToolPolicy {
                name: "shell_run",
                required_profile: SecurityProfile::Standard,
                required_computer_scope: ComputerScope::Disabled,
                is_write: true,
                requires_desktop: false,
                requires_all_tools: false,
            },
            descriptor: ToolDescriptor {
                name: "shell_run",
                title: super::tool_title("shell_run"),
                description: shell_run_desc!(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "command": { "type": "string" },
                        "cwd": { "type": "string" },
                        "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 300 },
                        "max_output_bytes": { "type": "integer", "minimum": 1, "maximum": 262144 },
                        "background": { "type": "boolean" }
                    },
                    "required": ["command"],
                    "additionalProperties": false
                }),
                annotations: exec_ann.clone(),
            },
        },
        ToolSpec {
            policy: ToolPolicy {
                name: "python_run",
                required_profile: SecurityProfile::Standard,
                required_computer_scope: ComputerScope::Disabled,
                is_write: true,
                requires_desktop: false,
                requires_all_tools: false,
            },
            descriptor: ToolDescriptor {
                name: "python_run",
                title: super::tool_title("python_run"),
                description: host_desc!(
                    "Run a multi-line Python script via stdin on the user's ",
                    ", auto-detecting a workspace virtual environment."
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "code": { "type": "string" },
                        "cwd": { "type": "string" },
                        "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 300 },
                        "max_output_bytes": { "type": "integer", "minimum": 1, "maximum": 262144 }
                    },
                    "required": ["code"],
                    "additionalProperties": false
                }),
                annotations: exec_ann.clone(),
            },
        },
        ToolSpec {
            policy: ToolPolicy {
                name: "git",
                required_profile: SecurityProfile::ReadOnly,
                required_computer_scope: ComputerScope::Disabled,
                is_write: false,
                requires_desktop: false,
                requires_all_tools: false,
            },
            descriptor: ToolDescriptor {
                name: "git",
                title: super::tool_title("git"),
                description: host_desc!(
                    "Run a git subcommand directly in a workspace on the user's ",
                    " with output compaction and secret redaction."
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "args": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                        "cwd": { "type": "string" },
                        "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 300 },
                        "max_bytes": { "type": "integer", "minimum": 1, "maximum": 262144 }
                    },
                    "required": ["args"],
                    "additionalProperties": false
                }),
                annotations: exec_ann.clone(),
            },
        },
        ToolSpec {
            policy: ToolPolicy {
                name: "exec_manage",
                required_profile: SecurityProfile::ReadOnly,
                required_computer_scope: ComputerScope::Disabled,
                is_write: false,
                requires_desktop: false,
                requires_all_tools: false,
            },
            descriptor: ToolDescriptor {
                name: "exec_manage",
                title: super::tool_title("exec_manage"),
                description: host_desc!(
                    "List, poll incremental output, read trailing filtered lines, or cancel tracked background jobs on the user's ",
                    "."
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "poll", "tail", "cancel"] },
                        "job_id": { "type": "string" },
                        "stdout_offset": { "type": "integer", "minimum": 0 },
                        "stderr_offset": { "type": "integer", "minimum": 0 },
                        "max_bytes": { "type": "integer", "minimum": 1, "maximum": 262144 },
                        "lines": { "type": "integer", "minimum": 1, "maximum": 500 },
                        "filter": { "type": "string" }
                    },
                    "required": ["action"],
                    "additionalProperties": false
                }),
                annotations: ToolAnnotations {
                    read_only_hint: false,
                    destructive_hint: false,
                    idempotent_hint: false,
                    open_world_hint: false,
                },
            },
        },
    ];

    if enable_all_tools {
        tools.push(ToolSpec {
            policy: ToolPolicy {
                name: "exec_run",
                required_profile: SecurityProfile::Standard,
                required_computer_scope: ComputerScope::Disabled,
                is_write: true,
                requires_desktop: false,
                requires_all_tools: true,
            },
            descriptor: ToolDescriptor {
                name: "exec_run",
                title: super::tool_title("exec_run"),
                description: host_desc!(
                    "Run an allowlisted executable directly without a shell inside a workspace on the user's ",
                    "."
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "program": { "type": "string" },
                        "args": { "type": "array", "items": { "type": "string" } },
                        "cwd": { "type": "string" },
                        "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 300 },
                        "max_output_bytes": { "type": "integer", "minimum": 1, "maximum": 262144 },
                        "background": { "type": "boolean" },
                        "mutating": { "type": "boolean" }
                    },
                    "required": ["program"],
                    "additionalProperties": false
                }),
                annotations: exec_ann,
            },
        });

        tools.push(ToolSpec {
            policy: ToolPolicy {
                name: "workspace_diagnostics",
                required_profile: SecurityProfile::Standard,
                required_computer_scope: ComputerScope::Disabled,
                is_write: false,
                requires_desktop: false,
                requires_all_tools: true,
            },
            descriptor: ToolDescriptor {
                name: "workspace_diagnostics",
                title: super::tool_title("workspace_diagnostics"),
                description: host_desc!(
                    "Run auto-detected or explicit project diagnostics (cargo, tsc, python) inside a workspace on the user's ",
                    " and return structured errors and warnings."
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "cwd": { "type": "string" },
                        "tool": { "type": "string", "enum": ["auto", "cargo", "tsc", "python"] },
                        "timeout_secs": { "type": "integer", "minimum": 5, "maximum": 120 }
                    },
                    "additionalProperties": false
                }),
                annotations: ToolAnnotations {
                    read_only_hint: true,
                    destructive_hint: false,
                    idempotent_hint: true,
                    open_world_hint: false,
                },
            },
        });
    }

    tools
}
