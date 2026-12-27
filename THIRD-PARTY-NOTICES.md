# Minova Cinema Desktop — Third-party notices

## mpv

Minova Cinema Desktop bundles `libmpv-2.dll` for native Windows video decoding and rendering inside the application window.

- Project: https://mpv.io/
- Source: https://github.com/mpv-player/mpv
- Windows build: https://github.com/zhongfly/mpv-winbuild
- Pinned build: `2026-09-20-e76a35ec95`, x86-64
- Archive SHA-256: `5B4DE3EBB3717BBA282668BBA5A00E2435B42EB7E51381045A61665B308EE90A`
- Bundled DLL SHA-256: `B9BE86FE134546D5897D83AC21ABDD12FF38F7C373D517CB24A769FB5415839D`
- [Runtime notices and source links](https://github.com/minova-chromium/Minova-Cinema-Windows/blob/v2.0.0/rust/THIRD-PARTY-NOTICES.md)

The bundled build and Minova Cinema Desktop are distributed under GPL-compatible terms. Source and build instructions are available at the links above.

## ArtCNN

High and Ultra picture modes include ArtCNN GLSL shaders executed by mpv's native GPU renderer.

- Project: https://github.com/Artoriuz/ArtCNN
- Bundled release: `v1.6.2`
- `ArtCNN_C4F16.glsl` SHA-256: `03D0B3D31CB82C898A94A46663021A3E8F02C5A21D69C5CFDF0208DE4BFD453E`
- `ArtCNN_C4F32.glsl` SHA-256: `F773BCE6CF5FE7E5E5D599A695EDD40DF5CD7A20C3D08C4D164D07591D5BEAD3`
- License: MIT; a copy is included under `vendor/licenses/ArtCNN-MIT.txt`.

## electron-updater

Earlier versions use `electron-updater` to retrieve update metadata. Electron 1.1.6 checks the user-approved Rust installer against a fixed SHA-256.

- Project: https://github.com/electron-userland/electron-builder
- Package: `electron-updater` 6.6.2
- License: MIT
