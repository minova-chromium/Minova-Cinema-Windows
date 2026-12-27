# Minova Cinema for Windows 2.0.1

**[Download the Windows x64 installer](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.1/Minova-Cinema-Desktop-2.0.1-Setup.exe)**

Setup now waits if another Minova update is running. This fixes a case where one window showed **installer code 2** while another copy finished the update. Setup checks the installed version, location and application files before reporting success.

If you saw code 2, let setup finish and reopen Minova. If your expected version is already installed and working, you can skip reinstalling.

### Updating from Electron

- Older Electron clients receive the [corrected Electron 1.1.6 installer](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.1/Minova-Cinema-Electron-1.1.6-Setup.exe). The app inside is unchanged. Choose **Stay on Electron**, **Not now** or **Switch to Rust**. Electron 1.1.6 is the final Electron version and receives no further security fixes.
- If you already have Electron 1.1.6, its built-in switch still downloads Rust 2.0.0. Use the Windows x64 link above to go directly to 2.0.1. Setup asks before replacing Electron. Sign in to the same Plex account and server to see your watch history.

Both installers are unsigned. Windows may show an unknown publisher warning. [Checksums](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.1/SHA256SUMS.txt) · [Application source](https://github.com/minova-chromium/Minova-Cinema-Windows/tree/v2.0.1) · [Playback sources](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.1/Minova-Playback-Sources.zip)

# Minova Cinema for Windows 2.0.0

**[Download the Windows x64 installer](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.0/Minova-Cinema-Desktop-2.0.0-Setup.exe)**

Minova Cinema now runs as a native Rust app. Browse personalized rows, choose a version of a title, open chapters and episodes without leaving the player, and tune audio and subtitles for your setup. The player supports Direct Play, advanced upscaling on eligible GPUs, a pinned pop-out, and automatic A/V resync. HDR sources currently use SDR output.

### If you already use Electron

Accept the **1.1.6** update in the old app. It installs the final Electron version and asks whether you want to switch.

- **Switch to Rust** downloads and verifies the 2.0.0 installer. Setup asks for confirmation before replacing the old app.
- **Not now** postpones the decision until a later launch.
- **Stay on Electron** keeps 1.1.6 and stops reminders. You can change your mind under **Settings → Review upgrade**. Electron support ends with 1.1.6, including security fixes.

Sign in with the same Plex account and select the same server to recover your watch history and Continue Watching. Electron settings remain on disk. Rust uses a separate profile. You may need to sign in again and set playback preferences.

### Downloads and source

- [Rust 2.0.0 for Windows x64](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.0/Minova-Cinema-Desktop-2.0.0-Setup.exe)
- [Final Electron 1.1.6 with the optional switch](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.0/Minova-Cinema-Electron-1.1.6-Setup.exe)
- [Application source and build instructions](https://github.com/minova-chromium/Minova-Cinema-Windows/tree/v2.0.0/rust) · [Final Electron source](https://github.com/minova-chromium/Minova-Cinema-Windows/tree/v1.1.6) · [Playback sources, patches, recipes and dependency index](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.0/Minova-Playback-Sources.zip)

Both installers are unsigned. Windows may show an unknown publisher warning. See SHA256SUMS.txt for hashes. The playback source archive documents the available upstream revisions, including dependencies for which the historical build used moving branches. The legacy update feed intentionally stays on Electron 1.1.6.

# Minova Cinema Desktop 1.1.6

Final Electron release. Both layouts offer the option to switch to Minova Cinema 2.0.0 for Windows. Choose **Stay on Electron** to permanently disable reminders, **Not now** to decide on a later launch or **Switch to Rust** to verify and open the installer. To reconsider, open **Settings → Review upgrade**. No further updates or security fixes are planned for Electron.

The Rust installer replaces the application after confirmation and preserves the Electron profile on disk. Reconnect to the same Plex server and account for your watch history. Local preferences remain separate.

# Minova Cinema Desktop 1.1.5

## What's new

- **Smoother episode transitions.** Minova prepares Next Up during playback and saves watch progress in the background. If Plex is slow, you can see that Minova is looking for the next episode and go back at any time. The countdown keeps your selected button in focus.
- **Choose your audio output.** Open **Audio** during playback to switch between speakers, headphones, and other Windows outputs. Minova remembers your choice, falls back to the Windows default if the device disconnects, and leaves your system default unchanged.
- **Close Minova during playback.** The X stays visible in windowed playback and the pop-out player. In fullscreen, move the pointer to reveal it with the other controls. Use the back arrow to leave playback without closing the app.

These changes apply to both the Classic and Experimental desktop interfaces.

## Installation

Use the in-app updater or download `Minova-Cinema-Desktop-1.1.5-Setup.exe`. The installer is unsigned, so Windows may display an unknown publisher warning.

## Installer verification

SHA-256 `EEF4B76397A3F161F4F5CAB2E68F4C4DC557E7561A145FBF5FB662599F9ED7D9`
