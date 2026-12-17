#!/bin/bash
# Builds target/WinRAR.app (no cargo-bundle needed) and registers its file associations.
set -e
cd "$(dirname "$0")"

# ---------------------------------------------------------------------------
# Finder right-click actions (Quick Actions). They appear in Finder's context menu
# under "Quick Actions" (or "Services") and call the app with command-line flags.
# ---------------------------------------------------------------------------
make_quick_action() {   # $1 = menu title, $2 = app flag, $3 = "archives" | "any"
  local TITLE="$1" FLAG="$2" KIND="$3"
  local DIR="$HOME/Library/Services/$TITLE.workflow/Contents"
  mkdir -p "$DIR"
  local TYPES
  if [ "$KIND" = "archives" ]; then
    TYPES="<string>com.rarlab.rar-archive</string><string>public.zip-archive</string><string>org.7-zip.7-zip-archive</string><string>public.tar-archive</string><string>org.gnu.gnu-zip-archive</string><string>org.gnu.gnu-zip-tar-archive</string><string>public.bzip2-archive</string><string>org.tukaani.xz-archive</string>"
  else
    TYPES="<string>public.item</string>"
  fi
  cat > "$DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>NSServices</key>
  <array>
    <dict>
      <key>NSMenuItem</key><dict><key>default</key><string>$TITLE</string></dict>
      <key>NSMessage</key><string>runWorkflowAsService</string>
      <key>NSRequiredContext</key><dict><key>NSApplicationIdentifier</key><string>com.apple.finder</string></dict>
      <key>NSSendFileTypes</key><array>$TYPES</array>
    </dict>
  </array>
</dict>
</plist>
EOF
  local CMD="/Applications/WinRAR.app/Contents/MacOS/WinRAR $FLAG \"\$@\" &gt;/dev/null 2&gt;&amp;1 &amp;"
  cat > "$DIR/document.wflow" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>AMApplicationBuild</key><string>523</string>
  <key>AMApplicationVersion</key><string>2.10</string>
  <key>AMDocumentVersion</key><string>2</string>
  <key>actions</key>
  <array>
    <dict>
      <key>action</key>
      <dict>
        <key>AMAccepts</key>
        <dict>
          <key>Container</key><string>List</string>
          <key>Optional</key><true/>
          <key>Types</key><array><string>com.apple.cocoa.string</string></array>
        </dict>
        <key>AMActionVersion</key><string>2.0.3</string>
        <key>AMApplication</key><array><string>Automator</string></array>
        <key>AMParameterProperties</key>
        <dict>
          <key>COMMAND_STRING</key><dict/>
          <key>CheckedForUserDefaultShell</key><dict/>
          <key>inputMethod</key><dict/>
          <key>shell</key><dict/>
          <key>source</key><dict/>
        </dict>
        <key>AMProvides</key>
        <dict>
          <key>Container</key><string>List</string>
          <key>Types</key><array><string>com.apple.cocoa.string</string></array>
        </dict>
        <key>ActionBundlePath</key><string>/System/Library/Automator/Run Shell Script.action</string>
        <key>ActionName</key><string>Run Shell Script</string>
        <key>ActionParameters</key>
        <dict>
          <key>COMMAND_STRING</key><string>$CMD</string>
          <key>CheckedForUserDefaultShell</key><true/>
          <key>inputMethod</key><integer>1</integer>
          <key>shell</key><string>/bin/zsh</string>
          <key>source</key><string></string>
        </dict>
        <key>BundleIdentifier</key><string>com.apple.RunShellScript</string>
        <key>CFBundleVersion</key><string>2.0.3</string>
        <key>CanShowSelectedItemsWhenRun</key><false/>
        <key>CanShowWhenRun</key><true/>
        <key>Category</key><array><string>AMCategoryUtilities</string></array>
        <key>Class Name</key><string>RunShellScriptAction</string>
        <key>InputUUID</key><string>$(uuidgen)</string>
        <key>OutputUUID</key><string>$(uuidgen)</string>
        <key>UUID</key><string>$(uuidgen)</string>
        <key>UnlocalizedApplications</key><array><string>Automator</string></array>
        <key>arguments</key><dict/>
        <key>isViewVisible</key><integer>1</integer>
        <key>location</key><string>309.000000:305.000000</string>
        <key>nibPath</key><string>/System/Library/Automator/Run Shell Script.action/Contents/Resources/Base.lproj/main.nib</string>
      </dict>
      <key>isViewVisible</key><integer>1</integer>
    </dict>
  </array>
  <key>connectors</key><dict/>
  <key>workflowMetaData</key>
  <dict>
    <key>applicationBundleIDsByPath</key><dict/>
    <key>applicationPaths</key><array/>
    <key>inputTypeIdentifier</key><string>com.apple.Automator.fileSystemObject</string>
    <key>outputTypeIdentifier</key><string>com.apple.Automator.nothing</string>
    <key>presentationMode</key><integer>15</integer>
    <key>processesInput</key><integer>0</integer>
    <key>serviceApplicationBundleID</key><string>com.apple.finder</string>
    <key>serviceInputTypeIdentifier</key><string>com.apple.Automator.fileSystemObject</string>
    <key>serviceOutputTypeIdentifier</key><string>com.apple.Automator.nothing</string>
    <key>serviceProcessesInput</key><integer>0</integer>
    <key>systemImageName</key><string>NSActionTemplate</string>
    <key>useAutomaticInputType</key><integer>0</integer>
    <key>workflowTypeIdentifier</key><string>com.apple.Automator.servicesMenu</string>
  </dict>
</dict>
</plist>
EOF
}

install_quick_actions() {
  make_quick_action "WinRAR - Add to archive..."       "--add"          any
  make_quick_action "WinRAR - Add to archive.rar"      "--add-named"    any
  make_quick_action "WinRAR - Extract files..."        "--extract"      archives
  make_quick_action "WinRAR - Extract Here"            "--extract-here" archives
  make_quick_action "WinRAR - Extract to folder"       "--extract-to"   archives
  /System/Library/CoreServices/pbs -flush 2>/dev/null || true
  echo "Installed Finder Quick Actions (right-click > Quick Actions)."
}

if [ "$1" = "quickactions" ]; then install_quick_actions; exit 0; fi

# ---------------------------------------------------------------------------
# The RAR command-line tools are RARLAB's and are not shipped with this project.
# Do not build until `rar` and `unrar` have been placed in ./bin by the user.
# ---------------------------------------------------------------------------
check_rar_tools() {
  local missing=()
  for tool in rar unrar; do
    [ -f "bin/$tool" ] || missing+=("$tool")
  done

  if [ ${#missing[@]} -gt 0 ]; then
    echo
    echo "ERROR: missing in $(pwd)/bin : ${missing[*]}"
    echo
    echo "The build was NOT started. WinRAR needs the official RAR command-line tools from RARLAB:"
    echo
    echo "  1. Download the latest \"RAR for macOS\" package from the WinRAR website:"
    echo "       https://www.rarlab.com/download.htm      (or https://www.win-rar.com/download.html)"
    echo "     Pick the one that matches your Mac: ARM = Apple Silicon (M1/M2/M3/M4...), x64 = Intel."
    echo "  2. Unpack the .tar.gz you downloaded (double-click it, or: tar -xzf rarmacos-*.tar.gz)."
    echo "  3. Copy 'rar' and 'unrar' from the unpacked 'rar' folder into:"
    echo "       $(pwd)/bin/"
    echo "     (also copy 'default.sfx' if you want to create self-extracting archives)"
    echo "  4. Run ./bundle.sh again."
    echo
    mkdir -p bin
    exit 1
  fi

  # make sure they can be executed and match this Mac's processor
  chmod +x bin/rar bin/unrar 2>/dev/null || true
  xattr -dr com.apple.quarantine bin 2>/dev/null || true
  for tool in rar unrar; do
    if [ ! -x "bin/$tool" ]; then
      echo "ERROR: bin/$tool is not executable. Run: chmod +x bin/$tool"
      exit 1
    fi
    if "bin/$tool" 2>&1 | head -3 | grep -qiE "bad cpu|cannot execute|not supported|exec format"; then
      echo
      echo "ERROR: bin/$tool does not run on this Mac (wrong processor type)."
      echo "Download the matching package (ARM for Apple Silicon, x64 for Intel) from the WinRAR website"
      echo "and replace the files in $(pwd)/bin/ . The build was NOT started."
      exit 1
    fi
  done
  [ -f bin/default.sfx ] || echo "Note: bin/default.sfx is missing - creating self-extracting (SFX) archives will not work."
  echo "RAR tools found in bin/: rar, unrar - OK"
}
check_rar_tools

cargo build --release

APP="target/WinRAR.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/winrar-rs "$APP/Contents/MacOS/WinRAR"
[ -f assets/icon.icns ] && cp assets/icon.icns "$APP/Contents/Resources/icon.icns"
[ -f bin/rar ]   && cp bin/rar   "$APP/Contents/Resources/"
[ -f bin/unrar ] && cp bin/unrar "$APP/Contents/Resources/"
[ -f bin/default.sfx ] && cp bin/default.sfx "$APP/Contents/Resources/"

cat > "$APP/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>WinRAR</string>
  <key>CFBundleDisplayName</key><string>WinRAR</string>
  <key>CFBundleIdentifier</key><string>com.example.winrar-rs</string>
  <key>CFBundleExecutable</key><string>WinRAR</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.3.7</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>

  <key>UTExportedTypeDeclarations</key>
  <array>
    <dict>
      <key>UTTypeIdentifier</key><string>com.rarlab.rar-archive</string>
      <key>UTTypeDescription</key><string>RAR Archive</string>
      <key>UTTypeConformsTo</key><array><string>public.data</string><string>public.archive</string></array>
      <key>UTTypeTagSpecification</key>
      <dict>
        <key>public.filename-extension</key><array><string>rar</string><string>rev</string></array>
        <key>public.mime-type</key><array><string>application/vnd.rar</string><string>application/x-rar-compressed</string></array>
      </dict>
    </dict>
  </array>

  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>RAR Archive</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Default</string>
      <key>LSItemContentTypes</key><array><string>com.rarlab.rar-archive</string></array>
      <key>CFBundleTypeExtensions</key><array><string>rar</string><string>rev</string><string>r00</string><string>r01</string></array>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>Archive</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.zip-archive</string>
        <string>org.7-zip.7-zip-archive</string>
        <string>public.tar-archive</string>
        <string>org.gnu.gnu-zip-archive</string>
        <string>org.gnu.gnu-zip-tar-archive</string>
        <string>public.bzip2-archive</string>
        <string>org.tukaani.xz-archive</string>
        <string>public.iso-image</string>
      </array>
      <key>CFBundleTypeExtensions</key>
      <array><string>zip</string><string>7z</string><string>tar</string><string>gz</string><string>tgz</string><string>bz2</string><string>xz</string><string>iso</string></array>
    </dict>
  </array>
</dict>
</plist>
EOF

xattr -cr "$APP"
codesign --force --deep -s - "$APP"
echo "Built $APP"

if [ "$1" = "install" ]; then
  osascript -e 'tell application "WinRAR" to quit' 2>/dev/null || true
  rm -rf /Applications/WinRAR.app
  cp -R "$APP" /Applications/WinRAR.app
  LSREG=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
  "$LSREG" -f -R -trusted /Applications/WinRAR.app
  killall Finder 2>/dev/null || true
  echo "Installed to /Applications and registered with Launch Services."
  install_quick_actions
fi