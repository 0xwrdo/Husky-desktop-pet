use arboard::Clipboard;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;

use crate::pet::{AccessoryKind, CollarColor, DogStyle, PetState, ToyKind};

#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub name: String,
    pub arguments: Value,
}

pub const RUN_COMMAND_TIMEOUT_SECS: u64 = 120;

/// Side-effect returned to the UI/pet layer after executing a tool.
#[derive(Debug, Clone)]
pub enum PetEffect {
    None,
    SetState(PetState),
    SetToy(ToyKind),
    SetAccessory(AccessoryKind),
    SetStyle(DogStyle),
    SetCollar(CollarColor),
    JumpToApp {
        app_query: String,
        then_state: Option<PetState>,
    },
    SetTimer {
        seconds: u64,
        label: String,
    },
    SetVoice(bool),
    SetPacing {
        speed: Option<f32>,
        depth: Option<String>,
    },
    Bark,
}

pub struct ToolResult {
    pub output: String,
    pub effect: PetEffect,
}

fn redact_api_keys(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut i = 0;
    let bytes = msg.as_bytes();
    while i < bytes.len() {
        let rem = &msg[i..];
        let matched = ["AIza", "gsk_", "sk-", "ghp_", "gho_", "xoxb-"]
            .iter()
            .any(|p| rem.starts_with(p));
        if matched {
            let end = rem
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .unwrap_or(rem.len());
            if end >= 14 {
                out.push_str("[REDACTED_KEY]");
                i += end;
                continue;
            }
        }
        if let Some(ch) = rem.chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

pub fn log_to_file(msg: &str) {
    use std::io::Write;
    let dir = voice_data_dir();
    let path = dir.join("bruno.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 1_048_576 {
            let old = dir.join("bruno.log.old");
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&path, &old);
        }
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let safe_msg = redact_api_keys(msg);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "[{ts}] {safe_msg}");
    }
}

pub fn parse_direct_app_command(input: &str) -> Option<&'static str> {
    let clean: String = input
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c.is_ascii_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }

    // Do not intercept multi-step or web/file/UI tasks
    if words.iter().any(|w| {
        matches!(
            *w,
            "and"
                | "then"
                | "search"
                | "youtube"
                | "google"
                | "file"
                | "folder"
                | "create"
                | "write"
                | "run"
                | "stats"
                | "clipboard"
                | "note"
                | "website"
                | "type"
                | "click"
                | "press"
        )
    }) {
        return None;
    }

    let mut slice = words.as_slice();
    loop {
        match slice {
            ["hey", rest @ ..]
            | ["hi", rest @ ..]
            | ["ok", rest @ ..]
            | ["okay", rest @ ..]
            | ["yo", rest @ ..]
            | ["bruno", rest @ ..]
            | ["jarvis", rest @ ..]
            | ["please", rest @ ..]
            | ["can", "you", rest @ ..]
            | ["could", "you", rest @ ..]
            | ["would", "you", rest @ ..]
            | ["just", rest @ ..] => slice = rest,
            _ => break,
        }
    }
    while let Some(&last) = slice.last() {
        if matches!(last, "please" | "now" | "app") {
            slice = &slice[..slice.len() - 1];
        } else if slice.len() >= 2 && slice[slice.len() - 2] == "for" && last == "me" {
            slice = &slice[..slice.len() - 2];
        } else {
            break;
        }
    }

    let target = match slice {
        ["open", "up", rest @ ..]
        | ["open", rest @ ..]
        | ["launch", rest @ ..]
        | ["start", rest @ ..] => rest.join(" "),
        _ => return None,
    };

    let canonical = match target.as_str() {
        "vs code" | "vscode" | "visual studio code" | "code" => "vscode",
        "chrome" | "google chrome" => "chrome",
        "brave" | "brave browser" => "brave",
        "edge" | "microsoft edge" | "msedge" => "edge",
        "firefox" | "mozilla firefox" => "firefox",
        "antigravity" => "antigravity",
        "cursor" => "cursor",
        "notepad" => "notepad",
        "calculator" | "calc" => "calculator",
        "terminal" | "windows terminal" | "wt" => "terminal",
        "powershell" | "pwsh" => "powershell",
        "cmd" | "command prompt" => "cmd",
        "explorer" | "file explorer" | "files" => "explorer",
        "spotify" => "spotify",
        "discord" => "discord",
        "steam" => "steam",
        "paint" | "mspaint" => "paint",
        "settings" | "windows settings" => "settings",
        "task manager" | "taskmgr" => "task manager",
        "vlc" => "vlc",
        "obs" => "obs",
        _ => return None,
    };

    Some(canonical)
}

pub fn try_handle_direct_app_command(input: &str) -> Option<ToolResult> {
    let canonical = parse_direct_app_command(input)?;
    log_to_file(&format!(
        "[direct_open] input={input:?} -> app={canonical:?}"
    ));
    Some(execute_tool(&ToolCall {
        name: "open_app".into(),
        arguments: json!({ "app_name": canonical }),
    }))
}

#[cfg(windows)]
fn clear_host_electron_env(cmd: &mut Command) {
    for (k, _) in std::env::vars_os() {
        if let Some(ks) = k.to_str() {
            if ks.eq_ignore_ascii_case("ELECTRON_RUN_AS_NODE")
                || ks.starts_with("VSCODE_")
                || ks.starts_with("ANTIGRAVITY_")
            {
                cmd.env_remove(&k);
            }
        }
    }
}

#[cfg(not(windows))]
fn clear_host_electron_env(_cmd: &mut Command) {}

#[cfg(windows)]
fn spawn_shell_open(target: &str, extra_arg: Option<&str>) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new("cmd");
    clear_host_electron_env(&mut cmd);
    cmd.args(["/C", "start", "", target]);
    if let Some(arg) = extra_arg {
        cmd.arg(arg);
    }
    cmd.creation_flags(CREATE_NO_WINDOW).spawn()
}

#[cfg(not(windows))]
fn spawn_shell_open(target: &str, extra_arg: Option<&str>) -> std::io::Result<std::process::Child> {
    let mut cmd = Command::new("xdg-open");
    clear_host_electron_env(&mut cmd);
    cmd.arg(extra_arg.unwrap_or(target));
    cmd.spawn()
}

fn find_start_menu_shortcut(query: &str) -> Option<PathBuf> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return None;
    }
    let mut roots = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    if let Some(progdata) = std::env::var_os("ProgramData") {
        roots.push(PathBuf::from(progdata).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    let mut stack = roots;
    let mut partial_match = None;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if stem == q {
                    return Some(path);
                }
                if partial_match.is_none() && stem.contains(&q) {
                    partial_match = Some(path);
                }
            }
        }
    }
    partial_match
}

#[cfg(windows)]
fn send_media_vk(vk: u8) {
    extern "system" {
        fn keybd_event(bVk: u8, bScan: u8, dwFlags: u32, dwExtraInfo: usize);
    }
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    unsafe {
        keybd_event(vk, 0, 0, 0);
        keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
    }
}

fn resolve_browser_or_app_exe(app_lower: &str) -> Option<(String, &'static [&'static str])> {
    let candidates: (&[&str], &[&str]) = match app_lower {
        "brave" | "brave browser" => (
            &[
                "%ProgramFiles%\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                "%ProgramFiles(x86)%\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                "%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
            ],
            &["--force-renderer-accessibility"],
        ),
        "chrome" | "google chrome" => (
            &[
                "%ProgramFiles%\\Google\\Chrome\\Application\\chrome.exe",
                "%ProgramFiles(x86)%\\Google\\Chrome\\Application\\chrome.exe",
                "%LOCALAPPDATA%\\Google\\Chrome\\Application\\chrome.exe",
            ],
            &["--force-renderer-accessibility"],
        ),
        "edge" | "microsoft edge" | "msedge" => (
            &[
                "%ProgramFiles(x86)%\\Microsoft\\Edge\\Application\\msedge.exe",
                "%ProgramFiles%\\Microsoft\\Edge\\Application\\msedge.exe",
            ],
            &["--force-renderer-accessibility"],
        ),
        "firefox" | "mozilla firefox" => (
            &[
                "%ProgramFiles%\\Mozilla Firefox\\firefox.exe",
                "%ProgramFiles(x86)%\\Mozilla Firefox\\firefox.exe",
            ],
            &[],
        ),
        "vscode" | "vs code" | "visual studio code" | "code" => (
            &[
                "%LOCALAPPDATA%\\Programs\\Microsoft VS Code\\Code.exe",
                "%ProgramFiles%\\Microsoft VS Code\\Code.exe",
                "%ProgramFiles(x86)%\\Microsoft VS Code\\Code.exe",
            ],
            &["--force-renderer-accessibility"],
        ),
        "cursor" => (
            &[
                "%LOCALAPPDATA%\\Programs\\cursor\\Cursor.exe",
                "%ProgramFiles%\\Cursor\\Cursor.exe",
            ],
            &["--force-renderer-accessibility"],
        ),
        "antigravity" => (
            &[
                "%LOCALAPPDATA%\\Programs\\Antigravity\\Antigravity.exe",
                "%ProgramFiles%\\Antigravity\\Antigravity.exe",
            ],
            &["--force-renderer-accessibility"],
        ),
        "spotify" => (&["%APPDATA%\\Spotify\\Spotify.exe"], &[]),
        "terminal" | "windows terminal" | "wt" => {
            (&["%LOCALAPPDATA%\\Microsoft\\WindowsApps\\wt.exe"], &[])
        }
        _ => (&[], &[]),
    };
    for raw in candidates.0 {
        let mut p = raw.to_string();
        for var in [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "LOCALAPPDATA",
            "APPDATA",
        ] {
            let tok = format!("%{var}%");
            if p.contains(&tok) {
                if let Ok(v) = std::env::var(var) {
                    p = p.replace(&tok, &v);
                }
            }
        }
        if std::path::Path::new(&p).exists() {
            return Some((p, candidates.1));
        }
    }
    None
}

#[cfg(windows)]
fn normalize_window_keyword(raw: &str) -> String {
    let q = raw.trim().to_ascii_lowercase();
    match q.as_str() {
        "vscode" | "vs code" | "code" => "visual studio code".into(),
        "chrome" => "google chrome".into(),
        "edge" | "msedge" => "edge".into(),
        "terminal" | "wt" => "terminal".into(),
        "explorer" | "files" => "file explorer".into(),
        _ => q,
    }
}

#[cfg(windows)]
fn list_non_pet_windows() -> Vec<(isize, String)> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
    };
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if matches!(
            title.as_str(),
            "Program Manager"
                | "Bruno Desktop Pet"
                | "Minecraft Wolf Pet"
                | "Windows Input Experience"
        ) {
            return 1;
        }
        let list = &mut *(lparam as *mut Vec<(isize, String)>);
        list.push((hwnd as isize, title));
        1
    }
    let mut wins = Vec::new();
    unsafe {
        EnumWindows(Some(cb), &mut wins as *mut Vec<(isize, String)> as LPARAM);
    }
    wins
}

#[cfg(windows)]
fn force_focus_hwnd(hwnd: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };
    let h = hwnd as HWND;
    unsafe {
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        } else {
            ShowWindow(h, SW_SHOW);
        }
        let fg = GetForegroundWindow();
        let fg_tid = if fg != 0 {
            GetWindowThreadProcessId(fg, std::ptr::null_mut())
        } else {
            0
        };
        let cur_tid = GetCurrentThreadId();
        let target_tid = GetWindowThreadProcessId(h, std::ptr::null_mut());
        if fg_tid != 0 && fg_tid != cur_tid {
            AttachThreadInput(cur_tid, fg_tid, 1);
        }
        if target_tid != 0 && target_tid != cur_tid {
            AttachThreadInput(cur_tid, target_tid, 1);
        }
        SetForegroundWindow(h);
        BringWindowToTop(h);
        if fg_tid != 0 && fg_tid != cur_tid {
            AttachThreadInput(cur_tid, fg_tid, 0);
        }
        if target_tid != 0 && target_tid != cur_tid {
            AttachThreadInput(cur_tid, target_tid, 0);
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(80));
}

#[cfg(windows)]
fn focus_matching_window(window_kw: &str) -> Option<String> {
    let q = normalize_window_keyword(window_kw);
    let wins = list_non_pet_windows();
    let found =
        if q.is_empty() || matches!(q.as_str(), "this" | "active" | "current" | "foreground") {
            wins.into_iter().next()
        } else {
            wins.into_iter()
                .find(|(_, title)| title.to_ascii_lowercase().contains(&q))
        }?;
    force_focus_hwnd(found.0);
    Some(found.1)
}

pub fn execute_tool(call: &ToolCall) -> ToolResult {
    match call.name.as_str() {
        "open_app" => {
            let Some(app) = call.arguments["app_name"].as_str() else {
                return ToolResult {
                    output: "Missing app_name argument.".into(),
                    effect: PetEffect::None,
                };
            };

            let app_lower = app.trim().to_ascii_lowercase();
            #[cfg(windows)]
            let wait_kw = normalize_window_keyword(&app_lower);

            if let Some((exe_path, extra_flags)) = resolve_browser_or_app_exe(&app_lower) {
                let mut cmd = Command::new(&exe_path);
                clear_host_electron_env(&mut cmd);
                for flag in extra_flags {
                    cmd.arg(flag);
                }
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                return match cmd.spawn() {
                    Ok(_) => {
                        #[cfg(windows)]
                        {
                            for _ in 0..22 {
                                std::thread::sleep(std::time::Duration::from_millis(160));
                                if let Some(title) = focus_matching_window(&wait_kw) {
                                    return ToolResult {
                                        output: format!("Opened and focused '{title}'."),
                                        effect: PetEffect::Bark,
                                    };
                                }
                            }
                        }
                        ToolResult {
                            output: format!("Opened {app}."),
                            effect: PetEffect::Bark,
                        }
                    }
                    Err(e) => ToolResult {
                        output: format!("Failed to open {app}: {e}"),
                        effect: PetEffect::None,
                    },
                };
            }

            let mapped = match app_lower.as_str() {
                "chrome" | "google chrome" | "browser" => Some("chrome.exe"),
                "edge" | "microsoft edge" | "msedge" => Some("msedge.exe"),
                "firefox" => Some("firefox.exe"),
                "brave" | "brave browser" => Some("brave.exe"),
                "vscode" | "vs code" | "visual studio code" | "code" => Some("code"),
                "terminal" | "windows terminal" | "wt" => Some("wt.exe"),
                "powershell" | "ps" => Some("powershell.exe"),
                "cmd" | "command prompt" => Some("cmd.exe"),
                "notepad" => Some("notepad.exe"),
                "calculator" | "calc" => Some("calc.exe"),
                "explorer" | "file explorer" | "files" => Some("explorer.exe"),
                "task manager" | "taskmgr" => Some("taskmgr.exe"),
                "settings" => Some("ms-settings:"),
                "paint" | "mspaint" => Some("mspaint.exe"),
                "snip" | "snipping tool" | "screenshot" => Some("ms-screenclip:"),
                "discord" => Some("discord"),
                "spotify" => Some("spotify"),
                "steam" => Some("steam"),
                "vlc" => Some("vlc.exe"),
                "obs" | "obs studio" => Some("obs64.exe"),
                "word" | "winword" => Some("winword.exe"),
                "excel" => Some("excel.exe"),
                "powerpoint" | "powerpnt" => Some("powerpnt.exe"),
                "minecraft" => Some("Minecraft.exe"),
                _ => None,
            };

            let shortcut_target =
                if mapped.is_none() || matches!(mapped, Some("discord" | "spotify" | "steam")) {
                    find_start_menu_shortcut(&app_lower)
                } else {
                    None
                };

            let owned_target = if let Some(lnk) = shortcut_target {
                lnk.to_string_lossy().into_owned()
            } else {
                mapped.unwrap_or(app.trim()).to_string()
            };

            match spawn_shell_open(&owned_target, None) {
                Ok(_) => {
                    #[cfg(windows)]
                    {
                        for _ in 0..20 {
                            std::thread::sleep(std::time::Duration::from_millis(160));
                            if let Some(title) = focus_matching_window(&wait_kw) {
                                return ToolResult {
                                    output: format!("Opened and focused '{title}'."),
                                    effect: PetEffect::Bark,
                                };
                            }
                        }
                    }
                    ToolResult {
                        output: format!("Opened {app}."),
                        effect: PetEffect::Bark,
                    }
                }
                Err(e) => ToolResult {
                    output: format!("Failed to open {app}: {e}"),
                    effect: PetEffect::None,
                },
            }
        }
        "open_folder" => {
            let Some(loc) = call.arguments["path"].as_str() else {
                return ToolResult {
                    output: "Missing path argument.".into(),
                    effect: PetEffect::None,
                };
            };
            let resolved = resolve_known_folder(loc);
            if !resolved.exists() {
                return ToolResult {
                    output: format!("Folder does not exist: {}", resolved.display()),
                    effect: PetEffect::None,
                };
            }
            let target = resolved.to_string_lossy().into_owned();
            match spawn_shell_open("explorer.exe", Some(&target)) {
                Ok(_) => ToolResult {
                    output: format!("Opened folder: {}", resolved.display()),
                    effect: PetEffect::Bark,
                },
                Err(e) => ToolResult {
                    output: format!("Failed to open folder {}: {e}", resolved.display()),
                    effect: PetEffect::None,
                },
            }
        }
        "open_url" => {
            let url_arg = call.arguments["url"].as_str().map(str::trim);
            let query_arg = call.arguments["query"].as_str().map(str::trim);
            let browser_arg = call.arguments["browser"]
                .as_str()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty() && s != "default");

            let final_url = match (url_arg, query_arg) {
                (Some(u), Some(q)) if !u.is_empty() && !q.is_empty() => {
                    let ul = u.to_ascii_lowercase();
                    let enc = percent_encode(q);
                    if ul.contains("youtube") || ul.contains("youtu.be") {
                        format!("https://www.youtube.com/results?search_query={enc}")
                    } else if ul.contains("github") {
                        format!("https://github.com/search?q={enc}")
                    } else if ul.contains("reddit") {
                        format!("https://www.reddit.com/search/?q={enc}")
                    } else if ul.contains("amazon") {
                        format!("https://www.amazon.com/s?k={enc}")
                    } else {
                        format!("https://www.google.com/search?q={enc}")
                    }
                }
                (Some(u), _) if !u.is_empty() => {
                    if u.starts_with("http://") || u.starts_with("https://") {
                        u.to_string()
                    } else {
                        format!("https://{u}")
                    }
                }
                (_, Some(q)) if !q.is_empty() => {
                    format!("https://www.google.com/search?q={}", percent_encode(q))
                }
                _ => {
                    return ToolResult {
                        output: "Missing url or query argument.".into(),
                        effect: PetEffect::None,
                    };
                }
            };

            if let Some(ref b) = browser_arg {
                if let Some((exe, extra_flags)) = resolve_browser_or_app_exe(b) {
                    let mut cmd = Command::new(&exe);
                    clear_host_electron_env(&mut cmd);
                    for flag in extra_flags {
                        cmd.arg(flag);
                    }
                    cmd.arg(&final_url);
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        cmd.creation_flags(0x0800_0000);
                    }
                    return match cmd.spawn() {
                        Ok(_) => ToolResult {
                            output: format!("Opened {final_url} in {b}."),
                            effect: PetEffect::Bark,
                        },
                        Err(e) => ToolResult {
                            output: format!("Failed to open {b}: {e}"),
                            effect: PetEffect::None,
                        },
                    };
                }
                return match spawn_shell_open(b, Some(&final_url)) {
                    Ok(_) => ToolResult {
                        output: format!("Opened {final_url} in {b}."),
                        effect: PetEffect::Bark,
                    },
                    Err(e) => ToolResult {
                        output: format!("Failed to open {final_url} in {b}: {e}"),
                        effect: PetEffect::None,
                    },
                };
            }

            match spawn_shell_open(&final_url, None) {
                Ok(_) => ToolResult {
                    output: format!("Opened in browser: {final_url}"),
                    effect: PetEffect::Bark,
                },
                Err(e) => ToolResult {
                    output: format!("Failed to open URL {final_url}: {e}"),
                    effect: PetEffect::None,
                },
            }
        }
        "media_control" => {
            let Some(action) = call.arguments["action"].as_str() else {
                return ToolResult {
                    output: "Missing action argument.".into(),
                    effect: PetEffect::None,
                };
            };
            let vk = match action.trim().to_ascii_lowercase().as_str() {
                "play_pause" | "play" | "pause" | "toggle" => Some(0xB3u8),
                "next" | "skip" => Some(0xB0u8),
                "prev" | "previous" | "back" => Some(0xB1u8),
                "stop" => Some(0xB2u8),
                "mute" | "unmute" => Some(0xADu8),
                "volume_up" | "up" | "louder" => Some(0xAFu8),
                "volume_down" | "down" | "quieter" => Some(0xAEu8),
                _ => None,
            };
            let Some(code) = vk else {
                return ToolResult {
                    output: "Unknown media action. Supported: play_pause, next, prev, stop, mute, volume_up, volume_down.".into(),
                    effect: PetEffect::None,
                };
            };
            #[cfg(windows)]
            send_media_vk(code);
            let _ = code;
            ToolResult {
                output: format!("Executed media control: {action}."),
                effect: PetEffect::Bark,
            }
        }
        "create_folder" => {
            let Some(name) = call.arguments["folder_name"].as_str() else {
                return ToolResult {
                    output: "Missing folder_name.".into(),
                    effect: PetEffect::None,
                };
            };
            let Some(parent) = call.arguments["parent_path"].as_str() else {
                return ToolResult {
                    output: "Missing parent_path; ask the user where to create the folder.".into(),
                    effect: PetEffect::None,
                };
            };
            if name.trim().is_empty()
                || name == "."
                || name == ".."
                || name
                    .chars()
                    .any(|c| "<>:\"/\\|?*".contains(c) || c.is_control())
                || name.ends_with(' ')
                || name.ends_with('.')
            {
                return ToolResult {
                    output: "That folder name is not valid on Windows.".into(),
                    effect: PetEffect::None,
                };
            }

            let parent = resolve_known_folder(parent);
            if !parent.is_dir() {
                return ToolResult {
                    output: format!("The parent folder does not exist: {}", parent.display()),
                    effect: PetEffect::None,
                };
            }
            let folder = parent.join(name);
            match std::fs::create_dir(&folder) {
                Ok(()) => ToolResult {
                    output: format!("Created folder: {}", folder.display()),
                    effect: PetEffect::None,
                },
                Err(e) => ToolResult {
                    output: format!("Couldn't create folder {}: {e}", folder.display()),
                    effect: PetEffect::None,
                },
            }
        }
        "open_extension_store" => {
            let Some(extension) = call.arguments["extension_name"].as_str() else {
                return ToolResult {
                    output: "Missing extension_name.".into(),
                    effect: PetEffect::None,
                };
            };
            let Some(browser) = call.arguments["browser"].as_str() else {
                return ToolResult {
                    output: "Missing browser; ask whether to use Chrome or Edge.".into(),
                    effect: PetEffect::None,
                };
            };
            let browser = browser.trim().to_ascii_lowercase();
            let (app, store) = match browser.as_str() {
                "chrome" | "google chrome" => ("chrome.exe", "https://chromewebstore.google.com/search/"),
                "edge" | "microsoft edge" => ("msedge.exe", "https://microsoftedge.microsoft.com/addons/search/"),
                _ => return ToolResult { output: "I can open the official Chrome Web Store or Microsoft Edge Add-ons. Which browser should I use?".into(), effect: PetEffect::None },
            };
            let query = percent_encode(extension.trim());
            let url = format!("{store}{query}");
            match spawn_shell_open(app, Some(&url)) {
                Ok(_) => ToolResult {
                    output: format!("Opened the official {browser} extension store search for '{extension}'. Review the listing and approve the install in the browser; I haven't installed it."),
                    effect: PetEffect::None,
                },
                Err(e) => ToolResult { output: format!("Couldn't open the {browser} extension store: {e}"), effect: PetEffect::None },
            }
        }
        "clipboard_copy" => {
            let Some(text) = call.arguments["text"].as_str() else {
                return ToolResult {
                    output: "Missing text argument.".into(),
                    effect: PetEffect::None,
                };
            };

            match Clipboard::new().and_then(|mut cb| cb.set_text(text.to_owned())) {
                Ok(_) => ToolResult {
                    output: "Copied text to clipboard.".into(),
                    effect: PetEffect::Bark,
                },
                Err(e) => ToolResult {
                    output: format!("Clipboard error: {e}"),
                    effect: PetEffect::None,
                },
            }
        }
        "clipboard_read" => match Clipboard::new().and_then(|mut cb| cb.get_text()) {
            Ok(text) => ToolResult {
                output: format!("Clipboard contains: {text}"),
                effect: PetEffect::None,
            },
            Err(_) => ToolResult {
                output: "Clipboard is empty or does not contain text.".into(),
                effect: PetEffect::None,
            },
        },
        "set_collar_color" => {
            let Some(color_str) = call.arguments["color"].as_str() else {
                return ToolResult {
                    output: "Missing color argument.".into(),
                    effect: PetEffect::None,
                };
            };

            if let Some(color) = CollarColor::from_str(color_str) {
                ToolResult {
                    output: format!("Changed collar color to {color_str}."),
                    effect: PetEffect::SetCollar(color),
                }
            } else {
                ToolResult {
                    output: format!(
                        "Unknown collar color '{color_str}'. Supported: red, blue, green, yellow, purple, orange, cyan, pink, white, black."
                    ),
                    effect: PetEffect::None,
                }
            }
        }
        "set_pet_state" => {
            let Some(state_str) = call.arguments["state"].as_str() else {
                return ToolResult {
                    output: "Missing state argument.".into(),
                    effect: PetEffect::None,
                };
            };

            let lower = state_str.trim().to_ascii_lowercase();
            if lower == "bone" {
                ToolResult {
                    output: "Bruno is chewing on a bone!".into(),
                    effect: PetEffect::SetToy(ToyKind::Bone),
                }
            } else if lower == "ball" || lower == "play" || lower == "playing" || lower == "fetch" {
                ToolResult {
                    output: "Bruno is playing with a bouncy ball!".into(),
                    effect: PetEffect::SetToy(ToyKind::Ball),
                }
            } else if let Some(state) = PetState::from_str(&lower) {
                ToolResult {
                    output: format!("Bruno is now {state_str}."),
                    effect: PetEffect::SetState(state),
                }
            } else {
                ToolResult {
                    output: format!(
                        "Unknown state '{state_str}'. Supported: idle, sit, walk, listen, bark, tilt, happy, thinking, confused, sleep, jump, play, ball, bone."
                    ),
                    effect: PetEffect::None,
                }
            }
        }
        "set_accessory" => {
            let Some(acc_str) = call.arguments["accessory"].as_str() else {
                return ToolResult {
                    output: "Missing accessory argument.".into(),
                    effect: PetEffect::None,
                };
            };
            if let Some(acc) = AccessoryKind::from_str(acc_str) {
                ToolResult {
                    output: format!("Updated puppy accessory to {acc_str}."),
                    effect: PetEffect::SetAccessory(acc),
                }
            } else {
                ToolResult {
                    output: format!(
                        "Unknown accessory '{acc_str}'. Supported: sunglasses, crown, party_hat, none."
                    ),
                    effect: PetEffect::None,
                }
            }
        }
        "set_dog_style" => {
            let Some(style_str) = call.arguments["style"].as_str() else {
                return ToolResult {
                    output: "Missing style argument.".into(),
                    effect: PetEffect::None,
                };
            };
            if let Some(style) = DogStyle::from_str(style_str) {
                ToolResult {
                    output: format!("Switched dog style to {style_str}."),
                    effect: PetEffect::SetStyle(style),
                }
            } else {
                ToolResult {
                    output: "Unknown style. Supported: 2d_husky or 3d_puppy.".into(),
                    effect: PetEffect::None,
                }
            }
        }
        "get_system_stats" => get_system_stats_result(),
        "get_screen_context" => get_screen_context_result(),
        "window_control" => {
            let action = call.arguments["action"].as_str().unwrap_or("list");
            let target = call.arguments["target"].as_str().unwrap_or("");
            window_control_result(action, target)
        }
        "set_brightness" => {
            let pct = call.arguments["percent"]
                .as_u64()
                .or_else(|| call.arguments["percent"].as_f64().map(|v| v.round() as u64));
            let Some(level) = pct else {
                return ToolResult {
                    output: "Missing percent (0-100).".into(),
                    effect: PetEffect::None,
                };
            };
            set_brightness_result(level.min(100) as u8)
        }
        "set_timer" => {
            let secs = call.arguments["seconds"]
                .as_u64()
                .or_else(|| {
                    call.arguments["minutes"]
                        .as_f64()
                        .map(|m| (m * 60.0).round() as u64)
                })
                .unwrap_or(0);
            if secs == 0 {
                return ToolResult {
                    output: "Specify seconds or minutes greater than 0.".into(),
                    effect: PetEffect::None,
                };
            }
            let label = call.arguments["label"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Timer done!")
                .to_string();
            ToolResult {
                output: format!("Set timer for {secs} seconds: {label}"),
                effect: PetEffect::SetTimer {
                    seconds: secs,
                    label,
                },
            }
        }
        "set_voice" => {
            let enabled = call.arguments["enabled"].as_bool().unwrap_or(true);
            ToolResult {
                output: if enabled {
                    "Jarvis voice replies enabled.".into()
                } else {
                    "Jarvis voice replies muted.".into()
                },
                effect: PetEffect::SetVoice(enabled),
            }
        }
        "set_voice_pacing" => {
            let pacing = call.arguments["pacing"]
                .as_str()
                .map(|s| s.trim().to_ascii_lowercase());
            let depth = call.arguments["depth"]
                .as_str()
                .map(|s| s.trim().to_ascii_lowercase());
            let speed = call.arguments["speed"]
                .as_f64()
                .map(|v| (v as f32).clamp(0.75, 1.5))
                .or_else(|| match pacing.as_deref() {
                    Some("faster" | "fast" | "quick") => Some(1.25),
                    Some("slower" | "slow" | "calm") => Some(0.88),
                    Some("normal" | "default") => Some(1.05),
                    _ => None,
                });
            let clean_depth = depth.as_deref().and_then(|d| match d {
                "short" | "brief" | "concise" => Some("short".to_string()),
                "detailed" | "deep" | "long" | "thorough" => Some("detailed".to_string()),
                "normal" | "balanced" | "default" => Some("normal".to_string()),
                _ => None,
            });
            ToolResult {
                output: format!(
                    "Updated pacing: speed={:?}, depth={:?}.",
                    speed, clean_depth
                ),
                effect: PetEffect::SetPacing {
                    speed,
                    depth: clean_depth,
                },
            }
        }
        "screen_see" => {
            let query = call.arguments["query"].as_str().unwrap_or("").trim();
            let window = call.arguments["window"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let save_path = call.arguments["save_path"].as_str().map(str::trim);
            match capture_screen_ocr_and_png(query, window, save_path, false) {
                Ok((summary, _)) => ToolResult {
                    output: summary,
                    effect: PetEffect::None,
                },
                Err(e) => ToolResult {
                    output: format!("Screen capture failed: {e}"),
                    effect: PetEffect::None,
                },
            }
        }
        "ui_action" => {
            let action = call.arguments["action"].as_str().unwrap_or("click");
            let window = call.arguments["window"].as_str().unwrap_or("");
            let name = call.arguments["name"].as_str().unwrap_or("");
            let role = call.arguments["role"].as_str().unwrap_or("");
            let text = call.arguments["text"].as_str().unwrap_or("");
            let timeout_ms = call.arguments["timeout_ms"].as_u64().unwrap_or(6000);
            let act_low = action.trim().to_ascii_lowercase();
            if let Some(target_win) = ui_action_requires_approval(&act_low, window, name, text) {
                let approved = consume_approved_call("ui_action", |a| {
                    a["action"]
                        .as_str()
                        .unwrap_or("")
                        .trim()
                        .eq_ignore_ascii_case(&act_low)
                        && a["window"].as_str().unwrap_or("") == window
                        && a["name"].as_str().unwrap_or("") == name
                        && a["role"].as_str().unwrap_or("") == role
                        && a["text"].as_str().unwrap_or("") == text
                });
                if !approved {
                    let label = if act_low == "set_value" {
                        let preview: String = text.chars().take(60).collect();
                        format!(
                            "ui_action(set_value, name={name:?}, role={role:?}, text={preview:?})"
                        )
                    } else {
                        format!("ui_action({act_low}, name={name:?}, role={role:?})")
                    };
                    return request_approval(label, target_win, call.clone());
                }
            }
            ui_action_result(action, window, name, role, text, timeout_ms)
        }
        "mouse_action" => {
            let action = call.arguments["action"].as_str().unwrap_or("click");
            let window = call.arguments["window"].as_str().unwrap_or("");
            let from_x = call.arguments["from_x"]
                .as_i64()
                .or_else(|| call.arguments["from_x"].as_f64().map(|v| v.round() as i64))
                .map(|v| v as i32);
            let from_y = call.arguments["from_y"]
                .as_i64()
                .or_else(|| call.arguments["from_y"].as_f64().map(|v| v.round() as i64))
                .map(|v| v as i32);
            let x = call.arguments["x"]
                .as_i64()
                .or_else(|| call.arguments["x"].as_f64().map(|v| v.round() as i64))
                .map(|v| v as i32);
            let y = call.arguments["y"]
                .as_i64()
                .or_else(|| call.arguments["y"].as_f64().map(|v| v.round() as i64))
                .map(|v| v as i32);
            let delta = call.arguments["scroll_delta"].as_i64().unwrap_or(360) as i32;
            if let Some(reason) =
                input_action_requires_approval(window, &[], x.or(from_x), y.or(from_y))
            {
                let approved = consume_approved_call("mouse_action", |a| {
                    a["action"].as_str() == Some(action)
                        && a["window"].as_str().unwrap_or("") == window
                        && a["x"] == call.arguments["x"]
                        && a["y"] == call.arguments["y"]
                        && a["from_x"] == call.arguments["from_x"]
                        && a["from_y"] == call.arguments["from_y"]
                });
                if !approved {
                    let coords = match (x, y) {
                        (Some(px), Some(py)) => format!("mouse_action({action}) at ({px}, {py})"),
                        _ => format!("mouse_action({action})"),
                    };
                    return request_approval(coords, reason, call.clone());
                }
            }
            mouse_action_result(action, from_x, from_y, x, y, delta)
        }
        "keyboard_action" => {
            let action = call.arguments["action"].as_str().unwrap_or("type");
            let text = call.arguments["text"].as_str().unwrap_or("");
            let window = call.arguments["window"].as_str().unwrap_or("");
            let keys: Vec<String> = if let Some(arr) = call.arguments["keys"].as_array() {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            } else if let Some(s) = call.arguments["keys"].as_str() {
                s.split('+')
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty())
                    .collect()
            } else {
                Vec::new()
            };
            if let Some(reason) = input_action_requires_approval(window, &keys, None, None) {
                let approved = consume_approved_call("keyboard_action", |a| {
                    a["action"].as_str() == Some(action)
                        && a["window"].as_str().unwrap_or("") == window
                        && a["text"].as_str().unwrap_or("") == text
                        && a["keys"] == call.arguments["keys"]
                });
                if !approved {
                    let label = if !text.is_empty() {
                        let preview: String = text.chars().take(60).collect();
                        format!("keyboard_action({action}): {preview:?}")
                    } else {
                        format!("keyboard_action({action}): {:?}", keys)
                    };
                    return request_approval(label, reason, call.clone());
                }
            }
            keyboard_action_result(action, text, &keys, window)
        }
        "cloud_drive" => {
            let action = call.arguments["action"].as_str().unwrap_or("status");
            let path = call.arguments["path"].as_str().unwrap_or("");
            let query = call.arguments["query"].as_str().unwrap_or("");
            let content = call.arguments["content"].as_str().unwrap_or("");
            let provider = call.arguments["provider"].as_str().unwrap_or("");
            cloud_drive_result(action, path, query, content, provider)
        }
        "run_command" => {
            let cmd = call.arguments["command"].as_str().unwrap_or("");
            let cwd = call.arguments["cwd"].as_str().unwrap_or("");
            run_command_result(cmd, cwd)
        }
        "vscode_open" => {
            let path = call.arguments["path"].as_str().unwrap_or("");
            let content = call.arguments["content"].as_str();
            let new_win = call.arguments["new_window"].as_bool().unwrap_or(false);
            vscode_open_result(path, content, new_win)
        }
        "write_document_file" => {
            let path = call.arguments["path"].as_str().unwrap_or("");
            let content = call.arguments["content"].as_str().unwrap_or("");
            write_document_file_result(path, content)
        }
        "remember_fact" => {
            let action = call.arguments["action"].as_str().unwrap_or("save");
            let fact = call.arguments["fact"].as_str().unwrap_or("");
            remember_fact_result(action, fact)
        }
        "jump_to_app" => {
            let app_query = call.arguments["app_name"]
                .as_str()
                .unwrap_or("other")
                .trim()
                .to_string();
            let then_state = call.arguments["then_action"]
                .as_str()
                .and_then(PetState::from_str);
            ToolResult {
                output: format!("Jumping onto app '{app_query}'."),
                effect: PetEffect::JumpToApp {
                    app_query,
                    then_state,
                },
            }
        }
        other => ToolResult {
            output: format!("Unknown tool: {other}"),
            effect: PetEffect::None,
        },
    }
}

#[cfg(windows)]
fn kill_process_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut k = Command::new("taskkill");
    k.args(["/F", "/T", "/PID", &pid.to_string()]);
    k.creation_flags(CREATE_NO_WINDOW);
    let _ = k.output();
}

#[cfg(not(windows))]
fn kill_process_tree(_pid: u32) {}

fn run_child_with_timeout(
    mut cmd: Command,
    timeout: std::time::Duration,
    label: &str,
) -> Result<std::process::Output, String> {
    use std::io::Read;
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn {label}: {e}"))?;
    let pid = child.id();
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    kill_process_tree(pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(format!("{label} timed out after {}s.", timeout.as_secs()));
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            Err(e) => {
                kill_process_tree(pid);
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(format!("{label} wait error: {e}"));
            }
        }
    };
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn hidden_ps(script: &str) -> Result<String, String> {
    let mut utf16 = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(((utf16.len() + 2) / 3) * 4);
    for chunk in utf16.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        encoded.push(TABLE[((n >> 18) & 63) as usize] as char);
        encoded.push(TABLE[((n >> 12) & 63) as usize] as char);
        encoded.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        encoded.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-WindowStyle",
        "Hidden",
        "-EncodedCommand",
        &encoded,
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = run_child_with_timeout(cmd, std::time::Duration::from_secs(20), "PowerShell helper")?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !stderr.is_empty() {
            return Err(stderr);
        }
    }
    Ok(stdout)
}

fn get_system_stats_result() -> ToolResult {
    let script = r#"
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1 Name, LoadPercentage
$os = Get-CimInstance Win32_OperatingSystem
$totRam = [Math]::Round($os.TotalVisibleMemorySize / 1MB, 1)
$freeRam = [Math]::Round($os.FreePhysicalMemory / 1MB, 1)
$usedRam = [Math]::Round($totRam - $freeRam, 1)
$bat = Get-CimInstance Win32_Battery -ErrorAction SilentlyContinue | Select-Object -First 1 EstimatedChargeRemaining, BatteryStatus
$disks = (Get-PSDrive -PSProvider FileSystem | Where-Object { $_.Free -ne $null } | ForEach-Object { "$($_.Name):$([Math]::Round($_.Free/1GB,0))GB" }) -join ', '
$gpu = nvidia-smi --query-gpu=name,utilization.gpu,temperature.gpu,memory.used,memory.total --format=csv,noheader 2>$null
$top = (Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 5 | ForEach-Object { "$($_.ProcessName)($([Math]::Round($_.WorkingSet64/1MB,0))MB)" }) -join ', '
Write-Output "CPU: $($cpu.Name) @ $($cpu.LoadPercentage)%"
Write-Output "RAM: $usedRam/$totRam GB used ($freeRam GB free)"
if ($gpu) { Write-Output "GPU: $gpu" }
if ($bat) { Write-Output "Battery: $($bat.EstimatedChargeRemaining)% (status=$($bat.BatteryStatus))" }
Write-Output "Disk Free: $disks"
Write-Output "Top RAM: $top"
"#;
    match hidden_ps(script) {
        Ok(out) => ToolResult {
            output: out,
            effect: PetEffect::None,
        },
        Err(e) => ToolResult {
            output: format!("Failed reading system stats: {e}"),
            effect: PetEffect::None,
        },
    }
}

fn set_brightness_result(percent: u8) -> ToolResult {
    let script = format!(
        "(Get-WmiObject -Namespace root/WMI -Class WmiMonitorBrightnessMethods).WmiSetBrightness(1, {percent})"
    );
    match hidden_ps(&script) {
        Ok(_) => ToolResult {
            output: format!("Set screen brightness to {percent}%."),
            effect: PetEffect::Bark,
        },
        Err(e) => ToolResult {
            output: format!("Couldn't change brightness: {e}"),
            effect: PetEffect::None,
        },
    }
}

#[cfg(windows)]
fn get_local_time_string() -> String {
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    extern "system" {
        fn GetLocalTime(lp: *mut SystemTime);
    }
    let mut st = SystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        ms: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    let dow = match st.day_of_week {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    };
    format!(
        "{dow} {:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.year, st.month, st.day, st.hour, st.minute, st.second
    )
}

#[cfg(not(windows))]
fn get_local_time_string() -> String {
    "unknown".into()
}

#[cfg(windows)]
fn get_screen_context_result() -> ToolResult {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
    };
    let fg_title = unsafe {
        let fg = GetForegroundWindow();
        let len = GetWindowTextLengthW(fg);
        if len > 0 {
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(fg, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..n.max(0) as usize])
        } else {
            String::new()
        }
    };
    let open: Vec<String> = crate::desktop::list_open_windows(0)
        .into_iter()
        .take(10)
        .map(|w| w.title)
        .collect();
    let now_str = get_local_time_string();
    ToolResult {
        output: format!(
            "Local time: {now_str}\nActive window: {}\nOther visible windows: {}",
            if fg_title.is_empty() {
                "(none)"
            } else {
                &fg_title
            },
            if open.is_empty() {
                "(none)".to_string()
            } else {
                open.join(" | ")
            }
        ),
        effect: PetEffect::None,
    }
}

#[cfg(not(windows))]
fn get_screen_context_result() -> ToolResult {
    ToolResult {
        output: "Window inspection is Windows-only.".into(),
        effect: PetEffect::None,
    }
}

pub fn get_screen_context_summary() -> String {
    get_screen_context_result().output
}

pub fn clipboard_image_png_b64() -> Option<String> {
    use image::codecs::png::PngEncoder;
    use image::imageops::FilterType;
    use image::{ColorType, ImageEncoder, RgbaImage};
    let mut cb = Clipboard::new().ok()?;
    let img = cb.get_image().ok()?;
    let raw_w = img.width as u32;
    let raw_h = img.height as u32;
    let (out_w, out_h, out_bytes) = if raw_w > 1280 {
        let new_h = ((raw_h as u64 * 1280) / raw_w as u64).max(1) as u32;
        let rgba = RgbaImage::from_raw(raw_w, raw_h, img.bytes.into_owned())?;
        let resized = image::imageops::resize(&rgba, 1280, new_h, FilterType::Triangle);
        (1280, new_h, resized.into_raw())
    } else {
        (raw_w, raw_h, img.bytes.into_owned())
    };
    let mut png_bytes = Vec::new();
    let enc = PngEncoder::new(&mut png_bytes);
    enc.write_image(&out_bytes, out_w, out_h, ColorType::Rgba8.into())
        .ok()?;
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((png_bytes.len() + 2) / 3) * 4);
    for chunk in png_bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    Some(out)
}

pub fn ocr_png_b64(b64: &str) -> Option<String> {
    let b64_esc = b64.trim().replace('\'', "");
    if b64_esc.is_empty() {
        return None;
    }
    let script = format!(
        r#"
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$bytes = [Convert]::FromBase64String('{b64_esc}')
$ms = New-Object System.IO.MemoryStream(, $bytes)
$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]
Function Await($op, $t) {{ $m = $asTask.MakeGenericMethod($t); $tsk = $m.Invoke($null, @($op)); $tsk.Wait(-1) | Out-Null; $tsk.Result }}
[Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType=WindowsRuntime] | Out-Null
[Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime] | Out-Null
$ras = [System.IO.WindowsRuntimeStreamExtensions]::AsRandomAccessStream($ms)
$dec = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($ras)) ([Windows.Graphics.Imaging.BitmapDecoder])
$sb = Await ($dec.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
$ocr = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
$res = Await ($ocr.RecognizeAsync($sb)) ([Windows.Media.Ocr.OcrResult])
($res.Lines | ForEach-Object {{ $_.Text.Trim() }} | Where-Object {{ $_ }}) -join "`n"
$ms.Dispose()
"#
    );
    hidden_ps(&script)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(windows)]
fn window_control_result(action: &str, target: &str) -> ToolResult {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible, PostMessageW,
        ShowWindow, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, WM_CLOSE,
    };

    struct WinEntry {
        hwnd: isize,
        title: String,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if matches!(
            title.as_str(),
            "Program Manager"
                | "Bruno Desktop Pet"
                | "Minecraft Wolf Pet"
                | "Windows Input Experience"
        ) {
            return 1;
        }
        let list = &mut *(lparam as *mut Vec<WinEntry>);
        list.push(WinEntry {
            hwnd: hwnd as isize,
            title,
        });
        1
    }

    let mut wins: Vec<WinEntry> = Vec::new();
    unsafe {
        EnumWindows(Some(cb), &mut wins as *mut Vec<WinEntry> as LPARAM);
    }

    let act = action.trim().to_ascii_lowercase();
    if act == "list" {
        let titles: Vec<String> = wins.into_iter().take(15).map(|w| w.title).collect();
        return ToolResult {
            output: if titles.is_empty() {
                "No visible windows found.".into()
            } else {
                format!("Open windows: {}", titles.join(" | "))
            },
            effect: PetEffect::None,
        };
    }
    if act == "minimize_all" {
        for w in &wins {
            unsafe {
                ShowWindow(w.hwnd as HWND, SW_MINIMIZE);
            }
        }
        return ToolResult {
            output: format!("Minimized {} open windows.", wins.len()),
            effect: PetEffect::Bark,
        };
    }

    let q = normalize_window_keyword(target);
    if q.is_empty() {
        return ToolResult {
            output: "Missing target window title keyword.".into(),
            effect: PetEffect::None,
        };
    }
    let found = if matches!(q.as_str(), "this" | "active" | "current" | "foreground") {
        wins.into_iter().next()
    } else {
        wins.into_iter()
            .find(|w| w.title.to_ascii_lowercase().contains(&q))
    };
    let Some(found) = found else {
        return ToolResult {
            output: format!("No visible window matching '{target}'."),
            effect: PetEffect::None,
        };
    };

    let hwnd = found.hwnd as HWND;
    unsafe {
        match act.as_str() {
            "focus" | "switch" | "show" => {
                force_focus_hwnd(found.hwnd);
            }
            "minimize" => {
                ShowWindow(hwnd, SW_MINIMIZE);
            }
            "maximize" => {
                ShowWindow(hwnd, SW_MAXIMIZE);
                force_focus_hwnd(found.hwnd);
            }
            "restore" => {
                ShowWindow(hwnd, SW_RESTORE);
            }
            "close" => {
                PostMessageW(hwnd, WM_CLOSE, 0 as WPARAM, 0 as LPARAM);
            }
            _ => {
                return ToolResult {
                    output: format!("Unknown window_control action '{action}'."),
                    effect: PetEffect::None,
                };
            }
        }
    }
    ToolResult {
        output: format!("{act} succeeded on '{}'.", found.title),
        effect: PetEffect::Bark,
    }
}

#[cfg(not(windows))]
fn window_control_result(_action: &str, _target: &str) -> ToolResult {
    ToolResult {
        output: "Window control is Windows-only.".into(),
        effect: PetEffect::None,
    }
}

pub fn capture_screen_ocr_and_png(
    query: &str,
    window_filter: Option<&str>,
    save_path: Option<&str>,
    include_b64: bool,
) -> Result<(String, Option<String>), String> {
    let dest = save_path
        .filter(|s| !s.is_empty())
        .map(resolve_known_folder)
        .unwrap_or_else(|| std::env::temp_dir().join("husky_screen.png"));
    let dest_str = dest.to_string_lossy().replace('\'', "''");
    let q_trim = query.trim();
    let q_low = q_trim.to_ascii_lowercase();
    let effective_q = if q_trim.split_whitespace().count() > 2
        || matches!(
            q_low.as_str(),
            "all" | "everything" | "screen" | "current" | "window" | "what is on my screen"
        )
        || q_low.starts_with("what ")
        || q_low.starts_with("describe ")
    {
        ""
    } else {
        q_trim
    };
    let query_esc = effective_q.replace('\'', "''");
    let win_esc = window_filter.unwrap_or("").replace('\'', "''");
    let b64_flag = if include_b64 { "$true" } else { "$false" };

    let script = format!(
        r#"
$__swTotal = [System.Diagnostics.Stopwatch]::StartNew()
$__swStage = [System.Diagnostics.Stopwatch]::StartNew()
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Collections.Generic;
public class HuskyWinApi {{
    [StructLayout(LayoutKind.Sequential)] public struct RECT {{ public int Left, Top, Right, Bottom; }}
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lp);
    public static IntPtr FindTarget(string q) {{
        string qt = (q ?? "").Trim().ToLowerInvariant();
        if (string.IsNullOrWhiteSpace(qt) || qt == "foreground" || qt == "current" || qt == "active" || qt == "this") {{
            IntPtr fg = GetForegroundWindow();
            var sb0 = new StringBuilder(256);
            GetWindowText(fg, sb0, 256);
            string ft = sb0.ToString();
            if (!string.IsNullOrWhiteSpace(ft) && !ft.Contains("Bruno Desktop Pet")) return fg;
        }}
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, lp) => {{
            if (!IsWindowVisible(h) || IsIconic(h)) return true;
            var sb = new StringBuilder(256);
            GetWindowText(h, sb, 256);
            string t = sb.ToString().Trim();
            if (string.IsNullOrEmpty(t) || t.Contains("Bruno Desktop Pet")) return true;
            if (string.IsNullOrEmpty(qt) || qt == "foreground" || qt == "current" || qt == "active" || qt == "this" || t.ToLowerInvariant().Contains(qt)) {{
                found = h;
                return false;
            }}
            return true;
        }}, IntPtr.Zero);
        return found;
    }}
}}
"@
[HuskyWinApi]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,System.Runtime.WindowsRuntime,UIAutomationClient,UIAutomationTypes

$q = '{query_esc}'.ToLowerInvariant()
$winFilter = '{win_esc}'.Trim()
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen
$pb = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$capRect = $pb

$targetHwnd = [HuskyWinApi]::FindTarget($winFilter)
$targetTitle = "Primary Desktop"
if ($targetHwnd -ne [IntPtr]::Zero) {{
    $sbTitle = New-Object System.Text.StringBuilder 256
    [HuskyWinApi]::GetWindowText($targetHwnd, $sbTitle, 256) | Out-Null
    $targetTitle = $sbTitle.ToString().Trim()
    if ($winFilter -and $winFilter.ToLowerInvariant() -notin @('screen','desktop','primary')) {{
        $wr = New-Object HuskyWinApi+RECT
        if ([HuskyWinApi]::GetWindowRect($targetHwnd, [ref]$wr)) {{
            $x = [Math]::Max($b.Left, $wr.Left)
            $y = [Math]::Max($b.Top, $wr.Top)
            $r = [Math]::Min($b.Right, $wr.Right)
            $bt = [Math]::Min($b.Bottom, $wr.Bottom)
            if (($r - $x) -gt 40 -and ($bt - $y) -gt 40) {{
                $capRect = New-Object System.Drawing.Rectangle $x, $y, ($r - $x), ($bt - $y)
            }}
        }}
    }}
}}
$__initMs = $__swStage.ElapsedMilliseconds
$__swStage.Restart()

$bmp = New-Object System.Drawing.Bitmap $capRect.Width, $capRect.Height
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($capRect.Location, [System.Drawing.Point]::Empty, $capRect.Size)
$sw = [Math]::Min(1280, $capRect.Width)
$sh = [Math]::Max(1, [int]([double]$capRect.Height * $sw / [Math]::Max(1, $capRect.Width)))
$scaledBmp = if ($capRect.Width -gt 1280) {{ New-Object System.Drawing.Bitmap $bmp, $sw, $sh }} else {{ $bmp }}
$scaledBmp.Save('{dest_str}', [System.Drawing.Imaging.ImageFormat]::Png)
$__capMs = $__swStage.ElapsedMilliseconds
$__swStage.Restart()

Write-Output ("Target: " + $targetTitle + " | Capture: " + $capRect.Width + "x" + $capRect.Height + " (saved " + $sw + "x" + $sh + ") at (" + $capRect.X + "," + $capRect.Y + ") | Virtual: " + $b.Width + "x" + $b.Height + " | Saved: {dest_str}")

if ($targetHwnd -ne [IntPtr]::Zero) {{
    Write-Output "UI_TREE:"
    try {{
        $rootEl = [System.Windows.Automation.AutomationElement]::FromHandle($targetHwnd)
        $conds = @(
            [System.Windows.Automation.ControlType]::Button,
            [System.Windows.Automation.ControlType]::Edit,
            [System.Windows.Automation.ControlType]::ComboBox,
            [System.Windows.Automation.ControlType]::CheckBox,
            [System.Windows.Automation.ControlType]::RadioButton,
            [System.Windows.Automation.ControlType]::TabItem,
            [System.Windows.Automation.ControlType]::MenuItem,
            [System.Windows.Automation.ControlType]::Hyperlink,
            [System.Windows.Automation.ControlType]::ListItem,
            [System.Windows.Automation.ControlType]::TreeItem,
            [System.Windows.Automation.ControlType]::Document,
            [System.Windows.Automation.ControlType]::Slider
        ) | ForEach-Object {{ New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, $_) }}
        $orCond = New-Object System.Windows.Automation.OrCondition($conds)
        $all = $rootEl.FindAll([System.Windows.Automation.TreeScope]::Descendants, $orCond)
        $idx = 0
        foreach ($el in $all) {{
            if ($idx -ge 35) {{ break }}
            $cur = $el.Current
            $role = ($cur.ControlType.ProgrammaticName -replace '^ControlType\.', '')
            $name = ($cur.Name -replace '[\r\n]+', ' ').Trim()
            $rect = $cur.BoundingRectangle
            if (-not $cur.IsOffscreen -and -not $rect.IsEmpty -and $rect.Width -gt 4 -and $rect.Height -gt 4) {{
                $valTxt = ""
                try {{
                    $vp = $null
                    if ($el.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$vp)) {{
                        $v = ($vp.Current.Value -replace '[\r\n]+', ' ').Trim()
                        if ($v) {{
                            if ($v.Length -gt 35) {{ $v = $v.Substring(0,35) + "..." }}
                            $valTxt = " val=""$v"""
                        }}
                    }}
                }} catch {{}}
                $lineStr = ($role + " " + $name + " " + $valTxt).ToLowerInvariant()
                if ($name -or $valTxt) {{
                    if (-not $q -or $lineStr.Contains($q)) {{
                        $cx = [int]($rect.Left + $rect.Width / 2)
                        $cy = [int]($rect.Top + $rect.Height / 2)
                        Write-Output ("[$idx] $role ""$name""$valTxt [$cx,$cy]")
                        $idx++
                    }}
                }}
            }}
        }}
    }} catch {{}}
}}
$__uiMs = $__swStage.ElapsedMilliseconds
$__swStage.Restart()

$ms = New-Object System.IO.MemoryStream
$bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Bmp)
$ms.Position = 0
$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]
Function Await($op, $t) {{ $m = $asTask.MakeGenericMethod($t); $tsk = $m.Invoke($null, @($op)); $tsk.Wait(-1) | Out-Null; $tsk.Result }}
[Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType=WindowsRuntime] | Out-Null
[Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime] | Out-Null
$ras = [System.IO.WindowsRuntimeStreamExtensions]::AsRandomAccessStream($ms)
$dec = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($ras)) ([Windows.Graphics.Imaging.BitmapDecoder])
$sb = Await ($dec.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
$ocr = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
$res = Await ($ocr.RecognizeAsync($sb)) ([Windows.Media.Ocr.OcrResult])

Write-Output "OCR:"
$shown = 0
foreach ($line in $res.Lines) {{
    $txt = $line.Text.Trim()
    if (-not $txt) {{ continue }}
    if ($q -and -not $txt.ToLowerInvariant().Contains($q)) {{ continue }}
    $first = $line.Words | Select-Object -First 1
    $last = $line.Words | Select-Object -Last 1
    if ($null -eq $first -or $null -eq $last) {{ continue }}
    $x0 = $first.BoundingRect.X
    $x1 = $last.BoundingRect.X + $last.BoundingRect.Width
    $y0 = $first.BoundingRect.Y
    $y1 = $first.BoundingRect.Y + $first.BoundingRect.Height
    $cx = [int]($capRect.X + ($x0 + $x1) / 2)
    $cy = [int]($capRect.Y + ($y0 + $y1) / 2)
    Write-Output ("[" + $cx + "," + $cy + "] " + $txt)
    $shown++
    if ($shown -ge 30) {{ break }}
}}
$__ocrMs = $__swStage.ElapsedMilliseconds
$__swStage.Restart()
$__encMs = 0
if ({b64_flag}) {{
    $pms = New-Object System.IO.MemoryStream
    $scaledBmp.Save($pms, [System.Drawing.Imaging.ImageFormat]::Png)
    Write-Output ("__B64__:" + [Convert]::ToBase64String($pms.ToArray()))
    $pms.Dispose()
    $__encMs = $__swStage.ElapsedMilliseconds
}}
Write-Output ("__TIMING__:ps_init_ms=" + $__initMs + " screen_capture_ms=" + $__capMs + " ui_tree_ms=" + $__uiMs + " ocr_ms=" + $__ocrMs + " image_encoding_ms=" + $__encMs + " ps_internal_total_ms=" + $__swTotal.ElapsedMilliseconds)
if ($scaledBmp -ne $bmp) {{ $scaledBmp.Dispose() }}
$ms.Dispose(); $g.Dispose(); $bmp.Dispose()
"#
    );

    let t_ps = std::time::Instant::now();
    let out = hidden_ps(&script)?;
    let rust_ps_ms = t_ps.elapsed().as_millis();
    let mut b64 = None;
    let mut lines = Vec::new();
    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("__B64__:") {
            b64 = Some(rest.to_string());
        } else if let Some(timing) = line.strip_prefix("__TIMING__:") {
            let msg = format!(
                "[timing] screen_see capture stages: rust_ps_wall_ms={rust_ps_ms} {timing}"
            );
            eprintln!("{msg}");
            log_to_file(&msg);
        } else {
            lines.push(line);
        }
    }
    Ok((lines.join("\n"), b64))
}

#[cfg(windows)]
fn ui_action_result(
    action: &str,
    window: &str,
    name: &str,
    role: &str,
    text: &str,
    timeout_ms: u64,
) -> ToolResult {
    let act = action.trim().to_ascii_lowercase();
    if act == "snapshot" {
        let win_opt = if window.trim().is_empty() {
            Some("foreground")
        } else {
            Some(window.trim())
        };
        return match capture_screen_ocr_and_png(name.trim(), win_opt, None, false) {
            Ok((out, _)) => ToolResult {
                output: out,
                effect: PetEffect::None,
            },
            Err(e) => ToolResult {
                output: format!("UI snapshot failed: {e}"),
                effect: PetEffect::None,
            },
        };
    }

    if act == "wait" || act == "wait_gone" {
        if name.trim().is_empty() {
            return ToolResult {
                output: "Missing control/text name to wait for.".into(),
                effect: PetEffect::None,
            };
        }
        let deadline = std::time::Instant::now()
            + std::time::Duration::from_millis(timeout_ms.clamp(500, 15000));
        let win_opt = if window.trim().is_empty() {
            Some("foreground")
        } else {
            Some(window.trim())
        };
        loop {
            if let Ok((snap, _)) = capture_screen_ocr_and_png(name.trim(), win_opt, None, false) {
                let has_match = snap
                    .lines()
                    .any(|l| l.starts_with('[') && !l.starts_with("Target:"));
                if (act == "wait" && has_match) || (act == "wait_gone" && !has_match) {
                    return ToolResult {
                        output: format!(
                            "Condition '{act}' satisfied for '{}'.\n{snap}",
                            name.trim()
                        ),
                        effect: PetEffect::Bark,
                    };
                }
            }
            if std::time::Instant::now() >= deadline {
                return ToolResult {
                    output: format!("Timed out waiting ({act}) for '{}'.", name.trim()),
                    effect: PetEffect::None,
                };
            }
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
    }

    let win_esc = normalize_window_keyword(window).replace('\'', "''");
    let name_esc = name.trim().replace('\'', "''");
    let role_esc = role.trim().replace('\'', "''");
    let act_esc = act.replace('\'', "''");

    let script = format!(
        r#"
$__swTotal = [System.Diagnostics.Stopwatch]::StartNew()
$__swStage = [System.Diagnostics.Stopwatch]::StartNew()
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class HuskyUiAct {{
    [StructLayout(LayoutKind.Sequential)] public struct RECT {{ public int Left, Top, Right, Bottom; }}
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lp);
    public static IntPtr FindTarget(string q) {{
        string qt = (q ?? "").Trim().ToLowerInvariant();
        if (string.IsNullOrWhiteSpace(qt) || qt == "foreground" || qt == "current" || qt == "active" || qt == "this") {{
            IntPtr fg = GetForegroundWindow();
            var sb0 = new StringBuilder(256);
            GetWindowText(fg, sb0, 256);
            if (!sb0.ToString().Contains("Bruno Desktop Pet")) return fg;
        }}
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, lp) => {{
            if (!IsWindowVisible(h) || IsIconic(h)) return true;
            var sb = new StringBuilder(256);
            GetWindowText(h, sb, 256);
            string t = sb.ToString().Trim();
            if (string.IsNullOrEmpty(t) || t.Contains("Bruno Desktop Pet")) return true;
            if (string.IsNullOrEmpty(qt) || qt == "foreground" || qt == "current" || qt == "active" || qt == "this" || t.ToLowerInvariant().Contains(qt)) {{
                found = h;
                return false;
            }}
            return true;
        }}, IntPtr.Zero);
        return found;
    }}
    public static void FocusWin(IntPtr h) {{
        if (IsIconic(h)) ShowWindow(h, 9);
        IntPtr fg = GetForegroundWindow();
        uint dummy;
        uint fgTid = fg != IntPtr.Zero ? GetWindowThreadProcessId(fg, out dummy) : 0;
        uint curTid = GetCurrentThreadId();
        uint tgtTid = GetWindowThreadProcessId(h, out dummy);
        if (fgTid != 0 && fgTid != curTid) AttachThreadInput(curTid, fgTid, true);
        if (tgtTid != 0 && tgtTid != curTid) AttachThreadInput(curTid, tgtTid, true);
        SetForegroundWindow(h);
        BringWindowToTop(h);
        if (fgTid != 0 && fgTid != curTid) AttachThreadInput(curTid, fgTid, false);
        if (tgtTid != 0 && tgtTid != curTid) AttachThreadInput(curTid, tgtTid, false);
    }}
}}
"@
[HuskyUiAct]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,System.Runtime.WindowsRuntime,UIAutomationClient,UIAutomationTypes
$hwnd = [HuskyUiAct]::FindTarget('{win_esc}')
if ($hwnd -eq [IntPtr]::Zero) {{
    Write-Output "ERR:No matching visible window found."
    exit 0
}}
[HuskyUiAct]::FocusWin($hwnd)
Start-Sleep -Milliseconds 140

$qName = '{name_esc}'.ToLowerInvariant()
$qRole = '{role_esc}'.ToLowerInvariant()
$root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
$best = $null
try {{
    $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($el in $all) {{
        $c = $el.Current
        $r = ($c.ControlType.ProgrammaticName -replace '^ControlType\.', '').ToLowerInvariant()
        $n = ($c.Name -replace '[\r\n]+', ' ').Trim()
        $nl = $n.ToLowerInvariant()
        $rect = $c.BoundingRectangle
        if (-not $c.IsOffscreen -and -not $rect.IsEmpty -and $rect.Width -gt 4 -and $rect.Height -gt 4) {{
            $roleOk = (-not $qRole) -or ($r -eq $qRole)
            $nameOk = (-not $qName) -or ($nl -eq $qName) -or ($nl.Contains($qName))
            if ($roleOk -and $nameOk -and ($qName -or $qRole)) {{
                $best = $el
                if ($nl -eq $qName) {{ break }}
            }}
        }}
    }}
}} catch {{}}

if ($null -ne $best) {{
    $bc = $best.Current
    $br = $bc.BoundingRectangle
    $cx = [int]($br.Left + $br.Width / 2)
    $cy = [int]($br.Top + $br.Height / 2)
    $bRole = ($bc.ControlType.ProgrammaticName -replace '^ControlType\.', '')
    if ('{act_esc}' -eq 'focus') {{
        try {{ $best.SetFocus() }} catch {{}}
    }}
    Write-Output ("OK:" + $cx + ":" + $cy + ":" + $bRole + ":" + $bc.Name)
    exit 0
}}

# Fallback: Windows OCR inside the target window when UIA DOM doesn't expose internal labels
if ($qName) {{
    $wr = New-Object HuskyUiAct+RECT
    if ([HuskyUiAct]::GetWindowRect($hwnd, [ref]$wr)) {{
        $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
        $x = [Math]::Max($b.Left, $wr.Left); $y = [Math]::Max($b.Top, $wr.Top)
        $r = [Math]::Min($b.Right, $wr.Right); $bt = [Math]::Min($b.Bottom, $wr.Bottom)
        if (($r - $x) -gt 40 -and ($bt - $y) -gt 40) {{
            $bmp = New-Object System.Drawing.Bitmap ($r - $x), ($bt - $y)
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
            $ms = New-Object System.IO.MemoryStream
            $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Bmp)
            $ms.Position = 0
            $asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]
            Function Await($op, $t) {{ $m = $asTask.MakeGenericMethod($t); $tsk = $m.Invoke($null, @($op)); $tsk.Wait(-1) | Out-Null; $tsk.Result }}
            [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType=WindowsRuntime] | Out-Null
            [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime] | Out-Null
            $ras = [System.IO.WindowsRuntimeStreamExtensions]::AsRandomAccessStream($ms)
            $dec = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($ras)) ([Windows.Graphics.Imaging.BitmapDecoder])
            $sb = Await ($dec.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
            $ocr = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
            $res = Await ($ocr.RecognizeAsync($sb)) ([Windows.Media.Ocr.OcrResult])
            foreach ($line in $res.Lines) {{
                $lt = $line.Text.Trim()
                if ($lt.ToLowerInvariant().Contains($qName)) {{
                    $first = $line.Words | Select-Object -First 1
                    $last = $line.Words | Select-Object -Last 1
                    if ($null -ne $first -and $null -ne $last) {{
                        $cx = [int]($x + ($first.BoundingRect.X + $last.BoundingRect.X + $last.BoundingRect.Width) / 2)
                        $cy = [int]($y + $first.BoundingRect.Y + $first.BoundingRect.Height / 2)
                        $ms.Dispose(); $g.Dispose(); $bmp.Dispose()
                        Write-Output ("OK:" + $cx + ":" + $cy + ":OcrText:" + $lt)
                        exit 0
                    }}
                }}
            }}
            $ms.Dispose(); $g.Dispose(); $bmp.Dispose()
        }}
    }}
}}
Write-Output ("ERR:Control not found (name='{name_esc}', role='{role_esc}'). Try screen_see first.")
"#
    );

    let out = match hidden_ps(&script) {
        Ok(s) => s,
        Err(e) => {
            return ToolResult {
                output: format!("UI lookup error: {e}"),
                effect: PetEffect::None,
            };
        }
    };
    let line = out.lines().next().unwrap_or("").trim();
    if let Some(err) = line.strip_prefix("ERR:") {
        return ToolResult {
            output: err.to_string(),
            effect: PetEffect::None,
        };
    }
    let Some(rest) = line.strip_prefix("OK:") else {
        return ToolResult {
            output: format!("Unexpected UI result: {out}"),
            effect: PetEffect::None,
        };
    };
    let parts: Vec<&str> = rest.splitn(4, ':').collect();
    if parts.len() < 4 {
        return ToolResult {
            output: format!("Invalid UI coordinate output: {rest}"),
            effect: PetEffect::None,
        };
    }
    let (Ok(cx), Ok(cy)) = (parts[0].parse::<i32>(), parts[1].parse::<i32>()) else {
        return ToolResult {
            output: format!("Invalid UI coordinates in '{rest}'"),
            effect: PetEffect::None,
        };
    };
    let ctrl_desc = format!("{} \"{}\"", parts[2], parts[3]);

    match act.as_str() {
        "focus" => {
            let _ = mouse_action_result("move", None, None, Some(cx), Some(cy), 0);
            ToolResult {
                output: format!("Focused {ctrl_desc} at ({cx}, {cy})."),
                effect: PetEffect::Bark,
            }
        }
        "click" => {
            let res = mouse_action_result("click", None, None, Some(cx), Some(cy), 0);
            ToolResult {
                output: format!("Clicked {ctrl_desc} at ({cx}, {cy}). ({})", res.output),
                effect: PetEffect::Bark,
            }
        }
        "double_click" => {
            let res = mouse_action_result("double_click", None, None, Some(cx), Some(cy), 0);
            ToolResult {
                output: format!(
                    "Double-clicked {ctrl_desc} at ({cx}, {cy}). ({})",
                    res.output
                ),
                effect: PetEffect::Bark,
            }
        }
        "set_value" => {
            let _ = mouse_action_result("click", None, None, Some(cx), Some(cy), 0);
            std::thread::sleep(std::time::Duration::from_millis(90));
            let _ =
                keyboard_action_result("hotkey", "", &["ctrl".to_string(), "a".to_string()], "");
            std::thread::sleep(std::time::Duration::from_millis(50));
            let typed = keyboard_action_result("type", text, &[], "");
            ToolResult {
                output: format!("Set value on {ctrl_desc} at ({cx}, {cy}): {}", typed.output),
                effect: PetEffect::Bark,
            }
        }
        _ => ToolResult {
            output: format!("Unknown ui_action '{action}'."),
            effect: PetEffect::None,
        },
    }
}

#[cfg(not(windows))]
fn ui_action_result(
    _action: &str,
    _window: &str,
    _name: &str,
    _role: &str,
    _text: &str,
    _timeout_ms: u64,
) -> ToolResult {
    ToolResult {
        output: "UI Automation is Windows-only.".into(),
        effect: PetEffect::None,
    }
}

#[cfg(windows)]
fn mouse_action_result(
    action: &str,
    from_x: Option<i32>,
    from_y: Option<i32>,
    x: Option<i32>,
    y: Option<i32>,
    delta: i32,
) -> ToolResult {
    extern "system" {
        fn SetCursorPos(x: i32, y: i32) -> i32;
        fn mouse_event(dwFlags: u32, dx: i32, dy: i32, dwData: i32, dwExtraInfo: usize);
    }
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
    const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
    const MOUSEEVENTF_WHEEL: u32 = 0x0800;

    let act = action.trim().to_ascii_lowercase();
    if act == "drag" {
        let (Some(fx), Some(fy), Some(tx), Some(ty)) = (from_x, from_y, x, y) else {
            return ToolResult {
                output: "Drag requires from_x, from_y, x, y coordinates.".into(),
                effect: PetEffect::None,
            };
        };
        unsafe {
            SetCursorPos(fx, fy);
            std::thread::sleep(std::time::Duration::from_millis(30));
            mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
            let steps = 12;
            for i in 1..=steps {
                let ix = fx + (tx - fx) * i / steps;
                let iy = fy + (ty - fy) * i / steps;
                SetCursorPos(ix, iy);
                std::thread::sleep(std::time::Duration::from_millis(14));
            }
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        }
        return ToolResult {
            output: format!("Dragged from ({fx}, {fy}) to ({tx}, {ty})."),
            effect: PetEffect::Bark,
        };
    }

    if let (Some(px), Some(py)) = (x, y) {
        if !(-10000..=20000).contains(&px) || !(-10000..=20000).contains(&py) {
            return ToolResult {
                output: format!("Coordinates ({px}, {py}) out of desktop range."),
                effect: PetEffect::None,
            };
        }
        unsafe {
            SetCursorPos(px, py);
        }
    }

    unsafe {
        match act.as_str() {
            "move" => {}
            "click" | "left_click" => {
                mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
            }
            "double_click" => {
                mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                std::thread::sleep(std::time::Duration::from_millis(60));
                mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
            }
            "right_click" => {
                mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0, 0);
                mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, 0);
            }
            "scroll_up" => {
                mouse_event(MOUSEEVENTF_WHEEL, 0, 0, delta.abs(), 0);
            }
            "scroll_down" => {
                mouse_event(MOUSEEVENTF_WHEEL, 0, 0, -(delta.abs()), 0);
            }
            _ => {
                return ToolResult {
                    output: format!("Unknown mouse action '{action}'."),
                    effect: PetEffect::None,
                };
            }
        }
    }
    ToolResult {
        output: match (x, y) {
            (Some(px), Some(py)) => format!("Mouse {act} at ({px}, {py})."),
            _ => format!("Mouse {act} completed."),
        },
        effect: PetEffect::Bark,
    }
}

#[cfg(not(windows))]
fn mouse_action_result(
    _action: &str,
    _from_x: Option<i32>,
    _from_y: Option<i32>,
    _x: Option<i32>,
    _y: Option<i32>,
    _delta: i32,
) -> ToolResult {
    ToolResult {
        output: "Mouse control is Windows-only.".into(),
        effect: PetEffect::None,
    }
}

#[cfg(windows)]
fn keyboard_action_result(action: &str, text: &str, keys: &[String], window: &str) -> ToolResult {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeybdInput {
        w_vk: u16,
        w_scan: u16,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }
    #[repr(C)]
    union InputUnion {
        ki: KeybdInput,
        _mouse_pad: [u8; 32],
    }
    #[repr(C)]
    struct WinInput {
        type_: u32,
        u: InputUnion,
    }
    extern "system" {
        fn SendInput(cInputs: u32, pInputs: *const WinInput, cbSize: i32) -> u32;
        fn keybd_event(bVk: u8, bScan: u8, dwFlags: u32, dwExtraInfo: usize);
    }
    const INPUT_KEYBOARD: u32 = 1;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const KEYEVENTF_UNICODE: u32 = 0x0004;

    if !window.trim().is_empty() {
        let _ = focus_matching_window(window);
    }

    let act = action.trim().to_ascii_lowercase();
    if act == "type" || act == "type_text" {
        if text.is_empty() {
            return ToolResult {
                output: "Missing text to type.".into(),
                effect: PetEffect::None,
            };
        }
        let mut inputs = Vec::new();
        for ch in text.chars() {
            if ch == '\r' {
                continue;
            }
            if ch == '\n' || ch == '\t' {
                let vk: u16 = if ch == '\n' { 0x0D } else { 0x09 };
                inputs.push(WinInput {
                    type_: INPUT_KEYBOARD,
                    u: InputUnion {
                        ki: KeybdInput {
                            w_vk: vk,
                            w_scan: 0,
                            dw_flags: 0,
                            time: 0,
                            dw_extra_info: 0,
                        },
                    },
                });
                inputs.push(WinInput {
                    type_: INPUT_KEYBOARD,
                    u: InputUnion {
                        ki: KeybdInput {
                            w_vk: vk,
                            w_scan: 0,
                            dw_flags: KEYEVENTF_KEYUP,
                            time: 0,
                            dw_extra_info: 0,
                        },
                    },
                });
                continue;
            }
            let mut u16_buf = [0u16; 2];
            for &mut unit in ch.encode_utf16(&mut u16_buf) {
                inputs.push(WinInput {
                    type_: INPUT_KEYBOARD,
                    u: InputUnion {
                        ki: KeybdInput {
                            w_vk: 0,
                            w_scan: unit,
                            dw_flags: KEYEVENTF_UNICODE,
                            time: 0,
                            dw_extra_info: 0,
                        },
                    },
                });
                inputs.push(WinInput {
                    type_: INPUT_KEYBOARD,
                    u: InputUnion {
                        ki: KeybdInput {
                            w_vk: 0,
                            w_scan: unit,
                            dw_flags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                            time: 0,
                            dw_extra_info: 0,
                        },
                    },
                });
            }
        }
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<WinInput>() as i32,
            );
        }
        return ToolResult {
            output: format!("Typed {} characters.", text.chars().count()),
            effect: PetEffect::Bark,
        };
    }

    if keys.is_empty() {
        return ToolResult {
            output: "Missing keys array (e.g. [\"ctrl\",\"c\"] or [\"enter\"]).".into(),
            effect: PetEffect::None,
        };
    }
    let mut vks = Vec::new();
    for k in keys {
        if let Some(vk) = parse_vk(k) {
            vks.push(vk);
        } else {
            return ToolResult {
                output: format!("Unknown key name '{k}'."),
                effect: PetEffect::None,
            };
        }
    }
    unsafe {
        for &vk in &vks {
            keybd_event(vk, 0, 0, 0);
            std::thread::sleep(std::time::Duration::from_millis(14));
        }
        for &vk in vks.iter().rev() {
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    ToolResult {
        output: format!("Pressed key combo: {}", keys.join("+")),
        effect: PetEffect::Bark,
    }
}

#[cfg(not(windows))]
fn keyboard_action_result(
    _action: &str,
    _text: &str,
    _keys: &[String],
    _window: &str,
) -> ToolResult {
    ToolResult {
        output: "Keyboard control is Windows-only.".into(),
        effect: PetEffect::None,
    }
}

fn parse_vk(key: &str) -> Option<u8> {
    let k = key.trim().to_ascii_lowercase();
    let vk = match k.as_str() {
        "ctrl" | "control" => 0x11,
        "alt" | "menu" => 0x12,
        "shift" => 0x10,
        "win" | "super" | "lwin" | "cmd" => 0x5B,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "space" => 0x20,
        "backspace" | "back" => 0x08,
        "delete" | "del" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "`" | "grave" | "backtick" | "tilde" => 0xC0,
        "/" | "slash" => 0xBF,
        "\\" | "backslash" => 0xDC,
        "," | "comma" => 0xBC,
        "." | "period" => 0xBE,
        "+" | "=" | "plus" | "equal" => 0xBB,
        "-" | "minus" => 0xBD,
        "f1" => 0x70,
        "f2" => 0x71,
        "f3" => 0x72,
        "f4" => 0x73,
        "f5" => 0x74,
        "f6" => 0x75,
        "f7" => 0x76,
        "f8" => 0x77,
        "f9" => 0x78,
        "f10" => 0x79,
        "f11" => 0x7A,
        "f12" => 0x7B,
        other if other.len() == 1 => {
            let b = other.as_bytes()[0];
            if b.is_ascii_lowercase() {
                b.to_ascii_uppercase()
            } else if b.is_ascii_digit() {
                b
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some(vk)
}

fn discover_cloud_roots() -> Vec<(String, PathBuf)> {
    let mut roots = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut try_push = |label: &str, p: PathBuf| {
        if p.is_dir() && seen.insert(p.clone()) {
            roots.push((label.to_string(), p));
        }
    };

    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(v) = std::env::var_os(var) {
            try_push("OneDrive (SkyDrive)", PathBuf::from(v));
        }
    }
    if let Some(up) = std::env::var_os("USERPROFILE") {
        let home = PathBuf::from(up);
        try_push("OneDrive (SkyDrive)", home.join("OneDrive"));
        try_push("Google Drive", home.join("Google Drive"));
        try_push("Dropbox", home.join("Dropbox"));
        try_push("iCloud Drive", home.join("iCloudDrive"));
        try_push(
            "SkyDrive Local Vault",
            home.join("Documents").join("SkyDrive"),
        );
    }
    try_push("Google Drive", PathBuf::from("G:\\My Drive"));
    roots
}

fn normalize_cloud_subpath(root: &std::path::Path, subpath: &str) -> String {
    let mut s = subpath.trim().replace('/', "\\");
    let root_norm = root
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_string();
    let s_low = s.to_ascii_lowercase();
    let root_low = root_norm.to_ascii_lowercase();
    if !root_low.is_empty() && s_low.starts_with(&root_low) {
        s = s[root_norm.len()..].to_string();
    }
    loop {
        s = s.trim_start_matches(['\\', '/']).trim().to_string();
        let low = s.to_ascii_lowercase();
        let mut stripped = false;
        for pfx in [
            "documents\\skydrive\\",
            "documents\\onedrive\\",
            "skydrive\\",
            "onedrive\\",
            "google drive\\",
            "gdrive\\",
            "dropbox\\",
        ] {
            if low.starts_with(pfx) {
                s = s[pfx.len()..].to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    let low = s.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "skydrive" | "onedrive" | "google drive" | "gdrive" | "dropbox"
    ) {
        return String::new();
    }
    s
}

fn cloud_drive_result(
    action: &str,
    subpath: &str,
    query: &str,
    content: &str,
    provider: &str,
) -> ToolResult {
    let act = action.trim().to_ascii_lowercase();
    if act.is_empty() {
        return ToolResult {
            output: "Error: Invalid cloud_drive action '' (empty). Supported actions: status, list, search, read, save_note, open, open_web.".into(),
            effect: PetEffect::None,
        };
    }
    if act == "open_web" {
        let url = match provider.trim().to_ascii_lowercase().as_str() {
            "gdrive" | "google" | "google_drive" => "https://drive.google.com",
            "dropbox" => "https://www.dropbox.com/home",
            _ => "https://onedrive.live.com",
        };
        let res = match spawn_shell_open(url, None) {
            Ok(_) => ToolResult {
                output: format!("Opened {url} in browser."),
                effect: PetEffect::Bark,
            },
            Err(e) => ToolResult {
                output: format!("Failed opening {url}: {e}"),
                effect: PetEffect::None,
            },
        };
        eprintln!(
            "[cloud_drive] action={act} provider={provider} -> {}",
            res.output
        );
        return res;
    }

    let mut roots = discover_cloud_roots();
    if roots.is_empty() && matches!(act.as_str(), "save_note" | "open") {
        if let Some(up) = std::env::var_os("USERPROFILE") {
            let vault = PathBuf::from(up).join("Documents").join("SkyDrive");
            let _ = std::fs::create_dir_all(&vault);
            roots.push(("SkyDrive Local Vault".into(), vault));
        }
    }

    if act == "status" {
        let out = if roots.is_empty() {
            "No local OneDrive/Google Drive/Dropbox sync folder detected yet. You can use action='save_note' to initialize a SkyDrive vault in Documents\\SkyDrive or action='open_web' for OneDrive/Google Drive web.".into()
        } else {
            let desc: Vec<String> = roots
                .iter()
                .map(|(lbl, p)| {
                    let count = std::fs::read_dir(p).map(|d| d.count()).unwrap_or(0);
                    format!("{lbl}: {} ({count} items)", p.display())
                })
                .collect();
            desc.join("\n")
        };
        eprintln!("[cloud_drive] action=status -> {out}");
        return ToolResult {
            output: out,
            effect: PetEffect::None,
        };
    }

    let Some((label, root)) = roots.into_iter().next() else {
        return ToolResult {
            output: "No cloud drive folder found on this PC.".into(),
            effect: PetEffect::None,
        };
    };

    let clean_sub = normalize_cloud_subpath(&root, subpath);
    if clean_sub.contains("..") {
        let out =
            "Error: Invalid cloud_drive path — parent directory traversal ('..') is not allowed.";
        eprintln!("[cloud_drive] action={act} path={subpath} -> {out}");
        return ToolResult {
            output: out.into(),
            effect: PetEffect::None,
        };
    }
    let target = if clean_sub.is_empty() {
        root.clone()
    } else {
        root.join(&clean_sub)
    };

    let res = match act.as_str() {
        "open" => match spawn_shell_open("explorer.exe", Some(&target.to_string_lossy())) {
            Ok(_) => ToolResult {
                output: format!("Opened {label}: {}", target.display()),
                effect: PetEffect::Bark,
            },
            Err(e) => ToolResult {
                output: format!("Failed opening {}: {e}", target.display()),
                effect: PetEffect::None,
            },
        },
        "list" => {
            let Ok(entries) = std::fs::read_dir(&target) else {
                return ToolResult {
                    output: format!("Error: Cannot read directory: {}", target.display()),
                    effect: PetEffect::None,
                };
            };
            let mut items: Vec<String> = entries
                .flatten()
                .take(40)
                .map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if e.path().is_dir() {
                        format!("[DIR] {name}")
                    } else {
                        name
                    }
                })
                .collect();
            items.sort();
            ToolResult {
                output: if items.is_empty() {
                    format!("{label} ({}) is empty.", target.display())
                } else {
                    format!("{label} ({}):\n{}", target.display(), items.join("\n"))
                },
                effect: PetEffect::None,
            }
        }
        "search" => {
            let q = query.trim().to_ascii_lowercase();
            if q.is_empty() {
                return ToolResult {
                    output: "Error: Invalid cloud_drive search — 'query' cannot be empty.".into(),
                    effect: PetEffect::None,
                };
            }
            let mut stack = vec![target];
            let mut matches = Vec::new();
            while let Some(dir) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    let p = entry.path();
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if name.contains(&q) {
                        matches.push(p.display().to_string());
                        if matches.len() >= 25 {
                            break;
                        }
                    }
                    if p.is_dir() && matches.len() < 25 {
                        stack.push(p);
                    }
                }
            }
            ToolResult {
                output: if matches.is_empty() {
                    format!("No files matching '{query}' in {label}.")
                } else {
                    matches.join("\n")
                },
                effect: PetEffect::None,
            }
        }
        "read" => {
            if clean_sub.is_empty() {
                return ToolResult {
                    output: "Error: Invalid cloud_drive read — 'path' cannot be empty.".into(),
                    effect: PetEffect::None,
                };
            }
            match std::fs::read_to_string(&target) {
                Ok(txt) => {
                    let clipped: String = txt.chars().take(4000).collect();
                    ToolResult {
                        output: clipped,
                        effect: PetEffect::None,
                    }
                }
                Err(e) => ToolResult {
                    output: format!("Error: Failed reading {}: {e}", target.display()),
                    effect: PetEffect::None,
                },
            }
        }
        "save_note" => {
            if content.trim().is_empty() {
                return ToolResult {
                    output: "Error: Cannot save cloud_drive note — 'content' cannot be empty.".into(),
                    effect: PetEffect::None,
                };
            }
            let fname = if clean_sub.is_empty() {
                "husky_note.txt"
            } else {
                clean_sub.as_str()
            };
            let dest = root.join(fname);
            if dest.exists() {
                let approved = consume_approved_call("cloud_drive", |a| {
                    a["action"]
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("save_note"))
                        && a["path"].as_str().unwrap_or("") == subpath
                });
                if approval_prompts_enabled() && !approved {
                    let parent_str = dest
                        .parent()
                        .unwrap_or(&dest)
                        .to_string_lossy()
                        .into_owned();
                    let call = ToolCall {
                        name: "cloud_drive".into(),
                        arguments: json!({
                            "action": "save_note",
                            "path": subpath,
                            "content": content,
                            "provider": provider
                        }),
                    };
                    return request_approval(
                        format!("Overwrite existing file: {}", dest.display()),
                        parent_str,
                        call,
                    );
                }
            }
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::write(&dest, content) {
                Ok(_) => ToolResult {
                    output: format!("Saved to {label}: {}", dest.display()),
                    effect: PetEffect::Bark,
                },
                Err(e) => ToolResult {
                    output: format!("Error: Failed saving note {}: {e}", dest.display()),
                    effect: PetEffect::None,
                },
            }
        }
        _ => ToolResult {
            output: format!("Error: Invalid cloud_drive action '{action}'. Supported actions: status, list, search, read, save_note, open, open_web."),
            effect: PetEffect::None,
        },
    };
    eprintln!(
        "[cloud_drive] action={act} path={subpath:?} clean_sub={clean_sub:?} query={query:?} content_len={} -> {}",
        content.len(),
        res.output.replace('\n', " | ")
    );
    res
}

fn resolve_known_folder(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "desktop" | "documents" | "downloads" | "pictures" => {
            if let Some(profile) = std::env::var_os("USERPROFILE") {
                let leaf = match trimmed.to_ascii_lowercase().as_str() {
                    "desktop" => "Desktop",
                    "documents" => "Documents",
                    "pictures" => "Pictures",
                    _ => "Downloads",
                };
                return PathBuf::from(profile).join(leaf);
            }
        }
        _ => {}
    }
    PathBuf::from(trimmed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrainConfig {
    pub use_free_api: bool,
    pub api_key: String,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            use_free_api: false,
            api_key: String::new(),
        }
    }
}

fn voice_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("HuskyVoice");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn load_brain_config() -> BrainConfig {
    let path = voice_data_dir().join("brain.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<BrainConfig>(&s).ok())
        .unwrap_or_default()
}

pub fn save_brain_config(cfg: &BrainConfig) {
    let path = voice_data_dir().join("brain.json");
    if let Ok(json_s) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(path, json_s);
    }
}

pub fn load_memories_summary() -> String {
    let path = voice_data_dir().join("memory.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let Ok(list) = serde_json::from_str::<Vec<String>>(&raw) else {
        return String::new();
    };
    if list.is_empty() {
        return String::new();
    }
    list.join("\n- ")
}

fn remember_fact_result(action: &str, fact: &str) -> ToolResult {
    let path = voice_data_dir().join("memory.json");
    let mut list: Vec<String> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let act = action.trim().to_ascii_lowercase();
    let f = fact.trim();
    match act.as_str() {
        "list" => ToolResult {
            output: if list.is_empty() {
                "No saved memories yet.".into()
            } else {
                format!("Saved memories:\n- {}", list.join("\n- "))
            },
            effect: PetEffect::None,
        },
        "delete" | "remove" | "forget" => {
            if f.is_empty() {
                return ToolResult {
                    output: "Specify fact keyword to remove.".into(),
                    effect: PetEffect::None,
                };
            }
            let fl = f.to_ascii_lowercase();
            let before = list.len();
            list.retain(|item| !item.to_ascii_lowercase().contains(&fl));
            if let Ok(s) = serde_json::to_string_pretty(&list) {
                let _ = std::fs::write(&path, s);
            }
            ToolResult {
                output: format!("Removed {} matching memory item(s).", before - list.len()),
                effect: PetEffect::Bark,
            }
        }
        _ => {
            if f.is_empty() {
                return ToolResult {
                    output: "Missing fact text to remember.".into(),
                    effect: PetEffect::None,
                };
            }
            if !list.iter().any(|x| x.eq_ignore_ascii_case(f)) {
                list.push(f.to_string());
                if list.len() > 40 {
                    let excess = list.len() - 40;
                    list.drain(0..excess);
                }
                if let Ok(s) = serde_json::to_string_pretty(&list) {
                    let _ = std::fs::write(&path, s);
                }
            }
            ToolResult {
                output: format!("Remembered: {f}"),
                effect: PetEffect::Bark,
            }
        }
    }
}

fn resolve_workspace_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    for (prefix, folder) in [
        ("desktop/", "Desktop"),
        ("desktop\\", "Desktop"),
        ("documents/", "Documents"),
        ("documents\\", "Documents"),
        ("downloads/", "Downloads"),
        ("downloads\\", "Downloads"),
    ] {
        if lower.starts_with(prefix) {
            if let Some(up) = std::env::var_os("USERPROFILE") {
                return PathBuf::from(up)
                    .join(folder)
                    .join(&trimmed[prefix.len()..]);
            }
        }
    }
    // Remap guessed C:\Users\<other>\Documents|Desktop|Downloads if that user profile doesn't exist
    if lower.starts_with("c:\\users\\") || lower.starts_with("c:/users/") {
        let norm = trimmed.replace('/', "\\");
        let parts: Vec<&str> = norm.splitn(5, '\\').collect();
        if parts.len() >= 4 {
            let guessed_root = format!("{}\\{}\\{}", parts[0], parts[1], parts[2]);
            if !std::path::Path::new(&guessed_root).exists() {
                if let Some(up) = std::env::var_os("USERPROFILE") {
                    let mut p = PathBuf::from(up).join(parts[3]);
                    if parts.len() == 5 {
                        p = p.join(parts[4]);
                    }
                    return p;
                }
            }
        }
    }
    let p = resolve_known_folder(trimmed);
    if p.is_absolute() {
        p
    } else if let Some(up) = std::env::var_os("USERPROFILE") {
        PathBuf::from(up).join("Documents").join(p)
    } else {
        p
    }
}

fn vscode_open_result(path_raw: &str, content: Option<&str>, new_window: bool) -> ToolResult {
    if path_raw.trim().is_empty() {
        return ToolResult {
            output: "Missing file or folder path for vscode_open.".into(),
            effect: PetEffect::None,
        };
    }
    let target = resolve_workspace_path(path_raw);
    if let Some(body) = content {
        if target.exists() {
            let approved = consume_approved_call("vscode_open", |a| {
                a["path"].as_str().unwrap_or("") == path_raw
            });
            if approval_prompts_enabled() && !approved {
                let parent_str = target
                    .parent()
                    .unwrap_or(&target)
                    .to_string_lossy()
                    .into_owned();
                let call = ToolCall {
                    name: "vscode_open".into(),
                    arguments: json!({
                        "path": path_raw,
                        "content": body,
                        "new_window": new_window
                    }),
                };
                return request_approval(
                    format!("Overwrite existing file: {}", target.display()),
                    parent_str,
                    call,
                );
            }
        }
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&target, body) {
            return ToolResult {
                output: format!("Failed writing {}: {e}", target.display()),
                effect: PetEffect::None,
            };
        }
    }

    let Some((exe, extra)) = resolve_browser_or_app_exe("vscode") else {
        return ToolResult {
            output: "VS Code (Code.exe) was not found on this PC.".into(),
            effect: PetEffect::None,
        };
    };
    let mut cmd = Command::new(&exe);
    clear_host_electron_env(&mut cmd);
    for f in extra {
        cmd.arg(f);
    }
    if new_window {
        cmd.arg("-n");
    }
    cmd.arg(&target);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.spawn() {
        Ok(_) => {
            #[cfg(windows)]
            {
                for _ in 0..18 {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    if focus_matching_window("visual studio code").is_some() {
                        break;
                    }
                }
            }
            ToolResult {
                output: format!("Opened '{}' in VS Code.", target.display()),
                effect: PetEffect::Bark,
            }
        }
        Err(e) => ToolResult {
            output: format!("Failed launching VS Code on {}: {e}", target.display()),
            effect: PetEffect::None,
        },
    }
}

#[derive(Debug, Clone)]
pub struct PendingApproval {
    pub action_label: String,
    pub target_label: String,
    pub call: ToolCall,
}

static PENDING_APPROVAL: std::sync::Mutex<Option<PendingApproval>> = std::sync::Mutex::new(None);
static APPROVED_APPROVAL: std::sync::Mutex<Option<ToolCall>> = std::sync::Mutex::new(None);
static APPROVAL_PROMPTS_ENABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

pub fn set_approval_prompts_enabled(enabled: bool) {
    APPROVAL_PROMPTS_ENABLED.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

pub fn approval_prompts_enabled() -> bool {
    APPROVAL_PROMPTS_ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

struct SpeechTimingTracker {
    speech_end_at: std::time::Instant,
    reply_logged: bool,
    sound_logged: bool,
}

static SPEECH_TIMING: std::sync::Mutex<Option<SpeechTimingTracker>> = std::sync::Mutex::new(None);

pub fn mark_speech_end(transcript_ms: u64) {
    let now = std::time::Instant::now();
    let speech_end_at = now
        .checked_sub(std::time::Duration::from_millis(transcript_ms))
        .unwrap_or(now);
    if let Ok(mut g) = SPEECH_TIMING.lock() {
        *g = Some(SpeechTimingTracker {
            speech_end_at,
            reply_logged: false,
            sound_logged: false,
        });
    }
    log_to_file(&format!(
        "[timing] speech_end_to_transcript_ms={transcript_ms}"
    ));
}

pub fn clear_speech_timing() {
    if let Ok(mut g) = SPEECH_TIMING.lock() {
        *g = None;
    }
}

pub fn log_first_reply_if_pending() {
    if let Ok(mut g) = SPEECH_TIMING.lock() {
        if let Some(ref mut st) = *g {
            if !st.reply_logged {
                st.reply_logged = true;
                let ms = st.speech_end_at.elapsed().as_millis();
                log_to_file(&format!("[timing] speech_end_to_first_reply_ms={ms}"));
            }
        }
    }
}

pub fn log_first_sound_if_pending() {
    if let Ok(mut g) = SPEECH_TIMING.lock() {
        if let Some(ref mut st) = *g {
            if !st.sound_logged {
                st.sound_logged = true;
                let ms = st.speech_end_at.elapsed().as_millis();
                log_to_file(&format!("[timing] speech_end_to_first_sound_ms={ms}"));
            }
        }
    }
}

pub fn has_pending_approval() -> Option<PendingApproval> {
    PENDING_APPROVAL.lock().ok().and_then(|g| g.clone())
}

pub fn approve_pending_action() -> Option<PendingApproval> {
    let pending = PENDING_APPROVAL.lock().ok().and_then(|mut g| g.take());
    if let Some(ref p) = pending {
        if let Ok(mut app) = APPROVED_APPROVAL.lock() {
            *app = Some(p.call.clone());
        }
    }
    pending
}

pub fn reject_pending_action() {
    if let Ok(mut g) = PENDING_APPROVAL.lock() {
        *g = None;
    }
    if let Ok(mut app) = APPROVED_APPROVAL.lock() {
        *app = None;
    }
}

#[cfg(test)]
pub fn has_pending_shell_command() -> Option<(String, String)> {
    has_pending_approval().and_then(|p| {
        if p.call.name == "run_command" {
            Some((p.action_label, p.target_label))
        } else {
            None
        }
    })
}

#[cfg(test)]
pub fn approve_pending_shell_command() -> Option<(String, String)> {
    let is_shell = PENDING_APPROVAL
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|p| p.call.name == "run_command"))
        .unwrap_or(false);
    if !is_shell {
        return None;
    }
    approve_pending_action().map(|p| (p.action_label, p.target_label))
}

fn consume_approved_call(tool_name: &str, matches_args: impl FnOnce(&Value) -> bool) -> bool {
    APPROVED_APPROVAL
        .lock()
        .ok()
        .and_then(|mut app| {
            let ok = app
                .as_ref()
                .is_some_and(|c| c.name == tool_name && matches_args(&c.arguments));
            if ok {
                app.take();
                Some(true)
            } else {
                None
            }
        })
        .unwrap_or(false)
}

fn request_approval(
    action_label: impl Into<String>,
    target_label: impl Into<String>,
    call: ToolCall,
) -> ToolResult {
    let action_s = action_label.into();
    let target_s = target_label.into();
    let msg = format!(
        "APPROVAL_REQUIRED: Ask Raunak for confirmation before running `{action_s}` (in/on `{target_s}`). Wait for Raunak to reply 'yes' or 'approve'."
    );
    if let Ok(mut p) = PENDING_APPROVAL.lock() {
        *p = Some(PendingApproval {
            action_label: action_s,
            target_label: target_s,
            call,
        });
    }
    ToolResult {
        output: msg,
        effect: PetEffect::None,
    }
}

pub(crate) fn is_protected_input_window(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    for sub in [
        "terminal",
        "windows terminal",
        "powershell",
        "pwsh",
        "command prompt",
        "conhost",
        "wt.exe",
        "git bash",
        "mintty",
        "wsl",
        "alacritty",
        "wezterm",
        "kitty",
        "hyper",
        "visual studio code",
        "vscode",
        "vs code",
        "antigravity",
        "cursor",
        "windsurf",
        "jetbrains",
        "intellij",
        "pycharm",
        "clion",
        "webstorm",
        "rustrover",
        "goland",
        "rider",
        "phpstorm",
        "android studio",
        "visual studio",
        "sublime text",
        "neovim",
        "zed",
        "xcode",
        "eclipse",
        "run dialog",
        "windows run",
    ] {
        if low.contains(sub) {
            return true;
        }
    }
    if low == "run" || low.starts_with("run ") {
        return true;
    }
    low.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| {
        matches!(
            tok,
            "cmd" | "bash" | "sh" | "code" | "vim" | "nvim" | "emacs" | "ide"
        )
    })
}

fn is_win_r_hotkey(keys: &[String]) -> bool {
    let has_win = keys.iter().any(|k| {
        let kl = k.trim().to_ascii_lowercase();
        matches!(kl.as_str(), "win" | "lwin" | "rwin" | "super" | "meta")
    });
    let has_r = keys.iter().any(|k| k.trim().eq_ignore_ascii_case("r"));
    has_win && has_r
}

#[cfg(windows)]
fn foreground_or_point_window_title(x: Option<i32>, y: Option<i32>) -> Option<String> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW, WindowFromPoint,
        GA_ROOT,
    };
    unsafe {
        let hwnd = if let (Some(px), Some(py)) = (x, y) {
            let child = WindowFromPoint(POINT { x: px, y: py });
            let root = if child != 0 {
                GetAncestor(child, GA_ROOT)
            } else {
                0
            };
            if root != 0 {
                root
            } else {
                GetForegroundWindow()
            }
        } else {
            GetForegroundWindow()
        };
        if hwnd == 0 {
            return None;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..n as usize])
            .trim()
            .to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

#[cfg(not(windows))]
fn foreground_or_point_window_title(_x: Option<i32>, _y: Option<i32>) -> Option<String> {
    None
}

fn has_sensitive_ui_intent(s: &str) -> bool {
    let low = s.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    low.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| {
        matches!(
            tok,
            "delete"
                | "remove"
                | "erase"
                | "trash"
                | "purge"
                | "send"
                | "submit"
                | "post"
                | "publish"
                | "reply"
                | "email"
                | "mail"
                | "overwrite"
                | "replace"
                | "save"
                | "install"
                | "uninstall"
                | "buy"
                | "purchase"
                | "order"
                | "pay"
                | "checkout"
                | "transfer"
                | "format"
                | "confirm"
        )
    })
}

fn ui_action_requires_approval(
    act_low: &str,
    window_raw: &str,
    name: &str,
    text: &str,
) -> Option<String> {
    if !approval_prompts_enabled() {
        return None;
    }
    if !matches!(act_low, "click" | "double_click" | "set_value" | "invoke") {
        return None;
    }
    let trimmed = window_raw.trim();
    if trimmed.is_empty() {
        if let Some(fg) = foreground_or_point_window_title(None, None) {
            if is_protected_input_window(&fg) {
                return Some(fg);
            }
        }
    } else if is_protected_input_window(trimmed) {
        return Some(trimmed.to_string());
    } else {
        #[cfg(windows)]
        {
            let q = normalize_window_keyword(trimmed);
            if let Some((_, full_title)) = list_non_pet_windows()
                .into_iter()
                .find(|(_, title)| title.to_ascii_lowercase().contains(&q))
            {
                if is_protected_input_window(&full_title) {
                    return Some(full_title);
                }
            }
        }
    }
    if has_sensitive_ui_intent(name) || has_sensitive_ui_intent(text) {
        let win_lbl = if trimmed.is_empty() {
            "Active foreground window"
        } else {
            trimmed
        };
        return Some(win_lbl.to_string());
    }
    None
}

fn input_action_requires_approval(
    window_raw: &str,
    keys: &[String],
    x: Option<i32>,
    y: Option<i32>,
) -> Option<String> {
    if !approval_prompts_enabled() {
        return None;
    }
    if is_win_r_hotkey(keys) {
        return Some("Run box (Win+R)".into());
    }
    let trimmed = window_raw.trim();
    if trimmed.is_empty() {
        return Some(
            foreground_or_point_window_title(x, y)
                .unwrap_or_else(|| "active window (no target specified)".into()),
        );
    }
    if is_protected_input_window(trimmed) {
        return Some(trimmed.to_string());
    }
    #[cfg(windows)]
    {
        let q = normalize_window_keyword(trimmed);
        if let Some((_, full_title)) = list_non_pet_windows()
            .into_iter()
            .find(|(_, title)| title.to_ascii_lowercase().contains(&q))
        {
            if is_protected_input_window(&full_title) {
                return Some(full_title);
            }
        }
    }
    None
}

pub(crate) fn is_read_only_command(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    if low.contains('\n')
        || low.contains('\r')
        || low.contains(';')
        || low.contains("&&")
        || low.contains("||")
        || low.contains('>')
        || low.contains('<')
        || low.contains("$(")
        || low.contains('`')
    {
        return false;
    }
    for bad in [
        "remove-",
        "del ",
        "erase ",
        "rm ",
        "rmdir",
        "rd ",
        "move-",
        "mv ",
        "rename-",
        "ren ",
        "copy-",
        "cp ",
        "new-item",
        "set-",
        "add-",
        "clear-",
        "out-file",
        "export-",
        "import-",
        "invoke-webrequest",
        "invoke-restmethod",
        "invoke-expression",
        "start-process",
        "stop-",
        "restart-",
        "shutdown",
        "kill ",
        "taskkill",
        "install",
        "uninstall",
        "winget",
        "choco",
        "pip ",
        "npm ",
        "curl",
        "wget",
        "iwr",
        "irm",
        "iex",
        "reg ",
        "sc ",
        "netsh",
        "icacls",
        "takeown",
        "format",
        "send-",
    ] {
        if low.contains(bad) {
            return false;
        }
    }
    for seg in low.split('|') {
        let seg_t = seg.trim();
        if seg_t.is_empty() {
            return false;
        }
        let mut parts = seg_t.split_whitespace();
        let Some(head) = parts.next() else {
            return false;
        };
        if matches!(
            head,
            "get-date"
                | "get-location"
                | "get-childitem"
                | "get-content"
                | "get-item"
                | "get-itemproperty"
                | "get-process"
                | "get-service"
                | "get-computerinfo"
                | "get-host"
                | "get-uptime"
                | "get-timezone"
                | "get-culture"
                | "get-clipboard"
                | "get-netipaddress"
                | "get-netadapter"
                | "get-volume"
                | "get-disk"
                | "get-partition"
                | "get-psdrive"
                | "get-wmiobject"
                | "get-ciminstance"
                | "get-command"
                | "get-help"
                | "get-alias"
                | "get-history"
                | "get-hotfix"
                | "get-executionpolicy"
                | "select-object"
                | "select-string"
                | "where-object"
                | "sort-object"
                | "measure-object"
                | "format-table"
                | "format-list"
                | "out-string"
                | "convertto-json"
                | "write-output"
                | "dir"
                | "ls"
                | "pwd"
                | "echo"
                | "type"
                | "cat"
                | "findstr"
                | "where"
                | "where.exe"
                | "which"
                | "whoami"
                | "hostname"
                | "ver"
                | "systeminfo"
                | "tasklist"
                | "ipconfig"
                | "ping"
                | "nslookup"
                | "tracert"
                | "netstat"
                | "arp"
                | "nvidia-smi"
        ) {
            continue;
        }
        if head == "git" {
            let sub = parts.next().unwrap_or("");
            if matches!(
                sub,
                "status" | "log" | "diff" | "branch" | "show" | "rev-parse" | "remote"
            ) {
                continue;
            }
            return false;
        }
        if head == "ollama" {
            let sub = parts.next().unwrap_or("");
            if matches!(sub, "list" | "ps" | "--version" | "-v") {
                continue;
            }
            return false;
        }
        if matches!(head, "python" | "cargo" | "node" | "rustc") {
            let sub = parts.next().unwrap_or("");
            if matches!(sub, "--version" | "-v" | "-V") {
                continue;
            }
            return false;
        }
        return false;
    }
    true
}

fn run_command_result(command: &str, cwd: &str) -> ToolResult {
    let cmd_trimmed = command.trim();
    if cmd_trimmed.is_empty() {
        return ToolResult {
            output: "Error: Missing PowerShell command.".into(),
            effect: PetEffect::None,
        };
    }
    let lower = cmd_trimmed.to_ascii_lowercase();
    for dangerous in [
        "format ",
        "diskpart",
        "bcdedit",
        "shutdown ",
        "reg delete hklm",
        "rm -rf c:\\",
        "rd /s /q c:\\",
        "del /s /q c:\\",
    ] {
        if lower.contains(dangerous) {
            return ToolResult {
                output: format!(
                    "Blocked potentially destructive command containing '{dangerous}'."
                ),
                effect: PetEffect::None,
            };
        }
    }

    let work_dir = if cwd.trim().is_empty() {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        resolve_workspace_path(cwd)
    };
    let work_dir_str = work_dir.to_string_lossy().into_owned();

    let needs_approval = approval_prompts_enabled() && !is_read_only_command(cmd_trimmed);
    let is_approved = consume_approved_call("run_command", |a| {
        a["command"].as_str().unwrap_or("").trim() == cmd_trimmed
    });

    if needs_approval && !is_approved {
        let res = request_approval(
            cmd_trimmed,
            &work_dir_str,
            ToolCall {
                name: "run_command".into(),
                arguments: json!({ "command": cmd_trimmed, "cwd": cwd }),
            },
        );
        let msg =
            format!("[run_command] cwd={work_dir_str:?} cmd={cmd_trimmed:?} -> APPROVAL_REQUIRED");
        eprintln!("{msg}");
        log_to_file(&msg);
        return res;
    }

    log_to_file(&format!(
        "[run_command] START cwd={work_dir_str:?} cmd={cmd_trimmed:?}"
    ));

    let mut utf16 = Vec::with_capacity(cmd_trimmed.len() * 2);
    for unit in cmd_trimmed.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b64 = String::with_capacity(((utf16.len() + 2) / 3) * 4);
    for chunk in utf16.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        b64.push(TABLE[((n >> 18) & 63) as usize] as char);
        b64.push(TABLE[((n >> 12) & 63) as usize] as char);
        b64.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        b64.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }

    let mut p = Command::new("powershell");
    p.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
        &b64,
    ])
    .current_dir(&work_dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        p.creation_flags(0x0800_0000);
    }

    let out = match run_child_with_timeout(
        p,
        std::time::Duration::from_secs(RUN_COMMAND_TIMEOUT_SECS),
        "PowerShell command",
    ) {
        Ok(o) => o,
        Err(err) => {
            let msg =
                format!("[run_command] ERROR cwd={work_dir_str:?} cmd={cmd_trimmed:?} -> {err}");
            eprintln!("{msg}");
            log_to_file(&msg);
            return ToolResult {
                output: err,
                effect: PetEffect::None,
            };
        }
    };
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let combined = match (stdout.is_empty(), stderr.is_empty()) {
        (false, true) => stdout,
        (true, false) => format!("ERR: {stderr}"),
        (false, false) => format!("{stdout}\nERR: {stderr}"),
        (true, true) => format!(
            "Command completed (exit code {}).",
            out.status.code().unwrap_or(0)
        ),
    };
    let clipped: String = combined.chars().take(3500).collect();
    let msg = format!(
        "[run_command] FINISH exit={:?} cwd={work_dir_str:?} cmd={cmd_trimmed:?} -> {}",
        out.status.code(),
        clipped.replace('\n', " | ")
    );
    eprintln!("{msg}");
    log_to_file(&msg);
    ToolResult {
        output: clipped,
        effect: PetEffect::Bark,
    }
}

fn write_document_file_result(raw_path: &str, content: &str) -> ToolResult {
    if raw_path.trim().is_empty() {
        return ToolResult {
            output: "Error: Invalid write_document_file path — 'path' cannot be empty.".into(),
            effect: PetEffect::None,
        };
    }
    if content.trim().is_empty() {
        return ToolResult {
            output: "Error: Invalid write_document_file content — 'content' cannot be empty."
                .into(),
            effect: PetEffect::None,
        };
    }

    let docs_root = resolve_known_folder("documents");
    let _ = std::fs::create_dir_all(&docs_root);
    let Ok(canon_docs) = std::fs::canonicalize(&docs_root) else {
        return ToolResult {
            output: format!(
                "Error: Cannot access Documents folder: {}",
                docs_root.display()
            ),
            effect: PetEffect::None,
        };
    };

    let mut rel_str = raw_path.trim().replace('/', "\\");
    let docs_str = docs_root
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_string();
    let canon_docs_str = canon_docs
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_string();

    let rel_low = rel_str.to_ascii_lowercase();
    if rel_low.starts_with(&docs_str.to_ascii_lowercase()) {
        rel_str = rel_str[docs_str.len()..].to_string();
    } else if rel_low.starts_with(&canon_docs_str.to_ascii_lowercase()) {
        rel_str = rel_str[canon_docs_str.len()..].to_string();
    } else if rel_low.starts_with("documents\\") {
        rel_str = rel_str["documents\\".len()..].to_string();
    }
    rel_str = rel_str.trim_start_matches(['\\', '/']).to_string();

    if rel_str.is_empty() || std::path::Path::new(&rel_str).is_absolute() {
        return ToolResult {
            output: "Error: write_document_file only allows files inside Documents.".into(),
            effect: PetEffect::None,
        };
    }

    let rel_path = std::path::Path::new(&rel_str);
    if rel_path.components().any(|c| {
        matches!(
            c,
            std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_)
        )
    }) {
        return ToolResult {
            output: "Error: Path traversal or paths outside Documents are not allowed.".into(),
            effect: PetEffect::None,
        };
    }

    let dest = canon_docs.join(rel_path);
    if dest.exists() {
        return ToolResult {
            output: format!(
                "Error: File '{}' already exists — write_document_file will not overwrite existing files.",
                dest.display()
            ),
            effect: PetEffect::None,
        };
    }

    let Some(parent) = dest.parent() else {
        return ToolResult {
            output: "Error: Invalid destination path inside Documents.".into(),
            effect: PetEffect::None,
        };
    };

    // Walk up to existing ancestor and verify it stays inside canonical Documents (blocks symlinks/junctions)
    let mut anc = parent.to_path_buf();
    while !anc.exists() {
        let Some(up) = anc.parent() else { break };
        anc = up.to_path_buf();
    }
    if !std::fs::canonicalize(&anc).is_ok_and(|c| c.starts_with(&canon_docs)) {
        return ToolResult {
            output: "Error: Destination escapes the Documents folder.".into(),
            effect: PetEffect::None,
        };
    }

    if let Err(e) = std::fs::create_dir_all(parent) {
        return ToolResult {
            output: format!("Error: Failed creating folder {}: {e}", parent.display()),
            effect: PetEffect::None,
        };
    }

    let canon_parent = match std::fs::canonicalize(parent) {
        Ok(p) if p.starts_with(&canon_docs) => p,
        _ => {
            return ToolResult {
                output: "Error: Destination folder is outside Documents.".into(),
                effect: PetEffect::None,
            };
        }
    };
    let Some(file_name) = dest.file_name() else {
        return ToolResult {
            output: "Error: Missing filename for write_document_file.".into(),
            effect: PetEffect::None,
        };
    };
    let safe_dest = canon_parent.join(file_name);

    use std::io::Write;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&safe_dest)
    {
        Ok(mut f) => match f.write_all(content.as_bytes()) {
            Ok(_) => ToolResult {
                output: format!("Created file in Documents: {}", safe_dest.display()),
                effect: PetEffect::Bark,
            },
            Err(e) => ToolResult {
                output: format!("Error: Failed writing {}: {e}", safe_dest.display()),
                effect: PetEffect::None,
            },
        },
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => ToolResult {
            output: format!(
                "Error: File '{}' already exists — write_document_file will not overwrite existing files.",
                safe_dest.display()
            ),
            effect: PetEffect::None,
        },
        Err(e) => ToolResult {
            output: format!("Error: Failed creating {}: {e}", safe_dest.display()),
            effect: PetEffect::None,
        },
    }
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

pub fn get_tools_schema() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "open_app",
                "description": "Opens an application on the user's computer",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "app_name": {
                            "type": "string",
                            "description": "Name of the app (e.g., chrome, vscode, terminal, notepad, calculator, explorer, minecraft)"
                        }
                    },
                    "required": ["app_name"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "clipboard_copy",
                "description": "Copies specified text into the system clipboard",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "text": {
                            "type": "string",
                            "description": "The exact text to copy"
                        }
                    },
                    "required": ["text"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "create_folder",
                "description": "Creates one folder after the user specifies where it should go. Ask for the location if missing.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "folder_name": { "type": "string", "description": "A single folder name, not a path" },
                        "parent_path": { "type": "string", "description": "Existing parent directory path, or Desktop, Documents, or Downloads" }
                    },
                    "required": ["folder_name", "parent_path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "open_extension_store",
                "description": "Opens an official Chrome Web Store or Microsoft Edge Add-ons search page. It does not install the extension; the user reviews and approves installation in the browser.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "extension_name": { "type": "string", "description": "Name of the extension to search for" },
                        "browser": { "type": "string", "enum": ["chrome", "edge"] }
                    },
                    "required": ["extension_name", "browser"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "clipboard_read",
                "description": "Reads the current text stored in the user's clipboard",
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_collar_color",
                "description": "Changes the color of the Minecraft wolf's collar",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "color": {
                            "type": "string",
                            "description": "Collar color: red, blue, green, yellow, purple, orange, cyan, pink, white, or black"
                        }
                    },
                    "required": ["color"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_pet_state",
                "description": "Changes the wolf's pose or animation (e.g. sit/stay, idle/stand, walk, bark, tilt)",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "state": {
                            "type": "string",
                            "description": "Target state: idle, sit, walk, run, bark, tilt, happy, sleep, jump, play, ball, bone, spin, stretch, dig, sniff, shake, wave, or roll"
                        }
                    },
                    "required": ["state"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_accessory",
                "description": "Equips or removes a 3D accessory on the puppy (sunglasses, crown, party_hat, or none)",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "accessory": {
                            "type": "string",
                            "description": "Accessory name: sunglasses, crown, party_hat, or none"
                        }
                    },
                    "required": ["accessory"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_dog_style",
                "description": "Switches the pet between the 2D pixel-art Husky and the 3D golden puppy",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "style": {
                            "type": "string",
                            "description": "Dog style: 2d_husky or 3d_puppy"
                        }
                    },
                    "required": ["style"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "open_folder",
                "description": "Opens a folder in Windows File Explorer (Desktop, Documents, Downloads, Pictures, or an explicit path)",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Folder name (Desktop, Documents, Downloads, Pictures) or full folder path"
                        }
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "open_url",
                "description": "Opens a website or searches inside a site (YouTube, Google, GitHub, Reddit) directly in the user's real browser (chrome, brave, edge, firefox). Pass url (e.g. 'youtube.com'), query (e.g. 'minecraft'), and browser (e.g. 'chrome') together in ONE call!",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": {
                            "type": "string",
                            "description": "Target URL or site name (e.g. youtube.com, github.com, https://example.com)"
                        },
                        "query": {
                            "type": "string",
                            "description": "Search query (builds a YouTube search URL when url is youtube.com, otherwise Google search)"
                        },
                        "browser": {
                            "type": "string",
                            "description": "Browser to open in: chrome, brave, edge, firefox, or default"
                        }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "media_control",
                "description": "Controls media playback or system volume on Windows",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["play_pause", "next", "prev", "stop", "mute", "volume_up", "volume_down"]
                        }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_system_stats",
                "description": "Reads live CPU load, RAM usage, NVIDIA GPU usage/temp/VRAM, battery %, free disk space, and top memory apps",
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_screen_context",
                "description": "Gets current local date/time, the active foreground window title, and visible open desktop windows",
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_weather",
                "description": "Fetches live local weather forecast for a city (or automatic location if omitted)",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "location": {
                            "type": "string",
                            "description": "Optional city or region name (leave empty for current location)"
                        }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "window_control",
                "description": "Lists, focuses, minimizes, maximizes, restores, or closes an open desktop window, or minimizes all windows",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["list", "focus", "minimize", "maximize", "restore", "close", "minimize_all"]
                        },
                        "target": {
                            "type": "string",
                            "description": "Window title keyword (e.g. Brave, Discord, Code, Terminal)"
                        }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_brightness",
                "description": "Sets the laptop screen brightness percentage (0 to 100)",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "percent": {
                            "type": "integer",
                            "description": "Brightness level 0 to 100"
                        }
                    },
                    "required": ["percent"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_timer",
                "description": "Sets a countdown timer or reminder that barks and speaks an alert when time is up",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "seconds": { "type": "integer", "description": "Duration in seconds" },
                        "minutes": { "type": "number", "description": "Duration in minutes (alternative to seconds)" },
                        "label": { "type": "string", "description": "Reminder message when the timer goes off" }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_voice",
                "description": "Turns Bruno's spoken Jarvis TTS voice replies on or off",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "enabled": { "type": "boolean" }
                    },
                    "required": ["enabled"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "screen_see",
                "description": "Computer-use Tree-first + Vision snapshot: reads the Windows UI Automation Accessibility Tree (interactive controls with Role, Name, Value, [x,y]) AND OCR text + optional Ollama vision LLM. Supports targeting a specific window across all monitors or full screen.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Optional control name or screen text to filter for"
                        },
                        "window": {
                            "type": "string",
                            "description": "Optional window title keyword (e.g. 'Chrome', 'Code', 'Notepad', or 'foreground') to inspect & capture that specific window"
                        },
                        "save_path": {
                            "type": "string",
                            "description": "Optional path to save the screenshot PNG"
                        }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "ui_action",
                "description": "Tree-first Computer-Use control action (modeled on Antigravity computer-use): snapshot a window, click/double_click/focus a UI control by Name and Role, set_value into an Edit field, or wait / wait_gone for UI text.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["snapshot", "click", "double_click", "focus", "set_value", "wait", "wait_gone"]
                        },
                        "window": {
                            "type": "string",
                            "description": "Target window title keyword (leave empty for active foreground window)"
                        },
                        "name": {
                            "type": "string",
                            "description": "Visible control label/name or text to act on or wait for"
                        },
                        "role": {
                            "type": "string",
                            "description": "Optional UI Automation role: Button, Edit, ComboBox, CheckBox, TabItem, MenuItem, Hyperlink, Document"
                        },
                        "text": {
                            "type": "string",
                            "description": "Text to enter when action='set_value'"
                        },
                        "timeout_ms": {
                            "type": "integer",
                            "description": "Wait timeout in ms when action='wait' or 'wait_gone' (default 6000)"
                        }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "mouse_action",
                "description": "Computer-use mouse control: click, double_click, right_click, move, scroll_up/scroll_down, or smooth drag from (from_x, from_y) to (x, y)",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["click", "double_click", "right_click", "move", "drag", "scroll_up", "scroll_down"]
                        },
                        "window": { "type": "string", "description": "Optional target window title (approval required if omitted or targeting terminals, PowerShell, Run box, or IDEs)" },
                        "from_x": { "type": "integer", "description": "Drag start X pixel coordinate" },
                        "from_y": { "type": "integer", "description": "Drag start Y pixel coordinate" },
                        "x": { "type": "integer", "description": "Target screen X pixel coordinate" },
                        "y": { "type": "integer", "description": "Target screen Y pixel coordinate" },
                        "scroll_delta": { "type": "integer", "description": "Scroll amount (default 360)" }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "keyboard_action",
                "description": "Computer-use keyboard control: focus optional window, type text (supports newlines & tabs), or press keys/hotkeys (e.g. ['ctrl','shift','p'], ['ctrl','n'], ['ctrl','grave'], ['enter'])",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["type", "press", "hotkey"] },
                        "window": { "type": "string", "description": "Optional target window title to focus first (e.g. 'Visual Studio Code', 'Chrome', 'Notepad')" },
                        "text": { "type": "string", "description": "Text to type when action='type'" },
                        "keys": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Keys to press together when action='press' or 'hotkey'"
                        }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "cloud_drive",
                "description": "SkyDrive / OneDrive / Google Drive / Dropbox tool: check status, list/search/read files, save notes, open sync folder, or open OneDrive/Google Drive web",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["status", "list", "search", "read", "save_note", "open", "open_web"]
                        },
                        "path": { "type": "string", "description": "Relative path or filename inside the cloud drive" },
                        "query": { "type": "string", "description": "Search keyword when action='search'" },
                        "content": { "type": "string", "description": "Text content when action='save_note'" },
                        "provider": { "type": "string", "description": "For open_web: onedrive, skydrive, gdrive, or dropbox" }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "run_command",
                "description": "Runs a Windows PowerShell 5.1 command (shell is Windows PowerShell 5.1 — NEVER use '&&' or '||'; use ';' or newlines instead) and returns stdout/stderr. Much faster and more accurate than GUI clicking for dev & file tasks!",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "Windows PowerShell 5.1 command (use ';' between statements, never '&&')" },
                        "cwd": { "type": "string", "description": "Optional working directory (Desktop, Documents, Downloads, or explicit path)" }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "vscode_open",
                "description": "Creates/updates a file or opens a file/folder directly in VS Code and focuses it (much more reliable than simulating Ctrl+N keystrokes!).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "File or folder path (e.g. 'Documents/hello.py' or 'C:/Users/.../proj')" },
                        "content": { "type": "string", "description": "Optional file text content to write before opening in VS Code" },
                        "new_window": { "type": "boolean", "description": "Open in a fresh VS Code window" }
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "write_document_file",
                "description": "Creates a new text file or report strictly inside the user's Documents folder and refuses to overwrite existing files. Use this instead of run_command when saving text files/reports in Documents.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Relative file path inside Documents (e.g. 'reports/sys_report.txt' or 'Documents/reports/sys_report.txt')" },
                        "content": { "type": "string", "description": "Text content to write into the new file" }
                    },
                    "required": ["path", "content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "remember_fact",
                "description": "Saves, lists, or deletes persistent long-term facts/preferences about Raunak or his projects across restarts",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["save", "list", "delete"] },
                        "fact": { "type": "string", "description": "Short memorable fact or preference to save or delete" }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_voice_pacing",
                "description": "Adjusts speech speed (faster/slower/normal) and answer depth (short/normal/detailed) on the fly",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pacing": { "type": "string", "enum": ["faster", "slower", "normal"] },
                        "depth": { "type": "string", "enum": ["short", "normal", "detailed"] },
                        "speed": { "type": "number", "description": "Optional speed multiplier 0.75 to 1.5" }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "jump_to_app",
                "description": "Makes the dog jump onto an open desktop application window and perform a playful action on it",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "app_name": {
                            "type": "string",
                            "description": "Window title keyword (e.g. Chrome, Code, Terminal) or 'other' for another open window"
                        },
                        "then_action": {
                            "type": "string",
                            "description": "Action on landing: shake, sniff, dig, stretch, spin, wave, roll, sit, or sleep"
                        }
                    },
                    "required": ["app_name"]
                }
            }
        }
    ])
}

#[cfg(test)]
static TEST_APPROVAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn test_approval_lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_APPROVAL_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_drive_validation_and_prefix_normalization() {
        let fake_root = std::env::temp_dir().join("bruno_cloud_norm_unit");
        assert_eq!(
            normalize_cloud_subpath(&fake_root, "SkyDrive/mstep_note.txt"),
            "mstep_note.txt"
        );
        assert_eq!(
            normalize_cloud_subpath(&fake_root, "Documents\\SkyDrive\\mstep_note.txt"),
            "mstep_note.txt"
        );
        assert_eq!(normalize_cloud_subpath(&fake_root, "SkyDrive"), "");

        let empty_content = cloud_drive_result("save_note", "mstep_note.txt", "", "   ", "");
        assert!(
            empty_content.output.contains("Error:") && empty_content.output.contains("content"),
            "{}",
            empty_content.output
        );

        let empty_query = cloud_drive_result("search", "", "  ", "", "");
        assert!(
            empty_query.output.contains("Error:") && empty_query.output.contains("query"),
            "{}",
            empty_query.output
        );

        let empty_path = cloud_drive_result("read", "  ", "", "", "");
        assert!(
            empty_path.output.contains("Error:") && empty_path.output.contains("path"),
            "{}",
            empty_path.output
        );

        let bad_act = cloud_drive_result("destroy_everything", "", "", "", "");
        assert!(
            bad_act.output.contains("Error:")
                && bad_act.output.contains("Invalid cloud_drive action"),
            "{}",
            bad_act.output
        );
    }

    #[test]
    fn run_command_requires_explicit_approval_before_executing() {
        let _guard = test_approval_lock();
        reject_pending_action();
        let sentinel = std::env::temp_dir().join("bruno_approval_gate_test.txt");
        let _ = std::fs::remove_file(&sentinel);
        let cmd = format!(
            "'APPROVED_OK' | Out-File -FilePath '{}' -Encoding utf8",
            sentinel.display()
        );

        let first = run_command_result(&cmd, "");
        assert!(
            first.output.starts_with("APPROVAL_REQUIRED:"),
            "Expected gate, got: {}",
            first.output
        );
        assert!(!sentinel.exists(), "Command executed before approval!");
        assert!(
            has_pending_shell_command().is_some(),
            "Pending command was not recorded!"
        );

        assert!(approve_pending_shell_command().is_some());
        let second = run_command_result(&cmd, "");
        assert!(
            !second.output.starts_with("APPROVAL_REQUIRED:"),
            "Still blocked after approval: {}",
            second.output
        );
        assert!(sentinel.exists(), "Approved command did not execute!");

        // Next call must require fresh approval again
        let third = run_command_result(&cmd, "");
        assert!(
            third.output.starts_with("APPROVAL_REQUIRED:"),
            "Expected fresh gate on next run: {}",
            third.output
        );

        let _ = std::fs::remove_file(&sentinel);
        reject_pending_action();
    }

    #[test]
    fn write_document_file_scoped_to_documents_and_no_overwrite() {
        let rel = "bruno_unit_doc_test\\report.txt";
        let docs = resolve_known_folder("documents");
        let dir = docs.join("bruno_unit_doc_test");
        let target = dir.join("report.txt");
        let _ = std::fs::remove_dir_all(&dir);

        let outside = write_document_file_result("..\\outside.txt", "nope");
        assert!(outside.output.contains("Error:"), "{}", outside.output);

        let abs_outside = write_document_file_result("C:\\Windows\\System32\\nope.txt", "nope");
        assert!(
            abs_outside.output.contains("Error:"),
            "{}",
            abs_outside.output
        );

        let ok = write_document_file_result(rel, "hello report");
        assert!(
            ok.output.starts_with("Created file in Documents:"),
            "{}",
            ok.output
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello report");

        let overwrite =
            write_document_file_result("Documents\\bruno_unit_doc_test\\report.txt", "overwrite");
        assert!(
            overwrite.output.contains("already exists"),
            "{}",
            overwrite.output
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello report");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keyboard_and_mouse_require_approval_on_protected_or_unnamed_windows() {
        let _guard = test_approval_lock();
        reject_pending_action();

        // Unnamed keyboard_action -> APPROVAL_REQUIRED
        let kb_unnamed = execute_tool(&ToolCall {
            name: "keyboard_action".into(),
            arguments: json!({ "action": "type", "text": "echo hi" }),
        });
        assert!(
            kb_unnamed.output.starts_with("APPROVAL_REQUIRED:"),
            "{}",
            kb_unnamed.output
        );
        reject_pending_action();

        // Protected windows (PowerShell, Terminal, Run box, VS Code IDE) -> APPROVAL_REQUIRED
        for win in [
            "Windows PowerShell",
            "Terminal",
            "Run",
            "Visual Studio Code",
        ] {
            let kb_prot = execute_tool(&ToolCall {
                name: "keyboard_action".into(),
                arguments: json!({ "action": "type", "window": win, "text": "dir" }),
            });
            assert!(
                kb_prot.output.starts_with("APPROVAL_REQUIRED:"),
                "{win}: {}",
                kb_prot.output
            );
            reject_pending_action();

            let mouse_prot = execute_tool(&ToolCall {
                name: "mouse_action".into(),
                arguments: json!({ "action": "click", "window": win, "x": 100, "y": 100 }),
            });
            assert!(
                mouse_prot.output.starts_with("APPROVAL_REQUIRED:"),
                "{win}: {}",
                mouse_prot.output
            );
            reject_pending_action();
        }

        // Unnamed mouse_action -> APPROVAL_REQUIRED
        let mouse_unnamed = execute_tool(&ToolCall {
            name: "mouse_action".into(),
            arguments: json!({ "action": "click", "x": 100, "y": 100 }),
        });
        assert!(
            mouse_unnamed.output.starts_with("APPROVAL_REQUIRED:"),
            "{}",
            mouse_unnamed.output
        );
        reject_pending_action();

        // Win+R Run box hotkey even with unrelated window -> APPROVAL_REQUIRED
        let win_r = execute_tool(&ToolCall {
            name: "keyboard_action".into(),
            arguments: json!({ "action": "hotkey", "window": "Notepad", "keys": ["win", "r"] }),
        });
        assert!(
            win_r.output.starts_with("APPROVAL_REQUIRED:"),
            "{}",
            win_r.output
        );
        reject_pending_action();
    }

    #[test]
    fn existing_files_not_overwritten_without_approval() {
        let _guard = test_approval_lock();
        reject_pending_action();

        // 1) vscode_open must ask approval before overwriting existing file
        let docs = resolve_known_folder("documents");
        let dir = docs.join("bruno_unit_overwrite_test");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("existing.txt");
        std::fs::write(&file, "ORIGINAL").unwrap();

        let rel = "Documents\\bruno_unit_overwrite_test\\existing.txt";
        let blocked = vscode_open_result(rel, Some("OVERWRITTEN"), false);
        assert!(
            blocked.output.starts_with("APPROVAL_REQUIRED:"),
            "{}",
            blocked.output
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "ORIGINAL");

        // 2) cloud_drive save_note must also ask approval before overwriting existing note
        let sky = discover_cloud_roots().into_iter().next().map(|(_, p)| p);
        if let Some(root) = sky {
            let note = root.join("bruno_unit_overwrite_note.txt");
            std::fs::write(&note, "KEEP_ME").unwrap();
            let note_blocked =
                cloud_drive_result("save_note", "bruno_unit_overwrite_note.txt", "", "NEW", "");
            assert!(
                note_blocked.output.starts_with("APPROVAL_REQUIRED:"),
                "{}",
                note_blocked.output
            );
            assert_eq!(std::fs::read_to_string(&note).unwrap(), "KEEP_ME");
            let _ = std::fs::remove_file(&note);
        }

        reject_pending_action();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn direct_app_command_matches_open_shortcuts_only() {
        assert_eq!(
            parse_direct_app_command("Hey Bruno, please open VS Code"),
            Some("vscode")
        );
        assert_eq!(parse_direct_app_command("open Chrome"), Some("chrome"));
        assert_eq!(
            parse_direct_app_command("Bruno, launch Antigravity!"),
            Some("antigravity")
        );
        assert_eq!(
            parse_direct_app_command("open Chrome and search YouTube for minecraft"),
            None
        );
        assert_eq!(parse_direct_app_command("open Notepad, type hello"), None);
        assert_eq!(parse_direct_app_command("what is running on Chrome"), None);
    }

    #[test]
    fn ui_action_requires_approval_only_for_mutating_actions() {
        let _guard = test_approval_lock();
        reject_pending_action();

        for act in ["click", "double_click", "set_value", "invoke"] {
            let res = execute_tool(&ToolCall {
                name: "ui_action".into(),
                arguments: json!({
                    "action": act,
                    "window": "Notepad",
                    "name": "Save",
                    "role": "Button",
                    "text": "hi"
                }),
            });
            assert!(
                res.output.starts_with("APPROVAL_REQUIRED:"),
                "{act}: {}",
                res.output
            );
            reject_pending_action();
        }

        // Read-only ui_action ('wait_gone' on missing nonexistent window returns non-approval error)
        let ro = execute_tool(&ToolCall {
            name: "ui_action".into(),
            arguments: json!({
                "action": "wait_gone",
                "window": "__Bruno_NonExistent_Window_XYZ__",
                "name": "Missing",
                "timeout_ms": 100
            }),
        });
        assert!(
            !ro.output.starts_with("APPROVAL_REQUIRED:"),
            "{}",
            ro.output
        );
        reject_pending_action();
    }

    #[test]
    fn fewer_approvals_read_only_and_setting_toggle() {
        let _guard = test_approval_lock();
        reject_pending_action();
        set_approval_prompts_enabled(true);

        // Simple read-only commands pass without prompt; mutating/chained ones prompt
        assert!(is_read_only_command("Get-Date"));
        assert!(is_read_only_command("Get-Process | Select-Object -First 5"));
        assert!(is_read_only_command("git status"));
        assert!(!is_read_only_command("Remove-Item foo.txt"));
        assert!(!is_read_only_command("echo hi > out.txt"));
        assert!(!is_read_only_command("winget install foo"));
        assert!(!is_read_only_command("dir; del x"));

        let ro_cmd = run_command_result("Get-Date", "");
        assert!(
            !ro_cmd.output.starts_with("APPROVAL_REQUIRED:"),
            "{}",
            ro_cmd.output
        );
        let del_cmd = run_command_result("Remove-Item non_existent_12345.txt", "");
        assert!(
            del_cmd.output.starts_with("APPROVAL_REQUIRED:"),
            "{}",
            del_cmd.output
        );
        reject_pending_action();

        // Normal UI click/typing in browser allowed; sensitive action or terminal still prompts
        assert!(ui_action_requires_approval("click", "Chrome", "Search", "").is_none());
        assert!(ui_action_requires_approval("click", "Chrome", "Delete", "").is_some());
        assert!(input_action_requires_approval("Chrome", &[], None, None).is_none());
        assert!(input_action_requires_approval("Windows PowerShell", &[], None, None).is_some());

        // Turning prompts OFF disables approval prompts
        set_approval_prompts_enabled(false);
        assert!(ui_action_requires_approval("click", "Chrome", "Delete", "").is_none());
        assert!(input_action_requires_approval("Windows PowerShell", &[], None, None).is_none());
        let no_prompt_cmd =
            run_command_result("Remove-Item C:\\nonexistent_bruno_test_999.txt", "");
        assert!(
            !no_prompt_cmd.output.starts_with("APPROVAL_REQUIRED:"),
            "{}",
            no_prompt_cmd.output
        );
        set_approval_prompts_enabled(true);
        reject_pending_action();
    }
}
