<p align="center">
  <img src=".github/assets/logo.jpg" alt="StarfallEx MCP Server" width="160" />
</p>

<h1 align="center">StarfallEx-MCP-Server</h1>

<p align="center">
  <a href="https://glama.ai/mcp/servers/awsifying/StarfallEx-MCP-Server">
    <img src="https://glama.ai/mcp/servers/awsifying/StarfallEx-MCP-Server/badges/score.svg" alt="StarfallEx-MCP-Server MCP server" />
  </a>
  &nbsp;
  <a href="https://www.rust-lang.org">
    <img src="https://img.shields.io/badge/built%20with-Rust-1b2326?style=flat&labelColor=0e1618&logo=rust&logoColor=white" alt="Built with Rust" />
  </a>
  &nbsp;
  <img src="https://img.shields.io/badge/platform-linux%20%7C%20macos%20%7C%20windows%2010%2F11-1b2326?style=flat&labelColor=0e1618" alt="Platform: Linux | macOS | Windows 10/11" />
  &nbsp;
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/license-MIT-1b2326?style=flat&labelColor=0e1618" alt="License: MIT" />
  </a>
</p>

<p align="center">
  A Rust-based <a href="https://modelcontextprotocol.io">Model Context Protocol</a> server for <a href="https://github.com/thegrb93/StarfallEx"><strong>StarfallEx</strong></a> (Garry's Mod). Gives AI agents instant offline access to the official API documentation and <a href="https://github.com/lunarmodules/luacheck">luacheck</a> validation — preventing GLua hallucinations and catching errors before you run scripts in-game.
</p>

---

## What It Does

- `search_sf_docs` — Search across libraries, types, hooks, and directives with realm filtering (`shared`, `server`, `client`).
- `get_sf_item` — Get detailed documentation for a specific item (`render.drawRect`, `Entity:localToWorld`, `PlayerEnteredVehicle`, `--@shared`, `owner`).
- `list_sf_section` — List all entries in a section (`libraries`, `types`, `hooks`, `directives`).
- `get_sf_globals` — Return the list of valid StarfallEx global identifiers for a given realm.
- `check_sf_code` — Validate `--@...` directives, StarfallEx API/method/hook names & realms, CPU-quota and `net` anti-patterns, plus Lua syntax and globals via `luacheck`.

---

## Token Usage Benchmark

All byte sizes below were measured directly from the compiled `starfallex-mcp-server` binary over `stdio` JSON-RPC and live StarfallEx files (`~4 chars ≈ 1 token` estimate):

### 1. Exact Measured Payloads

| Source / MCP Call | Measured Size | Est. Tokens |
| :--- | ---: | ---: |
| **MCP `tools/list`** (one-time schema overhead) | `2,222 B` | `~556 tok` |
| **MCP `get_sf_item("render.drawRect")`** | `443 B` | `~111 tok` |
| **MCP `get_sf_item("Entity:localToWorld")`** | `406 B` | `~102 tok` |
| **MCP `search_sf_docs("hologram", limit=10)`** | `2,040 B` | `~510 tok` |
| **MCP `list_sf_section("directives")`** | `2,357 B` | `~590 tok` |
| **MCP `check_sf_code(...)`** (4-line script) | `682 B` | `~171 tok` |
| **GitHub `libs_sh/entities.lua`** (raw source) | `85,592 B` | `~21,398 tok` |
| **GitHub `libs_cl/render.lua`** (raw source) | `113,957 B` | `~28,490 tok` |
| **Docs SPA `index.html`** (HTML/JS shell, no docs) | `353,681 B` | `~88,421 tok` |
| **Docs data `sf_doc.json`** (full StarfallEx API) | `1,126,818 B` | `~281,705 tok` |

### 2. Real-World Session Comparison

For a typical 4-step StarfallEx task (**1 search + 2 API lookups + 1 lint check**, including the `tools/list` schema overhead = **`~1,450 tok` total**):

| Baseline Approach | Est. Tokens | MCP Savings | Notes |
| :--- | ---: | ---: | :--- |
| **Summarized Web Search** (3–4 queries, ~600–1,000 tok/result) | `~2,500 – 4,000 tok` | **~42% – 64%** | Snippets often mix GLua & outdated forum posts; slow (`5–15s`) |
| **Reading GitHub Source Files** (`render.lua` + `entities.lua`) | `~49,888 tok` | **~97.1%** | Accurate, but dumps entire library files into context |
| **Fetching `sf_doc.json`** (full docs dataset) | `~281,705 tok` | **~99.5%** | Exceeds most context budgets; unusable directly |

```text
Typical 4-step session (~tokens):
sf_doc.json (full docs)      ████████████████████████████████████████  ~281,705 tok
2 GitHub Lua source files    ███████                                    ~49,888 tok
Summarized Web Search (3-4x) ▌                                       ~2,500–4,000 tok
StarfallEx MCP (incl schema) ▏                                           ~1,450 tok
```

### 3. Methodology & Honest Caveats

- **Tokenizer variance:** The `~4 chars = 1 token` heuristic is a standard approximation; real BPE tokenizers (Claude, GPT, Gemini) vary by roughly `±15%` in absolute counts (JSON/Lua can be closer to `3.3–3.8 chars/token`), though relative `%` savings remain nearly identical.
- **Persistent schema cost:** While the MCP server is enabled, `tools/list` (`~556 tok`) is included in your agent's system prompt on every turn (usually cheap via prompt caching, but worth disabling when you are not working on StarfallEx).
- **Web search range:** Summarized web search sizes are shown as a range because different search providers/agents return different snippet lengths; all byte counts in Section 1 are directly measured.

---

## Quick Install (Prebuilt Binary — No Rust Required)

Downloads the prebuilt executable from GitHub Releases and automatically installs `luacheck` if missing (via `luarocks`/`scoop`/`choco` on Windows, or `brew`/`luarocks`/`apt`/`pacman`/`dnf`/`apk` on Linux/macOS).

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/awsifying/StarfallEx-MCP-Server/main/install.ps1 | iex
```

### Linux / macOS (bash)

```bash
curl -fsSL https://raw.githubusercontent.com/awsifying/StarfallEx-MCP-Server/main/install.sh | bash
```

---

## Build From Source (Requires Rust)

If you prefer to build it yourself (requires [Rust (`cargo`)](https://rustup.rs)):

```bash
cargo install --git https://github.com/awsifying/StarfallEx-MCP-Server.git
```

Or from a local clone:

```bash
git clone https://github.com/awsifying/StarfallEx-MCP-Server.git
cd StarfallEx-MCP-Server
cargo build --release
```

*(You can also pass `-FromSource` to `install.ps1` or `--from-source` to `install.sh`.)*

---

## MCP Client Configuration

### Universal Configuration (Most MCP Clients)

Works in **Antigravity**, **Cursor**, **Claude Desktop**, **Windsurf**, **Cline**, and any client using the standard `mcpServers` JSON format:

```json
{
  "mcpServers": {
    "starfallex": {
      "command": "starfallex-mcp-server"
    }
  }
}
```

### Antigravity

Open **MCP Servers** settings (or edit `~/.gemini/antigravity/mcp_config.json`) and add the universal `mcpServers` block above.

### Claude Code

Run in your terminal:

```bash
claude mcp add starfallex -- starfallex-mcp-server
```

Or add the universal `mcpServers` block to `.mcp.json` in your project root.

### Claude Desktop

Add the universal `mcpServers` block to `claude_desktop_config.json`:
- **Windows:** `%APPDATA%\Claude\claude_desktop_config.json`
- **macOS:** `~/Library/Application Support/Claude/claude_desktop_config.json`

### Cursor

Add the universal `mcpServers` block to `~/.cursor/mcp.json` (global) or `.cursor/mcp.json` (project).

### VS Code (GitHub Copilot)

Add to `.vscode/mcp.json`:

```json
{
  "servers": {
    "starfallex": {
      "type": "stdio",
      "command": "starfallex-mcp-server"
    }
  }
}
```

### Codex CLI & ChatGPT

- **Codex CLI** (`~/.codex/config.toml`):
  ```toml
  [mcp_servers.starfallex]
  command = "starfallex-mcp-server"
  ```
- **ChatGPT (Web / Desktop):** ChatGPT connects only to remote HTTP/SSE MCP servers (not local `stdio` binaries directly). To use it with ChatGPT, wrap `starfallex-mcp-server` with a stdio-to-HTTP bridge such as `mcp-proxy` or `supergateway` and add the exposed URL in **Settings -> Connectors / Developer Mode**.

---

## Options

- `--docs <path>` or `STARFALL_DOC_PATH` — Load a custom `sf_doc.json` instead of the embedded copy.
- `STARFALL_LUACHECK_BIN` — Override the `luacheck` executable path.
