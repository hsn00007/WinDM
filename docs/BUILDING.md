# Building WinDM from source

WinDM builds on Windows 10 / 11 (x64).

## What you need

- [Rust](https://www.rust-lang.org/tools/install) (stable, MSVC toolchain)
- [Node.js](https://nodejs.org) 20 or newer
- [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) and WebView2 (already on
  Windows 11) — see [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/)

## First: the browser helper

The app bundles the small browser helper (`windm-nmhost.exe`) and expects it in
`target\x86_64-pc-windows-gnu\release\`. Build it once (and again when `windm-nmhost/` changes), from the repository
root in PowerShell:

```powershell
cargo build --release -p windm-nmhost; New-Item -ItemType Directory -Force target\x86_64-pc-windows-gnu\release | Out-Null; Copy-Item target\release\windm-nmhost.exe target\x86_64-pc-windows-gnu\release\
```

## Run it while developing

```powershell
cd windm
npm install
npx tauri dev
```

## Run the tests

```powershell
cargo test -p windm-core
cargo test -p windm --bin windm
```

## Build the installer

After the browser helper (above), from the repository root, in PowerShell:

```powershell
cd windm; npm install; npm run build; npx tauri build; cd ..
```

That makes the plain installer `target\release\bundle\nsis\WinDM_<version>_x64-setup.exe`. To wrap it in the small
setup window (`WinDM-Setup.exe`):

```powershell
$env:WINDM_INSTALLER = "$PWD\target\release\bundle\nsis\WinDM_<version>_x64-setup.exe"; cargo build --release -p windm-setup
```

The result is `target\release\WinDM-Setup.exe`.

## The browser add-on

`extension-chrome/` is the add-on as it ships; the installer copies it next to WinDM. To try changes, load the folder
with **Load unpacked** in `edge://extensions` or `chrome://extensions` (Developer mode on).

## Linux (AppImage)

Tested on Ubuntu 24.04. Install the libraries Tauri needs, then build the helper and the AppImage:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev patchelf
cargo build --release -p windm-nmhost
cd windm && npm ci && npx tauri build
```

The AppImage is in `target/release/bundle/appimage/`. At its first start WinDM adds itself to the app menu, registers
the browser helper for Chrome, Chromium, Edge, Brave and Firefox, and copies the browser add-on to
`~/.local/share/WinDM/browser-extension` (load it unpacked from there).
