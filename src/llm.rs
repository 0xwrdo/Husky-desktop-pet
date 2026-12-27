use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

use crate::actions::{
    execute_tool, get_tools_schema, load_brain_config, load_memories_summary, PetEffect, ToolCall,
    ToolResult,
};
use crate::mcp::McpManager;

const SYSTEM_PROMPT: &str = include_str!("../SKILL.md");
pub const OUTER_TOOL_TIMEOUT_SECS: u64 = 135;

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
struct OllamaStreamChunk {
    #[serde(default)]
    message: Option<ChatMessage>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    done_reason: Option<String>,
    #[serde(default)]
    total_duration: Option<u64>,
    #[serde(default)]
    load_duration: Option<u64>,
    #[serde(default)]
    prompt_eval_duration: Option<u64>,
    #[serde(default)]
    eval_duration: Option<u64>,
    #[serde(default)]
    eval_count: Option<u64>,
}

pub struct OllamaClient {
    http: Client,
    base_url: String,
    model: String,
    auto_model: String,
    response_depth: String,
    history: Vec<ChatMessage>,
    mcp: Option<McpManager>,
}

impl OllamaClient {
    pub fn from_env() -> Self {
        let base_url = std::env::var("OLLAMA_HOST")
            .unwrap_or_else(|_| "http://localhost:11434".to_string())
            .trim_end_matches('/')
            .to_string();
        let model = std::env::var("OLLAMA_MODEL").unwrap_or_else(|_| "qwen3.5:9b".to_string());
        // Share the hot chat model for autonomous instinct unless explicitly overridden,
        // preventing 5-15s VRAM model-eviction reloads on 8GB GPUs.
        let auto_model = std::env::var("OLLAMA_AUTO_MODEL").unwrap_or_else(|_| model.clone());

        let http = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            http,
            base_url,
            model,
            auto_model,
            response_depth: "normal".into(),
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
        // Auto-select best local model: qwen3.5:9b, else qwen3.5:4b, else qwen3:8b
        if std::env::var("OLLAMA_MODEL").is_err() {
            if let Ok(resp) = self
                .http
                .get(format!("{}/api/tags", self.base_url))
                .timeout(Duration::from_secs(2))
                .send()
                .await
            {
                if let Ok(val) = resp.json::<Value>().await {
                    if let Some(arr) = val.get("models").and_then(Value::as_array) {
                        let has = |pfx: &str| {
                            arr.iter().any(|m| {
                                m.get("name")
                                    .and_then(Value::as_str)
                                    .is_some_and(|n| n.starts_with(pfx))
                            })
                        };
                        let picked = if has("qwen3.5:9b") {
                            Some("qwen3.5:9b")
                        } else if has("qwen3.5:4b") {
                            Some("qwen3.5:4b")
                        } else if has("qwen3:8b") {
                            Some("qwen3:8b")
                        } else {
                            None
                        };
                        if let Some(m) = picked {
                            self.model = m.into();
                            if std::env::var("OLLAMA_AUTO_MODEL").is_err() {
                                self.auto_model = m.into();
                            }
                        }
                    }
                }
            }
        }

        let manager =
            match tokio::time::timeout(Duration::from_secs(15), McpManager::from_config()).await {
                Ok(m) => m,
                Err(_) => {
                    let mut m = McpManager::default();
                    m.startup_notes
                        .push("MCP server startup timed out after 15s.".into());
                    m
                }
            };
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
        let memories = load_memories_summary();
        let mem_block = if memories.is_empty() {
            String::new()
        } else {
            format!("\n\n[Saved Long-Term Memories]\n- {memories}")
        };
        let mut extra = format!(
            "\n\n[Runtime Status] Active MCP servers: {summary}. Local filesystem MCP tools can access {profile_slash}/Documents, {profile_slash}/Desktop, and {profile_slash}/Downloads.{mem_block}"
        );
        if !manager.startup_notes.is_empty() {
            extra.push_str(&format!(
                " MCP warnings: {}",
                manager.startup_notes.join("; ")
            ));
        }
        if let Some(sys0) = self.history.first_mut() {
            sys0.content = format!("{SYSTEM_PROMPT}{extra}");
        }
        self.mcp = Some(manager);

        // Preload hot chat model into GPU VRAM immediately on startup
        let init_ctx = self.chat_ctx_size();
        let _ = self
            .http
            .post(format!("{}/api/chat", self.base_url))
            .json(&json!({
                "model": self.model,
                "messages": [],
                "think": false,
                "keep_alive": "30m",
                "options": { "num_ctx": init_ctx }
            }))
            .send()
            .await;
    }

    fn chat_ctx_size(&self) -> usize {
        if self.model.contains("qwen3.5:4b") {
            16384
        } else if self.model.contains("qwen3.5:9b") {
            // Smaller than the 4b window to leave headroom on 8GB GPUs.
            12288
        } else {
            8192
        }
    }

    fn shrink_history_for_context(&mut self, keep_tail: usize) {
        let sys_prefix = self
            .history
            .iter()
            .take_while(|m| m.role == "system")
            .count()
            .max(1);
        if self.history.len() > sys_prefix + keep_tail {
            let mut drop_end = self.history.len() - keep_tail;
            while drop_end < self.history.len() && self.history[drop_end].role == "tool" {
                drop_end += 1;
            }
            if drop_end > sys_prefix {
                self.history.drain(sys_prefix..drop_end);
            }
        }
    }

    /// Sends a user prompt (with optional PNG base64 image & desktop context).
    /// Streams sentence-by-sentence via `on_sentence` for `<1s` spoken audio and returns `(reply, effects, already_spoken)`.
    pub async fn chat<F>(
        &mut self,
        user_input: &str,
        image_b64: Option<String>,
        desktop_ctx: Option<String>,
        auto_screen_read: bool,
        mut on_sentence: F,
    ) -> Result<(String, Vec<PetEffect>, bool), String>
    where
        F: FnMut(String),
    {
        self.warmup_mcp().await;
        let depth_hint = match self.response_depth.as_str() {
            "short" => "[Keep answer ultra-brief: 1-2 short sentences] ",
            "detailed" => "[Give a detailed, thorough answer] ",
            _ => "",
        };

        let mut approved_tool_name: Option<String> = None;
        let mut approved_fallback: Option<(String, String)> = None;
        let mut pre_effects: Vec<PetEffect> = Vec::new();
        let mut effective_user_prompt = user_input.to_string();
        if crate::actions::has_pending_approval().is_some() {
            if is_approval_reply(user_input) {
                if let Some(pending) = crate::actions::approve_pending_action() {
                    approved_tool_name = Some(pending.call.name.clone());
                    crate::actions::log_to_file(&format!(
                        "[approval] START tool={} action={:?} target={:?}",
                        pending.call.name, pending.action_label, pending.target_label
                    ));
                    let approved_res = self.dispatch_tool_call(&pending.call, None).await;
                    if is_tool_error_output(&approved_res.output) {
                        crate::actions::log_to_file(&format!(
                            "[approval] ERROR tool={} -> {}",
                            pending.call.name,
                            approved_res.output.replace('\n', " | ")
                        ));
                    } else {
                        crate::actions::log_to_file(&format!(
                            "[approval] FINISH tool={} -> {}",
                            pending.call.name,
                            approved_res.output.replace('\n', " | ")
                        ));
                    }
                    pre_effects.push(approved_res.effect);
                    approved_fallback =
                        Some((pending.action_label.clone(), approved_res.output.clone()));
                    effective_user_prompt = format!(
                        "{user_input}\n\n[Approved Action Executed (`{}` on `{}`) -> Output:\n{}\nDo NOT repeat that approved action; finish any remaining requested step or summarize the result concisely.]",
                        pending.action_label,
                        pending.target_label,
                        truncate_tool_output(&approved_res.output, 2000)
                    );
                }
            } else if is_rejection_reply(user_input) {
                crate::actions::reject_pending_action();
                crate::actions::log_to_file(&format!(
                    "[approval] REJECTED by user: {user_input:?}"
                ));
                let reply = "Okay Raunak, I cancelled that action.".to_string();
                self.history.push(ChatMessage {
                    role: "user".into(),
                    content: user_input.to_string(),
                    tool_calls: None,
                });
                self.history.push(ChatMessage {
                    role: "assistant".into(),
                    content: reply.clone(),
                    tool_calls: None,
                });
                on_sentence(reply.clone());
                return Ok((reply, Vec::new(), true));
            } else {
                crate::actions::reject_pending_action();
                crate::actions::log_to_file(&format!(
                    "[approval] CLEARED pending approval due to new request: {user_input:?}"
                ));
            }
        }
        let forced_approved_shell = approved_tool_name.is_some();

        if !forced_approved_shell {
            if let Some(res) = crate::actions::try_handle_direct_app_command(user_input) {
                self.history.push(ChatMessage {
                    role: "user".into(),
                    content: user_input.to_string(),
                    tool_calls: None,
                });
                self.history.push(ChatMessage {
                    role: "assistant".into(),
                    content: res.output.clone(),
                    tool_calls: None,
                });
                on_sentence(res.output.clone());
                return Ok((res.output, vec![res.effect], true));
            }
        }

        let mut combined_user = match desktop_ctx {
            Some(ctx) if !ctx.trim().is_empty() && !forced_approved_shell => {
                format!(
                    "{depth_hint}{effective_user_prompt}\n\n[Foreground Desktop Context]\n{ctx}"
                )
            }
            _ => format!("{depth_hint}{effective_user_prompt}"),
        };

        if let Some(b64) = image_b64 {
            let mut visual_note = None;
            if let Some(vmodel) = self.pick_vision_model().await {
                if let Ok(Ok(desc)) = tokio::time::timeout(
                    Duration::from_secs(60),
                    self.describe_screen_with_vision(&vmodel, &b64, user_input),
                )
                .await
                {
                    if !desc.trim().is_empty() {
                        visual_note = Some(format!(
                            "[Attached Image Vision Summary ({vmodel})]\n{desc}"
                        ));
                    }
                }
            }
            if visual_note.is_none() {
                if let Some(ocr_text) =
                    tokio::task::spawn_blocking(move || crate::actions::ocr_png_b64(&b64))
                        .await
                        .ok()
                        .flatten()
                {
                    visual_note = Some(format!("[Attached Image OCR Text]\n{ocr_text}"));
                }
            }
            if let Some(note) = visual_note {
                combined_user.push_str(&format!("\n\n{note}"));
            }
        }

        self.history.push(ChatMessage {
            role: "user".into(),
            content: combined_user,
            tool_calls: None,
        });
        self.trim_history();

        let is_casual = !forced_approved_shell && is_casual_greeting(user_input);
        let tools = if is_casual {
            json!([])
        } else {
            select_relevant_tools(
                &effective_user_prompt,
                get_tools_schema(),
                self.mcp.as_ref(),
                auto_screen_read,
            )
        };
        let mut effects = pre_effects;
        let mut spoken_any = false;

        // Optional Hybrid Free API Brain (Google Gemini / Groq) when configured in Settings
        let brain = load_brain_config();
        if brain.use_free_api && !brain.api_key.trim().is_empty() {
            match self
                .try_free_api_rounds(
                    &brain.api_key,
                    &tools,
                    is_casual,
                    &mut effects,
                    &mut on_sentence,
                )
                .await
            {
                Ok((reply, spoke)) => return Ok((reply, effects, spoke)),
                Err(e) => {
                    eprintln!("Free API fallback to Ollama: {e}");
                }
            }
        }

        // Local Ollama streaming tool-calling loop (capped at 6 tool rounds, with 1 completion check)
        let ctx_size = self.chat_ctx_size();
        let mut active_tools = if let Some(ref tool_to_remove) = approved_tool_name {
            without_tool(&tools, tool_to_remove)
        } else {
            tools.clone()
        };
        let mut did_completion_check = false;
        let mut hit_approval_gate = false;
        let mut succeeded_calls: Vec<String> = Vec::new();
        let multi_step = !forced_approved_shell && looks_multi_step(user_input);

        for round in 0..6 {
            let t_round = std::time::Instant::now();
            crate::actions::log_to_file(&format!(
                "[timing] chat_round={round} START model={}",
                self.model
            ));
            let mut payload = json!({
                "model": self.model,
                "messages": self.history,
                "stream": true,
                "think": false,
                "keep_alive": "30m",
                "options": {
                    "num_ctx": ctx_size,
                    "temperature": if is_casual { 0.7 } else { 0.4 }
                }
            });
            if !is_casual {
                payload["tools"] = active_tools.clone();
            }

            let url = format!("{}/api/chat", self.base_url);
            let resp_res = self
                .http
                .post(&url)
                .timeout(Duration::from_secs(35))
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Cannot reach Ollama at {}: {e}", self.base_url));
            let mut resp = match resp_res {
                Ok(r) => r,
                Err(e) => {
                    if let Some((ref label, ref out)) = approved_fallback {
                        crate::actions::log_to_file(&format!(
                            "[approval] LLM follow-up HTTP error after {label:?}: {e}"
                        ));
                        let fallback = format!("Ran `{label}`:\n{out}");
                        self.history.push(ChatMessage {
                            role: "assistant".into(),
                            content: fallback.clone(),
                            tool_calls: None,
                        });
                        on_sentence(fallback.clone());
                        return Ok((fallback, effects, true));
                    }
                    return Err(e);
                }
            };

            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                if status.as_u16() == 400 && body.to_ascii_lowercase().contains("context") {
                    self.shrink_history_for_context(3);
                    payload["messages"] = json!(self.history);
                    let retry = self
                        .http
                        .post(&url)
                        .timeout(Duration::from_secs(35))
                        .json(&payload)
                        .send()
                        .await
                        .map_err(|e| format!("Cannot reach Ollama at {}: {e}", self.base_url))?;
                    if retry.status().is_success() {
                        resp = retry;
                    } else {
                        let rs = retry.status();
                        let rb = retry.text().await.unwrap_or_default();
                        return Err(format!("Ollama error ({rs}): {rb}"));
                    }
                } else {
                    return Err(format!("Ollama error ({status}): {body}"));
                }
            }

            let mut line_buf = String::new();
            let mut acc_content = String::new();
            let mut sentence_buf = String::new();
            let mut deferred_sentences: Vec<String> = Vec::new();
            let mut acc_tool_calls: Vec<OllamaToolCall> = Vec::new();
            let mut in_think = false;
            let mut chunk_load_ns: Option<u64> = None;
            let mut chunk_prompt_ns: Option<u64> = None;
            let mut chunk_eval_ns: Option<u64> = None;
            let mut chunk_total_ns: Option<u64> = None;
            let mut chunk_eval_count: Option<u64> = None;
            let mut chunk_done_reason: Option<String> = None;
            let defer_speech = multi_step
                && round > 0
                && !did_completion_check
                && round < 5
                && !hit_approval_gate
                && !succeeded_calls.is_empty();

            while let Some(chunk) =
                match tokio::time::timeout(Duration::from_secs(20), resp.chunk()).await {
                    Ok(Ok(c)) => c,
                    Ok(Err(e)) => {
                        let err_msg = format!("Ollama stream error: {e}");
                        if let Some((ref label, ref out)) = approved_fallback {
                            crate::actions::log_to_file(&format!(
                                "[approval] LLM follow-up stream error after {label:?}: {err_msg}"
                            ));
                            let fallback = format!("Ran `{label}`:\n{out}");
                            self.history.push(ChatMessage {
                                role: "assistant".into(),
                                content: fallback.clone(),
                                tool_calls: None,
                            });
                            on_sentence(fallback.clone());
                            return Ok((fallback, effects, true));
                        }
                        return Err(err_msg);
                    }
                    Err(_) => {
                        let err_msg =
                            "Ollama model stream timed out after 20s waiting for response chunk."
                                .to_string();
                        if let Some((ref label, ref out)) = approved_fallback {
                            crate::actions::log_to_file(&format!(
                                "[approval] LLM follow-up stream timeout after {label:?}"
                            ));
                            let fallback = format!("Ran `{label}`:\n{out}");
                            self.history.push(ChatMessage {
                                role: "assistant".into(),
                                content: fallback.clone(),
                                tool_calls: None,
                            });
                            on_sentence(fallback.clone());
                            return Ok((fallback, effects, true));
                        }
                        return Err(err_msg);
                    }
                }
            {
                line_buf.push_str(&String::from_utf8_lossy(&chunk));
                while let Some(nl) = line_buf.find('\n') {
                    let line = line_buf[..nl].trim().to_string();
                    line_buf.drain(..=nl);
                    if line.is_empty() {
                        continue;
                    }
                    let Ok(parsed) = serde_json::from_str::<OllamaStreamChunk>(&line) else {
                        continue;
                    };
                    if let Some(msg) = parsed.message {
                        if let Some(tcs) = msg.tool_calls {
                            for tc in tcs {
                                acc_tool_calls.push(tc);
                            }
                        }
                        if !msg.content.is_empty() {
                            let clean_piece = strip_think_stream(&msg.content, &mut in_think);
                            if !clean_piece.is_empty() {
                                acc_content.push_str(&clean_piece);
                                if acc_tool_calls.is_empty() {
                                    sentence_buf.push_str(&clean_piece);
                                    for s in pop_ready_sentences(&mut sentence_buf, false) {
                                        if defer_speech {
                                            deferred_sentences.push(s);
                                        } else {
                                            on_sentence(s);
                                            spoken_any = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if parsed.done {
                        chunk_total_ns = parsed.total_duration;
                        chunk_load_ns = parsed.load_duration;
                        chunk_prompt_ns = parsed.prompt_eval_duration;
                        chunk_eval_ns = parsed.eval_duration;
                        chunk_eval_count = parsed.eval_count;
                        chunk_done_reason = parsed.done_reason;
                        break;
                    }
                }
            }

            let round_wall_ms = t_round.elapsed().as_millis();
            let load_ms = chunk_load_ns.unwrap_or(0) / 1_000_000;
            let pe_ms = chunk_prompt_ns.unwrap_or(0) / 1_000_000;
            let ev_ms = chunk_eval_ns.unwrap_or(0) / 1_000_000;
            let tot_ms = chunk_total_ns.unwrap_or(0) / 1_000_000;
            let out_tok = chunk_eval_count.unwrap_or(0);
            let tok_s = if chunk_eval_ns.unwrap_or(0) > 0 {
                out_tok as f64 / (chunk_eval_ns.unwrap_or(1) as f64 / 1_000_000_000.0)
            } else {
                0.0
            };
            let stage_kind = if acc_tool_calls.is_empty() {
                "final_reply"
            } else {
                "tool_decision"
            };
            let rlog = format!(
                "[timing] chat_round={round} kind={stage_kind} wall_ms={round_wall_ms} model_load_ms={load_ms} prompt_eval_ms={pe_ms} eval_ms={ev_ms} ollama_total_ms={tot_ms} eval_count={out_tok} tok_per_sec={tok_s:.1} done_reason={}",
                chunk_done_reason.as_deref().unwrap_or("")
            );
            eprintln!("{rlog}");
            crate::actions::log_to_file(&rlog);

            let assistant_msg = ChatMessage {
                role: "assistant".into(),
                content: acc_content.clone(),
                tool_calls: if acc_tool_calls.is_empty() {
                    None
                } else {
                    Some(acc_tool_calls.clone())
                },
            };
            self.history.push(assistant_msg);

            if acc_tool_calls.is_empty() {
                if defer_speech && !acc_content.contains("APPROVAL_REQUIRED") {
                    did_completion_check = true;
                    deferred_sentences.clear();
                    sentence_buf.clear();
                    let done_list = succeeded_calls.join("; ");
                    self.history.push(ChatMessage {
                        role: "user".into(),
                        content: format!(
                            "[Completion Check: Verify whether EVERY part of the user's request is complete. Already succeeded (DO NOT repeat these): {done_list}. If any requested step is still undone, call ONLY the missing tool(s) now. Otherwise give your concise final answer to Raunak.]"
                        ),
                        tool_calls: None,
                    });
                    continue;
                }
                for s in deferred_sentences {
                    on_sentence(s);
                    spoken_any = true;
                }
                for s in pop_ready_sentences(&mut sentence_buf, true) {
                    on_sentence(s);
                    spoken_any = true;
                }
                let reply = if acc_content.trim().is_empty() {
                    if let Some((ref label, ref out)) = approved_fallback {
                        format!("Ran `{label}`:\n{out}")
                    } else {
                        "*wags tail*".to_string()
                    }
                } else {
                    acc_content
                };
                if approved_fallback.is_some() {
                    crate::actions::log_to_file(&format!(
                        "[approval] FINAL REPLY len={}: {}",
                        reply.len(),
                        reply.replace('\n', " | ")
                    ));
                }
                return Ok((reply, effects, spoken_any));
            }

            // Tool calls happened -> clear any accidental partial pre-tool text before next round
            sentence_buf.clear();
            deferred_sentences.clear();

            let plain_screen_only = acc_tool_calls.len() == 1
                && acc_tool_calls[0].function.name == "screen_see"
                && is_plain_screen_question(user_input);
            let mut direct_screen_reply: Option<String> = None;

            for tc in acc_tool_calls {
                let parsed_args = match tc.function.arguments {
                    Value::String(s) => {
                        serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::String(s))
                    }
                    other => other,
                };
                let call = ToolCall {
                    name: tc.function.name,
                    arguments: parsed_args,
                };
                let res = self.dispatch_tool_call(&call, Some(&active_tools)).await;
                if let PetEffect::SetPacing {
                    depth: Some(ref d), ..
                } = res.effect
                {
                    self.response_depth = d.clone();
                }
                if plain_screen_only && call.name == "screen_see" {
                    direct_screen_reply = extract_vision_reply(&res.output);
                }
                if res.output.starts_with("APPROVAL_REQUIRED:") {
                    hit_approval_gate = true;
                    active_tools = without_tool(&active_tools, &call.name);
                } else if !is_tool_error_output(&res.output) {
                    succeeded_calls.push(format!(
                        "{}({})",
                        call.name,
                        compact_args_summary(&call.arguments)
                    ));
                }
                effects.push(res.effect);
                self.history.push(ChatMessage {
                    role: "tool".into(),
                    content: truncate_tool_output(&res.output, 3000),
                    tool_calls: None,
                });
            }

            if let Some(reply) = direct_screen_reply {
                crate::actions::log_to_file(
                    "[timing] plain_screen_direct_reply=true (skipped second model call)",
                );
                self.history.push(ChatMessage {
                    role: "assistant".into(),
                    content: reply.clone(),
                    tool_calls: None,
                });
                for s in split_all_sentences(&reply) {
                    on_sentence(s);
                    spoken_any = true;
                }
                return Ok((reply, effects, spoken_any));
            }

            if hit_approval_gate {
                let reply = if let Some(p) = crate::actions::has_pending_approval() {
                    format_approval_prompt(&p)
                } else {
                    "Approval required before running that action. Reply 'yes' or 'approve' to run it.".to_string()
                };
                self.history.push(ChatMessage {
                    role: "assistant".into(),
                    content: reply.clone(),
                    tool_calls: None,
                });
                on_sentence(reply.clone());
                spoken_any = true;
                return Ok((reply, effects, spoken_any));
            }
        }

        // If tool rounds hit the cap, ask the model for one final honest summary without tools
        let summary_payload = json!({
            "model": self.model,
            "messages": self.history,
            "stream": false,
            "think": false,
            "keep_alive": "30m",
            "options": { "num_ctx": ctx_size, "temperature": 0.4 }
        });
        if let Ok(resp) = self
            .http
            .post(format!("{}/api/chat", self.base_url))
            .timeout(Duration::from_secs(25))
            .json(&summary_payload)
            .send()
            .await
        {
            if let Ok(parsed) = resp.json::<OllamaStreamChunk>().await {
                if let Some(msg) = parsed.message {
                    if !msg.content.trim().is_empty() {
                        let clean = strip_think_once(&msg.content);
                        for s in split_all_sentences(&clean) {
                            on_sentence(s);
                            spoken_any = true;
                        }
                        self.history.push(ChatMessage {
                            role: "assistant".into(),
                            content: clean.clone(),
                            tool_calls: None,
                        });
                        return Ok((clean, effects, spoken_any));
                    }
                }
            }
        }
        Ok((
            "I finished those steps, Raunak.".to_string(),
            effects,
            spoken_any,
        ))
    }

    async fn dispatch_tool_call(
        &mut self,
        call: &ToolCall,
        active_tools: Option<&Value>,
    ) -> ToolResult {
        const TOOL_TIMEOUT: Duration = Duration::from_secs(OUTER_TOOL_TIMEOUT_SECS);
        if let Some(allowed) = active_tools {
            if !tool_in_active_tools(allowed, &call.name) {
                return ToolResult {
                    output: format!(
                        "Error: Tool '{}' was rejected because it is not in active_tools.",
                        call.name
                    ),
                    effect: PetEffect::None,
                };
            }
        }
        if call.name == "get_weather" {
            let loc = call.arguments["location"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_string();
            let url = if loc.is_empty() {
                "https://wttr.in/?format=%l:+%C,+%t+(feels+%f),+humidity+%h,+wind+%w".to_string()
            } else {
                let q = loc.replace(' ', "+");
                format!("https://wttr.in/{q}?format=%l:+%C,+%t+(feels+%f),+humidity+%h,+wind+%w")
            };
            let weather_out = match self
                .http
                .get(&url)
                .timeout(Duration::from_secs(8))
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => r
                    .text()
                    .await
                    .unwrap_or_else(|_| "Weather unavailable.".into()),
                Ok(r) => format!("Weather lookup returned HTTP {}", r.status()),
                Err(e) => format!("Weather lookup failed: {e}"),
            };
            ToolResult {
                output: weather_out.trim().to_string(),
                effect: PetEffect::None,
            }
        } else if call.name == "screen_see" {
            const VISION_TIMEOUT: Duration = Duration::from_secs(60);
            crate::actions::log_to_file("[timing] screen_see START");
            let query = call.arguments["query"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_string();
            let window = call.arguments["window"]
                .as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let save_path = call.arguments["save_path"].as_str().map(str::to_string);
            let t_pick = std::time::Instant::now();
            let vision_model = self.pick_vision_model().await;
            let pick_ms = t_pick.elapsed().as_millis();
            let include_b64 = vision_model.is_some();
            let t_cap = std::time::Instant::now();
            let cap = match tokio::time::timeout(
                TOOL_TIMEOUT,
                tokio::task::spawn_blocking(move || {
                    crate::actions::capture_screen_ocr_and_png(
                        &query,
                        window.as_deref(),
                        save_path.as_deref(),
                        include_b64,
                    )
                }),
            )
            .await
            {
                Ok(joined) => joined.map_err(|e| e.to_string()),
                Err(_) => Ok(Err("screen_see capture timed out after 25s.".to_string())),
            };
            let cap_wall_ms = t_cap.elapsed().as_millis();
            crate::actions::log_to_file(&format!(
                "[timing] screen_see capture complete capture_ocr_encode_ms={cap_wall_ms} vision_available={}",
                vision_model.is_some()
            ));
            let t_vis = std::time::Instant::now();
            let out = match cap {
                Ok(Ok((ocr_text, Some(b64)))) => {
                    if let Some(vmodel) = vision_model {
                        crate::actions::log_to_file(&format!(
                            "[timing] screen_see vision START model={vmodel}"
                        ));
                        let v_answer = tokio::time::timeout(
                            VISION_TIMEOUT,
                            self.describe_screen_with_vision(
                                &vmodel,
                                &b64,
                                call.arguments["query"].as_str().unwrap_or(
                                    "Describe what is visible on screen and key UI elements.",
                                ),
                            ),
                        )
                        .await;
                        match v_answer {
                            Ok(Ok(desc)) => format!("Vision ({vmodel}): {desc}\n\n{ocr_text}"),
                            Ok(Err(e)) => format!("Vision ({vmodel}) error: {e}\n\n{ocr_text}"),
                            Err(_) => {
                                format!("Vision ({vmodel}) timed out after 60s.\n\n{ocr_text}")
                            }
                        }
                    } else {
                        ocr_text
                    }
                }
                Ok(Ok((ocr_text, None))) => ocr_text,
                Ok(Err(e)) => format!("Screen capture error: {e}"),
                Err(e) => format!("Screen task error: {e}"),
            };
            let vis_wall_ms = t_vis.elapsed().as_millis();
            let sl = format!(
                "[timing] screen_see summary: pick_vision_model_ms={pick_ms} capture_ocr_encode_ms={cap_wall_ms} vision_wall_ms={vis_wall_ms}"
            );
            eprintln!("{sl}");
            crate::actions::log_to_file(&sl);
            ToolResult {
                output: out,
                effect: PetEffect::None,
            }
        } else if let Some(manager) = self.mcp.as_mut() {
            match tokio::time::timeout(
                TOOL_TIMEOUT,
                manager.call(&call.name, call.arguments.clone()),
            )
            .await
            {
                Ok(Some(output)) => ToolResult {
                    output,
                    effect: PetEffect::None,
                },
                Ok(None) => run_execute_tool_with_timeout(call, TOOL_TIMEOUT).await,
                Err(_) => ToolResult {
                    output: format!("Error: MCP tool '{}' timed out after 25s.", call.name),
                    effect: PetEffect::None,
                },
            }
        } else {
            run_execute_tool_with_timeout(call, TOOL_TIMEOUT).await
        }
    }

    async fn try_free_api_rounds<F>(
        &mut self,
        api_key: &str,
        tools: &Value,
        is_casual: bool,
        effects: &mut Vec<PetEffect>,
        on_sentence: &mut F,
    ) -> Result<(String, bool), String>
    where
        F: FnMut(String),
    {
        let key = api_key.trim();
        let (endpoint, model_id) = if key.starts_with("AIza") {
            (
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
                "gemini-2.5-flash",
            )
        } else if key.starts_with("gsk_") {
            (
                "https://api.groq.com/openai/v1/chat/completions",
                "llama-3.3-70b-versatile",
            )
        } else {
            ("https://api.openai.com/v1/chat/completions", "gpt-4o-mini")
        };

        // Build turn-local OpenAI-formatted conversation snapshot
        let mut api_msgs: Vec<Value> = self
            .history
            .iter()
            .filter(|m| {
                m.role == "system"
                    || (m.role == "user" || (m.role == "assistant" && m.tool_calls.is_none()))
            })
            .map(|m| json!({ "role": m.role, "content": m.content }))
            .collect();

        for round in 0..8 {
            let mut body = json!({
                "model": model_id,
                "messages": api_msgs,
                "temperature": if is_casual { 0.7 } else { 0.35 }
            });
            if !is_casual && tools.as_array().is_some_and(|a| !a.is_empty()) {
                body["tools"] = tools.clone();
            }

            let resp = self
                .http
                .post(endpoint)
                .bearer_auth(key)
                .timeout(Duration::from_secs(20))
                .json(&body)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("HTTP {}", resp.status()));
            }
            let val: Value = resp.json().await.map_err(|e| e.to_string())?;
            let msg = &val["choices"][0]["message"];
            let content = msg["content"].as_str().unwrap_or("").trim().to_string();
            let tcs = msg["tool_calls"].as_array().cloned().unwrap_or_default();

            if tcs.is_empty() {
                let final_reply = if content.is_empty() {
                    "Done, Raunak.".to_string()
                } else {
                    content
                };
                self.history.push(ChatMessage {
                    role: "assistant".into(),
                    content: final_reply.clone(),
                    tool_calls: None,
                });
                let mut spoke = false;
                for s in split_all_sentences(&final_reply) {
                    on_sentence(s);
                    spoke = true;
                }
                return Ok((final_reply, spoke));
            }

            api_msgs.push(msg.clone());
            for (i, tc) in tcs.iter().enumerate() {
                let call_id = tc["id"]
                    .as_str()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("call_{round}_{i}"));
                let name = tc["function"]["name"].as_str().unwrap_or("").to_string();
                let args_val = match &tc["function"]["arguments"] {
                    Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(json!({})),
                    other => other.clone(),
                };
                let call = ToolCall {
                    name,
                    arguments: args_val,
                };
                let res = self.dispatch_tool_call(&call, Some(tools)).await;
                if let PetEffect::SetPacing {
                    depth: Some(ref d), ..
                } = res.effect
                {
                    self.response_depth = d.clone();
                }
                effects.push(res.effect);
                api_msgs.push(json!({
                    "role": "tool",
                    "tool_call_id": call_id,
                    "content": truncate_tool_output(&res.output, 6000)
                }));
            }
        }
        Ok(("Finished those steps, Raunak.".into(), false))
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
        let tools: Value = Value::Array(
            get_tools_schema()
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter(|t| {
                            matches!(
                                t["function"]["name"].as_str(),
                                Some("set_pet_state" | "jump_to_app")
                            )
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default(),
        );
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
            "stream": false,
            "think": false,
            "keep_alive": "30m",
            "options": { "num_ctx": 2048, "temperature": 0.7 }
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

        let parsed: OllamaStreamChunk = resp
            .json()
            .await
            .map_err(|e| format!("Autonomous LLM parse error: {e}"))?;

        let mut effects = Vec::new();
        for tc in parsed
            .message
            .and_then(|m| m.tool_calls)
            .unwrap_or_default()
        {
            let call = ToolCall {
                name: tc.function.name,
                arguments: tc.function.arguments,
            };
            let res = execute_tool(&call);
            effects.push(res.effect);
        }
        Ok(effects)
    }

    async fn pick_vision_model(&self) -> Option<String> {
        if let Ok(env_v) = std::env::var("OLLAMA_VISION_MODEL") {
            let trimmed = env_v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        // Reuse the chat model for vision so a second Qwen is not loaded into VRAM.
        if self.model.starts_with("qwen3.5") {
            return Some(self.model.clone());
        }
        let url = format!("{}/api/tags", self.base_url);
        let resp = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .ok()?;
        let val = resp.json::<Value>().await.ok()?;
        let models = val.get("models")?.as_array()?;
        for pref in [
            "qwen3.5",
            "qwen2.5vl",
            "qwen2.5-vl",
            "llama3.2-vision",
            "minicpm-v",
            "llava",
            "moondream",
            "gemma3:12b",
            "gemma3:4b",
        ] {
            if let Some(found) = models
                .iter()
                .filter_map(|m| m.get("name").and_then(Value::as_str))
                .find(|name| name.to_ascii_lowercase().contains(pref))
            {
                return Some(found.to_string());
            }
        }
        None
    }

    async fn describe_screen_with_vision(
        &self,
        vision_model: &str,
        png_b64: &str,
        query: &str,
    ) -> Result<String, String> {
        let prompt = if query.trim().is_empty() {
            "Briefly describe in 2-4 concise sentences what is currently visible on this Windows desktop screenshot."
                .to_string()
        } else {
            format!("Look at this Windows desktop screenshot and answer briefly in 2-4 concise sentences: {query}")
        };
        let keep_alive = if vision_model == self.model {
            "30m"
        } else {
            "90s"
        };
        let payload = json!({
            "model": vision_model,
            "messages": [{
                "role": "user",
                "content": prompt,
                "images": [png_b64]
            }],
            "stream": false,
            "think": false,
            "keep_alive": keep_alive,
            "options": {
                "num_ctx": self.chat_ctx_size(),
                "temperature": 0.2,
                "num_predict": 250
            }
        });
        let url = format!("{}/api/chat", self.base_url);
        let t_req = std::time::Instant::now();
        let resp = self
            .http
            .post(&url)
            .timeout(Duration::from_secs(60))
            .json(&payload)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let parsed: OllamaStreamChunk = resp.json().await.map_err(|e| e.to_string())?;
        let vision_wall_ms = t_req.elapsed().as_millis();
        let load_ms = parsed.load_duration.unwrap_or(0) / 1_000_000;
        let pe_ms = parsed.prompt_eval_duration.unwrap_or(0) / 1_000_000;
        let ev_ns = parsed.eval_duration.unwrap_or(0);
        let ev_ms = ev_ns / 1_000_000;
        let tot_ms = parsed.total_duration.unwrap_or(0) / 1_000_000;
        let out_tok = parsed.eval_count.unwrap_or(0);
        let tok_s = if ev_ns > 0 {
            out_tok as f64 / (ev_ns as f64 / 1_000_000_000.0)
        } else {
            0.0
        };
        let done_reason = parsed.done_reason.as_deref().unwrap_or("");
        let hit_limit = done_reason == "length" || out_tok >= 250;
        let raw_text = parsed
            .message
            .map(|m| m.content.trim().to_string())
            .unwrap_or_default();
        let clean_text = finish_cleanly_if_truncated(&raw_text, hit_limit);
        let vlog = format!(
            "[timing] vision_inference ({vision_model}): wall_ms={vision_wall_ms} model_load_ms={load_ms} prompt_eval_ms={pe_ms} eval_ms={ev_ms} ollama_total_ms={tot_ms} eval_count={out_tok} tok_per_sec={tok_s:.1} done_reason={done_reason} hit_limit={hit_limit} b64_bytes={}",
            png_b64.len()
        );
        eprintln!("{vlog}");
        crate::actions::log_to_file(&vlog);
        Ok(clean_text)
    }

    pub fn clear_chat_history(&mut self) {
        let keep_prefix = self
            .history
            .iter()
            .take_while(|m| m.role == "system")
            .count()
            .max(1);
        self.history.truncate(keep_prefix);
    }

    pub fn rollback_incomplete_turn(&mut self) {
        let sys_prefix = self
            .history
            .iter()
            .take_while(|m| m.role == "system")
            .count()
            .max(1);
        while self.history.len() > sys_prefix {
            let last = &self.history[self.history.len() - 1];
            if last.role == "assistant" && last.tool_calls.is_none() {
                break;
            }
            self.history.pop();
        }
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

fn select_relevant_tools(
    user_input: &str,
    local_tools: Value,
    mcp: Option<&McpManager>,
    auto_screen_read: bool,
) -> Value {
    let lower = user_input.to_ascii_lowercase();
    let allow_pw = should_allow_playwright(user_input);

    let need_screen = auto_screen_read
        || [
            "screen",
            "see",
            "look",
            "click",
            "press",
            "button",
            "type",
            "write",
            "scroll",
            "drag",
            "menu",
            "tab",
            "field",
            "input",
            "dialog",
            "cursor",
            "mouse",
            "keyboard",
            "shortcut",
            "ui",
            "hover",
            "double click",
            "right click",
            "app",
            "this",
            "what",
            "read",
            "error",
            "fix",
            "close",
        ]
        .iter()
        .any(|k| lower.contains(k));

    let need_files = [
        "file",
        "folder",
        "dir",
        "directory",
        "document",
        "desktop",
        "download",
        "path",
        "read",
        "edit",
        "save",
        "create",
        "delete",
        "move",
        "rename",
        "list",
        "note",
        "code",
        "project",
        "extension",
        "store",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let need_cloud = [
        "cloud",
        "skydrive",
        "onedrive",
        "google drive",
        "gdrive",
        "dropbox",
        "sync",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let need_sys = [
        "stat", "cpu", "gpu", "vram", "ram", "memory", "battery", "disk", "storage", "temp",
        "weather", "time", "date", "bright", "dim", "timer", "remind", "alarm", "minute", "second",
        "briefing", "report", "running", "app", "active",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let need_clip = ["clipboard", "paste", "copied", "copy", "summarize"]
        .iter()
        .any(|k| lower.contains(k));

    let need_pet = [
        "collar", "hat", "crown", "sunglass", "glasses", "style", "2d", "3d", "puppy", "husky",
        "bark", "jump", "sleep", "sit", "play", "ball", "bone", "spin", "roll", "dig", "sniff",
        "stretch", "wave", "shake",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let need_dev = [
        "vscode",
        "vs code",
        "code",
        "file",
        "folder",
        "dir",
        "script",
        "python",
        "node",
        "rust",
        "cargo",
        "git",
        "run",
        "command",
        "powershell",
        "terminal",
        "cmd",
        "port",
        "process",
        "build",
        "compile",
        "inside",
        "create",
        "write",
        "edit",
        "save",
        "hello",
        "program",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let need_mem = [
        "remember",
        "forget",
        "memory",
        "prefer",
        "always",
        "favorite",
        "favourite",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let need_pw = allow_pw
        && [
            "playwright",
            "scrape",
            "extract",
            "snapshot",
            "read the page",
            "read page",
            "summarize page",
            "summarize the page",
            "inspect",
            "fill form",
            "website",
            "webpage",
            "login",
            "sign in",
            "click on page",
        ]
        .iter()
        .any(|k| lower.contains(k));

    let mut selected = Vec::new();
    if let Some(arr) = local_tools.as_array() {
        for def in arr {
            let name = def["function"]["name"].as_str().unwrap_or("");
            let keep = match name {
                "open_app" | "open_url" | "window_control" | "media_control"
                | "set_voice_pacing" | "set_voice" | "set_pet_state" => true,
                "run_command" | "vscode_open" => need_dev,
                "remember_fact" => need_dev || need_mem,
                "screen_see" | "ui_action" | "mouse_action" | "keyboard_action" => need_screen,
                "open_folder" | "create_folder" | "open_extension_store" => need_files || need_dev,
                "write_document_file" => need_files || need_dev || need_sys,
                "cloud_drive" => need_cloud,
                "get_system_stats" | "get_screen_context" | "get_weather" | "set_brightness"
                | "set_timer" => need_sys || need_dev,
                "clipboard_read" | "clipboard_copy" => need_clip,
                "set_collar" | "set_accessory" | "set_dog_style" | "jump_to_app" => need_pet,
                _ => false,
            };
            if keep {
                selected.push(def.clone());
            }
        }
    }

    if let Some(remote) = mcp {
        for def in remote.tool_definitions() {
            let name = def["function"]["name"].as_str().unwrap_or("");
            if name.starts_with("mcp__playwright__") {
                if need_pw {
                    selected.push(def);
                }
            } else if name.starts_with("mcp__filesystem__") {
                if need_files {
                    selected.push(def);
                }
            } else {
                selected.push(def);
            }
        }
    }

    Value::Array(selected)
}

fn should_allow_playwright(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    let wants_real_browser =
        lower.contains("chrome") || lower.contains("brave") || lower.contains("firefox");
    let wants_automation = lower.contains("playwright")
        || lower.contains("scrape")
        || lower.contains("extract")
        || lower.contains("snapshot")
        || lower.contains("read the page")
        || lower.contains("read page")
        || lower.contains("summarize page")
        || lower.contains("summarize the page")
        || lower.contains("inspect");
    if wants_real_browser && !wants_automation {
        return false;
    }
    if (lower.contains("open youtube")
        || lower.contains("search youtube")
        || lower.contains("youtube.com"))
        && !wants_automation
    {
        return false;
    }
    true
}

fn is_casual_greeting(input: &str) -> bool {
    let clean: String = input
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace())
        .collect();
    let stripped: Vec<&str> = clean
        .split_whitespace()
        .filter(|w| !matches!(*w, "bruno" | "jarvis" | "please" | "buddy"))
        .collect();
    let norm = stripped.join(" ");
    matches!(
        norm.as_str(),
        "" | "hi"
            | "hello"
            | "hey"
            | "yo"
            | "hola"
            | "sup"
            | "good morning"
            | "good afternoon"
            | "good evening"
            | "good night"
            | "how are you"
            | "how r u"
            | "who are you"
            | "what is your name"
            | "whats your name"
            | "your name"
            | "thanks"
            | "thank you"
            | "good boy"
            | "good girl"
            | "love you"
            | "i love you"
    )
}

fn truncate_tool_output(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push_str("\n...[output truncated]");
    out
}

fn strip_think_stream(piece: &str, in_think: &mut bool) -> String {
    let mut out = String::new();
    let mut rest = piece;
    while !rest.is_empty() {
        if *in_think {
            if let Some(end) = rest.find("</think>") {
                *in_think = false;
                rest = &rest[end + "</think>".len()..];
            } else {
                break;
            }
        } else if let Some(start) = rest.find("<think>") {
            out.push_str(&rest[..start]);
            *in_think = true;
            rest = &rest[start + "<think>".len()..];
        } else {
            out.push_str(rest);
            break;
        }
    }
    out
}

fn strip_think_once(raw: &str) -> String {
    let mut in_think = false;
    strip_think_stream(raw, &mut in_think).trim().to_string()
}

fn pop_ready_sentences(buf: &mut String, force_all: bool) -> Vec<String> {
    let mut out = Vec::new();
    loop {
        let mut split_at = None;
        if let Some(pos) = buf.find('\n') {
            split_at = Some(pos + 1);
        } else {
            for pat in [". ", "! ", "? "] {
                if let Some(pos) = buf.find(pat) {
                    if pos >= 8 {
                        split_at = Some(pos + 2);
                        break;
                    }
                }
            }
            if split_at.is_none() && buf.len() >= 110 {
                // Ensure UTF-8 safe boundary before slicing
                let limit = buf
                    .char_indices()
                    .take_while(|&(i, _)| i <= 110)
                    .last()
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                if let Some(sp) = buf[..limit].rfind(' ') {
                    split_at = Some(sp + 1);
                }
            }
        }
        if let Some(idx) = split_at {
            let chunk = buf[..idx].trim().to_string();
            buf.drain(..idx);
            if !chunk.is_empty() {
                out.push(chunk);
            }
        } else {
            break;
        }
    }
    if force_all {
        let rem = buf.trim().to_string();
        buf.clear();
        if !rem.is_empty() {
            out.push(rem);
        }
    }
    out
}

fn split_all_sentences(text: &str) -> Vec<String> {
    let mut buf = text.to_string();
    pop_ready_sentences(&mut buf, true)
}

fn is_approval_reply(input: &str) -> bool {
    let clean: String = input
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace())
        .collect();
    let norm = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(
        norm.as_str(),
        "yes"
            | "y"
            | "yeah"
            | "yep"
            | "ok"
            | "okay"
            | "sure"
            | "approve"
            | "approved"
            | "confirm"
            | "go ahead"
            | "run it"
            | "do it"
            | "please run"
            | "yes approve"
            | "yes approved"
            | "yes run it"
    )
}

fn is_rejection_reply(input: &str) -> bool {
    let clean: String = input
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace())
        .collect();
    let norm = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(
        norm.as_str(),
        "no" | "n" | "nope" | "cancel" | "stop" | "reject" | "abort" | "dont" | "do not"
    )
}

fn looks_multi_step(input: &str) -> bool {
    let low = input.trim().to_ascii_lowercase();
    low.contains(" and then ")
        || low.contains(" then ")
        || low.contains(", and ")
        || low.contains(" after that")
        || low.contains("verify")
        || (low.contains(" and ") && low.split_whitespace().count() >= 6)
}

fn is_plain_screen_question(input: &str) -> bool {
    if looks_multi_step(input) || input.contains(',') {
        return false;
    }
    let low = input.trim().to_ascii_lowercase();
    let has_action_verb = [
        "click",
        "double click",
        "right click",
        "type",
        "write",
        "save",
        "create",
        "delete",
        "close",
        "minimize",
        "maximize",
        "open",
        "launch",
        "run",
        "execute",
        "copy",
        "paste",
        "drag",
        "scroll",
        "search",
        "remember",
        "forget",
        "set ",
        "brightness",
        "timer",
        "weather",
    ]
    .iter()
    .any(|k| low.contains(k));
    if has_action_verb {
        return false;
    }
    [
        "on my screen",
        "on the screen",
        "on screen",
        "my screen",
        "this screen",
        "this window",
        "am i looking at",
        "do you see",
        "can you see",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn extract_vision_reply(screen_see_output: &str) -> Option<String> {
    let rest = screen_see_output.strip_prefix("Vision (")?;
    let (_, after_model) = rest.split_once("): ")?;
    let desc = match after_model.split_once("\n\nTarget:") {
        Some((body, _)) => body,
        None => after_model,
    }
    .trim();
    if desc.is_empty() {
        None
    } else {
        Some(desc.to_string())
    }
}

fn finish_cleanly_if_truncated(raw: &str, hit_limit: bool) -> String {
    let trimmed = raw.trim();
    if !hit_limit || trimmed.is_empty() {
        return trimmed.to_string();
    }
    if trimmed.ends_with(['.', '!', '?']) {
        return trimmed.to_string();
    }
    if let Some(pos) = trimmed.rfind(['.', '!', '?']) {
        if pos >= 20 {
            return trimmed[..=pos].trim().to_string();
        }
    }
    let fallback = trimmed
        .rfind(char::is_whitespace)
        .filter(|&p| p >= 20)
        .map(|p| trimmed[..p].trim_end_matches([',', ';', ':', '-', ' ']))
        .unwrap_or(trimmed);
    format!("{fallback}.")
}

fn tool_in_active_tools(active_tools: &Value, name: &str) -> bool {
    active_tools.as_array().is_some_and(|arr| {
        arr.iter()
            .any(|t| t["function"]["name"].as_str() == Some(name))
    })
}

fn without_tool(tools: &Value, name_to_remove: &str) -> Value {
    let Some(arr) = tools.as_array() else {
        return tools.clone();
    };
    let filtered: Vec<Value> = arr
        .iter()
        .filter(|item| item["function"]["name"].as_str() != Some(name_to_remove))
        .cloned()
        .collect();
    Value::Array(filtered)
}

fn is_tool_error_output(output: &str) -> bool {
    let t = output.trim();
    t.starts_with("Error:")
        || t.starts_with("ERR:")
        || t.starts_with("Failed")
        || t.starts_with("Missing")
        || t.starts_with("Unknown")
        || t.starts_with("Blocked")
        || t.starts_with("APPROVAL_REQUIRED")
}

fn compact_args_summary(args: &Value) -> String {
    let Some(obj) = args.as_object() else {
        return String::new();
    };
    let parts: Vec<String> = obj
        .iter()
        .take(3)
        .map(|(k, v)| {
            let vs = match v {
                Value::String(s) => s.chars().take(28).collect::<String>(),
                other => other.to_string(),
            };
            format!("{k}={vs:?}")
        })
        .collect();
    parts.join(", ")
}

fn format_approval_prompt(p: &crate::actions::PendingApproval) -> String {
    if p.call.name == "run_command" {
        format!(
            "Approval required before running command.\nCommand: {}\nFolder: {}\nReply 'yes' or 'approve' to run it.",
            p.action_label, p.target_label
        )
    } else {
        format!(
            "Approval required before running {}.\nAction: {}\nTarget/Folder: {}\nReply 'yes' or 'approve' to proceed.",
            p.call.name, p.action_label, p.target_label
        )
    }
}

async fn run_execute_tool_with_timeout(call: &ToolCall, limit: Duration) -> ToolResult {
    let name = call.name.clone();
    let call_owned = call.clone();
    match tokio::time::timeout(
        limit,
        tokio::task::spawn_blocking(move || execute_tool(&call_owned)),
    )
    .await
    {
        Ok(Ok(res)) => res,
        Ok(Err(e)) => ToolResult {
            output: format!("Error: Tool '{name}' task failed: {e}"),
            effect: PetEffect::None,
        },
        Err(_) => ToolResult {
            output: format!("Error: Tool '{name}' timed out after {}s.", limit.as_secs()),
            effect: PetEffect::None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn approval_required_ends_turn_with_exact_code_command_and_folder() {
        let _guard = crate::actions::test_approval_lock();
        crate::actions::reject_pending_action();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();

        let srv = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut req_buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let Ok(n) = sock.read(&mut tmp).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    req_buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdr_end = pos + 4;
                            header_end = Some(hdr_end);
                            let hdrs =
                                String::from_utf8_lossy(&req_buf[..hdr_end]).to_ascii_lowercase();
                            for line in hdrs.lines() {
                                if let Some(v) = line.strip_prefix("content-length:") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                    if let Some(he) = header_end {
                        if req_buf.len() >= he + content_len {
                            break;
                        }
                    }
                }
                let chunk = json!({
                    "message": {
                        "role": "assistant",
                        "content": "MODEL_BOGUS_TEXT should never be shown",
                        "tool_calls": [{
                            "function": {
                                "name": "run_command",
                                        "arguments": { "command": "Remove-Item bruno-approval-test.txt", "cwd": "Documents" }
                            }
                        }]
                    },
                    "done": true
                });
                let body = format!("{chunk}\n");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.flush().await;
                let _ = sock.shutdown().await;
            }
        });

        let mut client = OllamaClient::from_env();
        client.base_url = format!("http://{addr}");
        client.model = "test-model".into();
        client.mcp = Some(McpManager::default());

        let expected_dir = std::env::var_os("USERPROFILE")
            .map(|p| std::path::PathBuf::from(p).join("Documents"))
            .unwrap();
        let (reply, _, spoke) = client
            .chat(
                "run command Remove-Item bruno-approval-test.txt in Documents",
                None,
                None,
                false,
                |_| {},
            )
            .await
            .unwrap();

        assert!(spoke);
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "Turn should stop after 1 round on APPROVAL_REQUIRED"
        );
        assert!(
            reply.contains("Command: Remove-Item bruno-approval-test.txt"),
            "Missing exact command in: {reply}"
        );
        assert!(
            reply.contains(&format!("Folder: {}", expected_dir.display())),
            "Missing exact folder in: {reply}"
        );
        assert!(
            !reply.contains("MODEL_BOGUS_TEXT"),
            "Leaked model text in: {reply}"
        );

        crate::actions::reject_pending_action();
        srv.abort();
    }

    #[tokio::test]
    async fn approval_yes_executes_harmless_command_and_replies_with_logging() {
        let _guard = crate::actions::test_approval_lock();
        crate::actions::reject_pending_action();

        let sentinel = std::env::temp_dir().join("bruno_HARMLESS_OK_test.txt");
        let _ = std::fs::remove_file(&sentinel);
        let command = format!("New-Item -Path '{}' -Force", sentinel.display());
        let pending_res = execute_tool(&ToolCall {
            name: "run_command".into(),
            arguments: json!({ "command": command, "cwd": "Documents" }),
        });
        assert!(pending_res.output.starts_with("APPROVAL_REQUIRED:"));

        // Reply "Yes." when follow-up LLM endpoint is unreachable -> should still run command & return output
        let mut client = OllamaClient::from_env();
        client.base_url = "http://127.0.0.1:9".into();
        client.mcp = Some(McpManager::default());

        let (reply, _, spoke) = client
            .chat("Yes.", None, None, false, |_| {})
            .await
            .unwrap();

        assert!(spoke);
        assert!(
            reply.contains("HARMLESS_OK"),
            "Expected harmless command output in reply, got: {reply}"
        );

        let log_path = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap())
            .join("HuskyVoice")
            .join("bruno.log");
        let log_txt = std::fs::read_to_string(&log_path).unwrap_or_default();
        assert!(
            log_txt.contains("[approval] START tool=run_command"),
            "Missing START log"
        );
        assert!(
            log_txt.contains("[run_command] FINISH"),
            "Missing FINISH log"
        );
        assert!(
            log_txt.contains("[approval] FINISH tool=run_command"),
            "Missing approval FINISH log"
        );
        let _ = std::fs::remove_file(&sentinel);
        crate::actions::reject_pending_action();
    }

    #[tokio::test]
    async fn dispatch_rejects_tool_not_in_active_tools() {
        let mut client = OllamaClient::from_env();
        let active = json!([
            { "type": "function", "function": { "name": "get_system_stats" } }
        ]);
        let res = client
            .dispatch_tool_call(
                &ToolCall {
                    name: "run_command".into(),
                    arguments: json!({ "command": "echo hacked" }),
                },
                Some(&active),
            )
            .await;
        assert!(
            res.output.contains("rejected") && res.output.contains("active_tools"),
            "Unexpected dispatch output: {}",
            res.output
        );
    }

    #[test]
    fn timeouts_configured_for_120s_run_command_and_larger_outer_timeout() {
        assert_eq!(crate::actions::RUN_COMMAND_TIMEOUT_SECS, 120);
        assert!(
            OUTER_TOOL_TIMEOUT_SECS > crate::actions::RUN_COMMAND_TIMEOUT_SECS,
            "OUTER_TOOL_TIMEOUT_SECS ({}) must exceed RUN_COMMAND_TIMEOUT_SECS ({})",
            OUTER_TOOL_TIMEOUT_SECS,
            crate::actions::RUN_COMMAND_TIMEOUT_SECS
        );
    }

    #[tokio::test]
    #[ignore]
    async fn whats_on_my_screen_with_both_models_loaded() {
        // 1. Start Bruno's real voice listener (loads & warms Whisper large-v3-turbo on CUDA int8_float16)
        let log_path = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap())
            .join("HuskyVoice")
            .join("bruno.log");
        let start_len = std::fs::metadata(&log_path)
            .map(|m| m.len() as usize)
            .unwrap_or(0);
        let _listener = crate::voice::WakeListener::start(|_| {});

        // Wait up to 45s for __RECOGNIZER__: line in bruno.log
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
        let mut rec_line = String::new();
        while std::time::Instant::now() < deadline {
            if let Ok(txt) = std::fs::read_to_string(&log_path) {
                let tail = txt.get(start_len.min(txt.len())..).unwrap_or("");
                if let Some(found) = tail.lines().find(|l| {
                    l.contains("[voice] Whisper active:")
                        || l.contains("[voice] Whisper fallback active:")
                }) {
                    rec_line = found.to_string();
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        println!("RECOGNIZER_LOG: {rec_line}");
        assert!(
            !rec_line.is_empty(),
            "Whisper recognizer did not log startup"
        );

        // 2. Warm up Ollama qwen3.5:4b so BOTH models are loaded in GPU VRAM concurrently
        let mut client = OllamaClient::from_env();
        client.warmup_mcp().await;

        for run_idx in 1..=3 {
            client.clear_chat_history();
            println!("\n=== WHAT'S ON MY SCREEN RUN {run_idx}/3 ===");
            let t0 = std::time::Instant::now();
            let t_ctx0 = std::time::Instant::now();
            let ctx = crate::actions::get_screen_context_summary();
            let ctx_ms = t_ctx0.elapsed().as_millis();
            println!("[timing] run={run_idx} pre_screen_context_ms={ctx_ms}");
            let chat_res = client
                .chat("what's on my screen", None, Some(ctx), true, |_| {})
                .await;
            let elapsed = t0.elapsed();

            let ps_out = std::process::Command::new("ollama")
                .arg("ps")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let vram_out = std::process::Command::new("nvidia-smi")
                .args([
                    "--query-gpu=name,memory.used,memory.total,utilization.gpu",
                    "--format=csv,noheader",
                ])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();

            println!("RUN_{run_idx}_ELAPSED_SECS: {:.2}", elapsed.as_secs_f64());
            println!("RUN_{run_idx}_OLLAMA_PS:\n{ps_out}");
            println!("RUN_{run_idx}_NVIDIA_SMI: {}", vram_out.trim());
            match &chat_res {
                Ok((reply, _, _)) => println!("RUN_{run_idx}_REPLY:\n{reply}"),
                Err(e) => println!("RUN_{run_idx}_ERR: {e}"),
            }
            assert!(
                chat_res.is_ok(),
                "run {run_idx} chat failed: {:?}",
                chat_res.err()
            );
        }
    }
}
