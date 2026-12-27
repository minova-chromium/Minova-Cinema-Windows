const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const { EventEmitter } = require('node:events');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createUpgrade } = require('../src/rust-upgrade.cjs');

const payload = Buffer.from('small fake binary');
const pin = () => crypto.createHash('sha256').update(payload).digest('hex');
const setupUrl = 'https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.0/Minova-Cinema-Desktop-2.0.0-Setup.exe';

function fixture(t) {
  const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'minova-bridge-'));
  t.after(() => fs.rmSync(tempDir, { recursive: true, force: true }));
  let settings = { volume: 95 };
  const ctx = { launches: [], requests: [], states: [], quit: 0 };
  const defaults = {
    enabled: true, currentVersion: '1.1.6', tempDir, pin,
    playing: () => false,
    read: () => settings,
    write: value => { settings = value; },
    notify: state => ctx.states.push(state),
    request: async (url, opts) => {
      ctx.requests.push(url.href);
      assert.equal(opts.redirect, 'manual');
      return new Response(payload, { headers: { 'Content-Length': payload.length } });
    },
    launch: (file, args, opts) => {
      const child = new EventEmitter();
      child.unref = () => {};
      ctx.launches.push({ file, args, opts });
      setImmediate(() => child.emit('spawn'));
      return child;
    },
    quit: () => { ctx.quit++; },
  };
  return Object.assign(ctx, {
    tempDir, read: defaults.read, request: defaults.request,
    start: overrides => createUpgrade({ ...defaults, ...overrides }),
  });
}

test('defer is session-only, declining persists, and review never clears a decline or checks online', async t => {
  const f = fixture(t);
  const a = f.start();
  assert.equal(a.state().status, 'offer');
  assert.equal(a.dismiss(false).status, 'deferred');
  await a.install();
  const b = f.start();
  assert.equal(b.state().status, 'offer');
  assert.equal(b.dismiss(true).status, 'declined');
  assert.deepEqual(f.read(), { volume: 95, stayOnElectron: true });
  const c = f.start();
  assert.equal(c.state().status, 'declined');
  await c.install();
  assert.equal(c.review().status, 'offer');
  assert.equal(c.dismiss(false).status, 'declined');
  assert.equal(f.start().state().status, 'declined');
  assert.deepEqual(f.requests, []);
  assert.deepEqual(f.launches, []);
});

test('only explicit consent can start the verified, non-silent installer, once', async t => {
  const f = fixture(t);
  const a = f.start();
  a.dismiss(true);
  a.review();
  assert.equal(a.state().availableVersion, '2.0.0');
  await Promise.all([a.install(), a.install()]);
  assert.deepEqual(f.requests, [setupUrl]);
  assert.equal(f.launches.length, 1);
  const { file, args, opts } = f.launches[0];
  assert.equal(path.dirname(path.dirname(file)), f.tempDir);
  assert.equal(path.basename(file), path.basename(setupUrl));
  assert.deepEqual(fs.readFileSync(file), payload);
  assert.deepEqual(args, ['--updated']);
  assert.equal(opts.detached, true);
  assert.deepEqual(f.states.slice(-2).map(s => s.status), ['verifying', 'launching']);
  assert.equal(f.quit, 1);
});

test('unavailable, tampered, truncated or redirected downloads and missing pins never launch setup', async t => {
  const f = fixture(t);
  const redirect = location => new Response(null, { status: 302, headers: { location } });
  for (const overrides of [
    { pin: () => undefined },
    { pin: () => { throw new Error('missing'); } },
    { request: async () => new Response('wrong content') },
    { request: async () => new Response(payload, { headers: { 'Content-Length': 3580 } }) },
    { request: async () => new Response(null, { status: 404 }) },
    { request: async () => redirect('http://github.com/unsafe') },
    { request: async () => redirect('https://github.com.example.com/unsafe') },
  ]) {
    const a = f.start(overrides);
    assert.equal((await a.install()).status, 'error');
    assert.deepEqual(fs.readdirSync(f.tempDir), []);
  }
  assert.equal(f.quit, 0);
  assert.equal(f.launches.length, 0);
});

test('accepts GitHub asset redirects but stays open if Windows fails to spawn setup', async t => {
  const f = fixture(t);
  const asset = 'https://release-assets.githubusercontent.com/download';
  const a = f.start({
    request: async url => url.href === setupUrl
      ? new Response(null, { status: 302, headers: { location: asset } })
      : f.request(url, { redirect: 'manual' }),
    launch: () => {
      const child = new EventEmitter();
      setImmediate(() => child.emit('error', new Error('blocked')));
      return child;
    },
  });
  const state = await a.install();
  assert.equal(state.status, 'error');
  assert.match(state.message, /Windows/);
  assert.deepEqual(f.requests, [asset]);
  assert.equal(f.quit, 0);
  assert.deepEqual(fs.readdirSync(f.tempDir), []);
});

test('playback, cancellation and non-production builds always prevent launch', async t => {
  const f = fixture(t);
  for (const options of [{ enabled: false }, { enabled: false, preview: 'qa' }, { playing: () => true }]) {
    const a = f.start(options);
    a.review();
    await a.install();
  }
  assert.equal(f.requests.length, 0);
  let active = false;
  const a = f.start({ playing: () => active, notify: s => { if (s.status === 'verifying') active = true; } });
  assert.equal((await a.install()).status, 'error');
  const b = f.start();
  const job = b.install();
  assert.equal(b.busy(), true);
  b.dismiss(false);
  assert.equal((await job).status, 'deferred');
  assert.equal(b.busy(), false);
  assert.equal(f.launches.length, 0);
  assert.equal(f.quit, 0);
  assert.deepEqual(fs.readdirSync(f.tempDir), []);
});

test('QA choices are isolated, and a failed decline never starts setup', async t => {
  const f = fixture(t);
  const preview = f.start({ enabled: false, preview: 'qa' });
  preview.review();
  assert.equal(preview.dismiss(true).status, 'declined');
  assert.deepEqual(f.read(), { volume: 95 });
  const broken = f.start({ write: () => { throw new Error('disk full'); } });
  assert.equal(broken.dismiss(true).status, 'error');
  assert.equal(broken.dismiss(false).status, 'deferred');
  assert.deepEqual(f.requests, []);
  assert.deepEqual(f.launches, []);
});
