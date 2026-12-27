# Minova Cinema for Windows

The Minova Cinema Rust application is licensed under the [GNU General Public License, version 3 only](LICENSE). Third-party code, fonts, and other materials retain their own licenses. The accompanying [licenses](licenses/) directory contains the notices and license texts described below.

## Playback runtime

Minova loads the Windows x64 `libmpv-2.dll` dynamically. The runtime identifies itself as mpv v0.41.0-1050-ge76a35ec9 with FFmpeg N-126711-gbf56c9459. Copyright © 2000–2026 mpv, MPlayer and mplayer2 contributors.

| Component | Source and license information |
| --- | --- |
| mpv | [Source at e76a35ec95](https://github.com/mpv-player/mpv/tree/e76a35ec95b27f5cf2d27b043b5e2e0d90e468ae) and [copyright notice](licenses/mpv-Copyright.txt). The default build uses GPL version 2 or later. |
| FFmpeg | [Source at bf56c9459](https://github.com/FFmpeg/FFmpeg/tree/bf56c9459d32f4c38ec3e4242cd4ec62fe037e6c) and [license details](licenses/FFmpeg-LICENSE.md). The applicable terms depend on the enabled components. |
| Windows build | [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild) with [release record 2026-09-20-e76a35ec95](https://github.com/zhongfly/mpv-winbuild/tree/1a921d0276202078acf3418f2ca74378ce7d70fd). The archive was `mpv-dev-x86_64-20260920-git-e76a35ec95.7z`, the standard build. |

The SHA-256 digest of the extracted DLL is `B9BE86FE134546D5897D83AC21ABDD12FF38F7C373D517CB24A769FB5415839D`.

The license texts include [GPL 2](licenses/mpv-LICENSE.GPL), [GPL 3](LICENSE), [LGPL 2.1](licenses/mpv-LICENSE.LGPL), and [LGPL 3](licenses/FFmpeg-COPYING.LGPLv3). [Additional runtime notices](licenses/Runtime-Components.txt) cover libass, SDL, Opus, libplacebo, AOMedia, libvpx, SVT-AV1 and libjpeg-turbo. This software is based in part on the work of the Independent JPEG Group.

### Source distribution

The [Windows release](https://github.com/minova-chromium/Minova-Cinema-Windows/releases/tag/v2.0.0) includes the Minova source and supplementary Minova-Playback-Sources.zip. Its manifest, recipes and build scripts identify dependency sources. The original build used moving branches for some dependencies. The archive documents remaining uncertainties. See [Windows build scripts](https://github.com/zhongfly/mpv-winbuild/tree/6b69eeea6585e8f68e62c7d220668a228e777f05) and [CMake recipes](https://github.com/shinchiro/mpv-winbuild-cmake/tree/05a60b3cfd04e3e3b89918f4a27f3dde2935dff2).

## Rendering and interface

- [ArtCNN](https://github.com/Artoriuz/ArtCNN) by Joao Chrisostomo and Kacper Michajłow, copyright © 2024. The C4F16 and C4F32 shaders use Minova adaptations for FP32 arithmetic and a single-channel luma output. Each shader preserves its [MIT license](licenses/ArtCNN-MIT.txt).
- [eframe 0.31.1](https://github.com/emilk/egui/tree/0.31.1/crates/eframe) and the egui family are used under the [MIT license](licenses/eframe-MIT.txt). The vendored eframe requests a modern OpenGL context first and retains the upstream fallbacks.
- Minova provides the branding, application icon and Shadow Detail shaders. Library images and media are supplied by the user's server.

## Fonts

The application uses Segoe UI and Windows icon fonts installed with Windows. The installer does not include copies of those system font files. See [Microsoft's font guidance](https://learn.microsoft.com/en-us/typography/fonts/font-faq).

The [epaint_default_fonts 0.31.1](https://crates.io/crates/epaint_default_fonts/0.31.1) crate embeds the following fallback fonts.

| Font | Attribution and license |
| --- | --- |
| Hack Regular | Copyright © 2018 Source Foundry Authors and © 2003 Bitstream, Inc. [MIT and Bitstream Vera notices](licenses/Hack-Regular.txt) |
| Noto Emoji | Copyright 2013 Google Inc. All Rights Reserved. [SIL Open Font License 1.1](licenses/Noto-Emoji-OFL.txt) |
| Ubuntu Light | Copyright 2011 Canonical Ltd. [Ubuntu Font Licence 1.0](licenses/Ubuntu-Light-UFL.txt) |
| Emoji Icon Font | Copyright © 2014 John Slegers. [MIT license](licenses/Emoji-Icon-Font-MIT.txt) |

## Rust dependencies

The [Rust crate notices](licenses/Rust-Crates.txt) list the normal and build dependencies for the locked Windows x64 configuration. The file groups identical license texts and includes additional notices from individual packages. The list includes build tools for attribution even when they are absent from the installed application.

The [Rust standard library notices](licenses/Rust-Standard-Library.html) accompany the [MIT](licenses/Rust-MIT.txt) and [Apache 2.0](licenses/Rust-Apache-2.0.txt) licenses. These notices come from the Rust 1.101.0 Windows MSVC toolchain.
