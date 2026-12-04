# Third-party notices

WinDM is MIT-licensed. It includes or uses the open-source work below; each keeps its own licence. The full list of
Rust crates is in `Cargo.lock` and of JavaScript packages in `windm/package-lock.json` — every one of them is under a
permissive licence (MIT, Apache-2.0, BSD, ISC, Zlib, MPL-2.0, Unicode, CC0, 0BSD, BlueOak or CDLA-Permissive-2.0).

## Built into WinDM

| Project | Used for | Licence |
|---|---|---|
| [Tauri](https://github.com/tauri-apps/tauri) | App shell, windows, installer | MIT or Apache-2.0 |
| [React](https://github.com/facebook/react) | User interface | MIT |
| [Fluent UI React v9](https://github.com/microsoft/fluentui) | Windows 11 controls and icons | MIT |
| [Animate UI](https://github.com/imskyleen/animate-ui) | Switches, menus, dialogs, pop-ups, toasts, animated icons | MIT (for WinDM, by the author's permission; see below) |
| [Base UI](https://github.com/mui/base-ui) | Building blocks under Animate UI | MIT |
| [Motion](https://github.com/motiondivision/motion) | Animations | MIT |
| [Hugeicons (free)](https://github.com/hugeicons/hugeicons-react) | Small icons | MIT |
| [librqbit](https://github.com/ikatson/rqbit) | Torrents | Apache-2.0 |
| [reqwest](https://github.com/seanmonstar/reqwest), [tokio](https://github.com/tokio-rs/tokio) | Networking | MIT (reqwest: MIT or Apache-2.0) |
| [suppaftp](https://github.com/veeso/suppaftp), [russh](https://github.com/Eugeny/russh) | FTP / FTPS / SFTP | MIT / Apache-2.0 |
| [quick-xml](https://github.com/tafia/quick-xml), [aes / cbc (RustCrypto)](https://github.com/RustCrypto/block-ciphers) | Video streams (DASH playlists, encrypted HLS pieces) | MIT / MIT or Apache-2.0 |

**Animate UI** is published under "MIT + Commons Clause". Its author gave WinDM written permission (December 2026)
to distribute the Animate UI files included in WinDM under the standard MIT licence, without the Commons Clause:
"You have my permission to distribute the Animate UI files included in WinDM (github.com/hsn00007/WinDM) under the
standard MIT license without the Commons Clause." So those files (under `windm/src/components/animate-ui/`,
`windm/src/animate-ui/` and the `@animate-ui` package) are MIT as part of WinDM. Animate UI itself, taken from its own
site, keeps its own licence. Thank you to [Animate UI](https://animate-ui.com) for the components.

## Downloaded by WinDM when first needed (not bundled)

| Project | Used for | Licence |
|---|---|---|
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | Video and music sites | Unlicense |
| [FFmpeg](https://ffmpeg.org) ([yt-dlp's builds](https://github.com/yt-dlp/FFmpeg-Builds)) | Joining and converting video / audio | GPL / LGPL (per build) |
| [Deno](https://github.com/denoland/deno) | JavaScript runtime yt-dlp needs for YouTube | MIT |

These run as separate programs and keep their own licences.
