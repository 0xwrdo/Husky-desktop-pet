//! MCP stdio client for configured local servers with concurrent startup,
//! schema/argument sanitization for local 7B/8B LLMs, and automatic reconnect.
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::task::JoinSet;
use tokio::time::{timeout, Duration};

const PROTOCOL_VERSION: &str = "2025-11-25";

#[derive(Default, Deserialize)]
struct ConfigFile {
    #[serde(default, rename = "mcpServers")]
    servers: HashMap<String, ServerConfig>,
}

#[derive(Clone, Deserialize)]
struct ServerConfig {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: HashMap<String, String>,
    #[serde(default)]
    disabled: bool,
}

struct McpServer {
    name: String,
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

#[derive(Clone)]
struct ToolBinding {
    public_name: String,
    server_name: String,
    remote_name: String,
    description: String,
    input_schema: Value,
}

#[derive(Default)]
pub struct McpManager {
    configs: HashMap<String, ServerConfig>,
    servers: HashMap<String, McpServer>,
    tools: Vec<ToolBinding>,
    pub startup_notes: Vec<String>,
}

impl McpManager {
    pub async fn from_config() -> Self {
        let Some(path) = resolve_config_path() else {
            return Self::default();
        };
        let config_text = match tokio::fs::read_to_string(&path).await {
            Ok(text) => text,
            Err(error) => {
                return Self {
                    startup_notes: vec![format!(
                        "Couldn't read MCP config {}: {error}",
                        path.display()
                    )],
                    ..Self::default()
                };
            }
        };
        let config: ConfigFile = match serde_json::from_str(&config_text) {
            Ok(config) => config,
            Err(error) => {
                return Self {
                    startup_notes: vec![format!(
                        "Invalid MCP config {}: {error}",
                        path.display()
                    )],
                    ..Self::default()
                };
            }
        };

        let mut manager = Self::default();
        let mut join_set = JoinSet::new();
        for (name, cfg) in config.servers {
            if cfg.disabled {
                continue;
            }
            manager.configs.insert(name.clone(), cfg.clone());
            join_set.spawn(async move {
                let res = McpServer::connect(&name, cfg).await;
                (name, res)
            });
        }

        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((name, Ok((server, bindings)))) => {
                    manager.tools.extend(bindings);
                    manager.servers.insert(name, server);
                }
                Ok((name, Err(error))) => {
                    manager
                        .startup_notes
                        .push(format!("MCP server '{name}' didn't start: {error}"));
                }
                Err(error) => {
                    manager
                        .startup_notes
                        .push(format!("MCP server startup task failed: {error}"));
                }
            }
        }
        manager
            .tools
            .sort_by(|a, b| a.public_name.cmp(&b.public_name));
        manager
    }

    pub fn summary(&self) -> String {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for tool in &self.tools {
            *counts.entry(tool.server_name.as_str()).or_insert(0) += 1;
        }
        if counts.is_empty() {
            return "none connected".to_string();
        }
        let mut parts: Vec<String> = counts
            .into_iter()
            .map(|(name, n)| format!("{name} ({n} tools)"))
            .collect();
        parts.sort();
        parts.join(", ")
    }

    pub fn tool_definitions(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.public_name,
                        "description": tool.description,
                        "parameters": tool.input_schema
                    }
                })
            })
            .collect()
    }

    pub async fn call(&mut self, public_name: &str, arguments: Value) -> Option<String> {
        let binding = self
            .tools
            .iter()
            .find(|tool| tool.public_name == public_name)?
            .clone();
        let clean_args = sanitize_arguments(arguments);
        let params = json!({
            "name": binding.remote_name,
            "arguments": clean_args,
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": PROTOCOL_VERSION,
                "io.modelcontextprotocol/clientInfo": {"name": "desktop-dog-helper", "version": "0.1.0"}
            }
        });

        let mut response = {
            let Some(server) = self.servers.get_mut(&binding.server_name) else {
                return Some(format!(
                    "MCP server '{}' is not connected.",
                    binding.server_name
                ));
            };
            timeout(Duration::from_secs(60), server.request("tools/call", params.clone())).await
        };

        // If the child process exited or broke its pipe, respawn that server once and retry.
        let needs_reconnect = match &response {
            Ok(Err(err)) => {
                err.contains("closed its stdout")
                    || err.contains("stdout read failed")
                    || err.contains("pipe")
            }
            _ => false,
        };
        if needs_reconnect {
            if let Some(cfg) = self.configs.get(&binding.server_name).cloned() {
                if let Ok((new_server, _)) = McpServer::connect(&binding.server_name, cfg).await {
                    self.servers.insert(binding.server_name.clone(), new_server);
                    if let Some(server) = self.servers.get_mut(&binding.server_name) {
                        response = timeout(
                            Duration::from_secs(60),
                            server.request("tools/call", params),
                        )
                        .await;
                    }
                }
            }
        }

        let response = match response {
            Ok(Ok(response)) => response,
            Ok(Err(error)) => return Some(format!("MCP tool call failed: {error}")),
            Err(_) => return Some("MCP tool call timed out after 60 seconds.".into()),
        };
        let is_error = response
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut parts = Vec::new();
        if let Some(content) = response.get("content").and_then(Value::as_array) {
            for item in content {
                if item.get("type").and_then(Value::as_str) == Some("text") {
                    if let Some(text) = item.get("text").and_then(Value::as_str) {
                        parts.push(text.to_owned());
                    }
                } else {
                    parts.push(item.to_string());
                }
            }
        }
        if let Some(structured) = response.get("structuredContent") {
            if !structured.is_null() {
                parts.push(structured.to_string());
            }
        }
        let output = if parts.is_empty() {
            response.to_string()
        } else {
            parts.join("\n")
        };
        Some(if is_error {
            format!("MCP tool reported an error: {output}")
        } else {
            output
        })
    }
}

impl McpServer {
    async fn connect(name: &str, cfg: ServerConfig) -> Result<(Self, Vec<ToolBinding>), String> {
        let expanded_cmd = expand_env_vars(&cfg.command);
        let expanded_args: Vec<String> = cfg.args.iter().map(|a| expand_env_vars(a)).collect();
        let mut command = Command::new(&expanded_cmd);
        command
            .args(&expanded_args)
            .envs(&cfg.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("couldn't launch '{}': {error}", cfg.command))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "server stdin wasn't available".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "server stdout wasn't available".to_string())?;
        let mut server = Self {
            name: name.to_owned(),
            _child: child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
        };

        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "desktop-dog-helper", "version": "0.1.0"}
        });
        let initialized = timeout(Duration::from_secs(90), server.request("initialize", init)).await;
        if matches!(initialized, Ok(Ok(_))) {
            server.notify("notifications/initialized", json!({})).await?;
        }
        let listed = timeout(Duration::from_secs(90), server.request("tools/list", json!({})))
            .await
            .map_err(|_| "timed out listing MCP tools".to_string())??;
        let remote_tools = listed
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| "tools/list returned no tools array".to_string())?;
        let mut bindings = Vec::new();
        for tool in remote_tools {
            let Some(remote_name) = tool.get("name").and_then(Value::as_str) else {
                continue;
            };
            let public_name = format!("mcp__{}__{}", safe_name(name), safe_name(remote_name));
            let desc = shorten_text(
                tool.get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("MCP tool"),
                160,
            );
            let mut schema = tool
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| json!({"type":"object","properties":{}}));
            clean_schema(&mut schema);
            bindings.push(ToolBinding {
                public_name,
                server_name: name.to_owned(),
                remote_name: remote_name.to_owned(),
                description: desc,
                input_schema: schema,
            });
        }
        Ok((server, bindings))
    }

    async fn write_json(&mut self, message: &Value) -> Result<(), String> {
        self.stdin
            .write_all(message.to_string().as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        self.stdin
            .write_all(b"\n")
            .await
            .map_err(|e| e.to_string())?;
        self.stdin.flush().await.map_err(|e| e.to_string())
    }

    async fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let message = json!({"jsonrpc":"2.0", "method":method, "params":params});
        self.write_json(&message).await
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params});
        self.write_json(&message).await?;

        let mut line = String::new();
        loop {
            line.clear();
            let count = self
                .stdout
                .read_line(&mut line)
                .await
                .map_err(|e| format!("{} stdout read failed: {e}", self.name))?;
            if count == 0 {
                return Err(format!("{} closed its stdout", self.name));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let value: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if value.get("id") == Some(&json!(id)) {
                if let Some(error) = value.get("error") {
                    return Err(format!("MCP error: {error}"));
                }
                return value
                    .get("result")
                    .cloned()
                    .ok_or_else(|| "MCP response had no result".to_string());
            }
            // Respond to server-initiated JSON-RPC requests cleanly if received in-flight.
            if let (Some(req_id), Some(req_method)) =
                (value.get("id").cloned(), value.get("method").and_then(Value::as_str))
            {
                let result = match req_method {
                    "ping" => json!({}),
                    "roots/list" => json!({"roots": []}),
                    _ => json!({}),
                };
                let _ = self
                    .write_json(&json!({"jsonrpc":"2.0","id":req_id,"result":result}))
                    .await;
            }
        }
    }
}

fn resolve_config_path() -> Option<PathBuf> {
    if let Some(env_path) = std::env::var_os("MCP_CONFIG_FILE") {
        let p = PathBuf::from(env_path);
        if p.exists() {
            return Some(p);
        }
    }
    let cwd_path = PathBuf::from("mcp-servers.json");
    if cwd_path.exists() {
        return Some(cwd_path);
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(4) {
            let candidate = ancestor.join("mcp-servers.json");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("mcp-servers.json");
    if manifest_path.exists() {
        return Some(manifest_path);
    }
    None
}

fn sanitize_arguments(args: Value) -> Value {
    let mut val = match args {
        Value::String(s) => serde_json::from_str::<Value>(s.trim()).unwrap_or_else(|_| json!({})),
        Value::Null => json!({}),
        other => other,
    };
    if let Some(obj) = val.as_object_mut() {
        obj.retain(|_, v| !v.is_null());
    }
    val
}

fn clean_schema(schema: &mut Value) {
    let Some(obj) = schema.as_object_mut() else {
        return;
    };
    obj.remove("$schema");
    obj.remove("additionalProperties");
    if let Some(Value::String(desc)) = obj.get_mut("description") {
        *desc = shorten_text(desc, 120);
    }
    if let Some(Value::Object(props)) = obj.get_mut("properties") {
        for prop_val in props.values_mut() {
            clean_schema(prop_val);
        }
    }
    if let Some(items) = obj.get_mut("items") {
        clean_schema(items);
    }
}

fn shorten_text(s: &str, max_chars: usize) -> String {
    let single_line: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if single_line.chars().count() <= max_chars {
        return single_line;
    }
    let mut out: String = single_line.chars().take(max_chars.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

fn expand_env_vars(input: &str) -> String {
    let mut out = input.to_string();
    for var in [
        "USERPROFILE",
        "ProgramFiles",
        "LOCALAPPDATA",
        "APPDATA",
        "SystemRoot",
    ] {
        let token = format!("%{var}%");
        if out.contains(&token) {
            if let Ok(val) = std::env::var(var) {
                out = out.replace(&token, &val.replace('\\', "/"));
            }
        }
    }
    if out.starts_with("~/") || out.starts_with("~\\") {
        if let Ok(val) = std::env::var("USERPROFILE") {
            out = format!("{}/{}", val.replace('\\', "/"), &out[2..]);
        }
    }
    out
}

fn safe_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "server".into()
    } else {
        out
    }
}
