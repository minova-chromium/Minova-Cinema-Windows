# Minova Cinema 2.0.0 for Windows

A native Windows x64 Plex client built with Rust, egui and libmpv. [Download the Windows installer](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/latest). Setup uses the same Windows application ID and replaces Electron only after confirmation. The Rust edition has its own settings. Sign in with the same Plex account for server history and Continue Watching. Earlier Rust preview profiles are supported.

## Run

Open **Minova Cinema** from Start. For a local build, open **out/Minova Cinema.exe**. Keep **libmpv-2.dll** and the **shaders** folder next to it.

Select **Sign in with Plex** to open the approval page in your browser with the code filled in. You can also enter the short code at [plex.tv/link](https://plex.tv/link/) on your phone. The app connects automatically if there is only one server. Otherwise, choose an owned or shared server. Manual entry can reuse the saved token if the server address still matches. Changing the protocol, host or port requires a token. You can also drop a local video into the window or use **Open file**.

## Browse your library

Home, Movies and Series each have a featured carousel, a Continue Watching row for the relevant titles, recommendations and ranked picks. Scroll vertically with the mouse wheel and use the row chevrons or directional keys to move through a row. The three-dot menu on a Continue Watching card lets you restart, open the series where applicable, or hide the title locally. Restore hidden titles under Settings → Home & library.

Choose **View all movies** or **View all series** to enter a full grid. Filter by any listed genre or sort by release date. When sorting by title, use the A–Z strip or type a letter. The index disregards leading English articles. Home and End go to the ends of the grid. Enable **Group grid by letter** for section headings. **Browse** takes you back to the corresponding feed. When you visit Search or Settings, use **Back** to return to the same poster, letter, filters and scroll position. This also works inside collections.

**Top Picks for You** has its own row directly below Continue Watching. Recommendations rotate daily. **Surprise me** opens a suggestion and **Not interested** hides a recommendation locally. In **Settings → Home & library**, adjust the remaining Home rows and spoiler protection. Grid filters include year, progress, rating, runtime and resolution. Search matches titles, genres, plot summaries and available cast names. After two characters the app also asks Plex for up to 32 episode matches. Episodes have their own results section with stills from the server.

In **Saved**, create personal collections and playlists on this PC. These lists reference titles on the selected Plex server. A playlist plays one episode for each series entry before moving on.

**Saved** contains Plex Watchlist matches in your library and your server’s Collections. Filter Watchlist by Movies or Series. Collection cards show the library and available title count. A filled bookmark means saved, a check means watched. Watchlist changes require a linked Plex account and connectivity to Plex Discover. A title’s detail view includes watched status, cast, related titles and trailers when available. Choose a person to see local filmography matches. Opening a profile requests a biography from English Wikipedia and looks up the person’s public Wikidata record for an IMDb link. Those requests use a separate client without Plex credentials. A missing biography or external ID still allows library browsing.

Media artwork and taglines come from the chosen Plex server. Continue Watching distinguishes unfinished episodes from the next episode. The series page shows the exact episode on the Play or Resume button. Choose **Seasons** to open a season poster, see episode progress or mark a season watched or unwatched. Episode controls remain accessible while scrolling. Marking an entire series watched or unwatched requires confirmation. You can also filter Saved titles by genre.

## Controls

| Shortcut | Action |
| --- | --- |
| / or Ctrl+K or Ctrl+F | Search titles, genres, plots and episodes |
| Home / End | Jump to the first or last item in the grid. Home also returns a feed to the top. |
| Backspace or mouse Back | Return to the previous view outside text fields |
| Ctrl+O | Open a local file |
| Space or Enter | Play or pause when no control has focus |
| Left / Right | Seek 10 seconds |
| Up / Down | Adjust volume |
| M | Toggle mute |
| F11 | Toggle fullscreen in the library or player |
| F | Toggle fullscreen during playback |
| A or T | Choose audio or subtitles |
| E | Browse episodes and seasons during playback |
| K | Browse chapters and available preview images |
| H | Continue elsewhere |
| Tab or Shift+Tab | Cycle through player controls |
| Arrow keys and Enter | Navigate and choose a menu item |
| I | Show playback information and delivery method |
| V | Open the Picture menu |
| S | Adjust Shadow detail for this movie or series |
| R | Resynchronize audio and video |
| Hold C | Compare the current picture with Original |
| P | Enter or leave the pop-out player |
| Esc | Return from pop-out, close a menu, leave fullscreen or go back |

Drag the pop-out by the video or header. Resize it using the edges or corners. It starts pinned above other windows. Use the pin to switch this off. Back returns to the library. The cross closes the app.

Open the headphones menu and choose **Language & tracks** or **Output device**. Use **CC** for subtitle tracks. The volume scale marks 100% and the boost range up to 250%. Click the percentage to reset to 100%. The app remembers the output device and restores matching tracks, subtitle choices and shadow detail for recent movies and series. If the device is unavailable the player uses the system default.

Hover over the timeline to see a timestamp and a preview image where Plex has generated a video preview index. Select the playback badge to check the file’s preview index, original resolution and current playback resolution. Skip Intro and Skip Credits appear when the server supplies matching markers. **Continue elsewhere** pauses the video and saves your position to Plex before leaving the player. Open Continue Watching on your other device to resume.

Use the player's **More** menu to set a sleep timer, including stopping at the end of the current video. Automatic intro and credit skipping are optional and require server markers. Adjust caption appearance and timing, or save volume and audio delay per output device. Playback monitors sustained A/V drift and can increase buffering after stalls. Press **R** to resync manually.

**Settings → Desktop** includes Windows media controls, taskbar buttons, window position and minimize to tray. Discord presence is off by default and requires a Discord application ID. Sharing titles has its own switch. **Shortcuts** lets you remap playback keys. **Activity** shows local viewing totals and player failure reports.

## Playback source

**Settings → Playback → Prefer Direct Play** is on by default and applies to the next title you start. With it enabled the player requests the original Plex media part. If opening or playing the original fails, the app can retry through a Plex-managed HLS stream at the last known position. Minova requests a Plex playback decision for the same session and stream limit before opening its playlist. If the playlist fails, it retries once with a fresh session. Trailers also get one automatic retry. On failure, select **Retry** to try again or **Go back** to leave the player. Turn off Prefer Direct Play to request the stream immediately. Plex may remux or transcode and offer fewer tracks or subtitles. **Plex stream limit** defaults to **No limit**. Optional resolution and bitrate limits apply only to the managed stream.

The badge identifies Direct Play, Direct Stream, Transcode or a local file. If Plex does not identify a managed stream's delivery method, the badge says Plex stream. Click the badge or press **I** to see why a route was chosen, whether Plex converted the video or audio, the source signal and available monitor information. The app renders SDR and requests BT.2390 tone mapping for HDR video. A Dolby Vision or HDR source label describes the file. Native HDR output is unavailable.

The library launches a separate playback process and passes session details through inherited pipes. If the player crashes, the library offers **Retry** at the last reported position with Balanced picture settings or **Go back**. The library treats an interrupted player as a stop, never as a completed episode.

## Scope and storage

For titles with multiple versions, Minova can select the best available version or remember your choice. The app uses Plex resume points, reports playback and pause changes, sends a final position when you stop or close the app, and checks watched status on completion. Continue Watching refreshes after playback, when the app regains focus and every 30 seconds while browsing. Pending final playback updates are protected on this PC and checked against server progress before retrying. Local videos keep separate resume points. Automated QA disables watch history writes and preference changes. Testing a managed stream starts a temporary Plex streaming session.

**Settings → Plex & profiles** manages saved Plex connections protected by Windows. **Storage & sync** lets you disable the encrypted catalog snapshot used for faster startup, prepare recent artwork in the background and check pending playback updates. The app still needs a reachable server to play Plex media.

The Up Next screen offers **Play now** and **Cancel this time**. With autoplay on, the next episode starts after ten seconds. With autoplay off, the offer stays open until you decide. Change autoplay here or in Playback settings. The app does not join multipart files.

**Save artwork locally** is off by default. When enabled it caches artwork as you browse, up to 512 MiB per library account. Use **Clear cache** to remove cached images. It stores images only. The optional encrypted catalog is managed separately. During an internet outage the Plex server must still be running and reachable on the same local network. After a successful connection the app remembers the server identity and alternate addresses. It checks the identity before sending credentials to an alternate address. This includes local HTTP fallback on a trusted network. The server card shows the connection route and last successful sync. **Sync now** retries your saved address and keeps Settings open. Online services including biographies, some trailers and Watchlist can be unavailable during an outage.

## Video enhancement

Balanced is the default and uses Lanczos scaling and debanding. Original uses standard bilinear scaling. Sources above 1080p or at least 3840 pixels wide use Original automatically.

High and Ultra run ArtCNN on compatible YUV sources when the picture is enlarged by more than 1.3 times along each axis. They require a dedicated GPU identified as the active OpenGL adapter, with at least 2 GiB and 6 GiB of VRAM respectively. Auto starts at the highest supported level for SD and can promote HD playback from High to Ultra after sustained headroom. The top-right picture control displays the active mode and source height.

Each neural mode is tested in a separate process using a generated clip before first use. Unavailable shaders, sustained dropped frames or slow GPU rendering cause a fallback to Balanced. A marker in the app profile selects Balanced on the next launch if enhanced playback ended abnormally.

The ArtCNN shaders include their MIT license and use FP32 calculations with single-channel luma output. The vendored eframe 0.31.1 (see vendor/eframe/LICENSE-MIT) requests a modern OpenGL context first for shader compatibility.

The app profile is in `%LOCALAPPDATA%\MinovaCinemaRustPreview`. Windows DPAPI protects the saved server connection for the current Windows user. Disconnect removes that connection. The client ID and settings, including local paths and resume positions, remain on the PC. Electron preferences stay separate.

## Updates

Under **Settings → Desktop**, enable automatic GitHub checks or check manually. A new release offers **Download update** or **Not now**. The download opens in your browser and installation requires your confirmation.

## Build locally

Use stable Rust for x86_64-pc-windows-msvc with the Visual Studio C++ build tools and Windows SDK. The build script recognizes a project-local Rust toolchain in .toolchain or uses cargo on PATH.

Copy libmpv-2.dll from a verified Minova Cinema 2.0.0 installation into runtime/. The original upstream build has rotated out of the download list. Build.ps1 verifies the DLL against the pinned SHA-256 in THIRD-PARTY-NOTICES.md. See the [supplementary playback sources](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.0/Minova-Playback-Sources.zip) for the available component sources, build recipes and dependency index.

Run `.\Build.ps1`, then `cargo test --release --locked` and `cargo clippy --release --locked -- -D warnings`. Only the optional qa feature enables self-capture checks for development. Keep screenshots, test output and all personal data out of source control.
