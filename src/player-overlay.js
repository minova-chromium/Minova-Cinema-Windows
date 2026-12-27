const root = document.getElementById('player-overlay');
const title = document.getElementById('title');
const transport = document.getElementById('transport');
const qualityBadge = document.getElementById('quality-badge');
const enhancementBadge = document.getElementById('enhancement-badge');
const message = document.getElementById('message');
const notice = document.getElementById('notice');
const trackMenu = document.getElementById('track-menu');
const skipMarker = document.getElementById('skip-marker');
const seek = document.getElementById('seek');
const seekPreview = document.getElementById('seek-preview');
const previewImage = seekPreview.querySelector('img');
const previewTime = seekPreview.querySelector('.seek-preview-time');
const previewStatus = seekPreview.querySelector('.seek-preview-status');
const volume = document.getElementById('volume');
const volumeValue = document.getElementById('volume-value');
const time = document.getElementById('time');
const audioLabel = document.getElementById('audio-label');
const subtitleLabel = document.getElementById('subtitle-label');
const shadowDetailLabel = document.getElementById('shadow-detail-label');
const enhancementLabel = document.getElementById('enhancement-label');
const handoffLabel = document.getElementById('handoff-label');
let state = { paused: false, position: 0, duration: 0, volume: 100, muted: false, tracks: [], markers: [], enhancement: 'balanced', shadowDetail: 'off' };
let hideTimer;
let seeking = false;
let miniPlayer = false;
let miniPlayerPinned = false;
let maximized = false;
let fullScreen = false;
let resizeSession = null;
let resizeFrame = null;
let moveSession = null;
let moveFrame = null;
let volumeTimer = null;
let panel = '';
let conversionInfoRequested = false;
let previewTimer;
let previewBucket = null;
let previewInFlight = false;
let previewUnavailable = false;
const previewCache = new Map();

function clock(value) {
  const seconds = Math.max(0, Math.floor(Number(value) || 0));
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const remainder = seconds % 60;
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${String(remainder).padStart(2, '0')}` : `${minutes}:${String(remainder).padStart(2, '0')}`;
}

function button(action) { return document.querySelector(`[data-action="${action}"]`); }

function activeMarker() {
  const positionMs = (Number(state.position) || 0) * 1000;
  return (state.markers || []).find((marker) =>
    ['intro', 'credits'].includes(marker.type)
      && positionMs >= Number(marker.startTimeMs)
      && positionMs < Number(marker.endTimeMs)
  ) || null;
}

function renderMarker() {
  const marker = activeMarker();
  skipMarker.hidden = !marker;
  skipMarker.textContent = marker?.type === 'credits' ? 'Skip credits' : 'Skip intro';
  skipMarker.dataset.endTime = marker ? String(Number(marker.endTimeMs) / 1000) : '';
}

function renderVolume(value = state.volume) {
  const level = Math.max(0, Math.min(250, Number(value) || 0));
  volume.value = state.muted ? 0 : level;
  volumeValue.textContent = `${Math.round(level)}%`;
  volumeValue.classList.toggle('boosted', level > 100);
  volume.setAttribute('aria-valuetext', level > 100 ? `${Math.round(level)} percent, boosted` : `${Math.round(level)} percent`);
}

function renderWindowMode(mode = {}) {
  if ('miniPlayer' in mode) miniPlayer = Boolean(mode.miniPlayer);
  if ('miniPlayerPinned' in mode) miniPlayerPinned = Boolean(mode.miniPlayerPinned);
  if ('maximized' in mode) maximized = Boolean(mode.maximized);
  if ('fullScreen' in mode) fullScreen = Boolean(mode.fullScreen);
  document.body.classList.toggle('mini-player', miniPlayer);
  document.body.classList.toggle('maximized', maximized);
  document.body.classList.toggle('fullscreen', fullScreen);
  const control = button('mini-player');
  control.classList.toggle('active', miniPlayer);
  control.setAttribute('aria-label', miniPlayer ? 'Restore full player' : 'Pop out mini-player');
  control.title = miniPlayer ? 'Restore full player' : 'Pop out mini-player';
  const pin = button('pin');
  pin.classList.toggle('active', miniPlayerPinned);
  pin.setAttribute('aria-pressed', String(miniPlayerPinned));
  pin.setAttribute('aria-label', miniPlayerPinned ? 'Unpin mini-player' : 'Keep mini-player on top');
  pin.title = miniPlayerPinned ? 'Unpin mini-player' : 'Keep mini-player on top';
  const back = button('back');
  back.setAttribute('aria-label', miniPlayer ? 'Return to full player' : 'Close player');
  back.title = miniPlayer ? 'Return to full player' : 'Close player';
  const maximize = button('window-maximize');
  if (maximize) maximize.setAttribute('aria-label', maximized ? 'Restore playback window' : 'Maximize playback window');
  if (miniPlayer) closePanel();
  showControls(true);
}

function showControls(sticky = false) {
  root.classList.remove('controls-hidden');
  clearTimeout(hideTimer);
  if (!sticky && !state.paused && !trackMenu.hidden) return;
  if (!sticky && !state.paused) hideTimer = setTimeout(() => root.classList.add('controls-hidden'), 3200);
}

function focusDirectional(key) {
  const active = document.activeElement;
  if (!active || active === document.body || !active.matches('button, input')) return false;
  const direction = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[key];
  if (!direction) return false;
  const candidates = [...document.querySelectorAll('button:not([hidden]), input:not([hidden])')]
    .filter((node) => node.offsetParent !== null && node !== active && !node.disabled);
  const origin = active.getBoundingClientRect();
  const ox = origin.left + origin.width / 2, oy = origin.top + origin.height / 2;
  const ranked = candidates.map((node) => {
    const rect = node.getBoundingClientRect();
    const dx = rect.left + rect.width / 2 - ox, dy = rect.top + rect.height / 2 - oy;
    const primary = dx * direction[0] + dy * direction[1];
    if (primary <= 3) return null;
    const cross = Math.abs(dx * direction[1] - dy * direction[0]);
    return { node, score: primary + cross * 2.2 };
  }).filter(Boolean).sort((a, b) => a.score - b.score);
  if (!ranked.length) return false;
  ranked[0].node.focus();
  showControls(true);
  return true;
}

function render(next) {
  const previousOutputs = state.audioDevices;
  const previousDevice = state.audioDevice;
  state = { ...state, ...next };
  if (panel === 'audio' && (state.audioDevice !== previousDevice ||
      JSON.stringify(previousOutputs) !== JSON.stringify(state.audioDevices))) renderAudioOutputs();
  title.textContent = state.title || 'Minova Cinema';
  const playbackMode = state.directPlay !== false ? 'Direct Play'
    : state.streamDecision === 'transcode' ? 'Plex Transcode'
    : state.streamDecision === 'copy' ? 'Plex Direct Stream' : 'Plex conversion';
  transport.textContent = `NOW PLAYING · ${playbackMode.toUpperCase()}`;
  qualityBadge.textContent = playbackMode.toUpperCase();
  enhancementBadge.textContent = state.enhancementLabel || 'GPU Balanced';
  enhancementLabel.textContent = ({ off: 'Off', balanced: 'Balanced', high: 'ArtCNN High', ultra: 'ArtCNN Ultra' })[state.enhancement] || 'Balanced';
  shadowDetailLabel.textContent = ({ off: 'Shadows off', low: 'Shadows low', medium: 'Shadows medium', high: 'Shadows high' })[state.shadowDetail] || 'Shadows off';
  const shadowControl = button('shadow-detail');
  shadowControl.classList.toggle('active', state.shadowDetail !== 'off');
  shadowControl.setAttribute('aria-label', `Shadow detail ${state.shadowDetail || 'off'}`);
  shadowControl.title = `Shadow detail for this ${state.shadowDetailScope === 'show' ? 'show' : 'title'}: ${state.shadowDetail || 'off'}`;
  button('play').classList.toggle('is-paused', Boolean(state.paused));
  button('play').setAttribute('aria-label', state.paused ? 'Play' : 'Pause');
  const volumeLevel = state.muted || state.volume <= 0 ? 'muted' : state.volume < 50 ? 'low' : 'high';
  button('mute').dataset.volumeLevel = volumeLevel;
  button('mute').setAttribute('aria-label', volumeLevel === 'muted' ? 'Unmute' : 'Mute');
  if (!seeking) {
    seek.max = Math.max(1, Number(state.duration) || 1);
    seek.value = Math.min(Number(state.position) || 0, Number(seek.max));
  }
  renderVolume();
  renderMarker();
  time.textContent = `${clock(state.position)} / ${clock(state.duration)}`;
  const audio = (state.tracks || []).find((track) => track.type === 'audio' && String(track.id) === String(state.audioId));
  const subtitle = (state.tracks || []).find((track) => track.type === 'sub' && String(track.id) === String(state.subtitleId));
  audioLabel.textContent = audio?.title || 'Audio';
  subtitleLabel.textContent = subtitle?.title || 'Subtitles off';
  if (panel === 'info') {
    renderPlaybackInfo(playbackMode, audio, subtitle);
    if (state.directPlay === false && !conversionInfoRequested) {
      conversionInfoRequested = true;
      window.nativePlayer.info().catch(() => {});
    }
  }
  root.classList.toggle('loading', Boolean(state.loading));
  root.classList.toggle('error', Boolean(state.error));
  message.querySelector('strong').textContent = state.error || 'Preparing playback…';
  if (state.paused) showControls(true);
}

function closePanel(restore = false) {
  const opener = { info: 'playback-info', audio: 'audio', subtitle: 'subtitles' }[panel];
  panel = '';
  trackMenu.hidden = true;
  button('playback-info').setAttribute('aria-expanded', 'false');
  button('audio').setAttribute('aria-expanded', 'false');
  if (restore && opener) button(opener)?.focus();
}

function renderPlaybackInfo(mode, audio, subtitle) {
  const video = state.tracks?.find((track) => track.type === 'video' && track.selected);
  const resolution = state.streamWidth && state.streamHeight ? `${state.streamWidth} × ${state.streamHeight}` : '';
  const fps = state.frameRate > 0 ? `${Number(state.frameRate.toFixed(2))} fps` : '';
  const facts = [
    ['Playback', mode],
    ['Audio output', state.audioDevices?.find((device) => device.name === state.audioDevice)?.description || 'Windows default'],
    ['Video stream', [resolution, video?.codec?.toUpperCase(), state.videoSignal, fps].filter(Boolean).join(' · ') || 'Waiting for stream details'],
    ['Audio track', [...new Set([audio?.title, audio?.language, audio?.codec?.toUpperCase(), audio?.channelLayout].filter(Boolean))].join(' · ') || 'Unavailable'],
    ['Subtitles', subtitle?.title || 'Off'],
    ['Decoder', state.hardwareDecoder && state.hardwareDecoder !== 'no' ? state.hardwareDecoder : (state.streamWidth ? 'Software' : 'Unavailable')],
  ];
  if (state.directPlay === false) {
    if (state.transcodeQuality) facts.push(['Quality target', state.transcodeQuality]);
    if (state.conversionReason) facts.push(['Reason', state.conversionReason]);
  }
  const list = trackMenu.querySelector('dl');
  const signature = JSON.stringify(facts);
  if (list.dataset.content === signature) return;
  list.dataset.content = signature;
  list.replaceChildren(...facts.map(([label, value]) => {
    const row = document.createElement('div');
    const term = document.createElement('dt');
    const detail = document.createElement('dd');
    term.textContent = label;
    detail.textContent = value;
    row.append(term, detail);
    return row;
  }));
}

function togglePlaybackInfo() {
  if (miniPlayer) return;
  if (panel === 'info') { closePanel(true); return; }
  closePanel();
  panel = 'info';
  trackMenu.innerHTML = '<h3>Playback info</h3><dl class="playback-info"></dl><button type="button">Close</button>';
  trackMenu.querySelector('button').addEventListener('click', () => { closePanel(true); showControls(); });
  trackMenu.hidden = false;
  button('playback-info').setAttribute('aria-expanded', 'true');
  trackMenu.querySelector('button').focus();
  render({});
  showControls(true);
}

async function command(action, value) {
  try { render(await window.nativePlayer.command(action, value)); }
  catch (error) { render({ loading: false, error: error.message || String(error) }); }
}

async function handoff() {
  const control = button('handoff');
  if (control.disabled) return;
  control.disabled = true;
  handoffLabel.textContent = 'Saving position';
  notice.textContent = 'Saving your exact position to Plex…';
  notice.hidden = false;
  showControls(true);
  try {
    await window.nativePlayer.handoff();
  } catch (error) {
    control.disabled = false;
    handoffLabel.textContent = 'Continue elsewhere';
    notice.textContent = `Could not save your position: ${error.message || String(error)}`;
    notice.hidden = false;
  }
}

function renderAudioOutputs() {
  const list = trackMenu.querySelector('.audio-outputs div');
  const focused = list.contains(document.activeElement) ? document.activeElement.dataset.device : null;
  const outputs = state.audioDevices || [{ name: 'auto', description: 'Windows default' }];
  list.replaceChildren(...outputs.map(({ name, description }) => {
    const item = document.createElement('button');
    item.textContent = description;
    item.dataset.device = name;
    const selected = name === (state.audioDevice || 'auto');
    item.classList.toggle('selected', selected);
    item.setAttribute('aria-pressed', String(selected));
    item.addEventListener('click', async () => {
      closePanel(true);
      showControls();
      try {
        render(await window.nativePlayer.command('audio-output', name));
        showNotice('Audio output · ' + description);
      } catch {
        showNotice('Could not switch audio. Choose another output.');
      }
    });
    return item;
  }));
  if (focused) (Array.from(list.children).find((item) => item.dataset.device === focused) || list.firstElementChild)?.focus();
}

function showTracks(kind) {
  if (panel === kind) { closePanel(true); showControls(); return; }
  closePanel();
  panel = kind;
  const isAudio = kind === 'audio';
  const tracks = (state.tracks || []).filter((track) => track.type === (isAudio ? 'audio' : 'sub'));
  const current = isAudio ? state.audioId : state.subtitleId;
  trackMenu.innerHTML = `<h3>${isAudio ? 'Audio tracks' : 'Subtitle tracks'}</h3>`;
  if (isAudio) {
    button('audio').setAttribute('aria-expanded', 'true');
    trackMenu.insertAdjacentHTML('afterbegin', '<section class="audio-outputs"><h3>Audio output</h3><div></div></section>');
    renderAudioOutputs();
    window.nativePlayer.command('audio-outputs').then(render).catch(() => {});
  }
  if (!isAudio) {
    const off = document.createElement('button');
    off.textContent = 'Off'; off.className = current == null || current === false ? 'selected' : '';
    off.addEventListener('click', () => { closePanel(true); command('subtitle', 'no'); showControls(); });
    trackMenu.appendChild(off);
  }
  for (const track of tracks) {
    const item = document.createElement('button');
    item.textContent = [track.title, track.language, track.codec].filter(Boolean).filter((value, index, values) => values.indexOf(value) === index).join(' · ');
    item.className = String(track.id) === String(current) ? 'selected' : '';
    item.addEventListener('click', () => { closePanel(true); command(isAudio ? 'audio' : 'subtitle', track.id); showControls(); });
    trackMenu.appendChild(item);
  }
  if (!tracks.length) {
    const empty = document.createElement('h3'); empty.textContent = `No ${kind} tracks reported by this stream`; trackMenu.appendChild(empty);
  }
  trackMenu.hidden = false;
  (trackMenu.querySelector('.audio-outputs .selected') || trackMenu.querySelector('button'))?.focus();
  showControls(true);
}

document.addEventListener('click', (event) => {
  if (event.target.closest('.window-resize-handle')) return;
  const control = event.target.closest('[data-action]');
  if (event.target.closest('.player-header') && !control) return;
  if (!control) {
    if (!trackMenu.hidden && !event.target.closest('#track-menu')) { closePanel(true); showControls(); return; }
    if (!event.target.closest('#track-menu, input, label')) command('toggle-pause');
    return;
  }
  const action = control.dataset.action;
  if (action === 'back') {
    if (miniPlayer) window.nativePlayer.miniPlayer(false).then((enabled) => renderWindowMode({ miniPlayer: enabled, miniPlayerPinned: false }));
    else window.nativePlayer.close();
  }
  else if (action === 'play') command('toggle-pause');
  else if (action === 'rewind') command('seek-relative', -10);
  else if (action === 'forward') command('seek-relative', 10);
  else if (action === 'skip-marker') command('seek-absolute', Number(skipMarker.dataset.endTime));
  else if (action === 'mute') command('mute');
  else if (action === 'audio') showTracks('audio');
  else if (action === 'subtitles') showTracks('subtitle');
  else if (action === 'playback-info') togglePlaybackInfo();
  else if (action === 'handoff') handoff();
  else if (action === 'resync') command('resync');
  else if (action === 'shadow-detail') {
    const modes = ['off', 'low', 'medium', 'high'];
    command('shadow-detail', modes[(modes.indexOf(state.shadowDetail) + 1) % modes.length]);
  }
  else if (action === 'pin') window.nativePlayer.pinMiniPlayer(!miniPlayerPinned).then((pinned) => renderWindowMode({ miniPlayer: true, miniPlayerPinned: pinned }));
  else if (action === 'mini-player') window.nativePlayer.miniPlayer(!miniPlayer).then((enabled) => renderWindowMode({ miniPlayer: enabled, miniPlayerPinned: enabled }));
  else if (action === 'fullscreen') window.nativePlayer.fullscreen();
  else if (action === 'window-minimize') window.nativePlayer.minimize();
  else if (action === 'window-close') window.nativePlayer.closeApp();
  else if (action === 'window-maximize') {
    window.nativePlayer.maximize().then(() => window.nativePlayer.miniPlayerState()).then(renderWindowMode);
  }
  else if (action === 'enhancement') {
    const modes = ['off', 'balanced', 'high', 'ultra'];
    command('enhancement', modes[(modes.indexOf(state.enhancement) + 1) % modes.length]);
  }
  showControls();
});

seek.addEventListener('pointerdown', () => { seeking = true; showControls(true); });
seek.addEventListener('input', () => { time.textContent = `${clock(seek.value)} / ${clock(state.duration)}`; });
seek.addEventListener('change', () => { seeking = false; command('seek-absolute', Number(seek.value)); });

function placeSeekPreview(x) {
  const footer = seekPreview.offsetParent?.getBoundingClientRect();
  if (!footer) return;
  const width = seekPreview.offsetWidth;
  seekPreview.style.left = `${Math.max(4, Math.min(footer.width - width - 4, x - footer.left - width / 2))}px`;
}

function displayPreviewImage(source) {
  previewImage.hidden = !source;
  if (source) previewImage.src = source;
  else previewImage.removeAttribute('src');
}

function showPreviewStatus(message) {
  previewStatus.textContent = message;
  previewStatus.hidden = !message;
  placeSeekPreview(previewX);
}

async function loadSeekPreview() {
  const bucket = previewBucket;
  if (bucket == null || previewInFlight || previewUnavailable || previewCache.has(bucket)) return;
  previewInFlight = true;
  try {
    const result = await window.nativePlayer.preview(bucket);
    if (result?.unavailable) {
      previewUnavailable = true;
      if (previewBucket != null) showPreviewStatus('No Plex thumbnail');
    }
    if (result?.image) {
      const { image } = result;
      previewCache.set(bucket, image);
      if (previewCache.size > 48) previewCache.delete(previewCache.keys().next().value);
      if (bucket === previewBucket) {
        displayPreviewImage(image);
        showPreviewStatus('');
      }
    } else if (!result?.unavailable && bucket === previewBucket) {
      showPreviewStatus('Preview unavailable');
    }
  } catch {
    if (bucket === previewBucket) showPreviewStatus('Preview unavailable');
  } finally {
    previewInFlight = false;
    if (previewBucket != null && previewBucket !== bucket) loadSeekPreview();
  }
}

let previewX = 0;
previewImage.addEventListener('load', () => placeSeekPreview(previewX));
seek.addEventListener('pointermove', (event) => {
  if (!state.duration) return;
  const bounds = seek.getBoundingClientRect();
  const ratio = Math.max(0, Math.min(1, (event.clientX - bounds.left) / bounds.width));
  const seconds = state.duration * ratio;
  const bucket = Math.floor(Math.min(seconds, Math.max(0, state.duration - .001)) / 2) * 2;
  previewTime.textContent = clock(seconds);
  seekPreview.hidden = false;
  previewX = event.clientX;
  if (bucket !== previewBucket) {
    previewBucket = bucket;
    const cached = previewCache.get(bucket);
    displayPreviewImage(cached);
    clearTimeout(previewTimer);
    if (!cached && (!state.canPreview || previewUnavailable)) showPreviewStatus('No Plex thumbnail');
    else showPreviewStatus('');
    if (!cached && state.canPreview && !previewUnavailable) previewTimer = setTimeout(loadSeekPreview, 100);
  }
  placeSeekPreview(previewX);
});
for (const name of ['pointerleave', 'pointercancel']) {
  seek.addEventListener(name, () => {
    if (name === 'pointercancel') seeking = false;
    seekPreview.hidden = true;
    previewBucket = null;
    clearTimeout(previewTimer);
  });
}
volume.addEventListener('click', (event) => event.stopPropagation());
volume.addEventListener('pointerdown', (event) => { event.stopPropagation(); showControls(true); });
volume.addEventListener('input', (event) => {
  event.stopPropagation();
  const value = Number(volume.value);
  state.volume = value;
  renderVolume(value);
  button('mute').dataset.volumeLevel = state.muted || value <= 0 ? 'muted' : value < 50 ? 'low' : 'high';
  clearTimeout(volumeTimer);
  volumeTimer = setTimeout(() => command('volume', value), 70);
});
volume.addEventListener('change', (event) => {
  event.stopPropagation();
  clearTimeout(volumeTimer);
  command('volume', Number(volume.value));
});

for (const resizeHandle of document.querySelectorAll('.window-resize-handle')) {
  resizeHandle.addEventListener('pointerdown', async (event) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const mode = await window.nativePlayer.miniPlayerState();
    if (!mode?.bounds || mode.fullScreen || mode.maximized) return;
    resizeSession = {
      x: event.screenX,
      y: event.screenY,
      edge: resizeHandle.dataset.resizeEdge,
      startBounds: mode.bounds,
    };
    resizeHandle.setPointerCapture(event.pointerId);
  });
  resizeHandle.addEventListener('pointermove', (event) => {
    if (!resizeSession) return;
    const request = {
      edge: resizeSession.edge,
      startBounds: resizeSession.startBounds,
      deltaX: event.screenX - resizeSession.x,
      deltaY: event.screenY - resizeSession.y,
    };
    cancelAnimationFrame(resizeFrame);
    resizeFrame = requestAnimationFrame(() => window.nativePlayer.resizePlaybackWindow(request));
  });
  for (const eventName of ['pointerup', 'pointercancel']) {
    resizeHandle.addEventListener(eventName, () => { resizeSession = null; });
  }
}

const moveHandle = document.querySelector('.player-header');
moveHandle.addEventListener('pointerdown', async (event) => {
  if (event.button !== 0 || event.target.closest('button')) return;
  event.preventDefault();
  const mode = await window.nativePlayer.miniPlayerState();
  if (!mode?.bounds || mode.fullScreen || mode.maximized) return;
  moveSession = { x: event.screenX, y: event.screenY, left: mode.bounds.x, top: mode.bounds.y };
  moveHandle.setPointerCapture(event.pointerId);
});
moveHandle.addEventListener('pointermove', (event) => {
  if (!moveSession) return;
  const position = {
    x: moveSession.left + event.screenX - moveSession.x,
    y: moveSession.top + event.screenY - moveSession.y,
  };
  cancelAnimationFrame(moveFrame);
  moveFrame = requestAnimationFrame(() => window.nativePlayer.movePlaybackWindow(position));
});
for (const eventName of ['pointerup', 'pointercancel']) {
  moveHandle.addEventListener(eventName, () => { moveSession = null; });
}

document.addEventListener('keydown', (event) => {
  if (!trackMenu.hidden && event.key === 'Escape') { event.preventDefault(); closePanel(true); showControls(); return; }
  if (!trackMenu.hidden && event.key.startsWith('Arrow')) {
    event.preventDefault();
    const buttons = Array.from(trackMenu.querySelectorAll('button'));
    const index = buttons.indexOf(document.activeElement);
    if (event.key === 'ArrowUp') buttons[Math.max(0, index - 1)]?.focus();
    if (event.key === 'ArrowDown') buttons[Math.min(buttons.length - 1, index + 1)]?.focus();
    return;
  }
  if (!trackMenu.hidden && ['Enter', ' '].includes(event.key) && trackMenu.contains(document.activeElement)) return;
  if (event.target.matches('input[type="range"]') && !['ArrowUp', 'ArrowDown'].includes(event.key)) return;
  if (event.key === 'Escape' || event.key === 'Backspace') {
    event.preventDefault();
    if (miniPlayer) window.nativePlayer.miniPlayer(false).then((enabled) => renderWindowMode({ miniPlayer: enabled, miniPlayerPinned: false }));
    else window.nativePlayer.close();
  }
  else if (event.key === ' ' || event.key === 'Enter' && event.target === document.body) { event.preventDefault(); command('toggle-pause'); }
  else if (event.key.startsWith('Arrow') && focusDirectional(event.key)) { event.preventDefault(); }
  else if (event.key === 'ArrowLeft') { event.preventDefault(); command('seek-relative', -10); }
  else if (event.key === 'ArrowRight') { event.preventDefault(); command('seek-relative', 10); }
  else if (event.key === 'ArrowUp') { event.preventDefault(); command('volume', Math.min(250, state.volume + 5)); }
  else if (event.key === 'ArrowDown') { event.preventDefault(); command('volume', Math.max(0, state.volume - 5)); }
  else if (event.key.toLowerCase() === 'm') command('mute');
  else if (event.key.toLowerCase() === 'i') { event.preventDefault(); togglePlaybackInfo(); }
  else if (event.key.toLowerCase() === 'h') { event.preventDefault(); handoff(); }
  else if (event.key.toLowerCase() === 'p') { event.preventDefault(); window.nativePlayer.miniPlayer(!miniPlayer).then((enabled) => renderWindowMode({ miniPlayer: enabled, miniPlayerPinned: enabled })); }
  else if (event.key.toLowerCase() === 'f' || event.key === 'F11') { event.preventDefault(); window.nativePlayer.fullscreen(); }
});

for (const eventName of ['mousemove', 'pointerdown']) document.addEventListener(eventName, () => showControls());
window.nativePlayer.onState(render);
let noticeTimer;
function showNotice(text) {
  clearTimeout(noticeTimer);
  notice.textContent = text; notice.hidden = false; showControls();
  noticeTimer = setTimeout(() => { notice.hidden = true; }, 3200);
}
window.nativePlayer.onNotice(showNotice);
window.nativePlayer.onWindowMode(renderWindowMode);
Promise.all([window.nativePlayer.state(), window.nativePlayer.miniPlayerState()]).then(([initial, mode]) => {
  renderWindowMode(mode || {});
  render(initial || {});
  button('play')?.focus();
}).catch((error) => render({ loading: false, error: error.message }));
