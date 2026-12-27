const test = require('node:test');
const assert = require('node:assert/strict');
const { NativeMpvPlayer } = require('../src/native-player.cjs');
const { PlexClient } = require('../src/plex.cjs');

const item = { kind: 'episode', ratingKey: '21', parentRatingKey: '2', grandparentRatingKey: 'show', seasonNumber: 2, episodeNumber: 1 };
const next = { ...item, ratingKey: '22', episodeNumber: 2 };
const output = { name: 'wasapi/one', description: 'Headphones' };

test('one finished episode releases the player before slow Plex requests resolve', async () => {
  const pending = Promise.withResolvers();
  const calls = [];
  const client = {
    nextEpisode: async () => { calls.push('next'); return next; },
    setWatched: async () => { calls.push('watched'); await pending.promise; },
    timeline: async (_, status) => { calls.push(status); await pending.promise; },
  };
  const player = new NativeMpvPlayer({ item, client });
  player.prepareNextEpisode();
  await player.nextLookup;
  const results = [];
  player.on('ended', (result) => results.push(result));
  await player.endFile({ reason: 'eof' });
  await player.endFile({ reason: 'eof' });
  await player.close();
  assert.equal(results.length, 1);
  assert.equal(results[0].nextEpisode, next);
  assert.deepEqual(calls, ['next', 'watched', 'stopped']);
  pending.resolve();
  assert.equal(await results[0].synced, true);
});

test('an unfinished lookup stays available after shutdown even if watched sync fails', async () => {
  const pending = Promise.withResolvers();
  const client = {
    nextEpisode: () => pending.promise,
    setWatched: async () => { throw new Error('offline'); },
    timeline: async () => {},
  };
  const player = new NativeMpvPlayer({ item, client });
  let result;
  player.on('ended', (event) => { result = event; });
  await player.endFile({ reason: 'eof' });
  await player.close();
  assert.equal(result.nextEpisode, undefined);
  assert.equal(await result.synced, false);
  pending.resolve(next);
  assert.equal(await result.nextLookup, next);
});

test('next episode reads only the needed seasons, including gaps and the series finale', async () => {
  const plex = new PlexClient('http://localhost:32400', 'test');
  const requests = [];
  const later = { ...item, ratingKey: '41', parentRatingKey: '4', seasonNumber: 4 };
  const data = {
    show: [4, 1, 3, 2].map((n) => ({ kind: 'season', seasonNumber: n, ratingKey: String(n) })),
    2: [next, item], 3: [], 4: [later],
  };
  plex.children = async (key) => { requests.push(key); return data[key]; };
  assert.equal(await plex.nextEpisode(item), next);
  assert.deepEqual(requests.splice(0), ['2']);
  assert.equal(await plex.nextEpisode(next), later);
  assert.deepEqual(requests.splice(0), ['2', 'show', '3', '4']);
  assert.equal(await plex.nextEpisode(later), null);
  assert.equal(await plex.nextEpisode({ ...item, parentRatingKey: null }), next);
});

test('device changes preserve playback and tracks, reject unknown devices and fall back on unplug', async () => {
  const commands = [];
  const player = new NativeMpvPlayer({ item, client: {}, audioDevice: output.name });
  player.command = async (cmd) => {
    commands.push(cmd);
    if (cmd[0] === 'get_property') return [{ name: 'auto' }, output, output, { name: 'null' }];
  };
  player.propertyChanged('aid', 7);
  await player.restoreAudioOutput();
  assert.deepEqual(player.snapshot().audioDevices.map((device) => device.name), ['auto', output.name]);
  assert.equal(player.snapshot().audioDevice, output.name);
  await assert.rejects(player.execute('audio-output', 'wasapi/missing'), /no longer available/);
  player.propertyChanged('audio-device-list', []);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(player.snapshot().audioDevice, 'auto');
  assert.equal(player.snapshot().audioId, 7);
  assert.equal(player.snapshot().paused, false);
  assert.deepEqual(commands, [
    ['get_property', 'audio-device-list'],
    ['set_property', 'audio-device', output.name],
    ['set_property', 'audio-device', 'auto'],
  ]);
});

test('missing or rejected output does not block playback or replace the active selection', async () => {
  const player = new NativeMpvPlayer({ item, client: {}, audioDevice: output.name });
  player.command = async () => { throw new Error('rejected'); };
  await player.restoreAudioOutput();
  player.propertyChanged('audio-device-list', [output]);
  await assert.rejects(player.execute('audio-output', output.name), /rejected/);
  assert.equal(player.snapshot().audioDevice, 'auto');
});
