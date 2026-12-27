# Minecraft Wolf Desktop Pet (Rust + Ollama)

A lightweight, local-first Minecraft-style wolf desktop pet written in Rust (`winit` + `softbuffer`) powered by a local or LAN Ollama 7B–8B LLM (`qwen2.5:7b` by default) with native tool-calling.

## Features

- **Transparent Click-Through Overlay**: Borderless, always-on-top `winit` window with Win32 `SetWindowRgn` clipping and DPI-aware layout so transparent areas pass clicks through natively at any display scale.
- **Real-Time 3D Voxel Puppy**: Software-rendered 3D voxel model (`src/dog.rs`) with orthographic projection, directional + ambient lighting, procedural pixel fur textures, soft ground shadow, and smooth pose blending (`Idle`, `Walking`, `Sitting`, `Sleeping`, `Thinking`, `Listening`, `Barking`, `HeadTilt`/`Confused`, and `Happy` petting with 3D hearts/props).
- **Ollama Tool-Calling Loop**: Supports app launching, clipboard read/copy and summaries, folder creation at a user-specified location, official Chrome/Edge extension-store searches, collar changes, and pose changes. It also discovers and calls tools from configured MCP servers over stdio.
- **Procedural Bark Audio**: Synthesizes a retro wolf bark via `rodio` without requiring external audio files.

## Controls

- **Left-click puppy**: Toggle the floating chat prompt (`Enter` to send, `Esc` to close).
- **Left-click + drag puppy**: Reposition the overlay anywhere on your desktop.
- **Hover over puppy**: Pet it—shows happy eyes, faster tail wag, and floating 3D hearts (wakes it if sleeping).
- **Right-click puppy**: Toggle Sit / Stand. Sitting keeps it in place; after ~30 seconds it curls up to sleep. Right-click or hover to wake it.
- **Cursor follow**: When standing, the puppy follows your cursor across monitors and stops nearby without blocking what you're clicking.

## Configurationdfdsf iuh iduf
oisj odif sodin oisdffsdfsdf
uh uieh esdunfk jn kjndjn idfn 
Set optional environment variables before running:

```powershell
$env:OLLAMA_HOST = "http://localhost:11434"   # Or a LAN machine, e.g. http://192.168.1.50:11434
$env:OLLAMA_MODEL = "qwen2.5:7b"             # Any Ollama model with tool-calling support
cargo run --release
```

### MCP servers

Doggo reads `mcp-servers.json` from its working directory, or the file named by `MCP_CONFIG_FILE`. It starts configured MCP servers when you first chat, discovers their tools, and makes them available to Ollama. The app currently supports local stdio servers. Restart Doggo after editing the config.

The included configuration connects the official filesystem server to `C:\Users\0xwrdo\Documents` and the Microsoft Playwright MCP server to a visible, persistent Edge profile. Node.js and npm are required. The first chat may be slower while `npx` prepares these server packages. The Playwright profile is separate from your normal Edge profile, and extension installs still need you to review and approve the browser prompt.

Example configuration:

```json
{
  "mcpServers": {
    "example": {
      "command": "node",
      "args": ["C:/path/to/your/mcp-server.js"],
      "env": {}
    }
  }
}
```

MCP servers run as your Windows user and can act only within the capabilities they expose. Configure servers you trust and limit their access in the server configuration.
