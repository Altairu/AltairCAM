# AltairCAM

[![Release](https://img.shields.io/github/v/release/Altairu/AltairCAM)](https://github.com/Altairu/AltairCAM/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Altairu/AltairCAM/total)](https://github.com/Altairu/AltairCAM/releases)

[日本語](README.md) | English

AltairCAM is a CAM software for milling printed circuit boards designed with tools such as KiCad on a CNC milling machine. It imports Gerber files and Excellon drill files and outputs G-code for milling.

Implemented in Rust, it runs as a standalone executable with no external dependencies. It also supports automatic updates via GitHub Releases.

## Download

Download `AltairCAM-windows-x86_64.exe` from the GitHub [Releases page](https://github.com/Altairu/AltairCAM/releases). No installation is required—simply place it in any folder and run it directly.

When a new version is available, a notification appears at startup so you can update directly from within the app.

## Build

To build locally, set up a Rust environment and run the following commands:

```bash
git clone https://github.com/Altairu/AltairCAM.git
cd AltairCAM
cargo build --release
```

Once complete, `target/release/AltairCAM.exe` will be generated.

## Features

* RS-274X Gerber import with support for aperture macros and polarity switching
* Excellon drill import with support for slotted holes and end-mill hole milling (Mill Holes)
* Copper trace merging and isolation toolpath generation with configurable multiple passes
* Minimum trace width / clearance measurement and DRC checking that highlights unmachinable areas
* Board outline cutting position switching (outside / inside / on-line), margin settings, and holding tabs (Gaps)
* Multi-pass Z-axis depth cutting and spindle speed configuration
* Workpiece origin alignment and mirroring around a reference point
* 2D preview (with post-milling image display) / 3D view / G-code simulator with actual tool width rendering
* Continuous machining time estimation, tool and cutting condition presets, automatic settings persistence, and per-project export
* Built-in GUI AI chat (supports OpenAI-compatible / Ollama / Gemini, interactive automatic cutting condition configuration)
* External AI agent integration via CLI / stdio MCP server (`altaircam-cli`)

## Usage

[Machining a Circuit Designed in KiCad with CNC - G-code Generation (Japanese)](https://qiita.com/_Altair_/items/89e248083b810d89da5b)


* Export the bottom copper, board outline, and drill files from KiCad.
* Select each file from the tabs in the left panel and click "Load All".
* Configure origin alignment, tool diameter, and cutting depth as needed.
* Verify the toolpaths using the 2D preview and simulation.
* Save the NC file from G-code export.

## AI Chat / CLI & MCP Server

### Built-in GUI AI Chat

Open the panel from the "AI Chat" button in the top-right corner to configure OpenAI-compatible APIs (OpenAI / Ollama / LM Studio), Gemini API, or ACP (external CLI agents such as Gemini CLI). You can consult on cutting conditions while referencing the current board size and DRC results, and in API mode, tool calls from the AI apply setting changes and presets to the preview in real time.

### CLI / MCP Server (`altaircam-cli`)

Using `altaircam-cli` included in Releases, you can operate via the command line and integrate with external AI agents using MCP (Model Context Protocol).

```bash
# Get project status and DRC results as JSON
altaircam-cli info --b-cu board-B_Cu.gbr --edge board-Edge_Cuts.gbr --drill board.drl

# Generate and output G-code
altaircam-cli generate --layer b_cu --output b_cu.nc --b-cu board-B_Cu.gbr
```

Example configuration for registering in an MCP client (such as Claude Desktop):

```json
{
  "mcpServers": {
    "altaircam": {
      "command": "C:\\path\\to\\altaircam-cli.exe",
      "args": ["mcp"]
    }
  }
}
```

## Release Process

Pushing a version tag starting with `v` triggers GitHub Actions to build the Windows executable and automatically publish it to Releases.

```bash
git tag v2.0.1
git push origin v2.0.1
```

## License

Released under the [GNU GPL v3 (GPL-3.0-or-later)](LICENSE). See [ATTRIBUTION.md](ATTRIBUTION.md) for algorithm references.

## Contributing

For bug reports, feature requests, and pull requests, please see [CONTRIBUTING.md](CONTRIBUTING.md).
