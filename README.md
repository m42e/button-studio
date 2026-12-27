# Button Designer

A native, cross-platform button designer built in Rust with `eframe` / `egui`.
It keeps the direct canvas workflow of the referenced web editor while using a
quieter desktop layout and a print-oriented export path.

![Button Designer with the “MAKE IT YOURS” text layer selected on a green sunburst button, alongside the text controls, layers, and finished button preview](docs/button-designer.png)

## Features

- Round button sizes from 25 mm to 75 mm
- Zoomable canvas (25% to 1600%) with panning, millimeter rulers, and zoom to selection
- Menu bar, tool rail, arrange bar, and an inspector that shows the selected object's properties
- Drag-to-position text, shape, and image layers; drop image files straight onto the canvas
- Shift-click or drag a marquee to select several objects; move, scale, rotate,
  duplicate, align, distribute, and group compositions together
- Numeric position and size in millimeters, proportional sizing, centering, and flips
- Snap to artwork, trim, safe-area, and object edges and centers with temporary guides
- Align layers to the artwork page or relative to another layer
- Resize from corner and edge handles with the opposite side fixed, and rotate with a handle
- Editable text, color, opacity, size, and visibility
- Named and locked layers, plus an internal clipboard that carries embedded artwork
- Text alignment and spacing, shape/text outlines, rounded rectangles, and image crop controls
- Persistent, searchable Font Browser for installed faces and styles on each text layer
- Star, heart, circle, diamond, and bolt shapes
- Solid, sunburst, confetti, grid, and cover-cropped photo backgrounds
- Layer ordering, duplication, deletion, and visibility controls
- Bounded undo and redo history
- Trim-accurate product preview in the corner of the canvas
- Trim, bleed, and safe-area guides; export review with resolution checks and an A4 placement preview
- PNG, JPEG, and WebP image import
- SVG and PDF artwork import as a single vector layer, and SVG export with fidelity warnings
- Self-contained, human-readable `.buttonstudio` project save/load
- A warning before unsaved changes are lost, and automatic backups to restore
- Embedded project artwork previews for macOS Finder and Quick Look
- Transparent PNG export sized at 300 DPI
- CSV series printing with personalized text and QR variables
- Series entry ranges, copies, personalized preview, and explicit invalid-row reporting
- Built-in layouts and reusable custom templates, palettes, and object styles
- MCP server for programmatic design editing, export, and visual snapshots

## MCP server

The main `button-studio` executable exposes the designer over the Model Context
Protocol using stdio. A normal launch starts the GUI and MCP together; MCP edits
are synchronized to the visible canvas, and GUI edits are available to MCP
tools. Run MCP without a window with:

```sh
cargo run -- --headless
```

The included [`.vscode/mcp.json`](.vscode/mcp.json) registers this headless mode
as `button-studio` in VS Code. Start or debug it from VS Code's MCP server
controls. A headless session starts with a blank 59 mm button. The server
provides tools to:

- create, open, inspect, and save designs
- add text, shape, QR code, and embedded image objects
- use an imported image as a cover-cropped background
- update object position, rotation, color, opacity, visibility, content, and size
- duplicate, delete, and reorder objects
- change button and background settings
- export PNG, printable PDF sheets, and `.buttonstudio` projects
- return an inline PNG snapshot for visual inspection

Paths may be absolute or relative to the MCP server process. Position values
are normalized relative to the artwork radius: `[0, 0]` is centered and each
axis ranges from `-1` to `1`. Colors use `#RRGGBB` or `#RRGGBBAA`.

## Series printing

Open the **Series** tool and import a comma-, semicolon-, or tab-separated file whose first row contains unique column names:

```csv
name;team;url
Ada;Research;https://example.com/42
Linus;Kernel;https://example.com/7
```

Each column becomes a variable such as `{{name}}` or `{{url}}`. Identical buttons,
including copies, are embedded only once to keep the PDF small. Select a text or QR layer and click a variable to append it to that layer, or type placeholders directly into its content. With series data loaded, **Export PDF** creates one button per CSV entry, keeps the standard A4 placement, and adds pages as needed. Remove the series data to return PDF export to its normal fill-the-page behavior.

## Run

Install the current stable Rust toolchain, then run:

```sh
cargo run --release
```

The same source builds on macOS, Windows, and Linux. The Linux build requires a
working desktop environment with WGPU support and an XDG desktop portal for
native file dialogs.

## Verify

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --all --check
```

To review the interface without opening a window, render its main states to PNG files:

```sh
UI_SCREENSHOT_DIR=/tmp cargo test --lib capture_ -- --ignored
```

CI runs formatting, Clippy, and the test suite on pushes to `main` and pull requests.

## Releases

Prepare a stable `MAJOR.MINOR.PATCH` release from a clean working tree:

```sh
scripts/release.py 0.1.1
git push origin main --follow-tags
```

The release script updates the crate and lockfile versions, commits the change,
and creates the matching `vMAJOR.MINOR.PATCH` tag. Pushing that commit and tag
builds macOS, Windows, and Linux release archives. On GitHub, the workflow
uploads all three archives to a GitHub Release whose title matches the tag and
generates release notes. On Gitea, it publishes them to the matching Gitea
release. The macOS app archive uses the ad-hoc signing configured by the app
bundle script. Gitea Actions must be enabled, with runners registered for the
`ubuntu-latest`, `windows-latest`, and `macos-latest` labels.

## Shortcuts

| Action | Shortcut |
| --- | --- |
| Zoom in / out | `Cmd/Ctrl++` / `Cmd/Ctrl+-` |
| Zoom at the pointer | Pinch, or `Cmd/Ctrl` + scroll |
| Show the whole button / zoom to selection | `Cmd/Ctrl+0` / `Cmd/Ctrl+2` |
| Move the view | Scroll, `Space` + drag, or middle-button drag |
| Select / pan tool | `V` / `H` |
| Text / shapes / QR code | `T` / `S` / `Q` |
| Import image / edit backdrop | `I` / `B` |
| Undo | `Cmd/Ctrl+Z` |
| Redo | `Cmd/Ctrl+Shift+Z` or `Cmd/Ctrl+Y` |
| Save / save as | `Cmd/Ctrl+S` / `Cmd/Ctrl+Shift+S` |
| Open project | `Cmd/Ctrl+O` |
| Export | `Cmd/Ctrl+E` |
| Select all / deselect | `Cmd/Ctrl+A` / `Esc` |
| Cut / copy / paste objects | `Cmd/Ctrl+X` / `Cmd/Ctrl+C` / `Cmd/Ctrl+V` |
| Paste style | `Cmd/Ctrl+Shift+V` |
| Duplicate | `Cmd/Ctrl+D` |
| Group / ungroup | `Cmd/Ctrl+G` / `Cmd/Ctrl+Shift+G` |
| Bring forward / send backward | `Cmd/Ctrl+]` / `Cmd/Ctrl+[` |
| Bring to front / send to back | Add `Shift`, or `Cmd/Ctrl+PageUp` / `Cmd/Ctrl+PageDown` |
| Nudge 0.5 mm / 2.5 mm | Arrow keys / `Shift` + arrow keys |
| Delete | `Delete` or `Backspace` |
| Shortcuts and tips | `F1` |

While dragging, `Shift` keeps a move straight, keeps a shape's proportions, or turns
in 15° steps. `Alt/Option` ignores snapping or resizes from the center.

Object shortcuts apply when a text field does not have keyboard focus. The object
clipboard works inside Button Designer; pasting text from another application adds it
as a text object. Text fields retain their normal system clipboard behavior.

Open **Templates** for built-in layouts and reusable templates, palettes, and styles.
Open **Export** to choose PNG, SVG, an A4 PDF sheet, or a personalized
series PDF. The review shows physical dimensions, print warnings, and sheet
placement. For series, choose the entry range and copies, inspect personalized
previews, and fix invalid entries or explicitly skip them with a row-number report.

## Files

Project files store design data as versioned JSON. Imported PNG, JPEG, and WebP
artwork is embedded in an asset table as base64 while preserving its original
encoded format. Image layers and photo backgrounds reference assets by the
SHA-256 digest of their bytes, so identical artwork imported repeatedly or used
in both roles is stored only once. Saving removes assets that are no longer used.
Base64 keeps projects easy to inspect but increases the encoded image payload by
roughly one third compared with the original binary data.

Each newly saved project also contains a derived 512 x 512 PNG under its
top-level `preview` key. The preview is not editable design state and is ignored
when loading, so projects remain backward compatible and other platforms can
continue treating them as JSON. Older projects gain a preview the next time they
are saved.

Version 7 and older path-based projects remain supported. Button Designer reads
each linked image when opening a legacy project, migrates it to the embedded
asset table in memory, and writes the self-contained format on the next save.
Missing legacy images are reported with their path. New-format projects never
need the original image files for previewing, reopening, or export. Selected
system fonts remain linked to their original paths; a missing font is reported
instead of silently changing the design.

Unsaved changes are backed up about ten seconds after an edit. A new version is
started every ten minutes, and the newest 30 backups of all projects are kept.
Restore one with **File > Restore a backup**; after a crash the window opens by
itself. A restored backup is a new unsaved project, so it never overwrites the
original file. Backups are ordinary project files in `Button Designer/Backups`
below `~/Library/Application Support` (macOS, inside the app's container for the
packaged app), `%APPDATA%` (Windows), or `~/.local/share` (Linux).

PNG exports include the circular artwork and wrap/bleed at 300 DPI, with transparency
outside the artwork circle. A 59 mm button has a 69.8 mm artwork diameter including
5.4 mm of wrap/bleed per side and exports at 824 × 824 pixels. The product preview
shows the finished 59 mm face. A4 sheet and series PDFs use lossless 600 DPI
for raster layers and retain supported vector artwork at its physical size.
Print at 100% to preserve that size.

Import an SVG or the first page of a PDF through **Image** or the backdrop
picker. Install Poppler so `pdftocairo` is available for PDF import
(`brew install poppler` on macOS). The project embeds the SVG artwork, including
the SVG converted from a PDF. Each import is a single layer. Some source filters
and image effects such as edge bleed require raster rendering. SVG export keeps
supported content as vectors and reports when it uses a raster fallback.
Keep the `.buttonstudio` project for fully editable design state.

Archivo Black is bundled under the SIL Open Font License; see
[`assets/fonts/OFL.txt`](assets/fonts/OFL.txt).

## macOS app bundle

Finder thumbnails and Space-bar Quick Look require the app's thumbnail and
preview extensions in addition to the embedded PNG. Build the app bundle with:

```sh
scripts/build-macos-app.sh
```

The result is `target/macos/Button Designer.app`. The script uses ad-hoc
signing by default for build verification. For an installable or distributable
build, pass one signing identity for the host and both extensions:

```sh
CODE_SIGN_IDENTITY="Developer ID Application: Example (TEAMID)" \
	scripts/build-macos-app.sh
```

Install the normally signed app in `/Applications` and open it once so Launch
Services registers the `.buttonstudio` document type and its Quick Look
providers.
