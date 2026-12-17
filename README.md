# WinRAR GUI for macOS (`winrar-rs`)

A WinRAR GUI for macOS written in Rust (`egui`/`eframe` + native macOS menu bar via `muda`), designed to recreate the Windows WinRAR program, interface, and workflow on Mac rather than act as a standalone archive manager.

Archive operations are powered by RARLAB's official `rar` and `unrar` CLI binaries, alongside macOS's built-in `bsdtar` for reading and extracting formats such as ZIP, 7z, TAR, GZ, BZ2, XZ, and ISO.

> **Disclaimer:** This is an independent project and is **not** affiliated with, endorsed by, or associated with `win.rar GmbH`. "WinRAR" is a trademark of `win.rar GmbH`.

---

## Features

- **Native macOS Integration:** Full top menu bar (`WinRAR`, `File`, `Edit`, `View`, `Commands`, `Tools`, `Favorites`, `Options`, `Window`, `Help`), Finder double-click / **Open With** file associations, optional Finder Quick Actions, clipboard and drag-out workflows, and Dock progress badge.
- **Classic & macOS Visual Styles:** Switch between **Classic** (Windows WinRAR look) and **macOS** style under **View ▸ Style**, with automatic system appearance support as well as light/dark overrides.
- **File & Archive Browsing:** Navigate local folders and inside archives with sortable multi-select columns, non-selectable file labels, Arabic/RTL text shaping (`src/rtl.rs`) with fallback font support, archive comment panel, Find, Favorites, and Benchmark.
- **Archive Operations & Progress:** Create, extract, test, view (internal text/hex viewer or external app), rename, delete, repair, lock, add comments, and create SFX archives (with `default.sfx`). Includes a streaming progress window with percentage, current file, elapsed time, Background / Pause / Cancel controls, and job queueing.
- **3-Step Wizard & Context Menus:** Windows-style 3-step Wizard with keyboard accelerators (`Alt`/`Option`) and multi-folder `-ap` collision handling, plus Windows-style right-click menus for archives, files, folders, and archive contents.
- **Settings & Theme Engine:** Independent native windows for **Settings** (`Options ▸ Settings…`, `Cmd+,`) and **Organize Themes** (`Options ▸ Themes…`) supporting `.theme.rar`, `.zip`, and theme folders (with `.ico`-to-PNG conversion).

---

## Prerequisites

1. **Rust Toolchain:** Install `rustc` and `cargo` via [rustup.rs](https://rustup.rs/).
2. **RAR for macOS:** Download the official package from [rarlab.com](https://www.rarlab.com/download.htm) or [win-rar.com](https://www.win-rar.com/download.html) matching your Mac's architecture (ARM64/Apple Silicon or x64/Intel).

---

## Build & Install on macOS

1. **Place RARLAB binaries in `bin/`:** folder in the project root and copy `rar` and `unrar` into it (plus `default.sfx` if you want self-extracting archive creation):

   ```bash
   mkdir -p bin
   cp /path/to/rar /path/to/unrar bin/
   # Optional for SFX creation:
   # cp /path/to/default.sfx bin/
   chmod +x bin/rar bin/unrar
   ```

   `./bundle.sh` verifies that `rar` and `unrar` are present in `bin/` before starting `cargo build`.

2. **Bundle and install `WinRAR.app`:**

   ```bash
   chmod +x bundle.sh
   ./bundle.sh install
   ```

   If `codesign` reports macOS metadata or resource forks inside the bundle, clear extended attributes and re-sign:

   ```bash
   xattr -cr target/WinRAR.app
   codesign --force --deep -s - target/WinRAR.app
   ```

---

## Changelog

- **Initial Release:** Native macOS menu bar, system/light/dark appearance support, file-browser and archive-browsing modes, sortable multi-select columns, Add/Extract/Test/View/Delete/Rename/Info/Comment/Protect/Lock/Repair/SFX actions, Wizard, Find, Favorites, drag-and-drop, and Benchmark.
- **v0.2:** Streaming progress window (percent, current file, elapsed time, Background / Pause / Cancel, status bar indicator, job queue); `View ▸ Style` switcher between **Classic** and **macOS**; 3-step Wizard; Finder Quick Actions (`--add`, `--add-named`, `--extract`, `--extract-here`, `--extract-to`).
- **v0.3:** Multi-folder add with `-ap` subfolder collision avoidance for same-named items from different folders, plus Wizard keyboard accelerators (`Alt`/`Option`).
- **v0.4:** Non-selectable file/folder labels without text-selection cursor; **macOS** visual style restyled while keeping **Classic** intact.
- **v0.5:** Arabic/RTL text shaping and ordering (`src/rtl.rs`) with Arabic fallback font support; removed alternating row striping; `"Folder"` label in Type column; toolbar separator between Info and Repair.
- **v0.6:** Right-click context menu on files and folders and drag-out support to Finder, Trash, or other apps (extracting archive items to a temp folder first).
- **v0.7:** Windows-style right-click menus for archives, files, folders, and archive contents (internal text/hex viewer with `Ctrl+Q`, copy files/full names to clipboard, create folder, View as, Sort by, and keyboard shortcuts).
- **v0.8:** `bsdtar` backend for opening/extracting ZIP, 7z, TAR, GZ, BZ2, XZ, ISO, and CAB; text-first internal viewer for text files while opening binary files in their default app via "View file".
- **v0.9:** 8-page Settings window (`Options ▸ Settings…`, `Cmd+,`), Theme engine (`Options ▸ Themes…`), archive comment panel, and move-by-default drag-out (`Option` to copy).
- **v0.10:** Settings and Organize Themes converted to independent native windows; post-drop Trash verification to remove moved originals.
- **v0.11+ & Build/Installer Updates:** Wizard, Add, Extract, progress, viewer, and small dialogs converted to native windows with pinned Settings footer buttons; `default.sfx` lookup/bundling (`bin/default.sfx`); pre-build `bin/rar` & `bin/unrar` check in `./bundle.sh`; and interactive installer/uninstaller scripts (`Install WinRAR.command` / `Uninstall WinRAR.command`) that fetch RARLAB packages and themes directly.

---

## Licensing & Legal Notes

- **Do not redistribute `rar` or `default.sfx`:** RARLAB's `rar` and `default.sfx` are shareware; keep local copies on your machine rather than committing them to a public repository.
- **Artwork & Trademarks:** Ensure any third-party icon themes or visual assets used locally follow their respective authors' terms, and keep the trademark disclaimer in mind if sharing or publishing this project.
