use std::io::{BufRead, Write};
use std::net::SocketAddr;

use pc_core::{ComputerScope, PcConfig, SecurityProfile};
use serde_json::{Value, json};

use crate::CliResult;
use crate::admin_ipc::{AdminClient, AdminStatusResponse};

pub const PANEL_RESOURCE_URI: &str = "ui://pc-mcp/control-panel.html";
pub const PANEL_MIME_TYPE: &str = "text/html;profile=mcp-app";
const PANEL_HTML: &str = include_str!("panel.html");
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Runs the pure-Rust MCP App UI stdio server (`pc panel`) for Antigravity Desktop.
pub fn run_panel(config: PcConfig, admin_addr: SocketAddr) -> CliResult<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|err| format!("panel stdin read failed: {err}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(reply) = handle_panel_jsonrpc(trimmed, &config, admin_addr) {
            let encoded = serde_json::to_string(&reply)
                .map_err(|err| format!("failed to serialize panel response: {err}"))?;
            writeln!(out, "{encoded}")
                .map_err(|err| format!("panel stdout write failed: {err}"))?;
            out.flush()
                .map_err(|err| format!("panel stdout flush failed: {err}"))?;
        }
    }
    Ok(())
}

/// Processes a single JSON-RPC 2.0 request line for `pc panel`.
/// Returns `None` for notifications (requests without an `id`).
pub fn handle_panel_jsonrpc(raw: &str, config: &PcConfig, admin_addr: SocketAddr) -> Option<Value> {
    let cleaned = raw.trim().trim_start_matches('\u{feff}');
    let req: Value = match serde_json::from_str(cleaned) {
        Ok(v) => v,
        Err(err) => {
            return Some(jsonrpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {err}"),
            ));
        }
    };

    let id = req.get("id")?.clone();
    let method = match req.get("method").and_then(Value::as_str) {
        Some(m) => m,
        None => {
            return Some(jsonrpc_error(id, -32600, "Invalid Request: missing method"));
        }
    };
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => {
            let negotiated = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(DEFAULT_PROTOCOL_VERSION);
            Some(jsonrpc_ok(
                id,
                json!({
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "pc-mcp-control",
                        "version": SERVER_VERSION
                    },
                    "instructions": "Local PC-MCP Control Panel for Antigravity Desktop. Call open_pc_control to open the interactive control panel."
                }),
            ))
        }
        "ping" => Some(jsonrpc_ok(id, json!({}))),
        "resources/list" => Some(jsonrpc_ok(
            id,
            json!({
                "resources": [
                    {
                        "uri": PANEL_RESOURCE_URI,
                        "name": "PC-MCP Control Panel",
                        "description": "Interactive control panel for pc-mcp daemon status, Tailscale Serve/Funnel exposure, OAuth pairing codes, write pause, and file checkpoints.",
                        "mimeType": PANEL_MIME_TYPE,
                        "_meta": {
                            "ui": { "prefersBorder": false }
                        }
                    }
                ]
            }),
        )),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            if uri != PANEL_RESOURCE_URI {
                return Some(jsonrpc_error(
                    id,
                    -32602,
                    &format!("Unknown resource URI: {uri}"),
                ));
            }
            Some(jsonrpc_ok(
                id,
                json!({
                    "contents": [
                        {
                            "uri": PANEL_RESOURCE_URI,
                            "mimeType": PANEL_MIME_TYPE,
                            "text": PANEL_HTML,
                            "_meta": {
                                "ui": { "prefersBorder": false }
                            }
                        }
                    ]
                }),
            ))
        }
        "tools/list" => Some(jsonrpc_ok(id, json!({ "tools": panel_tools() }))),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            Some(jsonrpc_ok(id, dispatch_panel_tool(name, &args, config, admin_addr)))
        }
        other => Some(jsonrpc_error(
            id,
            -32601,
            &format!("Method not found: {other}"),
        )),
    }
}

fn panel_tools() -> Value {
    json!([
        {
            "name": "open_pc_control",
            "title": "Open PC-MCP Control Panel",
            "description": "Open the PC-MCP Control MCP App panel in Antigravity Desktop to inspect daemon status, switch Tailscale Serve/Funnel, issue 2-minute pairing codes, pause writes, and restore file checkpoints.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": true,
                "openWorldHint": false
            },
            "_meta": {
                "ui": {
                    "resourceUri": PANEL_RESOURCE_URI
                },
                "com.google.antigravity/ui": {
                    "entrypoints": [
                        {
                            "type": "aux_pane",
                            "title": "PC-MCP Control",
                            "hideFloatingComposer": true
                        },
                        {
                            "type": "global",
                            "title": "PC-MCP Control"
                        }
                    ]
                }
            }
        },
        {
            "name": "pc_control_status",
            "title": "PC-MCP Daemon Status",
            "description": "Return current pc-mcp daemon status, Tailscale tunnel mode, workspaces, and recent file checkpoints.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": true,
                "openWorldHint": false
            }
        },
        {
            "name": "pc_control_tunnel",
            "title": "Switch Tailscale Tunnel Mode",
            "description": "Switch the running pc-mcp daemon between local only (off), private tailnet HTTPS (serve), and public HTTPS (funnel).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": {
                        "type": "string",
                        "enum": ["off", "serve", "funnel"],
                        "description": "Target exposure mode: off (local loopback), serve (tailnet only), or funnel (public HTTPS)."
                    }
                },
                "required": ["mode"],
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": false,
                "openWorldHint": false
            }
        },
        {
            "name": "pc_control_pair",
            "title": "Issue OAuth Pairing Code",
            "description": "Issue a single-use 2-minute Crockford Base32 pairing code on the running pc-mcp daemon.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "profile": {
                        "type": "string",
                        "enum": ["ro", "standard", "elevated"],
                        "description": "Maximum security profile ceiling (default: elevated)."
                    },
                    "computer": {
                        "type": "string",
                        "enum": ["off", "observe", "act"],
                        "description": "Maximum computer-use scope (default: act)."
                    }
                },
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": false,
                "openWorldHint": false
            }
        },
        {
            "name": "pc_control_writes",
            "title": "Pause or Resume Workspace Writes",
            "description": "Toggle the runtime writes_paused safety switch on the running pc-mcp daemon.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paused": {
                        "type": "boolean",
                        "description": "true to pause mutating writes, false to resume writes."
                    }
                },
                "required": ["paused"],
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": false,
                "openWorldHint": false
            }
        },
        {
            "name": "pc_control_checkpoint",
            "title": "Manage File Checkpoints",
            "description": "List, undo the latest file checkpoint, or restore a specific checkpoint ID on the running pc-mcp daemon.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "undo_latest", "restore"],
                        "description": "Action to perform."
                    },
                    "id": {
                        "type": "string",
                        "description": "Checkpoint ID when action is 'restore'."
                    }
                },
                "required": ["action"],
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": false,
                "openWorldHint": false
            }
        }
    ])
}

fn dispatch_panel_tool(
    name: &str,
    args: &Value,
    config: &PcConfig,
    admin_addr: SocketAddr,
) -> Value {
    match name {
        "open_pc_control" | "pc_control_status" => {
            let snap = build_panel_snapshot(config, admin_addr, None);
            let summary = summarize_snapshot(&snap);
            tool_result_ok(summary, snap)
        }
        "pc_control_tunnel" => {
            let mode = match args.get("mode").and_then(Value::as_str) {
                Some(m) if matches!(m, "off" | "serve" | "funnel") => m,
                _ => {
                    let snap = build_panel_snapshot(config, admin_addr, None);
                    return tool_result_err(
                        "Invalid tunnel mode; expected one of: off, serve, funnel.".to_string(),
                        snap,
                    );
                }
            };
            let result = AdminClient::new(admin_addr).and_then(|c| c.set_tunnel_mode(mode));
            let snap = build_panel_snapshot(config, admin_addr, None);
            match result {
                Ok(resp) => tool_result_ok(resp.message, snap),
                Err(err) => tool_result_err(err, snap),
            }
        }
        "pc_control_pair" => {
            let profile = match args
                .get("profile")
                .and_then(Value::as_str)
                .unwrap_or("elevated")
            {
                "ro" => SecurityProfile::ReadOnly,
                "standard" => SecurityProfile::Standard,
                _ => SecurityProfile::Elevated,
            };
            let computer = match args
                .get("computer")
                .and_then(Value::as_str)
                .unwrap_or("act")
            {
                "off" => ComputerScope::Disabled,
                "observe" => ComputerScope::Observe,
                _ => ComputerScope::Act,
            };
            match AdminClient::new(admin_addr).and_then(|c| c.pair(profile, computer)) {
                Ok(receipt) => {
                    let code = receipt
                        .get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let expires_at = receipt
                        .get("expires_at")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let snap = build_panel_snapshot(config, admin_addr, Some(receipt));
                    tool_result_ok(
                        format!("Issued 2-minute pairing code {code} (expires {expires_at})."),
                        snap,
                    )
                }
                Err(err) => {
                    let snap = build_panel_snapshot(config, admin_addr, None);
                    tool_result_err(err, snap)
                }
            }
        }
        "pc_control_writes" => {
            let Some(paused) = args.get("paused").and_then(Value::as_bool) else {
                let snap = build_panel_snapshot(config, admin_addr, None);
                return tool_result_err("Missing boolean 'paused' argument.".to_string(), snap);
            };
            let result =
                AdminClient::new(admin_addr).and_then(|c| c.set_switches(Some(paused), None));
            let snap = build_panel_snapshot(config, admin_addr, None);
            match result {
                Ok(resp) => {
                    let msg = if resp.writes_paused {
                        "Workspace writes paused."
                    } else {
                        "Workspace writes resumed."
                    };
                    tool_result_ok(msg.to_string(), snap)
                }
                Err(err) => tool_result_err(err, snap),
            }
        }
        "pc_control_checkpoint" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("list");
            match action {
                "list" => {
                    let snap = build_panel_snapshot(config, admin_addr, None);
                    tool_result_ok(summarize_snapshot(&snap), snap)
                }
                "undo_latest" => {
                    let result =
                        AdminClient::new(admin_addr).and_then(|c| c.undo_checkpoint(None));
                    let snap = build_panel_snapshot(config, admin_addr, None);
                    match result {
                        Ok(receipt) => tool_result_ok(
                            format!(
                                "Restored {}/{} from checkpoint {}.",
                                receipt.mount, receipt.rel_path, receipt.restored_checkpoint_id
                            ),
                            snap,
                        ),
                        Err(err) => tool_result_err(err, snap),
                    }
                }
                "restore" => {
                    let Some(id) = args
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        let snap = build_panel_snapshot(config, admin_addr, None);
                        return tool_result_err(
                            "Missing non-empty 'id' for checkpoint restore.".to_string(),
                            snap,
                        );
                    };
                    let result =
                        AdminClient::new(admin_addr).and_then(|c| c.undo_checkpoint(Some(id)));
                    let snap = build_panel_snapshot(config, admin_addr, None);
                    match result {
                        Ok(receipt) => tool_result_ok(
                            format!(
                                "Restored {}/{} from checkpoint {}.",
                                receipt.mount, receipt.rel_path, receipt.restored_checkpoint_id
                            ),
                            snap,
                        ),
                        Err(err) => tool_result_err(err, snap),
                    }
                }
                other => {
                    let snap = build_panel_snapshot(config, admin_addr, None);
                    tool_result_err(
                        format!(
                            "Unknown checkpoint action '{other}'; expected list, undo_latest, or restore."
                        ),
                        snap,
                    )
                }
            }
        }
        unknown => {
            let snap = build_panel_snapshot(config, admin_addr, None);
            tool_result_err(format!("Unknown panel tool: {unknown}"), snap)
        }
    }
}

fn build_panel_snapshot(
    config: &PcConfig,
    admin_addr: SocketAddr,
    pairing: Option<Value>,
) -> Value {
    let client_status: Option<(AdminClient, AdminStatusResponse)> = AdminClient::new(admin_addr)
        .ok()
        .and_then(|client| client.status().ok().map(|status| (client, status)));

    if let Some((client, status)) = client_status {
        let checkpoints = client
            .checkpoints()
            .map(|r| r.checkpoints)
            .unwrap_or_default();
        return json!({
            "daemon_running": true,
            "admin_addr": admin_addr.to_string(),
            "status": status,
            "checkpoints": checkpoints,
            "pairing": pairing
        });
    }

    let checkpoints = read_offline_checkpoints(config);
    json!({
        "daemon_running": false,
        "admin_addr": admin_addr.to_string(),
        "status": Value::Null,
        "checkpoints": checkpoints,
        "pairing": pairing
    })
}

fn read_offline_checkpoints(config: &PcConfig) -> Vec<pc_workspace::CheckpointInfo> {
    let manifests = config.data_dir.join("checkpoints").join("manifests");
    if !manifests.is_dir() {
        return Vec::new();
    }
    pc_workspace::CheckpointManager::new(config.data_dir.clone())
        .ok()
        .and_then(|mgr| mgr.list(30).ok())
        .unwrap_or_default()
}

fn summarize_snapshot(snap: &Value) -> String {
    let running = snap
        .get("daemon_running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let chk_count = snap
        .get("checkpoints")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if !running {
        return format!(
            "PC-MCP daemon is offline ({chk_count} checkpoint(s) on disk). Start with `pc up --tunnel tailscale`."
        );
    }
    let listen_mcp = snap
        .pointer("/status/listen_mcp")
        .and_then(Value::as_str)
        .unwrap_or("127.0.0.1:43871");
    let tunnel = snap
        .pointer("/status/tunnel_status")
        .and_then(Value::as_str)
        .unwrap_or("Standby");
    format!("PC-MCP daemon online at http://{listen_mcp}/mcp | tunnel: {tunnel} | checkpoints: {chk_count}")
}

fn tool_result_ok(text: String, structured: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "isError": false
    })
}

fn tool_result_err(text: String, structured: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "isError": true
    })
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    fn unused_loopback() -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1)
    }

    #[test]
    fn panel_initialize_and_resources_contract() -> CliResult<()> {
        let cfg = PcConfig::default();
        let addr = unused_loopback();

        let init = handle_panel_jsonrpc(
            "\u{feff}{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}",
            &cfg,
            addr,
        )
        .ok_or_else(|| "initialize must return a response".to_string())?;
        assert_eq!(init["result"]["serverInfo"]["name"], "pc-mcp-control");
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");

        let list = handle_panel_jsonrpc(
            r#"{"jsonrpc":"2.0","id":2,"method":"resources/list","params":{}}"#,
            &cfg,
            addr,
        )
        .ok_or_else(|| "resources/list must return a response".to_string())?;
        assert_eq!(list["result"]["resources"][0]["uri"], PANEL_RESOURCE_URI);
        assert_eq!(list["result"]["resources"][0]["mimeType"], PANEL_MIME_TYPE);

        let read = handle_panel_jsonrpc(
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"ui://pc-mcp/control-panel.html"}}"#,
            &cfg,
            addr,
        )
        .ok_or_else(|| "resources/read must return a response".to_string())?;
        let html = read["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or("");
        assert!(html.contains("ui/initialize"));
        assert!(!html.contains('\u{2014}'), "panel.html must not contain em dashes");
        Ok(())
    }

    #[test]
    fn panel_tools_list_includes_antigravity_entrypoints() -> CliResult<()> {
        let cfg = PcConfig::default();
        let resp = handle_panel_jsonrpc(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/list","params":{}}"#,
            &cfg,
            unused_loopback(),
        )
        .ok_or_else(|| "tools/list must return a response".to_string())?;
        let tools = resp["result"]["tools"]
            .as_array()
            .ok_or_else(|| "tools must be an array".to_string())?;
        assert_eq!(tools.len(), 6);
        let open = &tools[0];
        assert_eq!(open["name"], "open_pc_control");
        assert_eq!(open["_meta"]["ui"]["resourceUri"], PANEL_RESOURCE_URI);
        let entrypoints = &open["_meta"]["com.google.antigravity/ui"]["entrypoints"];
        assert_eq!(entrypoints[0]["type"], "aux_pane");
        assert_eq!(entrypoints[1]["type"], "global");
        Ok(())
    }

    #[test]
    fn panel_status_handles_offline_daemon_gracefully() -> CliResult<()> {
        let cfg = PcConfig::default();
        let resp = handle_panel_jsonrpc(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"pc_control_status","arguments":{}}}"#,
            &cfg,
            unused_loopback(),
        )
        .ok_or_else(|| "tools/call must return a response".to_string())?;
        assert_eq!(resp["result"]["isError"], false);
        assert_eq!(resp["result"]["structuredContent"]["daemon_running"], false);
        Ok(())
    }

    #[test]
    fn panel_notification_returns_none() {
        let cfg = PcConfig::default();
        let resp = handle_panel_jsonrpc(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#,
            &cfg,
            unused_loopback(),
        );
        assert!(resp.is_none());
    }
}
