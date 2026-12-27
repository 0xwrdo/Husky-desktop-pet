# Bruno (Husky Desktop Pet) — Project Handoff

Generated: 2026-12-28 | Status tags used throughout: `tested live` | `unit test only` | `untested` | `unknown`

## 1. Next Steps and Open Problems

### Immediate Open Issues (must verify or fix next)
- **Live end-to-end voice turn after latest edits**: **untested**
  - Prior to the final session edits, the user reported that a live voice request got no reply, replies felt slow, and voice transcription accuracy was poor (`bruno_review.zip` / `bruno.log` review requested earlier).
  - The final session added:
    1. `60`s hands-free awake window (`AWAKE_TIMEOUT_SECS = 60.0`) triggered by `"Hey Bruno"`, keeping awake across `__TASK__:1`/`__TASK__:0` and TTS playback, and barge-in interruption without repeating the wake word — **untested** live (code compiles and built into release binary).
    2. Relaxed approval rules + `APPROVAL PROMPTS` toggle (default `ON`) in Settings — **unit test only** (12 tests passed, 1 ignored with `cargo test --all-targets --all-features -- --test-threads=1`; UI click path and live voice approval flow **untested**).
    3. Speech latency logging (`speech_end_to_transcript_ms`, `speech_end_to_first_reply_ms`, `speech_end_to_first_sound_ms` in `%LOCALAPPDATA%\HuskyVoice\bruno.log`) — **untested** live.
- **Verify slow reply root cause using new `[timing]` logs**: **untested**
  - Launch the updated installed binary and speak commands while tailing `%LOCALAPPDATA%\HuskyVoice\bruno.log`.
  - Compare `speech_end_to_transcript_ms` (Whisper `large-v3-turbo` CUDA vs `base.en` CPU fallback) against `speech_end_to_first_reply_ms` (LLM / tool loop) and `speech_end_to_first_sound_ms` (Kokoro ONNX / SAPI TTS startup) to isolate where slowness or silence occurs.
  - Specifically check whether live voice requests still fail to return a reply after `__CMD__:` is emitted from `voice.rs` into `main.rs` (`WakeEvent::Command`) and `llm.rs`.
- **Voice transcription accuracy & live latency**: **untested** (after final changes)
  - Models must NOT be swapped without explicit user request (user fixed `qwen3.5:4b` and Whisper `large-v3-turbo` with `base.en` CPU fallback).
  - Investigate Whisper VAD/no-speech/logprob thresholds (`voice.rs`), noise floor adaptation, or mic device selection if mishearing persists, once `[timing]` and `[whisper] heard:` logs from a live test session are inspected.
- **Live voice behavior**: **untested**
  - README and installer were aligned to the current `qwen3.5:9b` chat model, `qwen2.5:3b` tuned brain, and `V`/`F8` voice controls; the v2 installer was rebuilt and embeds the updated app.
- **Stale pre-change zip & open artifact**:
  - `bruno_review.zip` exists in the repo (`unknown` exact timestamp relative to final edits — check/regenerate before sending to an external reviewer).

### Concrete Debugging Sequence for Next Session
1. Run `Start-Process "$env:LOCALAPPDATA\Programs\HuskyDesktopPet\minecraft-dog-pet.exe"` and watch `Get-Content "$env:LOCALAPPDATA\HuskyVoice\bruno.log" -Tail 80 -Wait`.
2. Verify Whisper backend startup line (`[voice]`) confirms `gpu_turbo` (`large-v3-turbo` on CUDA `int8_float16`) or CPU `base.en` fallback.
3. Say `"Hey Bruno"` cleanly (`tested` status: **untested**); verify wake greeting plays and `60`s awake timer holds without repeating `"Hey Bruno"`.
4. Say a follow-up command without `"Bruno"`, then interrupt mid-reply (`BargeIn`); confirm `[whisper] heard:` plus all three `[timing]` lines (`speech_end_to_transcript_ms`, `speech_end_to_first_reply_ms`, `speech_end_to_first_sound_ms`) appear.
5. Reproduce any missed voice reply; inspect whether Whisper dropped the audio (`no_speech_prob > 0.45`, `avg_logprob < -0.95`, `HALLUCINATIONS`, `n_speech < 8`), `WakeListener` failed to forward `__CMD__:`, or Ollama/LLM timed out (`chat_gen`).
6. Open `SET` panel visually verify all `12` rows fit inside `h = 306.0` and click `APPROVAL PROMPTS` (`ON`/`OFF`).
7. Run one live test each for: (a) read-only command (`Get-Date`), (b) Chrome click/type (must NOT prompt), (c) PowerShell/Delete/Overwrite action (MUST prompt cleanly and replay exact stored `ToolCall` on `"yes"`), and (d) toggling `APPROVAL PROMPTS` `OFF`.

### Key Open Questions to Answer on First Live Run
- Does a voice utterance consistently reach `WakeEvent::Command` and trigger `LlmReply`, or is `voice.rs` dropping audio on `no_speech_prob` / `avg_logprob` / `HALLUCINATIONS`?
- Which stage dominates end-to-end latency in `bruno.log`: Whisper (`speech_end_to_transcript_ms`), Ollama/tool loop (`speech_end_to_first_reply_ms`), or TTS startup (`speech_end_to_first_sound_ms`)?
- Does Whisper stay on `gpu_turbo` (`large-v3-turbo` CUDA) without silently falling back to CPU `base.en` under `qwen3.5:4b` load?
- Do all remaining `11` unit tests pass once `keyboard_and_mouse_require_approval_on_protected_or_unnamed_windows` is updated for the new unnamed-window policy?

### Queued Future Roadmap (User-Requested Later)
- **True full-duplex conversational feel**: **untested** — tighter barge-in / streaming overlap without dropping or colliding `chat_gen` turns.
- **"Start work" routine**: **untested** — automated multi-app/workspace launch routine requested for later once core voice loop is reliable.
- **Test/repo hygiene check**: Earlier `keyboard_and_mouse_require_approval_on_protected_or_unnamed_windows` unit test in `actions.rs` expected unnamed windows to prompt; only the 2 targeted unit tests were run at the end (`11 filtered out`), so full-suite unit test status after the relaxed unnamed-window change is **unknown**.

## 2. What Bruno Is, User Goals and Preferences

### What Bruno Is
- **Bruno** is a local-first Windows desktop companion and Jarvis-style assistant built in Rust (`winit` + `softbuffer` transparent always-on-top overlay).
- Features a 2D pixel-art Siberian Husky with `16` sprite animations (`idle`, `walk`, `run`, `jump`, `sit`, `sleep`, `play`, `happy`, `tilt`, `spin`, `stretch`, `dig`, `sniff`, `shake`, `wave`, `roll`) plus a switchable 3D golden voxel puppy (`2d_husky` / `3d_puppy`) — **tested live** in earlier sessions.
- Hops across non-maximized windows on both primary and secondary displays and sits along the bottom monitor edge when all apps are maximized (user hides taskbar due to OLED burn-in) — **tested live** in earlier sessions.
- Includes a ChatGPT/Claude-style persistent chat drawer + minimal glowing Voice Orb mode (`ORB`), Settings (`SET`), clipboard paste support, and natural female TTS voice (`af_heart` default via Kokoro ONNX with Windows SAPI fallback) — UI and voice behavior **tested live** in earlier sessions (`af_heart` and `SET` layout evolved over chat; final `APPROVAL PROMPTS` row is **untested** visually).

### Persona & Conversational Preferences (`SKILL.md`)
- Name: **Bruno** — must always identify warmly as Bruno (never "AI assistant" or "using available functions").
- Owner name: **Raunak**.
- Tone: kind-hearted, gentle, expressive female human warmth blended with loyal companion dog devotion; emotionally supportive and concise for a desktop chat bubble / spoken TTS reply.
- Spoken by default (`TTS:1`), female voice (`af_heart`), supportive greetings (e.g., `"Hi Raunak! How may I help?"`).

### Controls & Desktop UX Preferences
- **Mouse on Pet** (`README.md` + UI evolution — **tested live** earlier):
  - `Left-click`: open/close chat drawer (`Enter` to submit, `Esc` to close).
  - `Left-click + drag`: drag Bruno across primary/secondary displays.
  - `Hover` / `Right-click`: wake from sleep / toggle Sit & Stand.
  - `Middle-click`: play ball/bone or leap forward.
- **Keyboard Controls**:
  - `F8`: global hold-to-talk hotkey (`HOLD_TO_TALK_VK`; record while held with no silence cutoff, transcribe on release) — added in `voice.rs` (`Hold-to-talk listener ready on key F8`), **untested** in latest build.
  - `Space`, `Left`, `Right`, `F`, `B`: leap forward, walk left/right, toggle cursor follow, switch `2d_husky` / `3d_puppy` style (`README.md`; **tested live** earlier). Note `V`/`T` from `README.md` were superseded by hands-free / `SET` panel UI.
- **Display & Burn-In Preferences**:
  - Windows taskbar stays auto-hidden/hidden for OLED burn-in protection; Bruno should never camp randomly mid-screen blocking apps, staying at bottom only when all apps are maximized (`desktop.rs`).

### Core Functional Goals
- **24/7 Hands-Free Jarvis Experience**:
  - Continuous mic listening (`continuous_mic: true`), wake word required (`wake_enabled: true`), and screen context (`auto_screen_read: true`) enabled by default — **unit test/code verified, live re-test pending**.
  - Calling `"Bruno"` / `"Hey Bruno"` wakes Bruno; once awake, Bruno stays attentive for `60` seconds of inactivity (raised from `15`s), never sleeps while a task or TTS reply is active, and supports mid-speech barge-in corrections without repeating `"Hey Bruno"` — **untested** live after final edit.
  - Dedicated **`F8`** hold-to-talk key as an alternate input path without silence cutoff — **untested** in latest build.
- **Fast, Non-Annoying Execution**:
  - No approval prompts for opening apps/URLs, searching, normal mouse clicking or keyboard typing, or simple read-only PowerShell/CLI commands — **unit test only** (`actions.rs` test).
  - Keep strict approval gates for deleting, sending, overwriting, installing, buying/paying, typing into terminals/Run/IDEs, or non-read-only commands — **unit test only**.
  - Clean minimal UI without clutter: toggles live inside the dedicated `SET` panel, including the new `APPROVAL PROMPTS` toggle (`ON` by default).
- **Privacy & Safety Rules**:
  - API keys (e.g., optional Gemini/Groq free API) must never be written to logs (`redact_api_keys`) or handoff docs.
  - Distribution goal: standalone installer (`HuskyDesktopPet-Setup.exe`) in GitHub repo `0xwrdo/Husky-desktop-pet` that bundles Ollama + tuned model so others can install it cleanly — **untested** since switching to `qwen3.5:4b`.

## 3. Hardware, Models, Paths, Build, Install, and Log Commands

### Target Hardware & Environment
- **OS**: Windows (PowerShell 5.1; `&&` / `||` command chaining invalid in PS 5.1).
- **GPU**: NVIDIA RTX 5060 Laptop GPU, `8 GB` VRAM.
- **System RAM**: `16 GB`.
- **CPU / Rust toolchain**: Visual Studio 2022 Developer Command Prompt (`x64`) / Cargo (`rustls`, `reqwest`, `winit`, `softbuffer`).

### Models (Do Not Change Without Approval)
- **Primary LLM + Vision**: `qwen3.5:4b` via local Ollama (`http://localhost:11434`, handles both chat/tools and vision without swapping models). **Tested live** in earlier sessions alongside Whisper (`"what's on my screen"` took `3.93-5.31s` after vision speedup, `qwen3.5:4b` VRAM residency checked previously).
- **Speech Recognition (STT)**: Whisper `large-v3-turbo` on CUDA (`int8_float16`) warmed at startup, with automatic fallback to `base.en` on CPU (`int8`) if CUDA fails or OOMs during load or transcription. (`4.6-5.5s` startup warmup observed earlier; post-edit live accuracy/timing **untested**).
- **Voice Output (TTS)**: Kokoro ONNX (`af_heart` default; `af_bella`, `af_nova`, `af_sarah`, `af_sky`, `am_adam`, `am_michael`) with Windows SAPI PowerShell fallback (**tested live** in earlier sessions; `log_first_sound_if_pending` hook **untested** live).
- **NOTE**: The README describes the current installer defaults; optional vision model configuration remains available through `OLLAMA_VISION_MODEL`.

### Key Paths
- **Repo / Workspace**: `c:\Users\0xwrdo\Documents\desktop pet`
- **Built Release Binary**: `c:\Users\0xwrdo\Documents\desktop pet\target\release\minecraft-dog-pet.exe` (`8184320` bytes as of 2026-12-27 9:50:55 PM; **build verified**, copied to install dir)
- **Installed Exe**: `%LOCALAPPDATA%\Programs\HuskyDesktopPet\minecraft-dog-pet.exe`
  - **Warning**: An older build overwrote the installed exe once during testing; always stop the running process before copying and verify timestamps/sizes if running the installed copy vs `cargo run --release`.
- **Single-File Installer**: `dist\HuskyDesktopPet-Setup.exe` (**untested** with latest edits; previous `12.38 MB` build seen in earlier screenshot)
- **Runtime Log**: `%LOCALAPPDATA%\HuskyVoice\bruno.log`
- **MCP Config**: `mcp-servers.json` (in workspace root; **unknown** exact current contents)
- **GitHub Repo**: `https://github.com/0xwrdo/Husky-desktop-pet`

### Environment Variables & Voice Pipeline Constants
- **Active vs Legacy Env Vars** (`README.md` vs active setup):
  - `OLLAMA_HOST`: `http://localhost:11434`.
  - `OLLAMA_MODEL`: active local default is `qwen3.5:9b`, with `qwen3.5:4b` / `qwen3:8b` auto-selection fallbacks.
  - `OLLAMA_AUTO_MODEL` / `OLLAMA_VISION_MODEL` / `MCP_CONFIG_FILE`: referenced in `README.md` (`mcp-servers.json`). Exact default values inside `llm.rs` not inspected here (**unknown**).
- **Voice Worker Parameters** (observed in `voice.rs`):
  - `AWAKE_TIMEOUT_SECS = 60.0` (raised from `15.0`); `task_running` (`__TASK__:1`/`0`) and `tts_playing` (`__TTS__:1`/`0`) prevent sleeping mid-task/speech.
  - `HOLD_TO_TALK_VK` (`F8` global hotkey), `HANDS_FREE_SILENCE_FRAMES` (~`1`s silence wait), `HANDS_FREE_MAX_FRAMES` (`30`s max).
  - Filtering thresholds in `transcribe_frames`: `no_speech_prob > 0.45`, `avg_logprob < -0.95`, `n_speech < 8`, `HALLUCINATIONS` set, vocab hints (`VOCAB_PROMPT` / `VOCAB_HOTWORDS` including `Bruno, VS Code, Antigravity, Chrome, Brave`).
  - Wake regex `WAKE_RE`: tolerates `"hey/hi/ok/okay/yo/please"` + `"bruno/buno/pruno/bruna/brunos/runo/jarvis"`.

### Build, Test, Install, and Log Commands (PowerShell 5.1)
- **Targeted unit tests (release, offline)**:
  ```powershell
  cargo test --release --offline -- fewer_approvals_read_only_and_setting_toggle ui_action_requires_approval_only_for_mutating_actions
  ```
  (Last run: `2 passed; 0 failed; 11 filtered out` in `1.44s`.)
- **Build Release**:
  ```powershell
  cargo build --release --offline
  ```
- **Deploy updated exe to installed path**:
  ```powershell
  Stop-Process -Name minecraft-dog-pet -ErrorAction SilentlyContinue
  Copy-Item "target\release\minecraft-dog-pet.exe" "$env:LOCALAPPDATA\Programs\HuskyDesktopPet\minecraft-dog-pet.exe" -Force
  ```
- **Launch installed Bruno**:
  ```powershell
  Start-Process "$env:LOCALAPPDATA\Programs\HuskyDesktopPet\minecraft-dog-pet.exe"
  ```
- **Inspect live logs & Whisper/timing lines**:
  ```powershell
  Get-Content "$env:LOCALAPPDATA\HuskyVoice\bruno.log" -Tail 80 -Wait
  ```
- **Build installer**:
  ```powershell
  powershell -ExecutionPolicy Bypass -File ".\installer\build-installer.ps1"
  ```

## 4. Files: What Each One Does

- **`src/main.rs`** — Main `winit` event loop, tray/window management, user text/paste handling, `submit_prompt`, `UserEvent` handling (`LlmSentence`, `LlmReply`, `WakeEvent::{BargeIn, WakeCalled, Command, Cancelled, Error}`, `AutoDecision`), and Settings (`SET`) row click handlers (including row `11` `APPROVAL PROMPTS` toggle and `set_task_running` / `log_first_reply_if_pending` calls). **Unit/compile verified** via `cargo build --release --offline`; **untested** live after latest edit.
- **`src/llm.rs`** — Ollama HTTP client (`qwen3.5:4b`), optional free cloud API routing, system prompt loading (`SKILL.md` / `Modelfile` — exact internals not inspected in this resume), active tool filtering (`active_tools`), multi-step tool loop, timeouts, and vision `"what's on my screen"` fast path (`num_predict ~ 250` direct reply for plain screen queries). Earlier vision/fast-reply path **tested live**; full file not inspected in this session (**unknown** latest line count).
- **`src/actions.rs`** — Built-in tool execution (`execute_tool`), `active_tools` dispatch validation, `PendingApproval` state & `request_approval`/`approve_pending_action`/`reject_pending_action`, `APPROVAL_PROMPTS_ENABLED`, `is_read_only_command`, `is_protected_input_window`, `ui_action_requires_approval`, `input_action_requires_approval`, `log_to_file` (with `redact_api_keys`), `SpeechTimingTracker` (`mark_speech_end`, `clear_speech_timing`, `log_first_reply_if_pending`, `log_first_sound_if_pending`), and unit tests. Approval gating & read-only filter are **unit test only** (12 passed, 1 ignored); timing logging & live execution after final edit **untested**.
- **`src/voice.rs`** — Speech input and TTS output (`JarvisVoice` Kokoro ONNX + PowerShell SAPI fallback, `WakeListener`, Python `spawn_whisper_ear` worker using `faster-whisper` `large-v3-turbo` CUDA `int8_float16` with `base.en` CPU `int8` fallback, Windows fallback ear `spawn_ps_ear`). Implements `AWAKE_TIMEOUT_SECS = 60.0`, `__TASK__:1`/`0`, `__TTS__:1`/`0`, barge-in interruption, `F8` hold-to-talk (`__HOLD__:1`/`0`), `__VOICE_TIMING__:<ms>` emission, and `log_first_sound_if_pending()`. Compiled cleanly; live mic/Whisper/TTS turn after latest edit **untested**.
- **`src/pet.rs`** — `PetRenderer` software pixel renderer: chat panel (`chat_panel_rect`), scrollable chat history, ORB mode (`orb_center_rect`), Settings panel layout (`settings_row_rects`, `draw_settings_panel` with 12 rows across 4 groups including `APPROVAL PROMPTS`), pet animations, toys, and accessories. Visual layout of row `11` (`h = 306.0`) **untested** live (compiled only).
- **`src/mcp.rs`** — Concurrent stdio MCP client connecting to servers in `mcp-servers.json` (e.g., filesystem & Playwright), schema compaction, null-argument cleanup, auto-reconnect. Earlier integration **tested live**; untouched recently (**unknown** exact current contents).
- **`src/husky2d.rs` & `src/dog.rs`** — 2D pixel-art Husky sprite drawing (`16` animations) and 3D golden puppy pose/drawing (`target_pose`, `DogStyle`). **Tested live** in earlier sessions; untouched recently.
- **`src/audio.rs`** — Pet sound effects (`Bark`, `play_yip`, `play_bark`, etc.). **Tested live** in earlier sessions; untouched recently.
- **`src/desktop.rs`** — Multi-monitor display detection, non-maximized window geometry detection across primary/secondary displays, and bottom-edge maximized fallback for window hopping. **Tested live** in earlier sessions; untouched recently.
- **`src/bin/setup.rs`** & **`installer/build-installer.ps1`** — Single-file Rust Windows installer (`dist\HuskyDesktopPet-Setup.exe`) configuring shortcuts, autostart, Ollama + models, and MCP config. **Tested live** in earlier builds, though model/installer parity with `qwen3.5:4b` is **unknown** right now.
- **`README.md`**, **`SKILL.md`**, **`mcp-servers.json`**, **`Modelfile`**, **`HANDOFF.md`** — Project docs, Bruno persona/tool instructions, MCP server config, Ollama Modelfile (`unknown` if still `qwen2.5`), and this handoff document.

## 5. Tools and Approval Rules

### Built-In & MCP Tool Inventory (from `SKILL.md`, `README.md`, `actions.rs`)
- **Direct / OS & Browser Tools**: `open_app`, `open_url` (supports explicit `browser`: `brave`, `chrome`, `edge`, `firefox`), `open_folder`, `create_folder`, `open_extension_store`, `window_control`, `media_control`, `clipboard_read`, `clipboard_copy`, `set_brightness`, `set_timer`. (Earlier browser/app routing **tested live**; full current tool list status **unknown** beyond what is listed here.)
- **Awareness, Companion & Memory**: `get_system_stats`, `get_screen_context`, `get_weather`, `remember_fact`, `set_voice`, `set_voice_pacing`, `set_dog_style`, `set_pet_accessory`.
- **Computer Use & Vision**:
  - `screen_see`: DPI-aware screenshot (`1280`px downscaled capture + UIA tree + WinRT OCR coordinates; fast `num_predict ~ 250` direct path for plain screen questions) — **tested live** earlier (`3.93-5.31s`).
  - `ui_action`: UIA + OCR control lookup (`snapshot`, `wait`, `wait_gone`, `click`, `double_click`, `set_value`, `invoke`, `focus`).
  - `mouse_action`: pixel click/double-click/right-click/move/drag/scroll.
  - `keyboard_action`: typing & hotkeys (`window=...`).
- **Files, Cloud & Shell**:
  - `write_document_file`: writes strictly inside `Documents`, rejects outside paths and refuses overwrites — **unit test only** (earlier test).
  - `vscode_open`: clears host Electron env vars, writes optional content, opens file in VS Code.
  - `cloud_drive`: OneDrive (`SkyDrive`), Google Drive, Dropbox, and local `Documents\SkyDrive` inspect/search/read/save_note/open.
  - `run_command`: PowerShell 5.1 command execution (`120`s timeout; hard-blocks `format `, `diskpart`, `bcdedit`, `shutdown `, `reg delete hklm`, `rm -rf c:\`, `rd /s /q c:\`, `del /s /q c:\`).
  - **MCP (`src/mcp.rs`)**: `mcp__filesystem__*` (`Documents`, `Desktop`, `Downloads`) and `mcp__playwright__*`.

### Direct Commands, Approval Flow & Timing Internals
- **Direct App Routing**: Requests like `"open VS Code"` or `"open Chrome"` handle direct app launch in code (`actions.rs` fast path), avoiding LLM multi-step mistakes (**unit test only** via `parse_direct_app_command` in `actions.rs`, not re-run in final targeted test).
- **Timing Instrumentation Hooks (`[timing]` in `bruno.log`)**:
  - `voice.rs` captures `eos_ts = time.time()` right before `transcribe_frames(...)`, emits `__VOICE_TIMING__:<tx_ms>` before `__CMD__:...`, and `WakeListener` calls `actions::mark_speech_end(tx_ms)` -> logs `[timing] speech_end_to_transcript_ms=<ms>`.
  - `main.rs` calls `actions::clear_speech_timing()` on typed `submit_prompt` (so typed prompts don't log against stale speech) and `actions::log_first_reply_if_pending()` on `LlmSentence` / `LlmReply` -> logs `[timing] speech_end_to_first_reply_ms=<ms>`.
  - `voice.rs` calls `actions::log_first_sound_if_pending()` when `Sink::append` (Kokoro ONNX) or PowerShell SAPI writes output -> logs `[timing] speech_end_to_first_sound_ms=<ms>`.

### Skill Routing & Behavioral Rules (`SKILL.md`)
- **Tree-first screen reading**: When Raunak refers to an app, `"this"`, an error, or screen content, call `screen_see` (or `ui_action(action='snapshot', window='foreground')`) first rather than asking which app/file.
- **Shell & VS Code first**: Use `vscode_open`, `write_document_file` (for `Documents` reports, no overwrite), or `run_command` (PowerShell 5.1, no `&&`/`||`) rather than brittle `Ctrl+N` / GUI typing chains.
- **Multi-step discipline**: When operating GUI apps without CLI support, continue with `ui_action`/`keyboard_action`/`screen_see` until all steps finish; never repeat steps already reported complete.
- **Browser & search routing**: Use `open_url(url=..., query=..., browser=...)` directly in one call for named browsers (`chrome`, `brave`, `edge`, `firefox`) and YouTube searches; reserve `mcp__playwright__*` for live page automation when no specific browser was named.
- **Missing details & honesty**: Ask one short clarifying question instead of guessing (e.g., folder location if neither `Desktop`, `Documents`, `Downloads`, nor an explicit path was given; missing extension name/browser; missing summary text if clipboard wasn't requested). Never claim an action succeeded without a real tool success result.

### Settings Panel (`SET`) Layout (`pet.rs`, `main.rs`, indices `0..11`)
| Index | Label | Values / Behavior | Status |
|---|---|---|---|
| `0` | `24/7 MIC & CUT-OFF` | `ON` (default) / `OFF` | **tested live** earlier |
| `1` | `WAKE WORD (BRUNO)` | `REQUIRED` (default) / `OPEN MIC` | **tested live** earlier |
| `2` | `MIC INPUT DEVICE` | Cycles input devices (`Default Mic` default) | **tested live** earlier |
| `3` | `SPEAKER OUTPUT` | `ON` (default) / `OFF` | **tested live** earlier |
| `4` | `SPEAKER VOICE` | `af_heart` default (`af_bella`, `af_nova`, `af_sarah`, `af_sky`, `am_adam`, `am_michael`) | **tested live** earlier |
| `5` | `VOICE SPEED` | `0.88X` / `1.05X` (default) / `1.25X` | **tested live** earlier |
| `6` | `WINDOW CONTEXT` | `ON` (default) / `OFF` | **tested live** earlier |
| `7` | `AUTO READ DISPLAY` | `ON` (default) / `OFF` | **tested live** earlier |
| `8` | `SCREENSHOT` | `CAPTURE & ATTACH` / `ATTACHED (CLICK CLEAR)` | **tested live** earlier |
| `9` | `AI BRAIN MODE` | `LOCAL (FREE)` (default) / `FREE API (HYBRID)` | **tested live** earlier |
| `10` | `PASTE FREE API KEY` | Reads clipboard Gemini (`AIza`) / Groq (`gsk_`) key | **tested live** earlier |
| `11` | `APPROVAL PROMPTS` | `ON` (default) / `OFF` (controls `APPROVAL_PROMPTS_ENABLED`) | **untested** visually; logic **unit test only** |

### Current Approval Rules (`src/actions.rs`)
- Controlled globally by `APPROVAL_PROMPTS_ENABLED` (`set_approval_prompts_enabled` / `approval_prompts_enabled()`, default `true`), toggled in Settings (`SET` row `11`: `APPROVAL PROMPTS` `ON`/`OFF`). When `OFF`, all `request_approval` prompts are bypassed (destructive hard-block strings in `run_command_result` still block).
- When `APPROVAL_REQUIRED` triggers, code records `PendingApproval` (`action_label`, `target_label`, `ToolCall`), ends the turn, shows the code-generated command/target to the user, and executes the exact stored `ToolCall` once via `approve_pending_action()` + `consume_approved_call()` on `"yes"`/`"approve"`.
- **No prompt (when `APPROVAL PROMPTS = ON`)**:
  - Opening apps (`open_app`), URLs/searches (`open_url`), `screen_see`, `ui_action(snapshot|wait|wait_gone)`, info getters — **unit test only** (`wait_gone`) / earlier **tested live**.
  - Normal `ui_action(click|double_click|set_value|invoke)` in non-protected windows without sensitive labels — **unit test only** (`Chrome` + `Search`).
  - Normal `mouse_action` / `keyboard_action` in explicitly named non-protected windows can proceed; unnamed targets require approval — **unit test only**.
  - Simple read-only `run_command` matching `is_read_only_command`: no newlines, `;`, `&&`, `||`, `>`, `<`, `$(`, backticks, or write/delete/install/network tokens; every `|` segment begins with an allowlisted read-only command (`Get-Date`, `Get-Location`, `Get-ChildItem`, `Get-Content`, `Get-Item`, `Get-ItemProperty`, `Get-Process`, `Get-Service`, `Get-ComputerInfo`, `Get-Host`, `Get-Uptime`, `Get-Timezone`, `Get-Culture`, `Get-Clipboard`, `Get-NetIPAddress`, `Get-NetAdapter`, `Get-Volume`, `Get-Disk`, `Get-Partition`, `Get-PSDrive`, `Get-WmiObject`, `Get-CimInstance`, `Get-Command`, `Get-Help`, `Get-Alias`, `Get-History`, `Get-Hotfix`, `Get-ExecutionPolicy`, `Select-Object`, `Select-String`, `Where-Object`, `Sort-Object`, `Measure-Object`, `Format-Table`, `Format-List`, `Out-String`, `ConvertTo-Json`, `Write-Output`, `dir`, `ls`, `pwd`, `echo`, `type`, `cat`, `findstr`, `where`, `where.exe`, `which`, `whoami`, `hostname`, `ver`, `systeminfo`, `tasklist`, `ipconfig`, `ping`, `nslookup`, `tracert`, `netstat`, `arp`, `nvidia-smi`; safe `git status|log|diff|branch|show|rev-parse|remote`; safe `ollama list|ps|--version|-v`; `--version`/`-v`/`-V` on `python|cargo|node|rustc`) — **unit test only**.
- **Still asks approval (when `APPROVAL PROMPTS = ON`)**:
  - `ui_action` with sensitive tokens (`delete`, `remove`, `erase`, `trash`, `purge`, `send`, `submit`, `post`, `publish`, `reply`, `email`, `mail`, `overwrite`, `replace`, `save`, `install`, `uninstall`, `buy`, `purchase`, `order`, `pay`, `checkout`, `transfer`, `format`, `confirm`) or inside protected windows — **unit test only** (`Save`, `Delete`).
  - `keyboard_action` / `mouse_action` / `ui_action` targeting protected terminals, Run box (`Win+R` or `Run`), or IDEs (`Windows PowerShell`, `pwsh`, `Terminal`, `cmd`, `bash`, `sh`, VS Code, Antigravity, Cursor, JetBrains, etc.) — **unit test only** (`Windows PowerShell` tested; runtime foreground detection **untested**).
  - Overwriting existing files in `vscode_open` or `cloud_drive(save_note)` — **unit test only** (earlier suite; not re-run in final check).
  - Any `run_command` not matched cleanly by `is_read_only_command` (e.g., `Remove-Item`, `>`, `;`, `winget install`) — **unit test only**.

## 6. History: What Changed, Why, How It Was Tested

1. **Multi-Monitor Window Hopping & Maximized OLED Taskbar Mode**
   - **Change/Why**: User keeps the Windows taskbar hidden due to OLED burn-in and uses two displays. Tuned `desktop.rs` / `pet.rs` so Bruno jumps cleanly across non-maximized windows on both primary and secondary monitors, restores `20%` sleep chance, and walks along the bottom monitor edge only when all windows are maximized.
   - **Tested**: **tested live** (user confirmed `"bro perfect"` before subsequent Jarvis/LLM iterations).

2. **MCP, Browser Routing, Installer & GitHub Repo**
   - **Change/Why**: Improved MCP tool handling (`mcp.rs`), fixed browser preference routing (`open Brave` had opened Edge), created single-file installer (`bin/setup.rs`, `dist/HuskyDesktopPet-Setup.exe`) including Ollama/models, fixed double-launch bug on installer finish, and pushed to `0xwrdo/Husky-desktop-pet`.
   - **Tested**: **tested live** earlier (user built and tested installer; installer parity with later `qwen3.5:4b` switch is **unknown**).

3. **Jarvis Mode, Persona (`Bruno`), Female Voice & Minimal UI**
   - **Change/Why**: Renamed pet to Bruno, adopted warm empathetic female humanoid-husky persona (`SKILL.md`), switched default voice to female Kokoro ONNX (`af_heart`) with SAPI fallback, added ChatGPT/Claude-style history drawer + glowing `ORB` + compact `SET` panel, fixed clipboard paste, added `cloud_drive` (`SkyDrive`) and Computer Use (`screen_see`, `ui_action`, `mouse_action`, `keyboard_action`).
   - **Tested**: **tested live** in iterative sessions (screenshots in conversation artifacts); individual later fixes tested separately below.

4. **Model Migration (`qwen2.5` -> `qwen3.5:4b`) & Multi-Step Safety Hardening**
   - **Change/Why**: Replaced dual `qwen2.5:7b` + `qwen2.5vl:3b` setup with `qwen3.5:4b` for RTX 5060 `8 GB` VRAM (`16 GB` RAM). Fixed VS Code child env leakage, added tool/model timeouts (`120`s command timeout + child kill), added `active_tools` validation, code-driven `APPROVAL_REQUIRED` + exact replay on approval, `write_document_file` scoped to `Documents`, overwrite guards, and direct code fast-path for `"open VS Code"` / `"open Chrome"`.
   - **Tested**: **unit test only** / multi-step scripts earlier (**unknown** full pass rate after final relaxation edits; earlier `3`-step/`5`-step suite hung once at `28` min before timeouts were added).

5. **Speech Upgrade (`voice.rs`: F8 Hold-to-Talk & `large-v3-turbo` CUDA)**
   - **Change/Why**: Added `F8` hold-to-talk (no silence cutoff), raised hands-free silence wait to ~`1`s and max recording to `30`s, added vocab hint (`Bruno, VS Code, Antigravity, Chrome, Brave`), logged Whisper vs Windows fallback, switched to Whisper `large-v3-turbo` CUDA (`int8_float16`) warmed at startup (`4.6-5.5s`) with automatic CPU `base.en` (`int8`) fallback.
   - **Tested**: **tested live** earlier with both Whisper + `qwen3.5:4b` loaded (`qwen3.5:4b` VRAM residency verified earlier; ongoing voice accuracy/no-reply issues reported later).

6. **Vision Screen Query Speedup & Installer UI Fix**
   - **Change/Why**: Downscaled screenshots to `1280`px (`60`s vision timeout), added stage timing logs, set `num_predict ~ 250` on vision queries, and bypassed second LLM turn for plain `"what's on my screen"` answers (`3.93-5.31s` total across 3 earlier runs). Fixed installer UI bug shown in screenshot (`setup.rs`) and logged Whisper heard + Bruno reply (redacting API keys) to `%LOCALAPPDATA%\HuskyVoice\bruno.log`.
   - **Tested**: Vision speedup **tested live** (`3` runs earlier); `ui_action` mutating gate **unit test only**; installed exe synced.

7. **Latest Change Set (Hands-Free 60s Awake, Fewer Approvals, Latency Timing)**
   - **Change/Why**:
     - `voice.rs` & `main.rs`: Increased awake window from `15`s to `60`s (`AWAKE_TIMEOUT_SECS = 60.0`), prevented sleeping while tasks run (`__TASK__:1`/`0`), removed spurious `7.5`s `__CANCEL__` on wake-word calls, and preserved wake-word-free barge-in corrections.
     - `actions.rs`, `pet.rs`, `main.rs`: Exempted normal clicks/typing in non-protected windows and safe read-only commands (`is_read_only_command`) from prompts while keeping sensitive/overwrite/terminal/non-read-only gates, plus `APPROVAL PROMPTS` toggle in Settings (`ON` default).
     - `voice.rs`, `actions.rs`, `main.rs`: Added `speech_end_to_transcript_ms`, `speech_end_to_first_reply_ms`, and `speech_end_to_first_sound_ms` logging to `bruno.log`.
   - **Tested**: `fewer_approvals_read_only_and_setting_toggle` and `ui_action_requires_approval_only_for_mutating_actions` (**unit test only**, passed); release binary rebuilt and copied to `%LOCALAPPDATA%\Programs\HuskyDesktopPet\minecraft-dog-pet.exe`; live runtime behavior **untested**.

## 7. Test Results, Failures, and Unknowns

### Latest Observed Verification Results (Final Code State)
- **Rust unit tests — `unit test only`**:
  - Command: `cargo test --all-targets --all-features -- --test-threads=1`
  - Result: `test result: ok. 12 passed; 0 failed; 1 ignored`
  - Covered:
    - `actions::tests::fewer_approvals_read_only_and_setting_toggle`: `ok` (verified `Get-Date`, piped `Get-Process | Select-Object -First 5`, `git status` pass without prompt; `Remove-Item`, `>`, `winget install`, `;` chaining prompt; normal `ui_action`/`input_action` on `Chrome` allowed; `Delete` button and `Windows PowerShell` prompt; toggling `set_approval_prompts_enabled(false)` skips prompts).
    - `actions::tests::ui_action_requires_approval_only_for_mutating_actions`: `ok` (verified `click`, `double_click`, `set_value`, `invoke` with `name="Save"` require approval; `wait_gone` does not).
- **Release build & deployment**:
  - `cargo build --release --offline`: exited `0` (`6.53s`).
  - `Copy-Item "target\release\minecraft-dog-pet.exe" "$env:LOCALAPPDATA\Programs\HuskyDesktopPet\minecraft-dog-pet.exe" -Force`: succeeded (`8184320` bytes, timestamp `12/27/2026 9:50:55 PM`).

### Earlier / Pre-Final-Edit Results (Stale Relative to Final Edit)
- **Vision screen-query speed**: **tested live** earlier (`3.93-5.31s` total across 3 runs with Whisper + `qwen3.5:4b` loaded); re-test on current build needed.
- **Whisper `large-v3-turbo` CUDA startup**: **tested live** earlier (`4.6-5.5s` warmup); post-edit live transcription quality and timing **untested**.
- **28-minute hang during earlier 5-test automation run**: Historical failure prior to adding child-process kill and timeouts; fixed in earlier cycle (**untested** whether the current relaxed-approval policy passes all 5 historical multi-step tests end-to-end).

### Feature & Verification Matrix
| Area | State | Source / Evidence |
|---|---|---|
| Release build + installed exe copy | Compiled (`8184320` bytes) | `cargo build --release --offline`, `Copy-Item` |
| Read-only `run_command` allowlist | **unit test only** (`ok`) | `fewer_approvals_read_only_and_setting_toggle` |
| Normal `ui_action`/`input_action` skip vs terminal/sensitive ask | **unit test only** (`ok`) | `fewer_approvals_read_only_and_setting_toggle` |
| `ui_action` mutating (`Save`) vs `wait_gone` | **unit test only** (`ok`) | `ui_action_requires_approval_only_for_mutating_actions` |
| `APPROVAL PROMPTS` `ON`/`OFF` API toggle | **unit test only** (`ok`) | `fewer_approvals_read_only_and_setting_toggle` |
| `APPROVAL PROMPTS` Settings UI row `11` click & render | **untested** live | `pet.rs`, `main.rs` |
| 60s awake window, task-running lock, mid-speech barge-in | **untested** live | `voice.rs`, `main.rs` |
| Latency `[timing]` log lines in `bruno.log` | **untested** live | `voice.rs`, `actions.rs`, `main.rs` |
| Live Whisper `large-v3-turbo` accuracy & reply delivery | **untested** (bug reported prior to edits) | User report; check `bruno.log` live |
| `F8` hold-to-talk hotkey | **untested** in latest build | `voice.rs` |
| Remaining `11` crate unit tests | **untested** (`11 filtered out`) | Check `keyboard_and_mouse_...` test compatibility |
| Multi-monitor hopping, 2D/3D pet, OLED bottom-edge idle | **tested live** earlier | Confirmed by user prior to Jarvis/voice updates |
| Vision `"what's on my screen"` speedup (`3.93-5.31s`) | **tested live** earlier (stale) | `llm.rs`, `actions.rs` |
| Installer `dist\HuskyDesktopPet-Setup.exe` with `qwen3.5:4b` | **unknown** | `bin/setup.rs`, `installer/build-installer.ps1` |

### Untested & Unknown Items (Verify Next)
- **11 filtered-out unit tests (`actions.rs` / rest of crate)**: **untested** in final run (`unknown` pass/fail status — notably check `keyboard_and_mouse_require_approval_on_protected_or_unnamed_windows`, which previously asserted unnamed windows always required approval).
- **Live voice conversation flow (after final edit)**: **untested** — `"Hey Bruno"` wake, 60s awake timeout, `__TASK__:1`/`0` sleeping prevention, barge-in interruption, and `F8` hold-to-talk.
- **No-reply voice bug, slow replies & mishearing**: **untested** on latest build; root cause in live user environment **unknown** until `[timing]` and `[whisper] heard:` entries from `%LOCALAPPDATA%\HuskyVoice\bruno.log` are captured live.
- **UI rendering & click hit-test of Settings (`SET`) row `11` (`APPROVAL PROMPTS`)**: **untested** visually/live (`panel` height `306.0` scaled by DPI).
- **`[timing]` log output (`speech_end_to_transcript_ms`, `speech_end_to_first_reply_ms`, `speech_end_to_first_sound_ms`)**: **untested** live (including Kokoro ONNX vs SAPI fallback timing path).
- **Foreground protected-window heuristic when `window=""` at runtime**: **untested** live (`foreground_or_point_window_title` Win32 call for PowerShell/Terminal/IDE vs browser/Notepad).
- **Installer (`dist\HuskyDesktopPet-Setup.exe`) & `Modelfile` / `mcp-servers.json` contents**: **unknown** whether installer currently pulls `qwen3.5:4b` or still references outdated `qwen2.5` models (`README.md` is outdated).
- **`bruno_review.zip` contents & currency**: **unknown** (open in editor, not inspected or regenerated).
