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
| [Animate UI](https://github.com/imskyleen/animate-ui) | Switches, menus, dialogs, pop-ups, toasts, animated icons | MIT + Commons Clause (see below) |
| [Base UI](https://github.com/mui/base-ui) | Building blocks under Animate UI | MIT |
| [Motion](https://github.com/motiondivision/motion) | Animations | MIT |
| [Hugeicons (free)](https://github.com/hugeicons/hugeicons-react) | Small icons | MIT |
| [librqbit](https://github.com/ikatson/rqbit) | Torrents | Apache-2.0 |
| [reqwest](https://github.com/seanmonstar/reqwest), [tokio](https://github.com/tokio-rs/tokio) | Networking | MIT (reqwest: MIT or Apache-2.0) |
| [suppaftp](https://github.com/veeso/suppaftp), [russh](https://github.com/Eugeny/russh) | FTP / FTPS / SFTP | MIT / Apache-2.0 |
| [quick-xml](https://github.com/tafia/quick-xml), [aes / cbc (RustCrypto)](https://github.com/RustCrypto/block-ciphers) | Video streams (DASH playlists, encrypted HLS pieces) | MIT / MIT or Apache-2.0 |

**Animate UI** is "MIT + Commons Clause": it may be used, including commercially, as part of an application, but its
components may not be sold or redistributed on their own. WinDM includes them only as part of the app. If you reuse
WinDM's code, the files under `windm/src/components/animate-ui/` and `windm/src/animate-ui/` stay under Animate UI's
terms, not WinDM's MIT licence.

## Downloaded by WinDM when first needed (not bundled)

| Project | Used for | Licence |
|---|---|---|
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | Video and music sites | Unlicense |
| [FFmpeg](https://ffmpeg.org) ([yt-dlp's builds](https://github.com/yt-dlp/FFmpeg-Builds)) | Joining and converting video / audio | GPL / LGPL (per build) |
| [Deno](https://github.com/denoland/deno) | JavaScript runtime yt-dlp needs for YouTube | MIT |

These run as separate programs and keep their own licences.
