use arboard::Clipboard;
use serde::Deserialize;
use serde_json::{json, Value};
use std::process::Command;
use std::path::PathBuf;

use crate::pet::{AccessoryKind, CollarColor, DogStyle, PetState, ToyKind};

#[derive(Deserialize, Debug, Clone)]
pub struct ToolCall {
    pub name: String,
    pub arguments: Value,
}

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
    Bark,
}

pub struct ToolResult {
    pub output: String,
    pub effect: PetEffect,
}

#[cfg(windows)]
fn spawn_shell_open(target: &str, extra_arg: Option<&str>) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "start", "", target]);
    if let Some(arg) = extra_arg {
        cmd.arg(arg);
    }
    cmd.creation_flags(CREATE_NO_WINDOW).spawn()
}

#[cfg(not(windows))]
fn spawn_shell_open(target: &str, extra_arg: Option<&str>) -> std::io::Result<std::process::Child> {
    let mut cmd = Command::new("xdg-open");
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

fn resolve_browser_or_app_exe(app_lower: &str) -> Option<String> {
    let candidates: &[&str] = match app_lower {
        "brave" | "brave browser" => &[
            "%ProgramFiles%\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
            "%ProgramFiles(x86)%\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
            "%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
        ],
        "chrome" | "google chrome" => &[
            "%ProgramFiles%\\Google\\Chrome\\Application\\chrome.exe",
            "%ProgramFiles(x86)%\\Google\\Chrome\\Application\\chrome.exe",
            "%LOCALAPPDATA%\\Google\\Chrome\\Application\\chrome.exe",
        ],
        "edge" | "microsoft edge" | "msedge" => &[
            "%ProgramFiles(x86)%\\Microsoft\\Edge\\Application\\msedge.exe",
            "%ProgramFiles%\\Microsoft\\Edge\\Application\\msedge.exe",
        ],
        "firefox" | "mozilla firefox" => &[
            "%ProgramFiles%\\Mozilla Firefox\\firefox.exe",
            "%ProgramFiles(x86)%\\Mozilla Firefox\\firefox.exe",
        ],
        _ => &[],
    };
    for raw in candidates {
        let mut p = raw.to_string();
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            let tok = format!("%{var}%");
            if p.contains(&tok) {
                if let Ok(v) = std::env::var(var) {
                    p = p.replace(&tok, &v);
                }
            }
        }
        if std::path::Path::new(&p).exists() {
            return Some(p);
        }
    }
    None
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
            if let Some(browser_exe) = resolve_browser_or_app_exe(&app_lower) {
                let mut cmd = Command::new(&browser_exe);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                return match cmd.spawn() {
                    Ok(_) => ToolResult {
                        output: format!("Opened {app}."),
                        effect: PetEffect::Bark,
                    },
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
                "vscode" | "vs code" | "code" => Some("code"),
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

            let shortcut_target = if mapped.is_none() || matches!(mapped, Some("discord" | "spotify" | "steam")) {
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
                Ok(_) => ToolResult {
                    output: format!("Opened {app}."),
                    effect: PetEffect::Bark,
                },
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
                if let Some(exe) = resolve_browser_or_app_exe(b) {
                    let mut cmd = Command::new(&exe);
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
                return ToolResult { output: "Missing folder_name.".into(), effect: PetEffect::None };
            };
            let Some(parent) = call.arguments["parent_path"].as_str() else {
                return ToolResult { output: "Missing parent_path; ask the user where to create the folder.".into(), effect: PetEffect::None };
            };
            if name.trim().is_empty()
                || name == "."
                || name == ".."
                || name.chars().any(|c| "<>:\"/\\|?*".contains(c) || c.is_control())
                || name.ends_with(' ')
                || name.ends_with('.')
            {
                return ToolResult { output: "That folder name is not valid on Windows.".into(), effect: PetEffect::None };
            }

            let parent = resolve_known_folder(parent);
            if !parent.is_dir() {
                return ToolResult { output: format!("The parent folder does not exist: {}", parent.display()), effect: PetEffect::None };
            }
            let folder = parent.join(name);
            match std::fs::create_dir(&folder) {
                Ok(()) => ToolResult { output: format!("Created folder: {}", folder.display()), effect: PetEffect::None },
                Err(e) => ToolResult { output: format!("Couldn't create folder {}: {e}", folder.display()), effect: PetEffect::None },
            }
        }
        "open_extension_store" => {
            let Some(extension) = call.arguments["extension_name"].as_str() else {
                return ToolResult { output: "Missing extension_name.".into(), effect: PetEffect::None };
            };
            let Some(browser) = call.arguments["browser"].as_str() else {
                return ToolResult { output: "Missing browser; ask whether to use Chrome or Edge.".into(), effect: PetEffect::None };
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
                    output: "Doggo is chewing on a bone!".into(),
                    effect: PetEffect::SetToy(ToyKind::Bone),
                }
            } else if lower == "ball" || lower == "play" || lower == "playing" || lower == "fetch" {
                ToolResult {
                    output: "Doggo is playing with a bouncy ball!".into(),
                    effect: PetEffect::SetToy(ToyKind::Ball),
                }
            } else if let Some(state) = PetState::from_str(&lower) {
                ToolResult {
                    output: format!("Doggo is now {state_str}."),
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
                "description": "Opens a web URL or Google search in the requested browser (e.g. brave, chrome, edge, firefox, or default). Always pass browser if the user named one!",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": {
                            "type": "string",
                            "description": "Full http/https URL or domain (e.g., https://youtube.com)"
                        },
                        "query": {
                            "type": "string",
                            "description": "Web search query when no exact URL is specified"
                        },
                        "browser": {
                            "type": "string",
                            "description": "Browser to open in: brave, chrome, edge, firefox, or default"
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
