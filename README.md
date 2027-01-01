<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Fonts: Preview, compare and temporarily load fonts"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Fonts</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Fonts/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Fonts/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Fonts/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Fonts/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#workflow">Workflow</a> &middot; <a href="#shortcuts">Shortcuts</a> &middot; <a href="#privacy">Privacy</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Fonts/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Rusty Fonts is a native Windows type library for inspecting installed fonts, proofing local files, comparing lettering and organizing faces by project. You can temporarily make a trusted local font available to other applications without permanently installing it.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Fonts/releases/latest/download/Fonts-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Fonts/releases/latest/download/Fonts-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Fonts/releases/latest/download/Fonts-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Fonts/releases/latest/download/Fonts-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Fonts** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Fonts.exe`. Keep `rusty-fonts-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Fonts.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Fonts-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Fonts/releases/latest/download/SHA256SUMS.txt) from the same release.

## Workflow

1. Let **Library** index installed faces. Choose **Add fonts**, choose **Folder** or drop local TTF, OTF, TTC or OTC files. Browsing does not activate fonts.
2. Enter a specimen, narrow the list and open a card. Adjust size, tracking, kerning, ligatures and any supported variable axes. Check **Glyphs** for the exact characters you need.
3. Use **Compare +** on up to eight faces. Compare a shared sample in rows or side by side. Favorite individual faces or save a selection to **Collections**.
4. To use a local file in another app, open **Specimen → Activate**, read the confirmation and keep Fonts running. Deactivate when finished or close Fonts to release its resources.

## Usage

Library search matches family, style, PostScript name, designer, maker, weight, outline format and path. Multiple terms narrow results. Source, style and script filters combine. Script filters check the representative characters shown on hover, not a full language. Byte-identical copies with the same face index appear once.

Use **Samples** to pick a starting text or explicitly save your own. Specimen previews use OpenType shaping and actual glyph outlines, not a system fallback. Use **Reverse** to check lettering on the opposite background and **Size waterfall** to compare scales. Variable settings change the preview, not the file or the instance other applications receive. Face details include metrics, file location, designer and available license metadata; check actual licensing terms separately.

**Glyphs** lists Unicode mappings, including many-to-one mappings. Choose a block, enter a literal character or search for a code point such as `U+00E9`. Select a cell to see its glyph ID and default advance, copy the character or code, or append it to the specimen.

Create, rename and delete collections under **Collections**. Add the selected face or the whole comparison set. **Collect** on a specimen toggles individual memberships. Collections and favorites use file fingerprints plus face index: moved files reconnect when added again; a different font revision is distinct. Choose **Reopen at launch** for a local file if you want it indexed automatically. Forget paths under Collections. Removing a local file from the library never deletes it.

**Active fonts** lists resources owned by this app. Activation uses a Windows session font resource, not a registry install. The entire file is shared, including every face in a collection. Other apps may need reopening to refresh. Close documents that depend on a font before deactivating. Fonts retains a read handle while active and attempts to release each resource on normal exit. Activation is never restored on launch.

## Shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+O / Ctrl+Shift+O | Add local files / folder |
| Ctrl+L / Ctrl+F | Library / search current library or glyph view |
| Alt+Left / Alt+Right | Previous / next filtered face |
| Ctrl+Enter / Ctrl+G | Specimen / Glyphs |
| Ctrl+D / Ctrl+E | Toggle favorite / comparison |
| Ctrl+B | Toggle sidebar |

## Privacy

No account, uploads, telemetry service or font downloads. Indexing reads Windows font directories, registered font paths and files you select or explicitly remember. Local previews do not register resources. Only confirmed activation shares a file with applications in your Windows session. No font files are copied into the organizer. `%LOCALAPPDATA%\Rusty\Fonts.WinUI` holds appearance, the session lock and `library.json` with named collections, face fingerprints, favorites, explicitly saved text and remembered paths. Clipboard actions use the Windows clipboard.

## Limitations

Windows x64 or ARM64. Local drives only; links, cloud placeholders, web fonts, legacy Type 1 files and remote paths are not supported. Some app-private or dynamically supplied fonts are not discoverable. Up to 6,000 faces, 60,000 entries per scan, 12 folder levels, 64 MiB per file, 128 faces per file and 64 simultaneous temporary files. The organizer allows 64 collections, 24 saved specimens and 4 MiB of settings.

Specimens allow 600 characters; previews can be clipped. The rasterizer renders monochrome outlines without hinting, not color layers, embedded bitmaps or SVG-only glyphs. Complex mixed-direction paragraphs can differ from an application’s layout. Glyphs checks up to six Unicode subtables and displays up to 120,000 mappings, not variation sequences or every contextual substitution. Up to 24 visible variable axes are exposed.

## Troubleshooting

Open the issue count for skipped files and save errors. Refresh after changing files. If a font is missing, check permissions, filters and whether the file is fully local. Missing outlines or a missing-glyph mark do not necessarily mean the file is damaged. If a library file cannot be read, the app protects it until you choose to archive and reset it.

If activation fails, verify the font is trusted, valid and licensed for this use. Some apps maintain their own font catalog or prefer an installed face with the same name. If deactivation fails, close the consuming applications and retry. An abnormal shutdown can leave a temporary resource in the current Windows session; signing out clears session resources.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Fonts.exe --handoff "C:\Example\Specimen.ttf"` uses the same import flow as a drop. Local font files and folders are added after initial indexing. No font is activated.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Fonts.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyFonts.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Fonts.exe` in the build output. Keep `rusty-fonts-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use stable Rust with the MSVC toolchain, Visual Studio C++ build tools and the Windows SDK. Run `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings`. Tests build synthetic font files and use a simulated font-resource backend. Run `.\release.ps1 -Architecture x64` or `.\release.ps1 -Architecture arm64` with the matching Rust target and MSVC libraries. The Rust engine uses the static CRT.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
