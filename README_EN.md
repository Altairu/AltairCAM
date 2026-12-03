# AltairCAM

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

## Usage

[Machining a Circuit Designed in KiCad with CNC - G-code Generation (Japanese)](https://qiita.com/_Altair_/items/89e248083b810d89da5b)


* Export the bottom copper, board outline, and drill files from KiCad.
* Select each file from the tabs in the left panel and click "Load All".
* Configure origin alignment, tool diameter, and cutting depth as needed.
* Verify the toolpaths using the 2D preview and simulation.
* Save the NC file from G-code export.

## Release Process

Pushing a version tag starting with `v` triggers GitHub Actions to build the Windows executable and automatically publish it to Releases.

```bash
git tag v2.0.1
git push origin v2.0.1
```

## License

Released under the [MIT License](LICENSE). See [ATTRIBUTION.md](ATTRIBUTION.md) for algorithm references.

## Contributing

For bug reports, feature requests, and pull requests, please see [CONTRIBUTING.md](CONTRIBUTING.md).
