<p align="center"><img src="docs/images/logo.png" width="96" alt="WinDM logo"></p>

<h1 align="center">WinDM</h1>

<p align="center">A download manager for Windows 11 — files, videos and torrents in one queue.<br>
No accounts, no sign-ins, no ads, no tracking.</p>

<p align="center">
  <a href="../../releases/latest"><b>Download the latest release</b></a> ·
  <a href="docs/BUILDING.md">Build from source</a> ·
  <a href="LICENSE">MIT licence</a>
</p>

<p align="center"><img src="docs/images/settings.png" width="760" alt="WinDM's main window with Settings open"></p>

## What it does

- **Fast, resumable file downloads** — splits a file into up to 32 pieces, keeps every byte across a pause, a lost
  connection or a crash, and goes on with fewer connections when a site limits them.
- **Videos and music** from YouTube, X, Instagram and many other sites, through [yt-dlp](https://github.com/yt-dlp/yt-dlp)
  and [FFmpeg](https://ffmpeg.org) (WinDM fetches them the first time you need them). Play a video while it downloads.
  HLS and DASH streams download in WinDM's own engine: several pieces at once, and Pause / Resume go on where they stopped.
- **Torrents and magnet links**, built in (no extra program).
- **Site grabber** — every file, image, SVG or GIF on a page, picked from one list.
- **FTP, FTPS and SFTP**, queues, a scheduler, speed limits, and a "sign in" window for sites that ask for a password
  (kept only until WinDM closes).
- **Browser add-on** for Edge and Chrome: downloads go to WinDM, and a **Download video** button appears on videos.
- **Updates itself**: new versions download in the background and install when you restart or quit WinDM (never
  during a download). Turn it off in Settings › About to only be told.
- A native Windows 11 look (Fluent UI, Mica), dark and light themes.

| Download video button | Download window |
|---|---|
| <img src="docs/images/video-button.png" alt="The Download video button on a web page"> | <img src="docs/images/download-window.png" alt="WinDM's download window over a web page"> |

## Install

1. Download `WinDM-Setup.exe` from the [latest release](../../releases/latest) and run it.
   Windows may show "Windows protected your PC": click **More info › Run anyway**. WinDM isn't code-signed yet, so
   Windows doesn't know the publisher.
2. The setup installs WinDM, connects the browser helper and starts WinDM. Nothing else to click.
3. **Browser add-on** (until it's in the Edge store): in WinDM open **Settings › Browser › Open folder** next to
   "Browser add-on". In Edge go to `edge://extensions` (Chrome: `chrome://extensions`), turn on **Developer mode**,
   click **Load unpacked** and pick that `browser-extension` folder.

Remove it from **Windows Settings › Apps › Installed apps › WinDM**. Your downloaded files stay where they are.

## Privacy

WinDM has no accounts and sends nothing to its developers. For a download your browser hands over, the add-on gives
WinDM that site's cookies, referrer and browser name, so the file downloads the way it would in the browser; WinDM
keeps them encrypted with that download (Windows DPAPI) and deletes them when it's done.

Once a day WinDM asks this repository's latest release whether there's a new version (a plain download of
`latest.json` from GitHub; nothing about you is sent). Updates are signed, and WinDM installs only a file whose
signature matches.

## Code signing policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by
[SignPath Foundation](https://signpath.org).

- Only WinDM's own programs are signed (`WinDM-Setup.exe` and the installer it contains), built by this repository's
  [release build](.github/workflows/release.yml) on GitHub from the code you see here. Nothing built on a personal PC is
  signed, and no other project's files are signed with WinDM's certificate.
- **Committers and reviewers:** [hsn00007](https://github.com/hsn00007). A change from anyone else is reviewed by a
  committer before it is merged.
- **Approvers:** [hsn00007](https://github.com/hsn00007). Every release is approved by hand before it is signed.
- **Privacy:** this program will not transfer any information to other networked systems unless specifically requested
  by the user or the person installing or operating it (see [Privacy](#privacy) for the downloads you start and the
  daily update check).

## Project layout

| Folder | What it is |
|---|---|
| `windm/` | The app: [Tauri 2](https://v2.tauri.app) + React + TypeScript (`src/`), Rust backend (`src-tauri/`) |
| `windm-core/` | The download engine: segmented, resumable HTTP, speed limiter, local control port |
| `windm-nmhost/` | Native-messaging helper between the browser add-on and the running app |
| `windm-setup/` | The small setup window (`WinDM-Setup.exe`) that runs the installer |
| `extension-chrome/` | The browser add-on (Manifest V3, Edge and Chrome) |

## Contributing

Bug reports and ideas are welcome in [Issues](../../issues). See [CONTRIBUTING.md](CONTRIBUTING.md) and, for security
problems, [SECURITY.md](SECURITY.md).

## Licence

WinDM is released under the [MIT licence](LICENSE). It is built on open-source libraries listed with their licences
in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Thanks to [Animate UI](https://animate-ui.com) for WinDM's switches, menus, dialogs and pop-ups.
