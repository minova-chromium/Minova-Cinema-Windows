# Minova Cinema for Windows

[**Download Minova Cinema 2.0.1 for Windows x64**](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.1/Minova-Cinema-Desktop-2.0.1-Setup.exe) · [Rust user guide](rust/README.md) · [Release notes](RELEASE_NOTES.md)

The native Rust edition is the active Windows app. It uses Plex for library artwork, playback progress, Continue Watching and watch history. HDR files currently play through SDR tone mapping.

### Build the Windows app

Follow the [native build instructions](rust/README.md#build-locally). Run `pnpm install --frozen-lockfile` in the repository root for the NSIS packaging tools, then run `scripts\Build-RustInstaller.ps1`. The output is under `dist\native-2.0.1`.

### Maintaining the migration path

Carry forward the corrected 1.1.6 Electron installer and matching `latest.yml` from **v2.0.1** on subsequent Windows releases. The legacy feed points only to `Minova-Cinema-Electron-1.1.6-Setup.exe`. The Rust app checks the newest stable release for the version-matched `Minova-Cinema-Desktop-X.Y.Z-Setup.exe` asset. Never replace the v2.0.0 desktop asset because the final Electron release pins its SHA-256. Use a new version for subsequent releases.

To test overlapping Electron updates, run `scripts\Test-InstallerOverlap.ps1 -OldInstaller <1.1.5-setup-path> -NewInstaller <1.1.6-setup-path>` on a PC with Windows Sandbox. This starts both update attempts inside a disposable VM and checks that one installation completes and damaged files fail verification.

## Final Electron release 1.1.6

Start Minova Cinema to choose **Switch to Rust**, **Not now** or **Stay on Electron**. Staying disables reminders. Use **Settings → Review upgrade** to switch later. This is the last Electron release and will receive no further updates or security fixes.

Rust replaces the Windows application after a separate confirmation. Plex keeps server-side progress. Local settings stay separate and you may need to sign in again.

## Electron features

- Secure Plex browser sign-in with automatic owned/shared server discovery and local-first connection selection.
- Automatic direct-LAN fallback for browsing and playback during internet outages when the Windows PC and Plex server remain on the same router.
- Optional private offline artwork storage for posters, backdrops, and cast photos viewed in the app, bounded to 512 MB and manageable from Settings.
- Advanced manual connection for reverse proxies, Tailscale, and custom Plex server addresses.
- Windows-encrypted Plex token; the renderer never receives the token.
- Continue Watching, discovery shelves, Movies, Series, Collections, Watchlist, and search.
- Personalized Home discovery, complete genre shelves and filtering, clean edge-arrow shelf controls, and an alphabetical grid with A–Z keyboard jumping.
- Movie, series, season, and episode details.
- Cast-member profiles with biography information, an IMDb link, and every matching title in the connected Plex libraries.
- Series Play/Resume automatically selects an in-progress episode, the next unwatched episode, or episode one for a fresh series.
- Embedded libmpv Direct Play with automatic Plex HLS conversion fallback.
- Optional next-episode autoplay with a Next Up countdown and background Plex progress updates.
- Choose an audio output during playback. Minova remembers the device and falls back to the Windows default if it disconnects.
- D3D11 hardware decoding, native audio/subtitle track discovery, precise seeking, and fullscreen playback.
- A movable, resizable playback window with minimize, maximize, and close controls. The close button stays visible in windowed and pop-out playback.
- GPU scaling plus optional ArtCNN High and Ultra shader modes for 1080p-and-lower video.
- Plex timeline progress plus watched and Watchlist updates.
- Continue elsewhere handoff with confirmed Plex progress saving and foreground Continue Watching refresh.
- Optional switch to Rust with installer verification.
- Continuous or separated A–Z grid organization, Arrow-key navigation, Enter, Escape/Backspace, Ctrl+F search, and fullscreen controls.
- Diverse recommendation shelves that favor recent viewing and distinctive genres without repeating the same leading titles.

## Development

```powershell
pnpm install --frozen-lockfile
pnpm test
pnpm start
```

`pnpm demo` opens a credential-free visual demo. Demo playback is deliberately disabled.

## Packaging

Minova Cinema Desktop supports 64-bit Windows 10 and Windows 11. Build the installer from this repository with:

```powershell
pnpm install --frozen-lockfile
pnpm run dist
```

The installer is written to `dist`. Copy the pinned libmpv-2.dll from an existing 1.1.5 or 1.1.6 installation into vendor/native-host before building. The build scripts verify its hash and compile the native Windows host.

The browsing interface is rendered by Electron, but video is not played through Chromium. A pinned `libmpv-2.dll` is loaded by Minova's native Windows media host and renders into a child HWND inside the main Electron window. The child surface has no separate top-level window, taskbar entry, focus target, or independent close button. Electron supplies the cinema-styled playback controls above that embedded surface.

libmpv is controlled over a private local IPC pipe. The Plex token remains in the main process and is never exposed to the renderer or placed on a process command line. `scripts\Get-LibMpv.ps1` verifies the pinned runtime checksum, and `scripts\Build-LibMpvHost.ps1` compiles the small Win32 child-window host automatically before packaging.

The desktop application uses the separate application ID `com.minova.cinema.desktop`; it does not change the Android application ID, APK signing key, or Android release pipeline.

Older releases use latest.yml to find 1.1.6. This last Electron build never polls for updates. On request it downloads the pinned Windows 2.0.0 setup, checks the SHA-256 in src/rust-release.json and opens the interactive installer. Do not replace the published Rust installer with a different build.

## License

Minova Cinema Desktop is licensed under the GNU General Public License v3.0. See [LICENSE](LICENSE). Third-party component notices are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
