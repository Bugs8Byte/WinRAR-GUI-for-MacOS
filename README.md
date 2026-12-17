# winrar-rs

WinRAR-style GUI for macOS in Rust (egui/eframe + native macOS menu bar via `muda`).
All archive work is done by the official RARLAB `rar` / `unrar` binaries.

## Build
1. Install Rust (rustup).
2. Download "RAR for macOS" from https://www.rarlab.com/download.htm and put `rar` and `unrar`
   in /usr/local/bin, /opt/homebrew/bin, ~/rar, or bundle them next to the app.
3. `cargo run --release`
4. For a real .app (correct menu-bar app name, Dock icon): `cargo install cargo-bundle && cargo bundle --release`

## Implemented
- Native macOS menu bar: WinRAR / File / Edit / View / Commands / Tools / Favorites / Options / Window / Help
- Automatic dark mode (follows system; override in Settings)
- File-browser mode and archive mode (RAR/ZIP/7z/... as supported by your `rar`/`unrar`), folder navigation, sortable columns, multi-select
- Add (RAR5/RAR4/ZIP, method, dictionary, volumes, update modes, password, header encryption, recovery record, lock, SFX, test, delete-after, comment)
- Extract to / Extract here (update + overwrite modes, full paths, keep broken), Test, View, Delete, Rename, Info, Comment, Protect, Lock, Repair, Convert to SFX
- Wizard, Find (filter), Favorites, drag-and-drop, Benchmark

## Not implemented yet
Archive-in-archive, Convert archive formats, Files/Backup/Time tabs of the Add dialog, progress percentages
(commands run to completion), cancel, drag-out of files, context menus, original WinRAR icon artwork.


## v0.2
- Real progress window (percent, current file, elapsed time, Background / Pause / Cancel); background jobs show in the status bar.
- Two looks, switchable under View > Style: **Classic** (Windows WinRAR look) and **macOS**. The choice is remembered.
- Wizard rebuilt after the Windows one (3 steps: Unpack / Create / Add to existing archive).
- Finder right-click Quick Actions (installed by `./bundle.sh install`, or `./bundle.sh quickactions` on its own):
  Add to archive..., Add to archive.rar, Extract files..., Extract Here, Extract to folder.
  They call the app with `--add`, `--add-named`, `--extract`, `--extract-here`, `--extract-to <paths>`.

## v0.3
- Items from different folders never overwrite each other: clashing names are stored in a subfolder named after their source folder (`-ap`).
- Wizard keyboard accelerators on every page (hold Alt/Option to see the underlines).

## v0.4
- Labels (file and folder names) are no longer selectable and no longer show a text cursor.
- macOS style restyled after MacPacker (rounded card list, soft grey buttons, blue accent, system font). Classic untouched.

## v0.5
- Arabic file names: joined letters + right-to-left order (src/rtl.rs) and a system font fallback with Arabic glyphs.
- File list no longer striped; folder type column says "Folder"; toolbar separator between Info and Repair.

## v0.6
- Right-click menu on files and folders (Open, Add to archive, Add to "Name.rar", Extract here / to "Name/", Rename, Move to Trash, Reveal in Finder, Copy path).
- Drag files out of the list to Finder, the Trash or other apps (items inside archives are extracted to a temp folder first).

## v0.7
- Right-click menus copied from the original WinRAR (archive file / other file / folder / items inside an archive): Show archive contents, internal viewer (Ctrl+Q, text + hex), Select all, Copy files / full names to clipboard, Add, Extract (specified folder / without confirmation), Delete, View file, Create a new folder, Rename, View as, Sort by. Ctrl/Alt shortcuts shown in the menu work in the file list.

## v0.8
- ZIP / 7z / tar / gz / bz2 / xz / iso / cab now open and extract through macOS built-in bsdtar (no extra install). RAR still uses rar/unrar.
- View file: text files open in the internal viewer (text view first); binary files (PDF, images ...) open in their default app. Ctrl+Q always uses the internal viewer.

## v0.9
- Settings window (Options > Settings, Cmd+,): Interface, System, Compression, Paths, File list, Viewer, Security, Integration. Saved in ~/Library/Application Support/winrar-rs/settings.txt.
- Theme engine (Options > Themes): add a .theme.rar / .zip / folder; replaces toolbar, About, Wizard and file/RAR icons.
- Archive comment panel (Settings > Interface: show / word wrap).
- Dragging out now moves by default (Option = copy).

## v0.10
- Settings and Organize themes open as their own native windows (movable anywhere, even outside the main window).
- Dragging a file onto the Trash now removes the original once the Trash has its copy (the first drag asks for permission to control Finder).

## v0.11
- Wizard, Add, Extract, progress, viewer and all small dialogs are their own native windows too. Settings footer (OK / Cancel / Help) is always visible.
