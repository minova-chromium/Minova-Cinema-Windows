const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const root = path.join(__dirname, '..');
const read = (file) => fs.readFileSync(path.join(root, file), 'utf8');

test('ships stable and experimental renderers in one application', () => {
  const stable = read('src/index.html');
  const experimental = read('src/index-experimental.html');

  assert.match(stable, /styles\.css/);
  assert.match(stable, /app\.js/);
  assert.doesNotMatch(stable, /experimental/i);
  assert.match(experimental, /styles-experimental\.css/);
  assert.match(experimental, /app-experimental\.js/);
});

test('persists the selected interface and reloads only the renderer', () => {
  const main = read('src/main.cjs');
  const preload = read('src/preload.cjs');

  assert.match(main, /stored\.uiMode === 'experimental'/);
  assert.match(main, /ipcMain\.handle\('ui:set-mode'/);
  assert.match(main, /loadSelectedRenderer\(\)/);
  assert.match(preload, /setUiMode: \(mode\) => ipcRenderer\.invoke\('ui:set-mode', mode\)/);
});

test('both interfaces expose the Stable and Experimental UI setting', () => {
  for (const file of ['src/app.js', 'src/app-experimental.js']) {
    const renderer = read(file);
    assert.match(renderer, /id="ui-mode"/);
    assert.match(renderer, />Stable UI</);
    assert.match(renderer, />Experimental UI</);
    assert.match(renderer, /window\.minova\.setUiMode\(mode\)/);
  }
});

test('experimental portrait shelves keep every poster card at one fixed width', () => {
  const styles = read('src/styles-experimental.css');
  const renderer = read('src/app-experimental.js');

  assert.match(styles, /\.cinematic-poster-card\.media-card\s*\{[^}]*width:\s*clamp\(150px,\s*12\.2vw,\s*196px\);[^}]*min-width:\s*0;[^}]*max-width:\s*clamp\(150px,\s*12\.2vw,\s*196px\);/s);
  assert.match(styles, /\.cinematic-poster-art\s*\{[^}]*aspect-ratio:\s*2\s*\/\s*3;/s);
  assert.match(styles, /\.cinematic-poster-art\s*>\s*img\s*\{[^}]*width:\s*100%;[^}]*height:\s*100%;[^}]*object-fit:\s*cover;/s);
  assert.match(renderer, /Long movie and show names cannot widen portrait shelf cards/);
});
