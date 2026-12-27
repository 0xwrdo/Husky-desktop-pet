use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

use crate::actions::{execute_tool, get_tools_schema, PetEffect, ToolCall, ToolResult};
use crate::mcp::McpManager;

const SYSTEM_PROMPT: &str = include_str!("../SKILL.md");

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<OllamaToolCall>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct OllamaToolCall {
    pub function: OllamaFunctionCall,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct OllamaFunctionCall {
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Deserialize)]
struct OllamaChatResponse {
    message: ChatMessage,
}

pub struct OllamaClient {
    http: Client,
    base_url: String,
    model: String,
    auto_model: String,
    history: Vec<ChatMessage>,
    mcp: Option<McpManager>,
}

impl OllamaClient {
    pub fn from_env() -> Self {
        let base_url = std::env::var("OLLAMA_HOST")
            .unwrap_or_else(|_| "http://localhost:11434".to_string())
            .trim_end_matches('/')
            .to_string();
        let model = std::env::var("OLLAMA_MODEL").unwrap_or_else(|_| "qwen2.5:7b".to_string());
        let auto_model =
            std::env::var("OLLAMA_AUTO_MODEL").unwrap_or_else(|_| "husky-brain".to_string());

        let http = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            http,
            base_url,
            model,
            auto_model,
            mcp: None,
            history: vec![ChatMessage {
                role: "system".into(),
                content: SYSTEM_PROMPT.into(),
                tool_calls: None,
            }],
        }
    }

    pub fn model_name(&self) -> &str {
        &self.model
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn warmup_mcp(&mut self) {
        if self.mcp.is_some() {
            return;
        }
        let manager = McpManager::from_config().await;
        for note in &manager.startup_notes {
            eprintln!("{note}");
        }
        let summary = manager.summary();
        eprintln!(
            "Connected MCP servers: {summary} ({} tools total)",
            manager.tool_definitions().len()
        );
        let profile = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:/Users/Public".into());
        let profile_slash = profile.replace('\\', "/");
        let mut status_lines = vec![format!(
            "Active MCP servers: {summary}. Local filesystem MCP tools can access {profile_slash}/Documents, {profile_slash}/Desktop, and {profile_slash}/Downloads."
        )];
        if !manager.startup_notes.is_empty() {
            status_lines.push(format!("MCP warnings: {}", manager.startup_notes.join("; ")));
        }
        self.history.push(ChatMessage {
            role: "system".into(),
            content: status_lines.join(" "),
            tool_calls: None,
        });
        self.mcp = Some(manager);
    }

    /// Sends a user prompt to Ollama, executes any returned tool calls, and returns
    /// the final reply text along with any pet state/collar side-effects.
    pub async fn chat(&mut self, user_input: &str) -> Result<(String, Vec<PetEffect>), String> {
        self.warmup_mcp().await;
        self.history.push(ChatMessage {
            role: "user".into(),
            content: user_input.to_string(),
            tool_calls: None,
        });
        self.trim_history();

        let mut tools = get_tools_schema();
        if let (Some(local), Some(remote)) = (tools.as_array_mut(), self.mcp.as_ref()) {
            local.extend(remote.tool_definitions());
        }
        let mut effects = Vec::new();

        // Allow up to 10 tool-call rounds per turn for multi-step MCP tasks
        for _ in 0..10 {
            let payload = json!({
                "model": self.model,
                "messages": self.history,
                "tools": tools,
                "stream": false,
                "options": {
                    "num_ctx": 8192,
                    "temperature": 0.35
                }
            });

            let url = format!("{}/api/chat", self.base_url);
            let resp = self
                .http
                .post(&url)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Cannot reach Ollama at {}: {e}", self.base_url))?;

            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(format!("Ollama error ({status}): {body}"));
            }

            let parsed: OllamaChatResponse = resp
                .json()
                .await
                .map_err(|e| format!("Invalid Ollama JSON response: {e}"))?;

            let assistant_msg = parsed.message;
            let tool_calls = assistant_msg.tool_calls.clone().unwrap_or_default();
            self.history.push(assistant_msg.clone());

            if tool_calls.is_empty() {
                let reply = if assistant_msg.content.trim().is_empty() {
                    "*wags tail*".to_string()
                } else {
                    assistant_msg.content
                };
                return Ok((reply, effects));
            }

            for tc in tool_calls {
                let parsed_args = match tc.function.arguments {
                    Value::String(s) => serde_json::from_str::<Value>(s.trim())
                        .unwrap_or(Value::String(s)),
                    other => other,
                };
                let call = ToolCall {
                    name: tc.function.name,
                    arguments: parsed_args,
                };
                let res = if let Some(manager) = self.mcp.as_mut() {
                    match manager.call(&call.name, call.arguments.clone()).await {
                        Some(output) => ToolResult {
                            output,
                            effect: PetEffect::None,
                        },
                        None => execute_tool(&call),
                    }
                } else {
                    execute_tool(&call)
                };
                effects.push(res.effect);
                self.history.push(ChatMessage {
                    role: "tool".into(),
                    content: truncate_tool_output(&res.output, 6000),
                    tool_calls: None,
                });
            }
        }

        Ok(("*barks happily* Done!".to_string(), effects))
    }

    /// Autonomous background decision: asks the LLM to pick the next playful movement
    /// or app-to-app jump based on open desktop windows, without polluting chat history.
    pub async fn decide_autonomous_action(
        &self,
        rooms_summary: &str,
        recent_actions: &str,
        current_state: &str,
        awake_secs: u64,
        work_mins: u64,
    ) -> Result<Vec<PetEffect>, String> {
        let prompt = format!(
            "Visible window rooms: [{rooms_summary}]. User working: {work_mins}m; awake: {awake_secs}s. Current pose: {current_state}. Recent: [{recent_actions}]. Alternate naturally between set_pet_state (play, ball, bone, dig, stretch, spin, shake, wave, roll, walk, run, sniff, sit) and jump_to_app (app_name='other', then_action='shake'|'dig'|'stretch'|'spin'|'wave'|'roll') whenever window rooms exist and JumpToApp is NOT in Recent. Never call jump_to_app when rooms is desktop-floor. Only pick sleep if awake >= 120s and Sleeping is NOT in Recent. Only call one tool."
        );
        let tools = get_tools_schema();
        let payload = json!({
            "model": self.auto_model,
            "messages": [
                {
                    "role": "system",
                    "content": "You are the instinct brain of an energetic Siberian Husky desktop pet. Always call exactly one tool (jump_to_app or set_pet_state) and prefer active animations over sleeping."
                },
                {
                    "role": "user",
                    "content": prompt
                }
            ],
            "tools": tools,
            "stream": false
        });

        let url = format!("{}/api/chat", self.base_url);
        let resp = self
            .http
            .post(&url)
            .timeout(Duration::from_secs(10))
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Autonomous LLM unavailable: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("Autonomous LLM status {}", resp.status()));
        }

        let parsed: OllamaChatResponse = resp
            .json()
            .await
            .map_err(|e| format!("Autonomous LLM parse error: {e}"))?;

        let mut effects = Vec::new();
        for tc in parsed.message.tool_calls.unwrap_or_default() {
            let call = ToolCall {
                name: tc.function.name,
                arguments: tc.function.arguments,
            };
            let res = execute_tool(&call);
            effects.push(res.effect);
        }
        Ok(effects)
    }

    fn trim_history(&mut self) {
        // Preserve leading system messages (`SKILL.md` + optional MCP status) and up to 14 recent turns
        let sys_prefix = self
            .history
            .iter()
            .take_while(|m| m.role == "system")
            .count()
            .max(1);
        const MAX_TURNS: usize = 14;
        if self.history.len() > sys_prefix + MAX_TURNS {
            let mut drop_end = self.history.len() - MAX_TURNS;
            while drop_end < self.history.len() && self.history[drop_end].role == "tool" {
                drop_end += 1;
            }
            if drop_end > sys_prefix {
                self.history.drain(sys_prefix..drop_end);
            }
        }
    }
}

fn truncate_tool_output(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push_str("\n...[output truncated]");
    out
}
