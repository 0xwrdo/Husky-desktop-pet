# Husky Desktop Pet (Rust + Ollama + MCP)

A lightweight, local-first desktop companion for Windows written in Rust (`winit` + `softbuffer`), featuring a 2D pixel-art Siberian Husky (plus switchable 3D golden puppy), multi-monitor window jumping, local Ollama tool-calling (`qwen2.5:7b` + tuned `husky-brain`), and MCP stdio integration.

## Quick Install (Windows 10/11)

Download and run the standalone single-file installer directly from this repository:

- **[Download `HuskyDesktopPet-Setup.exe` (1-Click Windows Installer)](https://github.com/0xwrdo/Husky-desktop-pet/raw/main/dist/HuskyDesktopPet-Setup.exe)** (`~11 MB`, stored in [`dist/HuskyDesktopPet-Setup.exe`](dist/HuskyDesktopPet-Setup.exe))

The installer automatically:
1. Installs **Husky Desktop Pet** to `%LOCALAPPDATA%\Programs\HuskyDesktopPet\` with Start Menu / optional Desktop shortcuts and a Windows **Settings -> Apps** uninstaller.
2. Installs **Ollama** (if not already present) and starts the local service.
3. Pulls **`qwen2.5:7b`** (chat + MCP brain) and **`qwen2.5:3b`**, then builds the custom tuned **`husky-brain`** model from [`Modelfile`](Modelfile).
4. Configures portable **MCP servers** (`filesystem` for `Documents`, `Desktop`, `Downloads` + Playwright Edge automation) if Node.js is available.

## Features

- **2D Pixel-Art Husky + 3D Puppy**: 16 crisp sprite-sheet animations (`idle`, `walk`, `run`, `jump`, `sit`, `sleep`, `play`, `happy`, `tilt`, `spin`, `stretch`, `dig`, `sniff`, `shake`, `wave`, `roll`) plus switchable 3D voxel puppy (`2d_husky` / `3d_puppy`).
- **Transparent Click-Through Overlay**: Always-on-top `winit` overlay with Win32 `SetWindowRgn` clipping and per-monitor DPI scaling.
- **Multi-Monitor Window Hopping**: Detects visible, non-maximized windows across displays so the Husky jumps between windows and stays along the bottom edge when all apps are maximized.
- **Desktop Commands & Tool Calling (`qwen2.5:7b`)**:
  - Open apps (`open_app` — Brave, Chrome, Edge, Firefox, Discord, Spotify, VS Code, Terminal, Settings, Task Manager, Steam, Start Menu shortcuts, etc.)
  - Open URLs & searches in a chosen browser (`open_url` with `brave`, `chrome`, `edge`, `firefox`, or default)
  - Open folders (`open_folder`), create folders (`create_folder`), read/copy clipboard (`clipboard_read` / `clipboard_copy`), control media/volume (`media_control`), and search extension stores (`open_extension_store`)
- **MCP Support (`src/mcp.rs`)**: Connects concurrently over stdio to configured servers in [`mcp-servers.json`](mcp-servers.json) with schema compaction, null-argument cleanup, and auto-reconnect.

## Controls

- **Left-click**: Open / close chat prompt (`Enter` to send, `Esc` to close).
- **Left-click + drag**: Move the Husky onto either display.
- **Hover**: Pet reaction (wakes from sleep).
- **Right-click**: Toggle Sit / Stand (also wakes from sleep).
- **Middle-click**: Play with ball/bone or leap forward.
- **`Space` / `Left` / `Right` / `F`**: Leap forward, walk left/right, or toggle cursor follow.

## Build from Source

Requires Rust + Visual Studio Build Tools (`x64`) on Windows:

```powershell
# Run the pet directly
cargo run --release

# Or rebuild both the app and dist\HuskyDesktopPet-Setup.exe
powershell -ExecutionPolicy Bypass -File ".\installer\build-installer.ps1"
```

### Environment Variables

```powershell
$env:OLLAMA_HOST = "http://localhost:11434"
$env:OLLAMA_MODEL = "qwen2.5:7b"
$env:OLLAMA_AUTO_MODEL = "husky-brain"
$env:MCP_CONFIG_FILE = "mcp-servers.json"
```
