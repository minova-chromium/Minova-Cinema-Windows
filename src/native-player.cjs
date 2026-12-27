const { EventEmitter } = require('node:events');
const { spawn } = require('node:child_process');
const { randomUUID } = require('node:crypto');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const { matchRememberedTrack, trackSignature, videoSignal } = require('./playback-tracks.cjs');

const ENHANCEMENT_MODES = ['off', 'balanced', 'high', 'ultra'];
const SHADOW_DETAIL_MODES = ['off', 'low', 'medium', 'high'];
const PROGRESS_UPDATE_INTERVAL_MS = 200;
const MAX_VOLUME = 250;
const PLAYER_PROPERTIES = [
  'time-pos', 'duration', 'pause', 'volume', 'mute', 'aid', 'sid', 'track-list',
  'video-params', 'vo-configured', 'current-vo', 'hwdec-current', 'container-fps', 'audio-device-list',
];

function audioOutputs(devices) {
  const outputs = [{ name: 'auto', description: 'Windows default' }];
  for (const device of devices) {
    if (!device?.name?.startsWith('wasapi/') || outputs.some((entry) => entry.name === device.name)) continue;
    outputs.push({ name: device.name, description: device.description || device.name });
  }
  return outputs;
}

function clampVolume(value, fallback = 100) {
  const number = Number(value);
  return Math.max(0, Math.min(MAX_VOLUME, Number.isFinite(number) ? number : fallback));
}

function playbackPreferenceKey(item = {}) {
  if (item.kind === 'episode' && item.grandparentRatingKey) return `show:${item.grandparentRatingKey}`;
  return `${item.kind || 'media'}:${item.ratingKey || 'unknown'}`;
}

function resourcePath(...segments) {
  const root = process.resourcesPath && fs.existsSync(path.join(process.resourcesPath, 'vendor'))
    ? process.resourcesPath
    : path.join(__dirname, '..');
  return path.join(root, ...segments);
}

function nativeWindowId(window) {
  const handle = window.getNativeWindowHandle();
  return handle.length >= 8 ? handle.readBigUInt64LE(0).toString() : String(handle.readUInt32LE(0));
}

function mediaUrl(server, mediaPath) {
  return /^https?:\/\//i.test(mediaPath)
    ? mediaPath
    : new URL(String(mediaPath).replace(/^\//, ''), `${server.replace(/\/$/, '')}/`).toString();
}

function safeTrack(track, index) {
  return {
    id: track.id,
    type: track.type,
    index,
    title: track.title || track.lang || `${track.type === 'audio' ? 'Audio' : track.type === 'sub' ? 'Subtitle' : 'Video'} ${index + 1}`,
    language: track.lang || '',
    codec: track.codec || '',
    name: track.title || '',
    forced: Boolean(track.forced),
    hearingImpaired: Boolean(track['hearing-impaired']),
    visualImpaired: Boolean(track['visual-impaired']),
    channelCount: Number(track['demux-channel-count'] || track['audio-channels']) || 0,
    channelLayout: track['demux-channels'] || '',
    dolbyVisionProfile: Number(track['dolby-vision-profile']) || 0,
    selected: Boolean(track.selected),
    external: Boolean(track.external),
  };
}

class NativeMpvPlayer extends EventEmitter {
  constructor({ window, client, item, directUrl, hlsUrl, directPlay = true, transcodeQuality = '', trackPreferences = {}, enhancement = 'balanced', shadowDetail = 'off', volume = 100, audioDevice = 'auto' }) {
    super();
    this.window = window;
    this.client = client;
    this.item = item;
    this.directUrl = directUrl;
    this.hlsUrl = hlsUrl;
    this.trackPreferences = { ...trackPreferences };
    this.videoParams = null;
    this.fallbackPosition = null;
    this.lastReadyPosition = null;
    this.enhancement = ENHANCEMENT_MODES.includes(enhancement) ? enhancement : 'balanced';
    this.shadowDetail = SHADOW_DETAIL_MODES.includes(shadowDetail) ? shadowDetail : 'off';
    this.shadowDetailKey = playbackPreferenceKey(item);
    this.volume = clampVolume(volume);
    this.preferredDevice = audioDevice;
    this.process = null;
    this.windowBridge = null;
    this.socket = null;
    this.buffer = '';
    this.requestId = 1;
    this.pending = new Map();
    this.fallbackUsed = false;
    this.closed = false;
    this.completed = false;
    this.handoffCommitted = false;
    this.timelineTimer = null;
    this.stateEmitTimer = null;
    this.lastStateEmitAt = 0;
    this.resumeApplied = false;
    this.state = {
      ready: false,
      videoSurfaceReady: false,
      loading: true,
      paused: false,
      position: Math.max(0, Number(item.viewOffsetMs || 0) / 1000),
      duration: Math.max(0, Number(item.durationMs || 0) / 1000),
      volume: this.volume,
      muted: false,
      title: item.secondaryTitle ? `${item.title}  •  ${item.secondaryTitle}` : item.title,
      tracks: [],
      audioId: null,
      audioDevice: 'auto',
      audioDevices: audioOutputs([]),
      subtitleId: null,
      sourceWidth: item.technical?.width || 0,
      sourceHeight: item.technical?.height || 0,
      videoOutputConfigured: false,
      videoOutput: '',
      hardwareDecoder: '',
      enhancement: this.enhancement,
      enhancementActive: false,
      enhancementLabel: 'Starting native player…',
      shadowDetail: this.shadowDetail,
      shadowDetailScope: item.kind === 'episode' && item.grandparentRatingKey ? 'show' : 'title',
      directPlay: Boolean(directPlay),
      transcodeQuality,
      conversionReason: directPlay ? '' : 'A playback quality limit is selected in Settings.',
      canPreview: Boolean(item.playback?.previewIndex),
      markers: Array.isArray(item.markers) ? item.markers.map((marker) => ({ ...marker })) : [],
      error: null,
    };
  }

  async start() {
    const libMpv = resourcePath('vendor', 'native-host', 'libmpv-2.dll');
    if (!fs.existsSync(libMpv)) throw new Error('The bundled libmpv runtime is missing. Rebuild Minova Cinema Desktop.');
    const pipeName = `\\\\.\\pipe\\minova-cinema-mpv-${randomUUID()}`;
    const shaderCache = path.join(os.tmpdir(), 'MinovaCinema', 'mpv-shader-cache');
    fs.mkdirSync(shaderCache, { recursive: true });
    await this.startWindowBridge(pipeName, shaderCache);
    await this.connect(pipeName);
    this.socket.setEncoding('utf8');
    this.socket.on('data', (chunk) => this.consume(chunk));
    this.socket.on('error', (error) => { if (!this.closed) this.fail(error.message); });
    this.socket.on('close', () => { if (!this.closed) this.fail('The native player connection closed unexpectedly.'); });

    await this.command(['set_property', 'http-header-fields', `X-Plex-Token: ${this.client.token},X-Plex-Client-Identifier: ${this.client.clientIdentifier || 'MinovaCinemaDesktop'},X-Plex-Product: Minova Cinema`]);
    await this.command(['set_property', 'volume', this.volume]);
    await this.observe();
    await this.restoreAudioOutput();
    await this.applyEnhancement(this.enhancement);
    await this.loadMedia(this.directUrl);
    if (this.closed || this.completed) return this.snapshot();
    this.prepareNextEpisode();
    this.timelineTimer = setInterval(() => this.reportTimeline().catch(() => {}), 10000);
    this.emitState();
    return this.snapshot();
  }

  async loadMedia(url) {
    if (this.trackPreferences.audio || this.trackPreferences.sub) {
      await this.command(['set_property', 'pause', true]);
    }
    await this.command(['loadfile', url, 'replace']);
  }

  startWindowBridge(pipeName, shaderCache) {
    const helper = resourcePath('vendor', 'native-host', 'MinovaCinema.LibMpvHost.exe');
    if (!fs.existsSync(helper)) throw new Error('The embedded libmpv host is missing. Rebuild Minova Cinema Desktop.');
    const bounds = this.window.getContentBounds();
    this.process = spawn(helper, [
      nativeWindowId(this.window), String(bounds.width), String(bounds.height), pipeName, shaderCache,
    ], { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    this.windowBridge = this.process;
    this.windowBridge.stdin.on('error', () => {});
    this.windowBridge.stdout.setEncoding('utf8');
    this.windowBridge.stderr.setEncoding('utf8');
    return new Promise((resolve, reject) => {
      let settled = false;
      let output = '';
      let errors = '';
      const timer = setTimeout(() => finish(new Error('The native video surface did not appear within 15 seconds.')), 16000);
      const finish = (error) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        if (error) reject(error);
        else resolve();
      };
      this.windowBridge.stdout.on('data', (chunk) => {
        output += chunk;
        if (output.split(/\r?\n/).some((line) => line.startsWith('READY\t'))) {
          this.state.videoSurfaceReady = true;
          this.emitState();
          finish();
        }
      });
      this.windowBridge.stderr.on('data', (chunk) => { errors = `${errors}${chunk}`.slice(-2000); });
      this.windowBridge.once('error', (error) => finish(error));
      this.windowBridge.once('exit', (code) => {
        const detail = errors.trim() ? `: ${errors.trim()}` : '.';
        if (!settled) finish(new Error(`Embedded libmpv host exited (${code})${detail}`));
        else if (!this.closed) this.fail(`Embedded libmpv host exited unexpectedly (${code})${detail}`);
      });
    });
  }

  writeWindowBridge(command) {
    const input = this.windowBridge?.stdin;
    if (!input || input.destroyed || input.writableEnded || !input.writable) return;
    try { input.write(`${command}\n`, () => {}); } catch {}
  }

  syncVideoBounds(bounds, visible = true) {
    if (!bounds) return;
    if (visible) this.writeWindowBridge(`bounds\t0\t0\t${bounds.width}\t${bounds.height}`);
    else this.writeWindowBridge('hide');
  }

  async captureComposedWindow(outputPath) {
    try { fs.unlinkSync(outputPath); } catch {}
    this.writeWindowBridge(`capture\t${outputPath}`);
    let previousSize = -1;
    let stableChecks = 0;
    for (let attempt = 0; attempt < 100; attempt += 1) {
      const size = fs.existsSync(outputPath) ? fs.statSync(outputPath).size : 0;
      if (size > 0 && size === previousSize) stableChecks += 1;
      else stableChecks = 0;
      if (stableChecks >= 3) return outputPath;
      previousSize = size;
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    throw new Error('The embedded player screenshot did not complete.');
  }

  connect(pipeName) {
    return new Promise((resolve, reject) => {
      let attempts = 0;
      const attempt = () => {
        if (this.closed) return reject(new Error('Native player startup was cancelled.'));
        const socket = net.createConnection(pipeName);
        socket.once('connect', () => { this.socket = socket; resolve(); });
        socket.once('error', (error) => {
          socket.destroy();
          attempts += 1;
          if (attempts >= 100) reject(new Error(`Could not connect to native mpv: ${error.message}`));
          else setTimeout(attempt, 50);
        });
      };
      attempt();
    });
  }

  consume(chunk) {
    this.buffer += chunk;
    for (;;) {
      const newline = this.buffer.indexOf('\n');
      if (newline < 0) break;
      const line = this.buffer.slice(0, newline).trim();
      this.buffer = this.buffer.slice(newline + 1);
      if (!line) continue;
      try { this.handleMessage(JSON.parse(line)); } catch {}
    }
  }

  handleMessage(message) {
    if (message.request_id != null && this.pending.has(message.request_id)) {
      const pending = this.pending.get(message.request_id);
      this.pending.delete(message.request_id);
      if (message.error && message.error !== 'success') pending.reject(new Error(`mpv: ${message.error}`));
      else pending.resolve(message.data);
      return;
    }
    if (message.event === 'property-change') this.propertyChanged(message.name, message.data);
    else if (message.event === 'file-loaded') this.fileLoaded().catch((error) => this.fail(error.message));
    else if (message.event === 'end-file') this.endFile(message).catch((error) => this.fail(error.message));
  }

  propertyChanged(name, value, { emit = true } = {}) {
    if (name === 'time-pos' && Number.isFinite(value)) {
      this.state.position = value;
      if (this.state.ready && !this.state.loading) this.lastReadyPosition = value;
    }
    else if (name === 'duration') this.state.duration = Number(value) || this.state.duration;
    else if (name === 'pause') this.state.paused = Boolean(value);
    else if (name === 'volume') this.state.volume = Number(value) || 0;
    else if (name === 'mute') this.state.muted = Boolean(value);
    else if (name === 'audio-device-list' && Array.isArray(value)) {
      this.state.audioDevices = audioOutputs(value);
      if (!this.state.audioDevices.some(({ name }) => name === this.state.audioDevice)) {
        this.selectAudioOutput('auto').then(() => {
          this.emit('notice', 'Audio device disconnected. Using Windows default.');
        }).catch(() => this.emit('notice', 'Could not switch audio. Choose another output.'));
      }
    }
    else if (name === 'aid') this.state.audioId = value === false ? null : value;
    else if (name === 'sid') this.state.subtitleId = value === false ? null : value;
    else if (name === 'track-list') this.state.tracks = (value || []).map(safeTrack);
    else if (name === 'vo-configured') this.state.videoOutputConfigured = Boolean(value);
    else if (name === 'current-vo') this.state.videoOutput = value || '';
    else if (name === 'hwdec-current') this.state.hardwareDecoder = value || '';
    else if (name === 'container-fps') this.state.frameRate = Number(value) || 0;
    else if (name === 'video-params') {
      this.videoParams = value || null;
      this.state.sourceWidth = Number(value?.w || value?.dw) || 0;
      this.state.sourceHeight = Number(value?.h || value?.dh) || 0;
      this.refreshEnhancementLabel();
    }
    if (!emit) return;
    if (name === 'time-pos') this.scheduleStateEmit(PROGRESS_UPDATE_INTERVAL_MS);
    else this.scheduleStateEmit();
  }

  async fileLoaded() {
    await this.restoreTrackPreferences();
    if (this.closed) return;
    this.state.ready = true;
    this.state.loading = false;
    this.state.error = null;
    const position = this.fallbackPosition ?? (this.resumeApplied ? 0 : this.item.viewOffsetMs / 1000);
    this.fallbackPosition = null;
    this.resumeApplied = true;
    if (position > 0) await this.command(['seek', position, 'absolute+exact']);
    await this.command(['set_property', 'pause', false]);
    this.syncVideoBounds(this.window.getContentBounds(), true);
    await this.refreshProperties();
    if (this.closed || this.completed) return;
    await this.reportTimeline('playing').catch(() => {});
    this.emitState();
  }

  prepareNextEpisode() {
    if (this.item.kind !== 'episode' || !this.client.nextEpisode) return;
    this.nextLookup = this.client.nextEpisode(this.item).then((episode) => {
      this.nextEpisode = episode;
      return episode;
    }).catch(() => {
      this.nextLookup = null; // Retry a failed prefetch once at the end.
      return null;
    });
  }

  async endFile(message) {
    if (this.closed || this.completed) return;
    if (message.reason === 'error' && !this.fallbackUsed && this.hlsUrl) {
      this.fallbackUsed = true;
      this.fallbackPosition = this.lastReadyPosition ?? ((this.item.viewOffsetMs || 0) / 1000);
      this.state.directPlay = false;
      this.state.ready = false;
      this.state.loading = true;
      this.state.error = null;
      const causes = {
        'loading failed': 'The original stream could not be opened.',
        'unrecognized file format': 'The original container format was not recognized.',
        'no audio or video data played': 'The original stream produced no playable audio or video.',
      };
      this.state.conversionReason = ['Direct Play failed.', causes[message.file_error], 'Minova switched to Plex conversion.'].filter(Boolean).join(' ');
      this.state.tracks = [];
      this.state.audioId = null;
      this.state.subtitleId = null;
      this.state.frameRate = 0;
      this.state.hardwareDecoder = '';
      this.propertyChanged('video-params', null);
      this.emit('notice', 'Direct Play unavailable — Plex conversion started.');
      await this.loadMedia(this.hlsUrl);
      return;
    }
    if (message.reason === 'eof') {
      this.completed = true;
      clearInterval(this.timelineTimer);
      if (!this.nextLookup) this.prepareNextEpisode();
      // Neither Plex request should keep the idle video surface on screen.
      const synced = Promise.allSettled([
        this.client.setWatched(this.item.ratingKey, true),
        this.reportTimeline('stopped'),
      ]).then(([watched]) => watched.status === 'fulfilled');
      this.emit('ended', { synced, nextEpisode: this.nextEpisode, nextLookup: this.nextLookup });
      return;
    }
    if (message.reason === 'error') this.fail(`mpv could not play this item${message.file_error ? `: ${message.file_error}` : '.'}`);
  }

  observe() {
    return Promise.all(PLAYER_PROPERTIES.map((name, index) => this.command(['observe_property', index + 1, name])));
  }

  async refreshProperties() {
    const values = await Promise.all(PLAYER_PROPERTIES.map(async (name) => {
      try { return [name, await this.command(['get_property', name])]; }
      catch { return null; }
    }));
    for (const entry of values) {
      if (entry) this.propertyChanged(entry[0], entry[1], { emit: false });
    }
    this.emitState();
  }

  async restoreTrackPreferences() {
    const { audio, sub } = this.trackPreferences;
    if (!audio && !sub) return;
    const rawTracks = await this.command(['get_property', 'track-list']).catch(() => []);
    const tracks = Array.isArray(rawTracks) ? rawTracks.map(safeTrack) : [];
    for (const [type, property, preference] of [['audio', 'aid', audio], ['sub', 'sid', sub]]) {
      const match = matchRememberedTrack(tracks, type, preference);
      if (match || preference?.off) {
        await this.command(['set_property', property, match?.id ?? 'no']).catch(() => {});
      }
    }
  }

  async selectTrack(type, value) {
    const off = type === 'sub' && (value == null || value === 'no');
    const track = this.state.tracks.find((entry) => entry.type === type && String(entry.id) === String(value));
    if (!off && !track) return;
    await this.command(['set_property', type === 'audio' ? 'aid' : 'sid', off ? 'no' : track.id]);
    this.state[type === 'audio' ? 'audioId' : 'subtitleId'] = off ? null : track.id;
    if (this.item.kind === 'episode' && this.item.grandparentRatingKey) {
      const preference = off ? { off: true } : trackSignature(track);
      this.trackPreferences[type] = preference;
      this.emit('track-preference', type, preference);
    }
    this.emitState();
  }

  async refreshAudioOutputs() {
    const devices = await this.command(['get_property', 'audio-device-list']).catch(() => null);
    if (devices) this.propertyChanged('audio-device-list', devices);
  }

  async restoreAudioOutput() {
    if (this.preferredDevice === 'auto') return;
    await this.refreshAudioOutputs();
    await this.selectAudioOutput(this.preferredDevice).catch(() => this.emit('notice', 'Using Windows default audio.'));
  }

  async selectAudioOutput(name) {
    if (!this.state.audioDevices.some((device) => device.name === name)) {
      throw new Error('That audio device is no longer available.');
    }
    if (name === this.state.audioDevice) return;
    await this.command(['set_property', 'audio-device', name]);
    this.state.audioDevice = name;
    this.emitState();
  }

  playbackInfo() {
    if (this.state.directPlay || !this.client.conversionDecision) return Promise.resolve(this.snapshot());
    this.conversionInfo ||= this.client.conversionDecision(this.hlsUrl || this.directUrl).catch(() => null);
    return this.conversionInfo.then((decision) => {
      if (decision && !this.closed) {
        this.state.streamDecision = decision;
        this.emitState();
      }
      return this.snapshot();
    });
  }

  command(command) {
    if (!this.socket || this.socket.destroyed) return Promise.reject(new Error('Native player is not connected.'));
    const requestId = this.requestId++;
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => {
        this.pending.delete(requestId);
        reject(new Error(`mpv command timed out: ${command[0]}`));
      }, 5000);
      this.pending.set(requestId, {
        resolve: (value) => { clearTimeout(timeout); resolve(value); },
        reject: (error) => { clearTimeout(timeout); reject(error); },
      });
      this.socket.write(`${JSON.stringify({ command, request_id: requestId })}\n`);
    });
  }

  async execute(action, value) {
    if (action === 'toggle-pause') {
      this.state.paused = !this.state.paused;
      this.emitState();
      await this.command(['cycle', 'pause']);
    }
    else if (action === 'seek-relative') {
      const offset = Number(value) || 0;
      this.state.position = Math.max(0, Math.min(this.state.duration || Number.POSITIVE_INFINITY, this.state.position + offset));
      this.emitState();
      await this.command(['seek', offset, 'relative+keyframes']);
    }
    else if (action === 'seek-absolute') {
      const position = Math.max(0, Number(value) || 0);
      this.state.position = Math.min(this.state.duration || Number.POSITIVE_INFINITY, position);
      this.emitState();
      await this.command(['seek', position, 'absolute+exact']);
    }
    else if (action === 'volume') {
      this.state.volume = clampVolume(value, 0);
      this.emitState();
      await this.command(['set_property', 'volume', this.state.volume]);
    }
    else if (action === 'mute') {
      this.state.muted = !this.state.muted;
      this.emitState();
      await this.command(['cycle', 'mute']);
    }
    else if (action === 'audio-outputs') await this.refreshAudioOutputs();
    else if (action === 'audio-output') await this.selectAudioOutput(value);
    else if (action === 'audio') await this.selectTrack('audio', value);
    else if (action === 'subtitle') await this.selectTrack('sub', value);
    else if (action === 'enhancement') await this.applyEnhancement(String(value));
    else if (action === 'shadow-detail') await this.applyShadowDetail(String(value));
    else if (action === 'resync') await this.command(['seek', 0, 'relative+exact']);
    return this.snapshot();
  }

  async applyEnhancement(mode) {
    this.enhancement = ENHANCEMENT_MODES.includes(mode) ? mode : 'balanced';
    this.state.enhancement = this.enhancement;
    await this.applyShaders();
    const neural = this.enhancement === 'high' || this.enhancement === 'ultra';
    const enabled = this.enhancement !== 'off' && (!this.state.sourceHeight || this.state.sourceHeight <= 1080);
    await this.command(['set_property', 'scale', enabled ? 'ewa_lanczossharp' : 'bilinear']);
    await this.command(['set_property', 'cscale', enabled ? 'ewa_lanczossharp' : 'bilinear']);
    await this.command(['set_property', 'dscale', neural ? 'ewa_lanczossharp' : enabled ? 'mitchell' : 'bilinear']);
    await this.command(['set_property', 'sigmoid-upscaling', enabled ? 'yes' : 'no']);
    await this.command(['set_property', 'deband', enabled ? 'yes' : 'no']);
    this.refreshEnhancementLabel();
    this.emitState();
  }

  async applyShadowDetail(mode) {
    this.shadowDetail = SHADOW_DETAIL_MODES.includes(mode) ? mode : 'off';
    this.state.shadowDetail = this.shadowDetail;
    await this.applyShaders();
    this.emitState();
  }

  async applyShaders() {
    await this.command(['change-list', 'glsl-shaders', 'clr', '']);
    const neural = this.enhancement === 'high' || this.enhancement === 'ultra';
    const shader = this.enhancement === 'ultra' ? 'ArtCNN_C4F32.glsl' : neural ? 'ArtCNN_C4F16.glsl' : null;
    if (shader) {
      const shaderPath = resourcePath('vendor', 'shaders', shader);
      if (fs.existsSync(shaderPath)) await this.command(['change-list', 'glsl-shaders', 'append', shaderPath]);
      else this.enhancement = 'balanced';
    }
    if (this.shadowDetail !== 'off') {
      const shadowShader = resourcePath('vendor', 'shaders', `ShadowDetail_${this.shadowDetail}.glsl`);
      if (fs.existsSync(shadowShader)) await this.command(['change-list', 'glsl-shaders', 'append', shadowShader]);
      else {
        this.shadowDetail = 'off';
        this.state.shadowDetail = 'off';
      }
    }
  }

  refreshEnhancementLabel() {
    const height = this.state.sourceHeight;
    const active = this.enhancement !== 'off' && (!height || height <= 1080);
    this.state.enhancementActive = active;
    const label = { off: 'Off', balanced: 'GPU Balanced', high: 'ArtCNN High', ultra: 'ArtCNN Ultra' }[this.enhancement];
    this.state.enhancementLabel = !active && height > 1080
      ? `Native ${height}p · enhancement bypassed`
      : `${label}${height ? ` · ${height}p source` : ''}`;
  }

  async reportTimeline(state) {
    const playbackState = state || (this.state.paused ? 'paused' : 'playing');
    await this.client.timeline(this.item, playbackState, this.state.position * 1000);
  }

  async handoff() {
    await this.command(['set_property', 'pause', true]);
    this.state.paused = true;
    try {
      this.propertyChanged('time-pos', await this.command(['get_property', 'time-pos']), { emit: false });
    } catch {}
    this.emitState();
    await this.reportTimeline('paused');
    this.handoffCommitted = true;
    return this.snapshot();
  }

  snapshot() {
    return {
      ...this.state,
      streamWidth: Number(this.videoParams?.w) || 0,
      streamHeight: Number(this.videoParams?.h) || 0,
      videoSignal: videoSignal(this.videoParams, this.state.tracks),
      tracks: this.state.tracks.map((track) => ({ ...track })),
      markers: this.state.markers.map((marker) => ({ ...marker })),
    };
  }

  scheduleStateEmit(minimumIntervalMs = 0) {
    if (this.stateEmitTimer || this.closed) return;
    const elapsed = Date.now() - this.lastStateEmitAt;
    const delay = Math.max(0, minimumIntervalMs - elapsed);
    this.stateEmitTimer = setTimeout(() => {
      this.stateEmitTimer = null;
      this.emitState();
    }, delay);
    this.stateEmitTimer.unref?.();
  }

  emitState() {
    if (this.stateEmitTimer) clearTimeout(this.stateEmitTimer);
    this.stateEmitTimer = null;
    this.lastStateEmitAt = Date.now();
    this.emit('state', this.snapshot());
  }

  fail(message) {
    this.state.loading = false;
    this.state.error = message || 'Native playback failed.';
    this.emitState();
    this.emit('error-state', this.state.error);
  }

  async close() {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.timelineTimer);
    clearTimeout(this.stateEmitTimer);
    const bridge = this.windowBridge;
    if (bridge?.stdin && !bridge.stdin.destroyed && !bridge.stdin.writableEnded) {
      try { bridge.stdin.end('hide\nquit\n', () => {}); } catch {}
    }
    const stopped = !this.handoffCommitted && !this.completed
      ? this.reportTimeline('stopped').catch(() => {}) : null;
    if (this.socket && !this.socket.destroyed) {
      try { this.socket.write(`${JSON.stringify({ command: ['quit'] })}\n`); } catch {}
      this.socket.destroy();
    }
    if (bridge && bridge.exitCode == null) {
      const forceClose = setTimeout(() => { if (bridge.exitCode == null) bridge.kill(); }, 1000);
      forceClose.unref();
    }
    for (const pending of this.pending.values()) pending.reject(new Error('Native player closed.'));
    this.pending.clear();
    await stopped;
  }
}

module.exports = {
  NativeMpvPlayer, ENHANCEMENT_MODES, SHADOW_DETAIL_MODES, MAX_VOLUME,
  clampVolume, playbackPreferenceKey, mediaUrl, nativeWindowId, resourcePath,
};
