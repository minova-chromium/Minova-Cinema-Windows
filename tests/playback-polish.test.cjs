const test = require('node:test');
const assert = require('node:assert/strict');
const { createServer } = require('node:http');
const { NativeMpvPlayer } = require('../src/native-player.cjs');
const { matchRememberedTrack, trackSignature } = require('../src/playback-tracks.cjs');
const { PlexClient, mapMetadata } = require('../src/plex.cjs');

test('remembered tracks follow language and role across reordered episodes', () => {
  const preference = trackSignature({ language: 'eng', forced: true, codec: 'subrip' });
  const tracks = [
    { type: 'sub', id: 5, language: 'en', name: 'English SDH', codec: 'subrip' },
    { type: 'sub', id: 7, language: 'en', name: 'English Forced', codec: 'ass' },
    { type: 'sub', id: 2, language: 'de', forced: true, codec: 'subrip' },
  ];
  assert.equal(matchRememberedTrack(tracks, 'sub', preference)?.id, 7);
  assert.equal(matchRememberedTrack(tracks.filter((track) => track.id !== 7), 'sub', preference), null);
});

test('player saves explicit choices only after mpv accepts them and restores Off', async () => {
  const player = new NativeMpvPlayer({
    window: {}, client: {}, item: { ratingKey: '2', grandparentRatingKey: '1', kind: 'episode' },
    trackPreferences: { audio: { language: 'en', role: 'regular' } },
  });
  const audio = { type: 'audio', id: 4, title: 'English', lang: 'eng', codec: 'aac' };
  const changes = [];
  player.on('track-preference', (type, choice) => changes.push([type, choice]));
  player.command = async (command) => {
    if (command[0] === 'get_property') return [audio];
    if (command[1] === 'aid') throw new Error('Rejected');
  };
  player.propertyChanged('track-list', [audio], { emit: false });
  await assert.rejects(player.execute('audio', 4), /Rejected/);
  assert.deepEqual(changes, []);
  await player.execute('subtitle', 'no');
  assert.deepEqual(changes, [['sub', { off: true }]]);
  const commands = [];
  player.command = async (command) => {
    commands.push(command);
    if (command[0] === 'get_property') return [{ ...audio, id: 12 }];
  };
  await player.restoreTrackPreferences();
  assert.deepEqual(commands.slice(1), [['set_property', 'aid', 12], ['set_property', 'sid', 'no']]);
});

test('fallback reports why it happened and resumes from the actual playback position', async () => {
  const player = new NativeMpvPlayer({
    window: { getContentBounds: () => ({}) }, client: { timeline: async () => {} },
    item: { viewOffsetMs: 120000, technical: { width: 3840 } }, hlsUrl: 'http://example.test/stream',
  });
  const commands = [];
  player.command = async (command) => { commands.push(command); };
  player.syncVideoBounds = () => {};
  player.refreshProperties = async () => {};
  player.state.ready = true;
  player.state.loading = false;
  player.propertyChanged('time-pos', 145, { emit: false });
  player.propertyChanged('video-params', { w: 3840, h: 2160, gamma: 'pq' }, { emit: false });
  assert.equal(player.snapshot().videoSignal, 'PQ HDR');
  await player.endFile({ reason: 'error' });
  assert.equal(player.snapshot().streamWidth, 0);
  assert.match(player.snapshot().conversionReason, /Direct Play failed/);
  await player.fileLoaded();
  assert.deepEqual(commands[1], ['seek', 145, 'absolute+exact']);
});

test('Plex thumbnail and conversion requests use the documented part and session endpoints', async (t) => {
  const calls = [];
  const server = createServer((request, response) => {
    calls.push(request.url);
    assert.equal(request.headers['x-plex-token'], 'local-test');
    if (request.url === '/library/parts/23/indexes/sd/4000') {
      response.writeHead(200, { 'Content-Type': 'image/jpeg' });
      response.end(Buffer.from([0xff, 0xd8, 0xff, 0xd9]));
    } else if (request.url === '/video/:/transcode/universal/decision?session=test') {
      response.writeHead(200, { 'Content-Type': 'application/json' });
      response.end(JSON.stringify({ MediaContainer: { Metadata: [{ Media: [{ Part: [{ decision: 'transcode' }] }] }] } }));
    } else {
      response.writeHead(404);
      response.end();
    }
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => new Promise((resolve) => server.close(resolve)));
  const origin = `http://127.0.0.1:${server.address().port}`;
  const client = new PlexClient(origin, 'local-test');
  const item = mapMetadata({ type: 'movie', duration: 6000, Media: [{ Part: [{ id: 23, key: '/file', indexes: 'sd' }] }] });
  assert.deepEqual(await client.previewThumbnail(item, 6000), { image: 'data:image/jpeg;base64,/9j/2Q==' });
  assert.deepEqual(await client.previewThumbnail(item, 0), { unavailable: true });
  assert.equal(await client.previewThumbnail({ playback: { partId: 23 } }, 5000), null);
  assert.equal(await client.conversionDecision(origin + '/video/:/transcode/universal/start.m3u8?session=test'), 'transcode');
  assert.equal(calls.length, 3);
});
