// Final Electron release. The offer is local and installation is opt-in.
// Neither the URL nor the hash comes from release metadata or the renderer.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const { pipeline } = require('node:stream/promises');

const VERSION = '2.0.0';
const SETUP = 'Minova-Cinema-Desktop-2.0.0-Setup.exe';
const URL_PIN = 'https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.0/Minova-Cinema-Desktop-2.0.0-Setup.exe';
const MAX_BYTES = 1024 * 1024 * 1024;

async function getSetup(request, signal) {
  let url = new URL(URL_PIN);
  for (let hop = 0; hop < 4; hop++) {
    const response = await request(url, { signal, redirect: 'manual', credentials: 'omit' });
    if (response.status === 200 && response.body) return response;
    await response.body?.cancel();
    const location = response.headers.get('location');
    if (![301, 302, 303, 307, 308].includes(response.status) || !location) break;
    url = new URL(location, url);
    if (url.protocol !== 'https:' || url.username || url.password || url.port ||
        !['github.com', 'release-assets.githubusercontent.com', 'objects.githubusercontent.com'].includes(url.hostname)) break;
  }
  throw new Error('Setup unavailable');
}

async function prepareSetup({ folder, sha256, signal, progress, verify, request = fetch }) {
  if (typeof sha256 !== 'string' || !/^[0-9a-f]{64}$/i.test(sha256)) throw new Error('Missing integrity pin');
  const response = await getSetup(request, signal);
  const size = Number(response.headers.get('content-length'));
  if (!Number.isSafeInteger(size) || size < 0 || size > MAX_BYTES) {
    await response.body.cancel();
    throw new Error('Unexpected file size');
  }
  const file = path.join(folder, SETUP);
  let bytes = 0;
  let previous = -1;
  async function* chunks() {
    for await (const chunk of response.body) {
      bytes += chunk.length;
      if (bytes > (size || MAX_BYTES)) throw new Error('Unexpected file size');
      const percent = size ? Math.floor(bytes / size * 100) : null;
      if (percent !== previous) progress(percent);
      previous = percent;
      yield chunk;
    }
  }
  await pipeline(chunks(), fs.createWriteStream(file, { flags: 'wx', mode: 0o600 }), { signal });
  if (!bytes || (size && bytes !== size)) throw new Error('Incomplete file');
  verify();
  // Hash the file on disk, including the final bytes flushed to storage.
  const hash = crypto.createHash('sha256');
  for await (const buffer of fs.createReadStream(file, { signal })) hash.update(buffer);
  if (hash.digest('hex') !== sha256.toLowerCase()) throw new Error('Integrity check failed');
  return file;
}

function createUpgrade({
  enabled, preview, currentVersion, tempDir, read, write, notify, playing, quit,
  pin = () => require('./rust-release.json').sha256,
  request, launch = spawn,
}) {
  // Demo/QA may use a supplied profile. Keep its mock choice in memory only.
  let previewDeclined = false;
  const optedOut = () => enabled ? read().stayOnElectron === true : previewDeclined;
  let status = enabled || preview ? (optedOut() ? 'declined' : 'offer') : 'disabled';
  if (!enabled && preview === 'qa') status = 'deferred';
  let progress = null;
  let message = '';
  let transfer = null;
  const state = () => ({ status, currentVersion, availableVersion: VERSION, progress, message });
  const busy = () => !!transfer || status === 'launching';

  function set(next, text = '', percent = null) {
    status = next;
    message = text;
    progress = percent;
    notify(state());
    return state();
  }

  function review() {
    if (busy() || status === 'disabled' || playing()) return state();
    return set('offer');
  }

  function dismiss(stay) {
    if (status === 'disabled' || status === 'launching') return state();
    if (transfer) {
      transfer.abort();
      return state();
    }
    if (stay) {
      // Preserve connection, preferences, and the original profile.
      if (enabled) {
        try { write({ ...read(), stayOnElectron: true }); }
        catch { return set('error', 'Couldn’t save your choice. Please try again.'); }
      } else {
        previewDeclined = true;
      }
    }
    return set(optedOut() ? 'declined' : 'deferred');
  }

  async function install() {
    if (!enabled || busy() || !['offer', 'error'].includes(status)) return state();
    if (playing()) return set('error', 'Finish playback before switching to Rust.');
    const controller = new AbortController();
    transfer = controller;
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(15 * 60 * 1000)]);
    let folder;
    let launched = false;
    try {
      set('downloading');
      folder = await fs.promises.mkdtemp(path.join(tempDir, 'MinovaCinema-'));
      signal.throwIfAborted();
      const file = await prepareSetup({
        folder, sha256: pin(), request, signal,
        progress: value => set('downloading', '', value),
        verify: () => set('verifying'),
      });
      signal.throwIfAborted();
      if (playing()) return set('error', 'Finish playback before switching to Rust.');
      set('launching');
      const child = launch(file, ['--updated'], { cwd: folder, detached: true, stdio: 'ignore' });
      await once(child, 'spawn');
      launched = true;
      child.unref();
      quit();
      return state();
    } catch {
      if (controller.signal.aborted) return set(optedOut() ? 'declined' : 'deferred');
      const error = {
        downloading: 'Couldn’t download the installer. Check your connection and free disk space, then try again.',
        verifying: 'The downloaded installer failed verification. It was not opened. Please try again later.',
        launching: 'Windows couldn’t open the installer. You can try again from Settings.',
      };
      return set('error', error[status] || 'Unable to start setup. Please try again later.');
    } finally {
      if (!launched && folder) await fs.promises.rm(folder, { recursive: true, force: true }).catch(() => {});
      transfer = null;
    }
  }

  return { state, review, dismiss, install, busy, cancel: () => transfer?.abort() };
}

module.exports = { createUpgrade };
