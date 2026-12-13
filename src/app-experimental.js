const appRoot = document.getElementById('app');
const toastNode = document.getElementById('toast');

const state = {
  config: null,
  catalog: null,
  loading: true,
  error: null,
  tab: 'home',
  layout: 'rows',
  genre: null,
  hero: null,
  cinematicHeroKey: null,
  route: { type: 'browse' },
  routeStack: [],
  search: '',
  searchFilter: 'all',
  watchlistFilter: 'all',
  hls: null,
  timelineTimer: null,
  catalogSyncedAt: 0,
  syncing: false,
  manualSetup: false,
  plexSignIn: { status: 'idle', code: '', authorizationUrl: '', servers: [], error: null },
  update: { status: 'idle', currentVersion: '', availableVersion: null, progress: 0, message: 'Automatic update checks are enabled.' },
};
let dismissedUpdateVersion = null;
let nextUpTimer = null;
let seasonSelectionRequest = 0;

const tabs = [
  ['home', 'Home'], ['movies', 'Movies'], ['series', 'Series'],
  ['collections', 'Collections'], ['watchlist', 'Watchlist'], ['search', '⌕'],
];

function esc(value) {
  return String(value ?? '').replace(/[&<>'"]/g, (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', "'": '&#39;', '"': '&quot;' })[char]);
}

function base64Url(value) {
  const bytes = new TextEncoder().encode(value);
  let binary = '';
  bytes.forEach((byte) => { binary += String.fromCharCode(byte); });
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function art(path) {
  const builtInAssets = {
    'asset:minova-symbol-color.png': '../assets/minova-symbol-color.png',
    'asset:minova-cinema-wordmark.png': '../assets/minova-cinema-wordmark.png',
    'asset:demo-cosmos.svg': '../assets/demo-cosmos.svg',
    'asset:demo-storm.svg': '../assets/demo-storm.svg',
    'asset:demo-aurora.svg': '../assets/demo-aurora.svg',
    'asset:demo-sun.svg': '../assets/demo-sun.svg',
  };
  return builtInAssets[path] || (path ? `minova-plex://media/${base64Url(path)}` : '');
}

function formatTime(ms) {
  if (!ms) return '';
  const minutes = Math.round(ms / 60000);
  return minutes >= 60 ? `${Math.floor(minutes / 60)}h ${minutes % 60 ? `${minutes % 60}m` : ''}`.trim() : `${minutes} min`;
}

function formatBytes(bytes) {
  const value = Math.max(0, Number(bytes) || 0);
  return value < 1024 * 1024 ? `${Math.round(value / 1024)} KB` : `${(value / (1024 * 1024)).toFixed(value < 10 * 1024 * 1024 ? 1 : 0)} MB`;
}

function formatClock(secondsValue) {
  const seconds = Math.max(0, Math.floor(Number(secondsValue) || 0));
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const remainder = seconds % 60;
  return hours
    ? `${hours}:${String(minutes).padStart(2, '0')}:${String(remainder).padStart(2, '0')}`
    : `${minutes}:${String(remainder).padStart(2, '0')}`;
}

function metadata(item) {
  return [item?.year, item?.contentRating, item?.durationMs ? formatTime(item.durationMs) : null].filter(Boolean).join('  •  ');
}

function timeLeft(item) {
  const remaining = Math.max(0, (item.durationMs || 0) - (item.viewOffsetMs || 0));
  return remaining ? `${formatTime(remaining)} left` : item.secondaryTitle || metadata(item);
}

function showToast(message, duration = 2600) {
  toastNode.textContent = message;
  toastNode.classList.add('show');
  clearTimeout(showToast.timer);
  showToast.timer = setTimeout(() => toastNode.classList.remove('show'), duration);
}

function errorMessage(error) {
  return (error?.message || String(error || 'Something went wrong.'))
    .replace(/^Error invoking remote method '[^']+':\s*/i, '')
    .replace(/^(?:Error|TypeError):\s*/i, '');
}

function updateButtonLabel() {
  if (state.update?.status === 'checking') return 'Checking…';
  if (state.update?.status === 'downloading') return `Downloading… ${state.update.progress || 0}%`;
  return 'Check for updates';
}

function refreshUpdateDialog() {
  const dialog = document.getElementById('update-dialog');
  if (!dialog) return;
  const status = state.update || {};
  const shouldShow = ['available', 'downloading', 'downloaded'].includes(status.status)
    && (status.status === 'downloading' || status.availableVersion !== dismissedUpdateVersion);
  const wasHidden = dialog.hidden;
  dialog.hidden = !shouldShow;
  if (!shouldShow) return;
  const title = document.getElementById('update-dialog-title');
  const message = document.getElementById('update-dialog-message');
  const version = document.getElementById('update-dialog-version');
  const progress = dialog.querySelector('.update-dialog-progress');
  const progressBar = progress.querySelector('span');
  const dismiss = dialog.querySelector('[data-action="dismiss-update"]');
  const install = dialog.querySelector('[data-action="install-update"]');
  if (status.status === 'available') {
    title.textContent = 'A new version is available';
    message.textContent = 'Update directly from the official Minova Cinema GitHub release. Your Plex connection and preferences stay in place.';
    install.textContent = 'Update'; install.disabled = false; dismiss.hidden = false; progress.hidden = true;
  } else if (status.status === 'downloading') {
    title.textContent = 'Updating Minova Cinema';
    message.textContent = 'The update is downloading securely. The app will restart automatically when it is ready.';
    install.textContent = `Downloading ${status.progress || 0}%`; install.disabled = true; dismiss.hidden = true; progress.hidden = false;
    progressBar.style.width = `${status.progress || 0}%`;
  } else {
    title.textContent = 'Update ready to install';
    message.textContent = 'Restart Minova Cinema to finish installing the update.';
    install.textContent = 'Update & restart'; install.disabled = false; dismiss.hidden = false; progress.hidden = true;
  }
  version.textContent = `Version ${status.availableVersion || '—'} · currently ${status.currentVersion || '—'}`;
  if (wasHidden) setTimeout(() => install.focus(), 0);
}

function refreshUpdateCard() {
  const card = document.querySelector('.update-card');
  if (!card) return;
  const status = state.update || {};
  const message = card.querySelector('[data-update-message]');
  const version = card.querySelector('[data-update-version]');
  const progress = card.querySelector('.update-progress');
  const progressBar = card.querySelector('.update-progress span');
  const check = card.querySelector('[data-action="check-update"]');
  const install = card.querySelector('[data-action="install-update"]');
  if (message) message.textContent = status.message || 'Automatic update checks are enabled.';
  if (version) version.textContent = `Installed version ${status.currentVersion || '—'} · Updates from GitHub Releases`;
  if (progress) progress.hidden = status.status !== 'downloading';
  if (progressBar) progressBar.style.width = `${status.progress || 0}%`;
  if (check) {
    check.textContent = updateButtonLabel();
    check.disabled = ['checking', 'downloading'].includes(status.status);
  }
  if (install) {
    install.hidden = !['available', 'downloaded'].includes(status.status);
    install.textContent = status.status === 'available' ? 'Update now' : 'Install and restart';
  }
}

function logoMarkup(size = 'full') {
  return `<div class="brand-lockup ${size}"><img class="cinema-lockup" src="../assets/minova-cinema-wordmark.png" alt="Minova Cinema"></div>`;
}

function placeholderArt() {
  return `<span class="placeholder-art"><img src="../assets/minova-symbol-color.png" alt=""></span>`;
}

function card(item, { landscape = false, collection = false, alpha = null } = {}) {
  if (collection) return collectionCard(item);
  const imagePath = landscape ? item.backdropPath || item.posterPath : item.posterPath || item.backdropPath;
  const subtitle = item.progress > 0 ? timeLeft(item) : item.secondaryTitle || metadata(item);
  return `<button class="media-card${landscape ? ' landscape' : ''}" data-action="open" data-key="${esc(item.ratingKey)}" data-focus-key="${esc(item.ratingKey)}" ${alpha ? `data-alpha-start="${alpha}"` : ''} aria-label="${esc(item.title)}">
    ${imagePath ? `<img src="${art(imagePath)}" alt="" loading="lazy">` : placeholderArt()}
    ${item.isWatched ? '<span class="badge">✓</span>' : ''}
    <span class="card-overlay"><span class="card-title">${esc(item.title)}</span><span class="card-subtitle">${esc(subtitle)}</span></span>
    ${item.progress > 0 && item.progress < .98 ? `<span class="progress"><span style="width:${Math.round(item.progress * 100)}%"></span></span>` : ''}
  </button>`;
}

function collectionCard(item) {
  const subtitle = `${item.childCount ?? 0} ${item.childCount === 1 ? 'title' : 'titles'}${item.libraryTitle ? `  •  ${item.libraryTitle}` : ''}`;
  return `<button class="media-card collection-card" data-action="collection" data-key="${esc(item.ratingKey)}" data-focus-key="${esc(item.ratingKey)}" aria-label="${esc(item.title)}">
    <span class="collection-art">${item.posterPath ? `<img src="${art(item.posterPath)}" alt="${esc(item.title)} collection poster" loading="lazy">` : placeholderArt()}</span>
    <span class="collection-meta"><span class="collection-title">${esc(item.title)}</span><span class="collection-subtitle">${esc(subtitle)}</span></span>
  </button>`;
}

function header() {
  const showLayout = state.route.type === 'browse' && ['movies', 'series', 'watchlist'].includes(state.tab);
  const layoutLabel = state.layout === 'rows' ? 'Switch to grid view' : 'Switch to row view';
  const primaryTabs = tabs.filter(([id]) => id !== 'search');
  return `<header class="topbar">
    <div class="top-brand">${logoMarkup('compact')}</div>
    <nav class="nav" aria-label="Main navigation">
      <div class="nav-primary">${primaryTabs.map(([id, label]) => `<button class="nav-button ${state.tab === id ? 'active' : ''}" data-action="tab" data-tab="${id}" aria-label="${label}">${label}</button>`).join('')}</div>
      <div class="nav-tools" aria-label="View and application tools">
        <button class="nav-button nav-icon ${state.tab === 'search' ? 'active' : ''}" data-action="tab" data-tab="search" aria-label="Search" title="Search (Ctrl+F)">⌕</button>
        ${showLayout ? `<button class="nav-button nav-icon layout-button" data-action="layout" aria-label="${layoutLabel}" title="${layoutLabel}">${state.layout === 'rows' ? '▦' : '☰'}</button>` : ''}
        <button class="nav-button nav-icon ${state.route.type === 'settings' ? 'active' : ''}" data-action="settings" aria-label="Settings">⚙</button>
      </div>
    </nav>
  </header>`;
}

function heroMarkup(item, index = 0, count = 0) {
  if (!item) return '<div class="hero"></div>';
  return `<section class="hero"><div class="hero-copy">
    <div class="carousel-kicker">${Array.from({ length: Math.min(count, 10) }, (_, i) => `<span class="dot ${i === index ? 'active' : ''}"></span>`).join('')}<span class="keyboard-hint">← → Browse  ·  ↓ Shelves</span></div>
    <h1 id="hero-title">${esc(item.title)}</h1>
    <p class="meta" id="hero-meta">${esc(metadata(item))}</p>
    <p class="summary" id="hero-summary">${esc(item.summary || item.tagline || '')}</p>
    <div class="actions">
      ${item.kind !== 'show' ? `<button class="primary" data-action="play" data-key="${esc(item.ratingKey)}">▶ &nbsp;${item.progress > 0 ? 'Resume' : 'Play'}</button>` : ''}
      <button class="secondary" data-action="open" data-key="${esc(item.ratingKey)}">More info</button>
    </div>
  </div></section>`;
}

function shelf(title, items, landscape = false) {
  if (!items?.length) return '';
  const visibleItems = items.slice(0, 80);
  return `<section class="section"${title === 'Continue Watching' ? ' data-continue-watching' : ''}><div class="section-heading"><div class="section-heading-copy"><h2 class="section-title">${esc(title)}</h2><span>${visibleItems.length} ${visibleItems.length === 1 ? 'title' : 'titles'}</span></div><div class="section-controls" aria-label="${esc(title)} shelf controls">
    <button class="rail-arrow rail-arrow-left is-hidden" type="button" data-action="rail-scroll" data-direction="-1" tabindex="-1" aria-label="Scroll ${esc(title)} left">‹</button>
    <button class="rail-arrow rail-arrow-right" type="button" data-action="rail-scroll" data-direction="1" tabindex="-1" aria-label="Scroll ${esc(title)} right">›</button>
  </div></div><div class="rail-shell"><div class="rail">${visibleItems.map((item) => card(item, { landscape })).join('')}</div></div></section>`;
}

function uniqueTitles(items) {
  const seen = new Set();
  return items.filter((item) => {
    if (!item?.ratingKey || seen.has(item.ratingKey)) return false;
    seen.add(item.ratingKey);
    return true;
  });
}

function viewingActivity(item) {
  return Number(item?.lastViewedAt || 0) || (item?.isWatched || Number(item?.viewedCount || 0) > 0 ? 1 : 0);
}

function unfinishedContinueWatching(items) {
  return uniqueTitles(items || []).filter((item) => {
    if (item?.isWatched) return false;
    const progress = Number(item?.progress || 0);
    if (progress >= .98) return false;
    const duration = Number(item?.durationMs || 0);
    const offset = Number(item?.viewOffsetMs || 0);
    return !(duration > 0 && offset >= duration * .98);
  });
}

function recommendationScore(candidate, anchor, preferredGenres = new Map(), genreCounts = new Map(), librarySize = 0) {
  const sharedGenres = (candidate.genres || []).filter((genre) => anchor?.genres?.includes(genre));
  const shared = sharedGenres.reduce((total, genre) => {
    const frequency = Math.max(1, genreCounts.get(genre) || librarySize || 1);
    return total + 80 + Math.min(140, (Math.max(1, librarySize) / frequency) * 24);
  }, 0);
  const affinity = (candidate.genres || []).reduce((total, genre) => total + (preferredGenres.get(genre) || 0), 0);
  return shared + affinity * 12 + Number(candidate.audienceRating || 0) * 2
    + Math.min(10, Math.max(0, Number(candidate.year || 0) - 2016)) + Number(candidate.addedAt || 0) / 1e10;
}

function watchedAnchors(items) {
  return [...items].filter((item) => viewingActivity(item) > 0)
    .sort((left, right) => viewingActivity(right) - viewingActivity(left));
}

function preferredGenreWeights(items) {
  const weights = new Map();
  watchedAnchors(items).forEach((item, index) => {
    const weight = Math.max(1, 8 - index);
    for (const genre of item.genres || []) weights.set(genre, (weights.get(genre) || 0) + weight);
  });
  return weights;
}

function recommendationRows(items, maximum = 2) {
  return window.MinovaRecommendations.buildBecauseRows(items, maximum);
}

function topPicks(items) {
  const preferredGenres = preferredGenreWeights(items);
  return [...items].filter((item) => !item.isWatched)
    .sort((left, right) => recommendationScore(right, null, preferredGenres) - recommendationScore(left, null, preferredGenres));
}

function newestReleases(items) {
  const releaseValue = (item) => Date.parse(item.releaseDate || '') || Number(item.year || 0) * 31557600000;
  return [...items].sort((left, right) => releaseValue(right) - releaseValue(left) || Number(right.addedAt || 0) - Number(left.addedAt || 0));
}

function topRated(items) {
  return [...items].filter((item) => !item.isWatched && Number(item.audienceRating || 0) > 0)
    .sort((left, right) => Number(right.audienceRating || 0) - Number(left.audienceRating || 0)
      || Number(right.addedAt || 0) - Number(left.addedAt || 0));
}

function hiddenGems(items) {
  const cutoff = new Date().getFullYear() - 3;
  return topRated(items).filter((item) => Number(item.year || 0) > 0 && Number(item.year) <= cutoff);
}

function favoriteGenreRow(items) {
  const favorite = [...preferredGenreWeights(items).entries()].sort((left, right) => right[1] - left[1])[0]?.[0];
  if (!favorite) return null;
  const matches = topPicks(items).filter((item) => item.genres?.includes(favorite));
  return matches.length >= 2 ? { title: `More ${favorite} for You`, items: matches } : null;
}

function watchAgain(items) {
  return watchedAnchors(items).filter((item) => item.isWatched);
}

function diversifiedRecommendations(items, exposure, limit = 24, avoidKeys = new Set()) {
  const selected = uniqueTitles(items)
    .map((item, rank) => ({
      item,
      rank,
      avoided: avoidKeys.has(item.ratingKey) ? 1 : 0,
      exposure: exposure.get(item.ratingKey) || 0,
    }))
    .sort((left, right) => left.avoided - right.avoided || left.exposure - right.exposure || left.rank - right.rank)
    .slice(0, limit)
    .map((entry) => entry.item);
  for (const item of selected) exposure.set(item.ratingKey, (exposure.get(item.ratingKey) || 0) + 1);
  return selected;
}

function recommendationOverlap(left, right) {
  const leftKeys = new Set((left || []).map((item) => item.ratingKey));
  const rightKeys = new Set((right || []).map((item) => item.ratingKey));
  const smaller = Math.min(leftKeys.size, rightKeys.size);
  if (!smaller) return 0;
  return [...leftKeys].filter((key) => rightKeys.has(key)).length / smaller;
}

function homeShelves() {
  const { movies, shows, continueWatching, watchlist } = state.catalog;
  const library = uniqueTitles([...movies, ...shows]);
  const recentlyAdded = [...library].sort((left, right) => Number(right.addedAt || 0) - Number(left.addedAt || 0));
  const exposure = new Map();
  const discoveryUsed = new Set();
  const allocate = (items, limit = 24) => {
    const selected = diversifiedRecommendations(items, exposure, limit, discoveryUsed);
    selected.forEach((item) => discoveryUsed.add(item.ratingKey));
    return selected;
  };
  const newReleaseItems = allocate(newestReleases(library));
  const personalRows = recommendationRows(library, 1).map((row) => ({
    ...row,
    items: allocate(row.items),
  }));
  const personalKeys = new Set(personalRows.flatMap((row) => row.items.map((item) => item.ratingKey)));
  const personalizedTopPicks = allocate(topPicks(library).filter((item) => !personalKeys.has(item.ratingKey)));
  const favoriteRow = favoriteGenreRow(library);
  const favoriteItems = favoriteRow ? allocate(favoriteRow.items) : [];
  const comparisonRows = [...personalRows.map((row) => row.items), personalizedTopPicks];
  const diversifiedFavoriteRow = favoriteRow && favoriteItems.length >= 2
    && comparisonRows.every((items) => recommendationOverlap(favoriteItems, items) < .8)
    ? { ...favoriteRow, items: favoriteItems }
    : null;
  const hiddenGemItems = allocate(hiddenGems(library));
  const hiddenGemKeys = new Set(hiddenGemItems.map((item) => item.ratingKey));
  const topRatedItems = allocate(topRated(library).filter((item) => !hiddenGemKeys.has(item.ratingKey)));
  const recentlyAddedItems = allocate(recentlyAdded);
  return [
    shelf('Continue Watching', visibleContinueWatching(state.catalog, continueWatching), true),
    shelf('New Releases', newReleaseItems),
    ...personalRows.map((row) => shelf(row.title, row.items)),
    shelf('Top Picks for You', personalizedTopPicks),
    diversifiedFavoriteRow ? shelf(diversifiedFavoriteRow.title, diversifiedFavoriteRow.items) : '',
    shelf('Top Rated', topRatedItems),
    shelf('Hidden Gems', hiddenGemItems),
    shelf('Recently Added', recentlyAddedItems),
    shelf('Watch Again', uniqueTitles(watchAgain(library)).slice(0, 24)),
    shelf('From Your Watchlist', uniqueTitles(watchlist).slice(0, 24)),
  ].join('');
}

function genresFor(items) {
  return [...new Set(items.flatMap((item) => item.genres || []).filter(Boolean))].sort((a, b) => a.localeCompare(b));
}

function sortAlphabetically(items) {
  return [...items].sort((left, right) => String(left.title || '').localeCompare(String(right.title || ''), undefined, {
    numeric: true,
    sensitivity: 'base',
  }));
}

function alphabetLetter(item) {
  const first = String(item?.title || '').trim().charAt(0).toUpperCase();
  return /^[A-Z]$/.test(first) ? first : '#';
}

function alphabeticalGrid(items) {
  const groups = new Map();
  for (const item of sortAlphabetically(items)) {
    const letter = alphabetLetter(item);
    if (!groups.has(letter)) groups.set(letter, []);
    groups.get(letter).push(item);
  }
  const letters = [...groups.keys()].sort((left, right) => left === '#' ? 1 : right === '#' ? -1 : left.localeCompare(right));
  const index = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').map((letter) => `<button type="button" data-action="alpha-jump" data-letter="${letter}" ${groups.has(letter) ? '' : 'disabled'} aria-label="Jump to ${letter}">${letter}</button>`).join('');
  if (!state.config.splitAlphabetical) {
    return `<div class="alphabetical-layout continuous-alphabetical"><div class="grid continuous-grid">${letters.flatMap((letter) => groups.get(letter).map((item, index) => card(item, { alpha: index === 0 ? letter : null }))).join('')}</div><aside class="alpha-index" aria-label="Alphabetical jump">${index}</aside></div>`;
  }
  return `<div class="alphabetical-layout"><div class="alphabetical-groups">${letters.map((letter) => {
    const group = groups.get(letter);
    return `<section class="alpha-group" data-alpha-group="${letter}"><div class="alpha-heading"><h2>${letter}</h2><span>${group.length} ${group.length === 1 ? 'title' : 'titles'}</span></div><div class="grid">${group.map((item) => card(item)).join('')}</div></section>`;
  }).join('')}</div><aside class="alpha-index" aria-label="Alphabetical jump">${index}</aside></div>`;
}

function cinematicAlphabeticalLibrary(items) {
  const filtered = state.genre ? items.filter((item) => item.genres?.includes(state.genre)) : items;
  const groups = new Map();
  for (const item of sortAlphabetically(filtered)) {
    const letter = alphabetLetter(item);
    if (!groups.has(letter)) groups.set(letter, []);
    groups.get(letter).push(item);
  }
  const letters = [...groups.keys()].sort((left, right) => left === '#' ? 1 : right === '#' ? -1 : left.localeCompare(right));
  const index = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').map((letter) => `<button type="button" data-action="alpha-jump" data-letter="${letter}" ${groups.has(letter) ? '' : 'disabled'} aria-label="Jump to ${letter}">${letter}</button>`).join('');
  if (!letters.length) return `<div class="cinematic-empty"><strong>No titles in this genre</strong><span>Choose another genre to see more of your library.</span></div>`;
  if (!state.config.splitAlphabetical) {
    const cards = letters.flatMap((letter) => groups.get(letter).map((item, index) => cinematicCard(item, { portrait: true, alpha: index === 0 ? letter : null }))).join('');
    return `<div class="alphabetical-layout cinematic-alphabetical-layout cinematic-continuous-layout"><div class="grid cinematic-poster-grid cinematic-continuous-grid">${cards}</div><aside class="alpha-index cinematic-alpha-index" aria-label="Alphabetical jump">${index}</aside></div>`;
  }
  return `<div class="alphabetical-layout cinematic-alphabetical-layout"><div class="alphabetical-groups cinematic-alphabetical-groups">${letters.map((letter) => {
    const group = groups.get(letter);
    return `<section class="alpha-group cinematic-alpha-group" data-alpha-group="${letter}"><div class="alpha-heading cinematic-alpha-heading"><h2>${letter}</h2><span>${group.length} ${group.length === 1 ? 'title' : 'titles'}</span></div><div class="grid cinematic-poster-grid">${group.map((item) => cinematicCard(item, { portrait: true })).join('')}</div></section>`;
  }).join('')}</div><aside class="alpha-index cinematic-alpha-index" aria-label="Alphabetical jump">${index}</aside></div>`;
}

function rowsFor(items) {
  const genres = genresFor(items);
  if (state.genre) return shelf(state.genre, sortAlphabetically(items.filter((item) => item.genres?.includes(state.genre))));
  const result = recommendationRows(items, 1).map((row) => shelf(row.title, row.items));
  for (const genre of genres) {
    const matching = items.filter((item) => item.genres?.includes(genre));
    if (matching.length) result.push(shelf(genre, sortAlphabetically(matching)));
  }
  if (!result.length && items.length) result.push(shelf(state.tab === 'series' ? 'Browse Series' : 'Browse Movies', sortAlphabetically(items)));
  return result.join('');
}

function toolbar(title, items) {
  const genres = genresFor(items);
  const filteredCount = state.genre ? items.filter((item) => item.genres?.includes(state.genre)).length : items.length;
  const countLabel = state.genre ? `${filteredCount} of ${items.length} titles` : `${items.length} ${items.length === 1 ? 'title' : 'titles'}`;
  return `<div class="toolbar"><div class="toolbar-title"><h1>${esc(title)}</h1><span>${countLabel} · ${state.layout === 'grid' ? 'A–Z grid' : 'genre rows'}</span></div>
    <label class="genre-filter"><span>Genre</span><select id="genre-filter" aria-label="Filter by genre"><option value="">All genres</option>${genres.map((genre) => `<option value="${esc(genre)}" ${state.genre === genre ? 'selected' : ''}>${esc(genre)}</option>`).join('')}</select></label>
  </div>`;
}

function cinematicIcon(name) {
  const paths = {
    home: '<path d="M3 10.8 12 3l9 7.8v9.7a.5.5 0 0 1-.5.5H15v-7H9v7H3.5a.5.5 0 0 1-.5-.5z"/>',
    search: '<circle cx="10.5" cy="10.5" r="6.5"/><path d="m15.5 15.5 5 5"/>',
    movies: '<rect x="3" y="5" width="18" height="15" rx="2"/><path d="M3 9h18M8 5l2.5 4M14 5l2.5 4"/>',
    series: '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M8 22h8M12 19v3"/>',
    watchlist: '<path d="M20.8 5.8c-2-2.1-5.4-2.1-7.4 0L12 7.2l-1.4-1.4a5.1 5.1 0 0 0-7.4 7.1L12 21l8.8-8.1a5.1 5.1 0 0 0 0-7.1Z"/>',
    collections: '<rect x="5" y="4" width="14" height="16" rx="2"/><path d="M2 7v10M22 7v10M9 8h6M9 12h6M9 16h4"/>',
    settings: '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1-2.8 2.8-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.6v.2h-4V21a1.7 1.7 0 0 0-1-1.6 1.7 1.7 0 0 0-1.9.3l-.1.1L4.2 17l.1-.1a1.7 1.7 0 0 0 .3-1.9A1.7 1.7 0 0 0 3 14H2.8v-4H3a1.7 1.7 0 0 0 1.6-1 1.7 1.7 0 0 0-.3-1.9L4.2 7 7 4.2l.1.1a1.7 1.7 0 0 0 1.9.3A1.7 1.7 0 0 0 10 3V2.8h4V3a1.7 1.7 0 0 0 1 1.6 1.7 1.7 0 0 0 1.9-.3l.1-.1L19.8 7l-.1.1a1.7 1.7 0 0 0-.3 1.9 1.7 1.7 0 0 0 1.6 1h.2v4H21a1.7 1.7 0 0 0-1.6 1Z"/>',
  };
  return `<svg class="cinematic-side-icon" viewBox="0 0 24 24" aria-hidden="true">${paths[name] || ''}</svg>`;
}

function cinematicSidebar(active = state.tab) {
  const item = (tab, label) => `<button class="cinematic-side-button ${active === tab ? 'active' : ''}" data-action="tab" data-tab="${tab}" aria-label="${label}" title="${label}">${cinematicIcon(tab)}</button>`;
  return `<aside class="cinematic-sidebar" aria-label="Cinema navigation">
    <button class="cinematic-side-brand" data-action="tab" data-tab="home" aria-label="Minova Cinema home"><img src="../assets/minova-symbol-color.png" alt=""></button>
    <nav>
      ${item('home', 'Home')}
      ${item('search', 'Search')}
      ${item('movies', 'Movies')}
      ${item('series', 'TV Shows')}
      ${item('watchlist', 'Watchlist')}
      ${item('collections', 'Collections')}
    </nav>
    <button class="cinematic-side-button cinematic-side-settings ${active === 'settings' ? 'active' : ''}" data-action="settings" aria-label="Settings" title="Settings">${cinematicIcon('settings')}</button>
  </aside>`;
}

function cinematicBrandHeader({ back = false } = {}) {
  return `<div class="cinematic-brand-header${back ? ' has-back' : ''}">
    ${back ? '<button class="cinematic-back" data-action="back" aria-label="Back">‹</button>' : ''}
    ${logoMarkup('compact')}
  </div>`;
}

function cinematicCard(item, { episode = false, portrait = false, alpha = null } = {}) {
  const isEpisode = episode || item.kind === 'episode';
  const imagePath = portrait ? item.posterPath || item.backdropPath : item.backdropPath || item.posterPath;
  const [seriesTitle = '', episodeCodeFromMetadata = ''] = String(item.secondaryTitle || '').split(/\s*•\s*/);
  const episodeCode = episodeCodeFromMetadata || (item.seasonNumber && item.episodeNumber ? `S${item.seasonNumber} E${item.episodeNumber}` : item.episodeNumber ? `E${item.episodeNumber}` : '');
  const episodeDetails = [episodeCode, item.title || 'Episode', item.durationMs ? formatTime(item.durationMs) : ''].filter(Boolean).join(' · ');
  const subtitle = isEpisode ? seriesTitle || 'TV Episode' : item.title;
  if (portrait) {
    const type = item.kind === 'show' ? 'TV Show' : 'Movie';
    const details = [item.year, type].filter(Boolean).join(' · ');
    return `<button class="media-card cinematic-card cinematic-poster-card" data-action="open" data-key="${esc(item.ratingKey)}" data-focus-key="${esc(item.ratingKey)}" ${alpha ? `data-alpha-start="${alpha}"` : ''} aria-label="Open ${esc(item.title)}">
      <span class="cinematic-poster-art">${imagePath ? `<img src="${art(imagePath)}" alt="" loading="lazy" decoding="async">` : '<span class="cinematic-card-fallback" aria-hidden="true"></span>'}${item.isWatched ? '<span class="badge">✓</span>' : ''}${item.progress > 0 && item.progress < .98 ? `<span class="progress"><span style="width:${Math.round(item.progress * 100)}%"></span></span>` : ''}</span>
      <span class="cinematic-poster-copy"><strong>${esc(item.title)}</strong><small>${esc(details)}</small></span>
    </button>`;
  }
  return `<button class="media-card landscape cinematic-card${isEpisode ? ' cinematic-episode-card' : ''}" data-action="${isEpisode ? 'play' : 'open'}" data-key="${esc(item.ratingKey)}" data-focus-key="${esc(item.ratingKey)}" ${isEpisode ? `data-episode-title="${esc(item.title)}" data-episode-number="${esc(item.episodeNumber || '')}" data-episode-summary="${esc(item.summary || '')}"` : ''} aria-label="${isEpisode ? 'Play ' : 'Open '}${esc(item.title)}${isEpisode && seriesTitle ? ` from ${esc(seriesTitle)}` : ''}">
    ${imagePath ? `<img src="${art(imagePath)}" alt="">` : '<span class="cinematic-card-fallback" aria-hidden="true"></span>'}
    ${item.isWatched ? '<span class="badge">✓</span>' : ''}
    <span class="cinematic-card-shade"></span>
    <span class="cinematic-card-title">${isEpisode ? `<strong>${esc(subtitle)}</strong><small>${esc(episodeDetails)}</small>` : esc(subtitle)}</span>
    ${item.progress > 0 && item.progress < .98 ? `<span class="progress"><span style="width:${Math.round(item.progress * 100)}%"></span></span>` : ''}
  </button>`;
}

function cinematicShelf(title, items, { episode = false, portrait = false } = {}) {
  if (!items?.length) return '';
  return `<section class="section cinematic-section ${portrait ? 'cinematic-poster-section' : 'cinematic-landscape-section'}"${title === 'Continue Watching' ? ' data-continue-watching' : ''}><div class="cinematic-section-heading"><div class="cinematic-section-heading-copy"><h2 class="section-title">${esc(title)}</h2><span>${items.length} ${items.length === 1 ? 'title' : 'titles'}</span></div><div class="section-controls" aria-label="${esc(title)} shelf controls"><button class="rail-arrow rail-arrow-left is-hidden" type="button" data-action="rail-scroll" data-direction="-1" tabindex="-1" aria-label="Scroll ${esc(title)} left">‹</button><button class="rail-arrow rail-arrow-right" type="button" data-action="rail-scroll" data-direction="1" tabindex="-1" aria-label="Scroll ${esc(title)} right">›</button></div></div>
    <div class="rail-shell"><div class="rail">${items.slice(0, 40).map((item) => cinematicCard(item, { episode, portrait })).join('')}</div></div>
  </section>`;
}

function cinematicHomePage() {
  const { movies, shows, continueWatching, watchlist } = state.catalog;
  const library = uniqueTitles([...movies, ...shows]);
  const unfinished = unfinishedContinueWatching(visibleContinueWatching(state.catalog, continueWatching));
  const becauseCandidate = recommendationRows(library, 1)[0] || null;
  const becauseLimit = Math.min(24, Math.max(2, Math.floor(library.length / 2)));
  const becauseRow = becauseCandidate ? { ...becauseCandidate, items: uniqueTitles(becauseCandidate.items).slice(0, becauseLimit) } : null;
  const becauseKeys = new Set((becauseRow?.items || []).map((item) => item.ratingKey));
  const recommended = uniqueTitles(topPicks(library)).filter((item) => !becauseKeys.has(item.ratingKey)).slice(0, 24);
  const newReleases = uniqueTitles(newestReleases(library)).slice(0, 24);
  const gems = uniqueTitles(hiddenGems(library)).slice(0, 24);
  const gemKeys = new Set(gems.map((item) => item.ratingKey));
  const rated = uniqueTitles(topRated(library)).filter((item) => !gemKeys.has(item.ratingKey)).slice(0, 24);
  const selected = library.find((item) => item.ratingKey === state.cinematicHeroKey)
    || recommended.find((item) => item.kind === 'movie')
    || recommended[0]
    || unfinished[0]
    || library[0];
  state.cinematicHeroKey = selected?.ratingKey || null;
  const background = selected?.backdropPath || selected?.posterPath;
  return `<div class="screen cinematic-page cinematic-library-page cinematic-home-page" data-cinematic-kind="home">
    ${cinematicSidebar('home')}
    <main class="cinematic-main">
      <div id="cinematic-hero-bg" class="cinematic-hero-bg">${background ? `<img src="${art(background)}" alt="" aria-hidden="true">` : '<span class="cinematic-hero-fallback" aria-hidden="true"></span>'}</div>
      <div class="cinematic-scroll">
        ${cinematicBrandHeader()}
        <section class="cinematic-hero">
          <div class="cinematic-hero-copy">
            <span class="cinematic-kicker">Recommended for you</span>
            <h1 id="cinematic-hero-title">${esc(selected?.title || 'Your Cinema')}</h1>
            <p class="cinematic-meta" id="cinematic-hero-meta">${esc(selected ? metadata(selected) : '')}</p>
            <p class="cinematic-summary" id="cinematic-hero-summary">${esc(selected?.summary || 'Your Plex library, shaped around what you watch.')}</p>
            ${selected ? `<div class="actions cinematic-actions">${selected.kind !== 'show' ? `<button class="primary" data-action="play" data-key="${esc(selected.ratingKey)}">▶ <span>${selected.progress > 0 ? 'Resume' : 'Play'}</span></button>` : ''}<button class="secondary" data-action="open" data-key="${esc(selected.ratingKey)}">More info</button></div>` : ''}
          </div>
        </section>
        <div class="home-shelves cinematic-rows">
          ${cinematicShelf('Continue Watching', unfinished)}
          ${cinematicShelf('Top Picks for You', recommended, { portrait: true })}
          ${becauseRow ? cinematicShelf(becauseRow.title, becauseRow.items, { portrait: true }) : ''}
          ${cinematicShelf('New Releases', newReleases, { portrait: true })}
          ${cinematicShelf('Top Rated', rated, { portrait: true })}
          ${cinematicShelf('Hidden Gems', gems, { portrait: true })}
          ${cinematicShelf('Recently Added', uniqueTitles([...library].sort((left, right) => Number(right.addedAt || 0) - Number(left.addedAt || 0))).slice(0, 24), { portrait: true })}
          ${cinematicShelf('Watch Again', uniqueTitles(watchAgain(library)).slice(0, 24), { portrait: true })}
          ${cinematicShelf('From Your Watchlist', uniqueTitles(watchlist), { portrait: true })}
        </div>
      </div>
    </main>
  </div>`;
}

function cinematicUtilityShell(active, className, body, { back = false } = {}) {
  return `<div class="screen cinematic-page cinematic-utility-page ${className}">
    ${cinematicSidebar(active)}
    <main class="cinematic-main">
      <div class="cinematic-utility-ambient" aria-hidden="true"></div>
      <div class="cinematic-utility-scroll">${cinematicBrandHeader({ back })}${body}</div>
    </main>
  </div>`;
}

function cinematicWatchlistPage() {
  const items = uniqueTitles(state.catalog.watchlist || []);
  const selected = items.find((item) => item.ratingKey === state.cinematicHeroKey) || items[0];
  state.cinematicHeroKey = selected?.ratingKey || null;
  const background = selected?.backdropPath || selected?.posterPath;
  const movies = items.filter((item) => item.kind !== 'show');
  const shows = items.filter((item) => item.kind === 'show');
  const filtered = state.watchlistFilter === 'movies' ? movies : state.watchlistFilter === 'series' ? shows : items;
  const filters = [['all', 'All', items.length], ['movies', 'Movies', movies.length], ['series', 'TV Shows', shows.length]]
    .map(([value, label, count]) => `<button class="cinematic-filter-chip ${state.watchlistFilter === value ? 'active' : ''}" data-action="watchlist-filter" data-filter="${value}" aria-pressed="${state.watchlistFilter === value}">${label}<span>${count}</span></button>`).join('');
  return `<div class="screen cinematic-page cinematic-library-page cinematic-watchlist-page" data-cinematic-kind="watchlist">
    ${cinematicSidebar('watchlist')}
    <main class="cinematic-main">
      <div id="cinematic-hero-bg" class="cinematic-hero-bg">${background ? `<img src="${art(background)}" alt="" aria-hidden="true">` : '<span class="cinematic-hero-fallback" aria-hidden="true"></span>'}</div>
      <div class="cinematic-scroll">
        ${cinematicBrandHeader()}
        <section class="cinematic-hero">
          <div class="cinematic-hero-copy">
            <span class="cinematic-kicker">Saved for later</span>
            <h1 id="cinematic-hero-title">${esc(selected?.title || 'Your Watchlist')}</h1>
            <p class="cinematic-meta" id="cinematic-hero-meta">${esc(selected ? metadata(selected) : `${items.length} saved titles`)}</p>
            <p class="cinematic-summary" id="cinematic-hero-summary">${esc(selected?.summary || 'Everything you saved through Plex, ready when you are.')}</p>
            ${selected ? `<div class="actions cinematic-actions">${selected.kind !== 'show' ? `<button class="primary" data-action="play" data-key="${esc(selected.ratingKey)}">▶ <span>${selected.progress > 0 ? 'Resume' : 'Play'}</span></button>` : ''}<button class="secondary" data-action="open" data-key="${esc(selected.ratingKey)}">More info</button></div>` : ''}
          </div>
        </section>
        <div class="cinematic-rows cinematic-watchlist-library">
          <section class="cinematic-watchlist-content">
            <div class="cinematic-library-heading"><div><h2>Your Watchlist</h2><span>${filtered.length} ${filtered.length === 1 ? 'title' : 'titles'}</span></div><div class="cinematic-filter-chips" aria-label="Filter watchlist">${filters}</div></div>
            ${filtered.length ? `<div class="grid cinematic-poster-grid">${filtered.map((item) => cinematicCard(item, { portrait: true })).join('')}</div>` : items.length ? '<div class="cinematic-empty"><strong>No titles in this filter</strong><span>Choose another watchlist category.</span></div>' : '<div class="cinematic-empty"><strong>Your watchlist is empty</strong><span>Add titles from any movie or TV detail screen.</span></div>'}
          </section>
        </div>
      </div>
    </main>
  </div>`;
}

function cinematicCollectionCard(item) {
  return `<button class="cinematic-collection-card cinematic-collection-poster-card" data-action="collection" data-key="${esc(item.ratingKey)}" data-focus-key="${esc(item.ratingKey)}" aria-label="Open ${esc(item.title)} collection">
    <span class="cinematic-collection-art">${item.posterPath ? `<img src="${art(item.posterPath)}" alt="">` : '<span class="cinematic-collection-collage" aria-hidden="true"><i></i><i></i><i></i></span>'}<span class="cinematic-card-shade"></span></span>
    <span class="cinematic-collection-copy"><strong>${esc(item.title)}</strong><small>${item.childCount ?? 0} ${item.childCount === 1 ? 'title' : 'titles'}${item.libraryTitle ? ` · ${esc(item.libraryTitle)}` : ''}</small></span>
  </button>`;
}

function cinematicCollectionsPage() {
  const collections = state.catalog.collections || [];
  return cinematicUtilityShell('collections', 'cinematic-collections-page', `<section class="cinematic-utility-content">
    <div class="cinematic-page-heading"><span class="cinematic-kicker">Curated by Plex</span><h1>Collections</h1><p>Stories, franchises, and favorites grouped into one place.</p></div>
    ${collections.length ? `<div class="cinematic-collection-grid">${collections.map(cinematicCollectionCard).join('')}</div>` : '<div class="cinematic-empty"><strong>No collections found</strong><span>Create a collection in Plex and it will appear here.</span></div>'}
  </section>`);
}

function normalizeTitleSearch(value) {
  return String(value || '')
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, ' ')
    .trim();
}

function titleMatchesSearch(item, query) {
  const normalizedQuery = normalizeTitleSearch(query);
  return Boolean(normalizedQuery) && normalizeTitleSearch(item?.title).includes(normalizedQuery);
}

function unfilteredCinematicSearchResults() {
  return [...state.catalog.movies, ...state.catalog.shows].filter((item) => titleMatchesSearch(item, state.search));
}

function cinematicSearchResults() {
  const all = [...state.catalog.movies, ...state.catalog.shows];
  const matches = state.search.trim() ? all.filter((item) => titleMatchesSearch(item, state.search)) : [];
  if (state.searchFilter === 'movies') return matches.filter((item) => item.kind !== 'show');
  if (state.searchFilter === 'series') return matches.filter((item) => item.kind === 'show');
  return matches;
}

function cinematicSearchFilters() {
  const matches = state.search.trim() ? unfilteredCinematicSearchResults() : [];
  const filters = [
    ['all', 'All', matches.length],
    ['movies', 'Movies', matches.filter((item) => item.kind !== 'show').length],
    ['series', 'TV Shows', matches.filter((item) => item.kind === 'show').length],
  ];
  return filters.map(([value, label, count]) => `<button class="cinematic-filter-chip ${state.searchFilter === value ? 'active' : ''}" data-action="search-filter" data-filter="${value}" aria-pressed="${state.searchFilter === value}">${label}<span>${count}</span></button>`).join('');
}

function cinematicSearchResultsMarkup() {
  const query = state.search.trim();
  const results = cinematicSearchResults();
  const label = query ? `${results.length} ${results.length === 1 ? 'result' : 'results'}` : 'Your complete Plex library';
  return {
    count: label,
    filters: cinematicSearchFilters(),
    cards: results.map((item) => cinematicCard(item, { portrait: true })).join(''),
    empty: query && !results.length ? '<div class="cinematic-empty"><strong>No matching titles</strong><span>Try another movie or TV show title.</span></div>' : '',
    hint: query ? '' : '<div class="cinematic-search-hint">Start typing to explore your cinema.</div>',
  };
}

function cinematicSearchPage() {
  const results = cinematicSearchResultsMarkup();
  return cinematicUtilityShell('search', 'cinematic-search-page', `<section class="cinematic-utility-content">
    <div class="cinematic-page-heading"><span class="cinematic-kicker">Find your next story</span><h1>Search</h1><p>Search movie and TV show titles in your Plex library.</p></div>
    <label class="cinematic-search-field"><span aria-hidden="true">⌕</span><input id="search-input" value="${esc(state.search)}" placeholder="Search movie and TV show titles…" autocomplete="off" autofocus></label>
    <div class="cinematic-search-tools"><div id="search-result-count">${results.count}</div><div id="search-filters" class="cinematic-filter-chips" aria-label="Filter search results">${results.filters}</div></div>
    <div id="search-results" class="grid cinematic-result-grid cinematic-poster-grid">${results.cards}</div>
    <div id="search-empty">${results.empty}</div>
    <div id="search-hint">${results.hint}</div>
  </section>`);
}

function cinematicLibraryPage(items, kind) {
  const isSeries = kind === 'series';
  const selected = items.find((item) => item.ratingKey === state.cinematicHeroKey)
    || items.find((item) => item.ratingKey === state.hero?.ratingKey)
    || items[0];
  state.cinematicHeroKey = selected?.ratingKey || null;
  const visibleProgress = visibleContinueWatching(state.catalog);
  const continueItems = isSeries
    ? unfinishedContinueWatching(visibleProgress.filter((item) => item.kind === 'episode')).slice(0, 24)
    : unfinishedContinueWatching(visibleProgress.filter((item) => item.kind !== 'episode' && item.kind !== 'show')).slice(0, 12);
  const recentItems = [...items].sort((left, right) => Number(right.addedAt || 0) - Number(left.addedAt || 0)).slice(0, 18);
  const background = selected?.backdropPath || selected?.posterPath;
  return `<div class="screen cinematic-page cinematic-library-page" data-cinematic-kind="${kind}">
    ${cinematicSidebar(kind)}
    <main class="cinematic-main">
      <div id="cinematic-hero-bg" class="cinematic-hero-bg">${background ? `<img src="${art(background)}" alt="" aria-hidden="true">` : '<span class="cinematic-hero-fallback" aria-hidden="true"></span>'}</div>
      <div class="cinematic-scroll">
        ${cinematicBrandHeader()}
        <section class="cinematic-hero">
          <div class="cinematic-section-nav" aria-label="${isSeries ? 'TV Shows' : 'Movies'} navigation"><button data-action="tab" data-tab="${kind}" class="active" aria-current="page">${isSeries ? 'TV Shows' : 'Movies'}</button><button data-action="open-library" data-kind="${kind}">Library</button></div>
          <div class="cinematic-hero-copy">
            <span class="cinematic-kicker">${isSeries ? 'From your TV library' : 'Featured from your library'}</span>
            <h1 id="cinematic-hero-title">${esc(selected?.title || (isSeries ? 'TV Shows' : 'Movies'))}</h1>
            <p class="cinematic-meta" id="cinematic-hero-meta">${esc(selected ? metadata(selected) : '')}</p>
            <p class="cinematic-summary" id="cinematic-hero-summary">${esc(selected?.summary || '')}</p>
            ${selected ? `<div class="actions cinematic-actions">${selected.kind !== 'show' ? `<button class="primary" data-action="play" data-key="${esc(selected.ratingKey)}">▶ <span>${selected.progress > 0 ? 'Resume' : 'Play'}</span></button>` : ''}<button class="secondary" data-action="open" data-key="${esc(selected.ratingKey)}">More info</button></div>` : ''}
          </div>
        </section>
        <div class="cinematic-rows">
          ${cinematicShelf('Continue Watching', continueItems, { episode: isSeries })}
          ${cinematicShelf('Recently Added', recentItems, { portrait: true })}
          ${items.length ? cinematicShelf(isSeries ? 'All TV Shows' : 'More From Your Library', sortAlphabetically(items), { portrait: true }) : ''}
          ${items.length ? '' : `<div class="empty">No ${isSeries ? 'TV shows' : 'movies'} were found.</div>`}
        </div>
      </div>
    </main>
  </div>`;
}

function cinematicFullLibraryPage(kind) {
  const isSeries = kind === 'series';
  const items = isSeries ? state.catalog.shows : state.catalog.movies;
  const genres = genresFor(items);
  const filteredCount = state.genre ? items.filter((item) => item.genres?.includes(state.genre)).length : items.length;
  const title = isSeries ? 'TV Shows' : 'Movies';
  const organization = state.config.splitAlphabetical ? 'in separate A–Z sections' : 'in one continuous A–Z grid';
  return cinematicUtilityShell(kind, 'cinematic-full-library-page', `<section class="cinematic-utility-content cinematic-full-library-content">
    <div class="cinematic-full-library-toolbar">
      <div class="cinematic-page-heading cinematic-library-page-heading"><span class="cinematic-kicker">Your complete Plex library</span><div class="cinematic-library-title-row"><h1>${title}</h1><span>Library</span></div><p>${filteredCount} ${filteredCount === 1 ? 'title' : 'titles'}${state.genre ? ` in ${esc(state.genre)}` : ''}, arranged ${organization}.</p></div>
      <label class="genre-filter cinematic-genre-filter"><span>Genre</span><select id="genre-filter" aria-label="Filter ${title} by genre"><option value="">All genres</option>${genres.map((genre) => `<option value="${esc(genre)}" ${state.genre === genre ? 'selected' : ''}>${esc(genre)}</option>`).join('')}</select></label>
    </div>
    ${cinematicAlphabeticalLibrary(items)}
  </section>`, { back: true });
}

function browsePage() {
  if (state.tab === 'home') return cinematicHomePage();
  if (state.tab === 'movies') return cinematicLibraryPage(state.catalog.movies, 'movies');
  if (state.tab === 'series') return cinematicLibraryPage(state.catalog.shows, 'series');
  if (state.tab === 'watchlist') return cinematicWatchlistPage();
  if (state.tab === 'collections') return cinematicCollectionsPage();
  if (state.tab === 'search') return cinematicSearchPage();
  state.tab = 'home';
  return cinematicHomePage();
}

function onboarding() {
  const remembered = Boolean(state.config?.connected);
  const signIn = state.plexSignIn || { status: 'idle' };
  const statusMarkup = (() => {
    if (signIn.status === 'starting') return `<div class="plex-auth-panel"><span class="auth-spinner"></span><div><strong>Opening Plex sign-in…</strong><small>Requesting a secure link code.</small></div></div>`;
    if (signIn.status === 'waiting') return `<div class="plex-auth-panel waiting"><span class="auth-code">${esc(signIn.code)}</span><div><strong>Finish signing in through Plex</strong><small>Your browser has opened. Approve Minova there, or enter code <b>${esc(signIn.code)}</b> at plex.tv/link.</small><div class="auth-actions"><button class="secondary" type="button" data-action="plex-open">Open Plex website</button><button class="secondary" type="button" data-action="plex-cancel">Cancel</button></div></div></div>`;
    if (signIn.status === 'discovering') return `<div class="plex-auth-panel"><span class="auth-spinner"></span><div><strong>Finding your Plex servers…</strong><small>Sign-in was approved. Minova is checking the available connections.</small></div></div>`;
    if (signIn.status === 'connecting') return `<div class="plex-auth-panel"><span class="auth-spinner"></span><div><strong>Connecting to ${esc(signIn.serverName)}…</strong><small>Testing the fastest available server address.</small></div></div>`;
    if (signIn.status === 'select-server') return `<div class="plex-server-picker"><strong>Choose a Plex server</strong><small>Local connections are preferred automatically.</small>${signIn.servers.map((server) => `<button class="secondary plex-server-button" type="button" data-action="plex-select-server" data-server-id="${esc(server.id)}"><span>${esc(server.name)}</span><small>${server.owned ? 'Owned' : 'Shared'}</small></button>`).join('')}<button class="secondary" type="button" data-action="plex-cancel">Cancel</button></div>`;
    return `<button class="primary plex-sign-in-button" type="button" data-action="plex-sign-in" autofocus>${signIn.status === 'error' ? 'Try Plex sign-in again' : 'Sign in with Plex'}</button>
      <span class="plex-sign-in-note">Opens the official Plex website in your default browser. No Plex app or copied token required.</span>`;
  })();
  return `<div class="screen onboarding"><div class="connect-card">${logoMarkup()}
    <h1>Connect your Plex library</h1>
    <p>Authorize Minova securely with Plex, then choose from the servers available to your account. Your selected connection is encrypted by Windows and restored automatically.</p>
    ${statusMarkup}
    ${signIn.status === 'error' ? `<p class="error">${esc(signIn.error)}</p>` : ''}
    ${state.error ? `<p class="error">${esc(state.error)}</p>` : ''}
    <button class="manual-setup-toggle" type="button" data-action="toggle-manual">${state.manualSetup ? 'Hide advanced manual setup' : 'Advanced manual setup'}</button>
    ${state.manualSetup ? `<form id="connect-form" class="manual-connect-form">
      <p>For reverse proxies, Tailscale, or custom server addresses. A direct LAN address keeps playback available during an internet outage.</p>
      <label class="field"><span>Plex server</span><input id="server" value="${esc(state.config?.server || '')}" placeholder="192.168.1.10:32400" autocomplete="url" required></label>
      <label class="field"><span>X-Plex-Token</span><span class="token-row"><input id="token" type="password" placeholder="${remembered ? 'Saved securely — leave blank to reuse it' : 'Paste your Plex token'}" autocomplete="off" ${remembered ? '' : 'required'}><button class="secondary token-toggle" type="button" data-action="toggle-token" aria-label="Show Plex token">Show</button></span></label>
      <div class="connect-footer"><span class="connection-note">Windows encrypted &nbsp;•&nbsp; Auto reconnect &nbsp;•&nbsp; Direct Play</span><button class="primary connect-button" type="submit">Connect manually</button></div>
    </form>` : ''}
  </div></div>`;
}

function loading(message = 'Loading your cinema…') {
  return `<div class="screen loading-screen"><div class="loader"><img src="../assets/minova-cinema-wordmark.png" alt="Minova Cinema"><strong>${esc(message)}</strong><span>Connecting directly to Plex</span></div></div>`;
}

function settingsPage() {
  const serverLabel = state.config.server || 'Visual demo';
  const connectionLabel = state.config.demoMode ? 'Demo mode' : 'Connected';
  const securityLabel = state.config.demoMode ? 'Preview catalog' : 'Windows encrypted';
  const outageLabel = state.config.demoMode ? 'Preview only' : state.config.offlineLanReady ? 'LAN fallback ready' : 'Use a direct LAN address';
  return `<div class="screen cinematic-page cinematic-utility-page cinematic-settings-page">${cinematicSidebar('settings')}<main class="cinematic-main"><div class="cinematic-utility-ambient" aria-hidden="true"></div><div class="cinematic-utility-scroll">${cinematicBrandHeader()}<div class="settings-page">
    <div class="settings-heading"><div><span class="cinematic-kicker">Make it yours</span><h1 class="page-heading">Settings</h1><p class="page-subheading">Playback, connection, updates, and desktop controls</p></div><div class="settings-status"><span class="status-dot"></span>${connectionLabel}<small>${securityLabel}</small></div></div>
    <div class="settings-grid">
      <section class="settings-card playback-card"><div class="settings-card-head"><span class="settings-icon">▶</span><div><span class="settings-kicker">Native playback</span><h2>libmpv picture</h2></div></div>
        <p>Original uses Direct Play whenever possible. Video is decoded and rendered by native mpv rather than Chromium.</p>
        <label class="field"><span>Preferred quality</span><select id="quality">
          ${[['original','Original / Direct Play'],['4k','4K · 40 Mbps'],['1080','1080p · 12 Mbps'],['720','720p · 4 Mbps'],['480','480p · 2 Mbps']].map(([value,label]) => `<option value="${value}" ${state.config.quality === value ? 'selected' : ''}>${label}</option>`).join('')}
        </select></label>
        <label class="field"><span>GPU enhancement</span><select id="enhancement">
          ${[['off','Off'],['balanced','Balanced GPU scaling'],['high','ArtCNN High'],['ultra','ArtCNN Ultra']].map(([value,label]) => `<option value="${value}" ${state.config.enhancement === value ? 'selected' : ''}>${label}</option>`).join('')}
        </select></label>
        <label class="field"><span>Autoplay next episode</span><select id="autoplay-next"><option value="on" ${state.config.autoplayNextEpisode !== false ? 'selected' : ''}>On · 10-second Next Up countdown</option><option value="off" ${state.config.autoplayNextEpisode === false ? 'selected' : ''}>Off · wait for Play next</option></select></label>
        <button class="primary settings-button" data-action="save-settings">Save playback settings</button>
      </section>
      <section class="settings-card connection-card"><div class="settings-card-head"><span class="settings-icon">●</span><div><span class="settings-kicker">Plex</span><h2>Media Server</h2></div></div>
        <div class="connection-details"><span>Connection</span><strong>${connectionLabel}</strong><span>Server</span><strong class="server-value">${esc(serverLabel)}</strong><span>Internet outage</span><strong>${esc(outageLabel)}</strong></div>
        <div class="secure-note"><span>✓</span><div><strong>${state.config.offlineLanReady ? 'Local playback ready' : 'Remembered securely'}</strong><small>${state.config.offlineLanReady ? 'Minova will switch to the saved LAN address automatically when internet access is unavailable.' : 'Your token is encrypted by Windows and restored automatically.'}</small></div></div>
        <div class="settings-actions"><button class="secondary settings-button" data-action="sync">Sync Plex now</button>${state.catalog?.hiddenContinueWatching?.length ? '<button class="secondary settings-button" data-action="restore-continue-watching">Restore hidden Continue Watching titles</button>' : ''}${state.config.demoMode ? '' : '<button class="danger settings-button" data-action="disconnect">Disconnect</button>'}</div>
      </section>
      <section class="settings-card storage-card"><div class="settings-card-head"><span class="settings-icon">▣</span><div><span class="settings-kicker">Offline</span><h2>Artwork storage</h2></div></div>
        <p>Save posters, backdrops, and cast photos as you browse. Cached artwork remains available when Plex is reachable only through your local network.</p>
        <label class="field"><span>Save new artwork locally</span><select id="artwork-cache"><option value="on" ${state.config.artworkCacheEnabled !== false ? 'selected' : ''}>On · up to ${formatBytes(state.config.artworkCacheMaxBytes)}</option><option value="off" ${state.config.artworkCacheEnabled === false ? 'selected' : ''}>Off · do not save new artwork</option></select></label>
        <div class="connection-details"><span>Currently saved</span><strong>${formatBytes(state.config.artworkCacheBytes)} · ${Number(state.config.artworkCacheEntries || 0)} images</strong></div>
        <div class="settings-actions"><button class="primary settings-button" data-action="save-artwork-cache">Save artwork setting</button><button class="secondary settings-button" data-action="clear-artwork-cache">Clear saved artwork</button></div>
      </section>
      <section class="settings-card window-card"><div class="settings-card-head"><span class="settings-icon">⛶</span><div><span class="settings-kicker">Display</span><h2>Window mode</h2></div></div>
        <p>Use the normal resizable window or switch to a distraction-free cinema view.</p>
        <button class="secondary settings-button" data-action="fullscreen">Toggle full screen <span class="button-hint">F11</span></button>
      </section>
      <section class="settings-card interface-card"><div class="settings-card-head"><span class="settings-icon settings-icon-wide">UI</span><div><span class="settings-kicker">Appearance</span><h2>Interface mode</h2></div></div>
        <p>Experimental is the cinematic preview you are testing. Switch back to Stable at any time without changing your Plex connection or preferences.</p>
        <label class="field"><span>Interface</span><select id="ui-mode"><option value="stable" ${state.config.uiMode === 'experimental' ? '' : 'selected'}>Stable UI</option><option value="experimental" ${state.config.uiMode === 'experimental' ? 'selected' : ''}>Experimental UI</option></select></label>
        <button class="primary settings-button" data-action="switch-ui">Apply and switch</button>
      </section>
      <section class="settings-card library-card"><div class="settings-card-head"><span class="settings-icon settings-icon-wide">A–Z</span><div><span class="settings-kicker">Library</span><h2>Grid organization</h2></div></div>
        <p>Keep one compact alphabetical grid, or separate every letter into its own labeled section. Letter keys and the A–Z index work in both modes.</p>
        <label class="field"><span>Alphabetical layout</span><select id="grid-organization"><option value="continuous" ${state.config.splitAlphabetical ? '' : 'selected'}>Continuous grid</option><option value="sections" ${state.config.splitAlphabetical ? 'selected' : ''}>Separate A–Z sections</option></select></label>
        <button class="primary settings-button" data-action="save-browsing">Save browsing layout</button>
      </section>
      <section class="settings-card update-card"><div class="settings-card-head"><span class="settings-icon">↻</span><div><span class="settings-kicker">Application</span><h2>Automatic updates</h2></div></div>
        <p data-update-message>${esc(state.update?.message || 'Automatic update checks are enabled.')}</p>
        <div class="update-progress" ${state.update?.status === 'downloading' ? '' : 'hidden'}><span style="width:${Number(state.update?.progress || 0)}%"></span></div>
        <div class="settings-actions"><button class="secondary settings-button" data-action="check-update" ${['checking','downloading'].includes(state.update?.status) ? 'disabled' : ''}>${esc(updateButtonLabel())}</button><button class="primary settings-button" data-action="install-update" ${state.update?.status === 'downloaded' ? '' : 'hidden'}>Install and restart</button></div>
        <small class="update-version" data-update-version>Installed version ${esc(state.update?.currentVersion || '—')} · Updates from GitHub Releases</small>
      </section>
      <section class="settings-card controls-card"><div class="settings-card-head"><span class="settings-icon">⌨</span><div><span class="settings-kicker">Navigation</span><h2>Desktop controls</h2></div></div>
        <div class="shortcut-grid"><div><kbd>← ↑ ↓ →</kbd><span>Move</span></div><div><kbd>Enter</kbd><span>Select</span></div><div><kbd>Ctrl + F</kbd><span>Search</span></div><div><kbd>Esc</kbd><span>Back</span></div><div><kbd>F11</kbd><span>Full screen</span></div><div><kbd>Space</kbd><span>Play / pause</span></div></div>
      </section>
    </div>
    <p class="settings-footer">Minova Cinema Desktop · Your library stays between this PC and Plex.</p>
  </div></div></main></div>`;
}

function detailPage(item, children = [], seriesPlayback = null) {
  const inWatchlist = state.catalog.watchlist.some((entry) => entry.ratingKey === item.ratingKey);
  const bg = item.backdropPath || item.posterPath;
  const playTarget = item.kind === 'show' ? seriesPlayback?.episode : !['season'].includes(item.kind) ? item : null;
  const playLabel = item.kind === 'show' ? (seriesPlayback?.hasProgress ? 'Resume' : 'Play') : item.progress > 0 ? 'Resume' : 'Play';
  const isSeries = item.kind === 'show';
  const relatedPool = isSeries ? state.catalog.shows : state.catalog.movies;
  const related = relatedPool.filter((entry) => entry.ratingKey !== item.ratingKey).sort((left, right) => {
    const leftMatch = (left.genres || []).filter((genre) => item.genres?.includes(genre)).length;
    const rightMatch = (right.genres || []).filter((genre) => item.genres?.includes(genre)).length;
    return rightMatch - leftMatch || Number(right.addedAt || 0) - Number(left.addedAt || 0);
  }).slice(0, 12);
  const directors = (item.credits || []).filter((person) => /director/i.test(person.role || ''));
  const cast = (item.credits || []).filter((person) => !/director/i.test(person.role || ''));
  const trailer = (item.extras || []).find((extra) => /trailer/i.test(extra.extraType || extra.title || '') && extra.ratingKey);
  const creditButtons = (people) => people.slice(0, 8).map((person) => `<button class="cinematic-credit" data-action="person" data-person-id="${esc(person.personId || '')}" data-person-name="${esc(person.name)}" data-person-role="${esc(person.role)}" data-person-image="${esc(person.imagePath || '')}" ${person.personId ? '' : 'disabled'}>${esc(person.name)}</button>`).join('<span>•</span>');
  const episodes = isSeries ? (state.route.episodes || []) : [];
  const activeEpisode = episodes.find((episode) => episode.ratingKey === seriesPlayback?.episode?.ratingKey) || episodes[0] || seriesPlayback?.episode || null;
  const castSection = item.credits?.length ? `<section class="detail-section cast-section cinematic-cast-access"><h2 class="section-title">Cast & Crew</h2><div class="rail">${item.credits.slice(0,30).map((person) => `<button class="credit-card" data-action="person" data-person-id="${esc(person.personId || '')}" data-person-name="${esc(person.name)}" data-person-role="${esc(person.role)}" data-person-image="${esc(person.imagePath || '')}" ${person.personId ? '' : 'disabled'} aria-label="Open ${esc(person.name)}, ${esc(person.role)}"><span class="credit-avatar">${person.imagePath ? `<img src="${art(person.imagePath)}" alt="${esc(person.name)}" loading="lazy">` : `<span class="credit-initial">${esc(person.name?.[0]?.toUpperCase() || '?')}</span>`}</span><strong>${esc(person.name)}</strong><span class="credit-role">${esc(person.role)}</span></button>`).join('')}</div></section>` : '';
  return `<div class="screen detail-page cinematic-page cinematic-detail-page ${isSeries ? 'cinematic-series-detail' : 'cinematic-movie-detail'}">
    ${cinematicSidebar(isSeries ? 'series' : 'movies')}
    <main class="cinematic-main">
      <div class="detail-bg cinematic-hero-bg">${bg ? `<img src="${art(bg)}" alt="" aria-hidden="true">` : '<span class="cinematic-hero-fallback" aria-hidden="true"></span>'}</div>
      <div class="cinematic-detail-scroll">
        ${cinematicBrandHeader({ back: true })}
        <section class="detail-copy cinematic-detail-copy">
          <span class="cinematic-kicker">${esc(isSeries ? 'TV series' : 'Feature presentation')}</span>
          <h1>${esc(item.title)}</h1>
          <p class="cinematic-meta">${esc(metadata(item))}${item.genres?.length ? `  •  ${esc(item.genres.slice(0, 3).join('  •  '))}` : ''}</p>
          <p class="detail-summary">${esc(item.summary || 'No summary is available from Plex.')}</p>
          <div class="actions cinematic-actions">
            ${playTarget ? `<button class="primary" data-action="play" data-key="${esc(playTarget.ratingKey)}" data-series-action="${isSeries ? 'true' : 'false'}">▶ <span>${playLabel}${isSeries && activeEpisode ? ` S${activeEpisode.seasonNumber || 1} E${activeEpisode.episodeNumber || 1}` : ''}</span></button>` : ''}
            ${trailer ? `<button class="secondary cinematic-trailer" data-action="play" data-key="${esc(trailer.ratingKey)}">▶ <span>Trailer</span></button>` : ''}
            <button class="cinematic-round-action" data-action="watchlist" data-key="${esc(item.ratingKey)}" data-provider="${esc(item.providerRatingKey || '')}" data-value="${inWatchlist ? 'false' : 'true'}" aria-label="${inWatchlist ? 'Remove from' : 'Add to'} watchlist" title="${inWatchlist ? 'Remove from' : 'Add to'} watchlist">${inWatchlist ? '✓' : '+'}</button>
            <span class="cinematic-more-wrap"><button class="cinematic-round-action" data-action="more" aria-label="More options" title="More options" aria-expanded="false">•••</button><span class="cinematic-more-menu" hidden><button data-action="watched" data-key="${esc(item.ratingKey)}" data-value="${item.isWatched ? 'false' : 'true'}">${item.isWatched ? 'Mark unwatched' : 'Mark watched'}</button><button data-action="watchlist" data-key="${esc(item.ratingKey)}" data-provider="${esc(item.providerRatingKey || '')}" data-value="${inWatchlist ? 'false' : 'true'}">${inWatchlist ? 'Remove from watchlist' : 'Add to watchlist'}</button></span></span>
          </div>
          ${item.progress > 0 && item.progress < .98 ? `<div class="cinematic-title-progress"><span style="width:${Math.round(item.progress * 100)}%"></span></div>` : ''}
          ${!isSeries && (directors.length || cast.length) ? `<div class="cinematic-credits">${directors.length ? `<div><strong>Director</strong>${creditButtons(directors)}</div>` : ''}${cast.length ? `<div><strong>Cast</strong>${creditButtons(cast)}</div>` : ''}</div>` : ''}
        </section>
        ${isSeries ? `<section class="cinematic-series-content detail-section">
          ${cinematicSeasonPicker(item, children, state.route.activeSeasonKey || children[0]?.ratingKey)}
          <div class="cinematic-season-panel" aria-live="polite">${cinematicSeasonEpisodes(item, episodes, seriesPlayback)}</div>
        </section>${castSection}` : `${castSection}<section class="detail-section cinematic-related">${cinematicShelf('More Like This', related, { portrait: true })}</section>`}
      </div>
    </main>
  </div>`;
}

function seasonNumber(season, index = 0) {
  return season?.seasonNumber ?? String(season?.title || '').match(/\d+/)?.[0] ?? index + 1;
}

function seasonDisplayTitle(season, index = 0) {
  const number = seasonNumber(season, index);
  const title = String(season?.title || '').trim();
  if (Number(number) === 0) return title || 'Specials';
  return /^season\s+\d+$/i.test(title) || !title ? `Season ${number}` : title;
}

function cinematicSeasonPicker(show, seasons, activeKey) {
  const cards = seasons.map((season, index) => {
    const selected = season.ratingKey === activeKey;
    const title = seasonDisplayTitle(season, index);
    const imagePath = season.posterPath || show.posterPath || season.backdropPath || show.backdropPath;
    const count = Number(season.childCount || 0);
    return `<button class="cinematic-season-card${selected ? ' active' : ''}" type="button" role="tab" aria-selected="${selected}" aria-label="Open ${esc(title)}" data-action="season" data-key="${esc(season.ratingKey)}" data-season-title="${esc(title)}">
      <span class="cinematic-season-art">${imagePath ? `<img src="${art(imagePath)}" alt="${esc(title)} poster" loading="lazy" decoding="async">` : '<span class="cinematic-card-fallback" aria-hidden="true"></span>'}${season.isWatched ? '<span class="badge">✓</span>' : ''}</span>
      <span class="cinematic-season-copy"><strong>${esc(title)}</strong>${count ? `<small>${count} ${count === 1 ? 'episode' : 'episodes'}</small>` : ''}</span>
    </button>`;
  }).join('');
  return `<div class="cinematic-season-tabs"><div class="cinematic-season-heading"><span class="cinematic-season-label">Seasons</span><span class="cinematic-season-loading" aria-live="polite" hidden></span></div><div class="cinematic-season-list" role="tablist" aria-label="Choose a season">${cards}</div></div>`;
}

function cinematicSeasonEpisodes(show, episodes, seriesPlayback) {
  const activeEpisode = episodes.find((episode) => episode.ratingKey === seriesPlayback?.episode?.ratingKey) || episodes[0] || null;
  if (!activeEpisode) return '<div class="cinematic-season-empty">No episodes are available for this season.</div>';
  return `<div class="cinematic-episode-copy"><h2><span id="cinematic-episode-number">${esc(activeEpisode.episodeNumber || '')}</span> <span id="cinematic-episode-title">${esc(activeEpisode.title)}</span></h2><p id="cinematic-episode-summary">${esc(activeEpisode.summary || show.summary || '')}</p></div>${cinematicShelf('Episodes', episodes, { episode: true })}`;
}

function personPage(profile) {
  const media = profile?.media || [];
  return `<div class="screen cinematic-page person-page cinematic-person-page">${cinematicSidebar(state.tab)}<main class="cinematic-main">
    <div class="person-ambient"></div><div class="cinematic-utility-scroll">${cinematicBrandHeader({ back: true })}
    <section class="person-hero">
      <div class="person-portrait">${profile?.imagePath ? `<img src="${art(profile.imagePath)}" alt="${esc(profile.name)}">` : `<span>${esc(profile?.name?.[0]?.toUpperCase() || '?')}</span>`}</div>
      <div class="person-copy">
        <span class="eyebrow">Cast profile</span>
        <h1>${esc(profile?.name || 'Cast member')}</h1>
        <p class="person-role">${esc(profile?.role || 'Actor')}</p>
        <p class="person-biography">${esc(profile?.biography || 'No biography is available yet. You can still browse every matching title in this Plex library or open IMDb for more information.')}</p>
        <div class="person-actions">
          ${profile?.imdbUrl ? `<button class="primary" data-action="external" data-url="${esc(profile.imdbUrl)}">Open IMDb ↗</button>` : ''}
          ${profile?.sourceUrl ? `<button class="secondary" data-action="external" data-url="${esc(profile.sourceUrl)}">Biography source ↗</button>` : ''}
        </div>
        ${profile?.sourceLabel ? `<small class="person-source">Biography: ${esc(profile.sourceLabel)} · Library titles: Plex</small>` : '<small class="person-source">Library titles provided by Plex</small>'}
      </div>
    </section>
    <section class="person-library detail-section"><h2 class="section-title">Movies & Shows in Your Library</h2>
      ${media.length ? `<div class="rail">${media.map((item) => cinematicCard(item, { portrait: true })).join('')}</div>` : '<p class="person-empty">No matching movies or shows were returned by this Plex server.</p>'}
    </section></div></main>
  </div>`;
}

function nextUpPage(route) {
  const episode = route.episode;
  const bg = episode.backdropPath || episode.posterPath;
  return `<div class="screen next-up-page">
    <div class="detail-bg">${bg ? `<img src="${art(bg)}" alt="" aria-hidden="true">` : ''}</div>
    <section class="next-up-card">
      <span class="eyebrow">Next episode</span>
      <h1>${esc(episode.title)}</h1>
      <p class="meta">${esc(episode.secondaryTitle || metadata(episode))}</p>
      <p>${route.autoplay ? `Playing automatically in ${route.seconds} seconds.` : 'Autoplay is off. Start the episode when you are ready.'}</p>
      <div class="actions">
        <button class="primary" data-action="play-next" data-key="${esc(episode.ratingKey)}">▶ &nbsp;Play now</button>
        <button class="secondary" data-action="toggle-autoplay">${route.autoplay ? 'Disable autoplay' : 'Enable autoplay'}</button>
        <button class="secondary" data-action="cancel-next">Back to details</button>
      </div>
    </section>
  </div>`;
}

function collectionDetailPage(collection, members) {
  return cinematicUtilityShell('collections', 'cinematic-collection-detail-page', `<section class="cinematic-utility-content">
    <div class="cinematic-page-heading"><span class="cinematic-kicker">Plex collection</span><h1>${esc(collection.title)}</h1><p>${members.length} ${members.length === 1 ? 'title' : 'titles'} in this collection</p></div>
    <div class="grid cinematic-result-grid cinematic-poster-grid">${members.map((item) => cinematicCard(item, { portrait: true })).join('')}</div>
  </section>`, { back: true });
}

function playerPage(payload) {
  return `<div class="screen player-page native-player-page" aria-label="Native libmpv playback">
    <div class="native-player-underlay"><img src="../assets/minova-symbol-color.png" alt=""><span>Native libmpv playback</span></div>
  </div>`;
}

const browsePosition = createBrowsePosition(appRoot, state);

function render() {
  browsePosition.capture();
  continueWatchingMenu.close();
  clearTimeout(nextUpTimer);
  if (!state.config) { appRoot.innerHTML = loading('Starting Minova Cinema…'); refreshUpdateDialog(); return; }
  if (!state.config.connected && !state.config.demoMode) { appRoot.innerHTML = onboarding(); bindPage(); refreshUpdateDialog(); return; }
  if (state.loading) { appRoot.innerHTML = loading(); refreshUpdateDialog(); return; }
  if (state.route.type === 'settings') appRoot.innerHTML = settingsPage();
  else if (state.route.type === 'library') appRoot.innerHTML = cinematicFullLibraryPage(state.route.kind);
  else if (state.route.type === 'detail') appRoot.innerHTML = detailPage(state.route.item, state.route.children || [], state.route.seriesPlayback || null);
  else if (state.route.type === 'person') appRoot.innerHTML = personPage(state.route.profile);
  else if (state.route.type === 'collection') appRoot.innerHTML = collectionDetailPage(state.route.collection, state.route.members);
  else if (state.route.type === 'player') appRoot.innerHTML = playerPage(state.route.payload);
  else if (state.route.type === 'next-up') appRoot.innerHTML = nextUpPage(state.route);
  else appRoot.innerHTML = browsePage();
  bindPage();
  browsePosition.restore();
  refreshUpdateDialog();
  if (state.route.type === 'next-up' && state.route.autoplay) {
    nextUpTimer = setTimeout(() => {
      if (state.route.type !== 'next-up' || !state.route.autoplay) return;
      if (state.route.seconds <= 1) play(state.route.episode.ratingKey, { replace: true });
      else { state.route.seconds -= 1; render(); }
    }, 1000);
  }
}

function bindPage() {
  document.getElementById('connect-form')?.addEventListener('submit', connect);
  document.getElementById('genre-filter')?.addEventListener('change', (event) => {
    state.genre = event.target.value || null;
    render();
    requestAnimationFrame(() => document.getElementById('genre-filter')?.focus({ preventScroll: true }));
  });
  document.getElementById('search-input')?.addEventListener('input', (event) => {
    state.search = event.target.value;
    refreshCinematicSearchResults();
  });
  bindDynamicMediaCards(document);
  bindRailSections(document);
  const autofocus = document.querySelector('[autofocus]');
  if (autofocus) autofocus.focus();
  else if (document.activeElement === document.body) initialFocus()?.focus();
  requestAnimationFrame(() => {
    if (document.activeElement === document.body) initialFocus()?.focus();
  });
}

function bindRailSections(root) {
  root.querySelectorAll('.section').forEach((section) => {
    if (section.dataset.railBound === 'true') return;
    section.dataset.railBound = 'true';
    const rail = section.querySelector('.rail');
    if (!rail) return;
    const refresh = () => updateRailArrows(section);
    rail.addEventListener('scroll', refresh, { passive: true });
    rail.addEventListener('wheel', (event) => {
      event.preventDefault();
      rail.closest('.cinematic-scroll, .cinematic-detail-scroll, .cinematic-utility-scroll, .browse-scroll, .detail-page, .search-page, .collections-page')?.scrollBy({ top: event.deltaY, behavior: 'auto' });
    }, { passive: false });
    requestAnimationFrame(refresh);
  });
}

function refreshCinematicSearchResults({ focusFilter = false } = {}) {
  if (!document.querySelector('.cinematic-search-page')) return;
  const results = cinematicSearchResultsMarkup();
  const grid = document.getElementById('search-results');
  const filters = document.getElementById('search-filters');
  const count = document.getElementById('search-result-count');
  const empty = document.getElementById('search-empty');
  const hint = document.getElementById('search-hint');
  if (grid) grid.innerHTML = results.cards;
  if (filters) filters.innerHTML = results.filters;
  if (count) count.textContent = results.count;
  if (empty) empty.innerHTML = results.empty;
  if (hint) hint.innerHTML = results.hint;
  bindDynamicMediaCards(grid);
  if (focusFilter) requestAnimationFrame(() => document.querySelector(`.cinematic-filter-chip[data-filter="${state.searchFilter}"]`)?.focus());
}

function bindDynamicMediaCards(root) {
  if (!root) return;
  root.querySelectorAll('.media-card').forEach((node) => node.addEventListener('focus', () => {
    const key = node.dataset.key;
    const item = [...state.catalog.movies, ...state.catalog.shows, ...state.catalog.continueWatching].find((entry) => entry.ratingKey === key);
    if (state.tab === 'home' && item) updateHero(item);
    if (state.route.type === 'browse' && ['home', 'movies', 'series'].includes(state.tab) && item) updateCinematicHero(item);
    if (node.matches('.cinematic-episode-card')) updateCinematicEpisode(node);
    if (!browsePosition.isRestoringFocus()) revealRailCard(node, 'smooth');
  }));
}

function revealRailCard(node, behavior = 'auto') {
  const rail = node?.closest('.rail');
  if (!rail) return false;
  const cardRect = node.getBoundingClientRect();
  const railRect = rail.getBoundingClientRect();
  const styles = getComputedStyle(rail);
  const leftInset = Number.parseFloat(styles.scrollPaddingLeft) || Number.parseFloat(styles.paddingLeft) || 0;
  const rightInset = Number.parseFloat(styles.scrollPaddingRight) || Number.parseFloat(styles.paddingRight) || 0;
  let delta = 0;
  if (cardRect.left < railRect.left + leftInset) delta = cardRect.left - railRect.left - leftInset;
  else if (cardRect.right > railRect.right - rightInset) delta = cardRect.right - railRect.right + rightInset;
  if (Math.abs(delta) > 1) rail.scrollBy({ left: delta, behavior });
  (node.closest('.section, .detail-section') || node).scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'auto' });
  setTimeout(() => updateRailArrows(node.closest('.section')), behavior === 'smooth' ? 360 : 0);
  return true;
}

function updateRailArrows(shell) {
  const rail = shell?.querySelector('.rail');
  if (!rail) return;
  const left = shell.querySelector('.rail-arrow-left');
  const right = shell.querySelector('.rail-arrow-right');
  const maximum = Math.max(0, rail.scrollWidth - rail.clientWidth);
  const canGoLeft = rail.scrollLeft > 6;
  const canGoRight = maximum - rail.scrollLeft > 6;
  left?.classList.toggle('is-hidden', !canGoLeft);
  right?.classList.toggle('is-hidden', !canGoRight);
  if (left) left.disabled = !canGoLeft;
  if (right) right.disabled = !canGoRight;
}

function scrollRail(button) {
  const shell = button.closest('.section');
  const rail = shell?.querySelector('.rail');
  if (!rail) return;
  const direction = Number(button.dataset.direction) || 1;
  rail.scrollBy({ left: direction * Math.max(280, rail.clientWidth * .82), behavior: 'smooth' });
  setTimeout(() => updateRailArrows(shell), 360);
}

function jumpToLetter(letter) {
  const normalized = String(letter || '').toUpperCase();
  const target = document.querySelector(`[data-alpha-group="${normalized}"], [data-alpha-start="${normalized}"]`);
  if (!target) {
    showToast(`No ${state.tab === 'series' ? 'series' : 'movies'} beginning with ${normalized}.`);
    return false;
  }
  target.scrollIntoView({ block: 'start', behavior: 'auto' });
  const first = target.matches('.media-card') ? target : target.querySelector('.media-card');
  requestAnimationFrame(() => first?.focus({ preventScroll: true }));
  return true;
}

function visibleElements(selector, root = document) {
  return [...root.querySelectorAll(selector)].filter((node) => node.offsetParent !== null && !node.disabled);
}

function initialFocus() {
  if (state.route.type === 'library') return document.querySelector('.cinematic-back') || document.getElementById('genre-filter') || document.querySelector('.cinematic-full-library-page .media-card');
  if (state.route.type === 'detail') return document.querySelector('.detail-copy .primary') || document.querySelector('.detail-copy .secondary') || document.querySelector('.back-button');
  if (state.route.type === 'person') return document.querySelector('.cinematic-back, .person-actions button');
  if (state.route.type === 'collection') return document.querySelector('.cinematic-back, .cinematic-collection-detail-page .media-card');
  if (state.route.type === 'settings') return document.querySelector('.cinematic-side-settings, #quality');
  if (state.route.type === 'player') return null;
  if (state.route.type === 'browse' && ['movies', 'series'].includes(state.tab)) return document.querySelector('.cinematic-section-nav .active') || document.querySelector('.cinematic-sidebar .active');
  if (state.route.type === 'browse' && ['home', 'watchlist'].includes(state.tab)) return document.querySelector('.cinematic-sidebar .active');
  if (state.route.type === 'browse' && ['collections', 'search'].includes(state.tab)) return document.querySelector(`.cinematic-sidebar [data-tab="${state.tab}"]`);
  return document.querySelector(`.topbar [data-tab="${state.tab}"]`) || document.querySelector('.topbar button');
}

function focusNode(node) {
  if (!node) return false;
  node.focus({ preventScroll: true });
  if (!revealRailCard(node)) node.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'auto' });
  return true;
}

function closestHorizontal(nodes, source) {
  if (!nodes.length) return null;
  const rect = source.getBoundingClientRect();
  const x = rect.left + rect.width / 2;
  return [...nodes].sort((a, b) => {
    const ar = a.getBoundingClientRect(); const br = b.getBoundingClientRect();
    return Math.abs(ar.left + ar.width / 2 - x) - Math.abs(br.left + br.width / 2 - x);
  })[0];
}

function focusHeaderFor(active) {
  const currentTab = active?.dataset?.tab || state.tab;
  return focusNode(document.querySelector(`.cinematic-sidebar [data-tab="${currentTab}"]`) || document.querySelector(`.cinematic-sidebar [data-tab="${state.tab}"]`) || document.querySelector(`.topbar [data-tab="${currentTab}"]`) || document.querySelector(`.topbar [data-tab="${state.tab}"]`) || document.querySelector('.topbar button'));
}

function navigateRail(active, key) {
  const rail = active.closest('.rail');
  if (!rail) return false;
  const cards = visibleElements('.media-card, .credit-card[tabindex="0"]', rail);
  const index = cards.indexOf(active);
  if (key === 'ArrowLeft') return focusNode(cards[index - 1]);
  if (key === 'ArrowRight') return focusNode(cards[index + 1]);
  const rails = visibleElements('.rail');
  const railIndex = rails.indexOf(rail);
  if (key === 'ArrowUp') {
    if (railIndex > 0) {
      const previousCards = visibleElements('.media-card, .credit-card[tabindex="0"]', rails[railIndex - 1]);
      return focusNode(closestHorizontal(previousCards, active));
    }
    return focusNode(document.querySelector('.cinematic-hero .primary, .cinematic-hero .secondary, .hero .primary, .hero .secondary, #genre-filter')) || focusHeaderFor(active);
  }
  if (key === 'ArrowDown' && railIndex >= 0 && railIndex < rails.length - 1) {
    const nextCards = visibleElements('.media-card, .credit-card[tabindex="0"]', rails[railIndex + 1]);
    return focusNode(closestHorizontal(nextCards, active));
  }
  return false;
}

function navigateGrid(active, key) {
  const grid = active.closest('.grid');
  if (!grid) return false;
  const cards = visibleElements('.media-card', grid);
  const index = cards.indexOf(active);
  if (index < 0) return false;
  const group = active.closest('.alpha-group');
  const groups = group ? visibleElements('.alpha-group') : [];
  const groupIndex = groups.indexOf(group);
  if (key === 'ArrowLeft') {
    if (index > 0) return focusNode(cards[index - 1]);
    if (groupIndex > 0) return focusNode(visibleElements('.media-card', groups[groupIndex - 1]).at(-1));
    return false;
  }
  if (key === 'ArrowRight') {
    if (index < cards.length - 1) return focusNode(cards[index + 1]);
    if (groupIndex >= 0 && groupIndex < groups.length - 1) return focusNode(visibleElements('.media-card', groups[groupIndex + 1])[0]);
    return false;
  }
  const activeRect = active.getBoundingClientRect();
  const rows = [];
  for (const cardNode of cards) {
    const rect = cardNode.getBoundingClientRect();
    let row = rows.find((candidate) => Math.abs(candidate.top - rect.top) < 8);
    if (!row) { row = { top: rect.top, nodes: [] }; rows.push(row); }
    row.nodes.push(cardNode);
  }
  rows.sort((a, b) => a.top - b.top);
  const rowIndex = rows.findIndex((row) => row.nodes.includes(active));
  if (key === 'ArrowUp') {
    if (rowIndex > 0) return focusNode(closestHorizontal(rows[rowIndex - 1].nodes, active));
    if (groupIndex > 0) {
      const previous = visibleElements('.media-card', groups[groupIndex - 1]);
      return focusNode(closestHorizontal(previous.slice(-Math.max(1, rows[0]?.nodes.length || 1)), active));
    }
    if (grid.id === 'search-results') return focusNode(document.getElementById('search-input'));
    return focusNode(document.getElementById('genre-filter')) || focusHeaderFor(active);
  }
  if (key === 'ArrowDown' && rowIndex < rows.length - 1) {
    return focusNode(closestHorizontal(rows[rowIndex + 1].nodes, active));
  }
  if (key === 'ArrowDown' && groupIndex >= 0 && groupIndex < groups.length - 1) {
    return focusNode(closestHorizontal(visibleElements('.media-card', groups[groupIndex + 1]), active));
  }
  return false;
}

function navigateDpad(key) {
  const active = document.activeElement;
  if (!active || active === document.body) return focusNode(initialFocus());

  if (active.matches('#server')) {
    if (key === 'ArrowDown') return focusNode(document.getElementById('token'));
    return false;
  }
  if (active.matches('#token')) {
    if (key === 'ArrowUp') return focusNode(document.getElementById('server'));
    if (key === 'ArrowRight') return focusNode(document.querySelector('.token-toggle'));
    if (key === 'ArrowDown') return focusNode(document.querySelector('.connect-button'));
    return false;
  }
  if (active.matches('.token-toggle')) {
    if (key === 'ArrowLeft') return focusNode(document.getElementById('token'));
    if (key === 'ArrowDown') return focusNode(document.querySelector('.connect-button'));
    if (key === 'ArrowUp') return focusNode(document.getElementById('server'));
  }
  if (active.matches('.connect-button') && key === 'ArrowUp') return focusNode(document.getElementById('token'));

  if (active.matches('#search-input')) {
    if (key === 'ArrowDown') return focusNode(document.querySelector('.cinematic-filter-chip.active, #search-results .media-card'));
    if (key === 'ArrowUp') return focusHeaderFor(active);
    return false;
  }
  if (active.matches('.cinematic-filter-chip')) {
    const chips = visibleElements('.cinematic-filter-chip');
    const index = chips.indexOf(active);
    if (key === 'ArrowLeft') return focusNode(chips[index - 1]);
    if (key === 'ArrowRight') return focusNode(chips[index + 1]);
    if (key === 'ArrowUp') return focusNode(document.getElementById('search-input') || document.querySelector('.cinematic-hero .primary, .cinematic-hero .secondary'));
    if (key === 'ArrowDown') return focusNode(document.querySelector('#search-results .media-card, .cinematic-watchlist-library .media-card'));
    return false;
  }
  if (active.matches('select')) {
    if (key === 'ArrowUp') {
      if (active.id === 'autoplay-next') return focusNode(document.getElementById('enhancement'));
      if (active.id === 'enhancement') return focusNode(document.getElementById('quality'));
      if (active.id === 'grid-organization') return focusNode(document.querySelector('[data-action="fullscreen"]'));
      return focusHeaderFor(active);
    }
    if (key === 'ArrowDown') {
      if (active.id === 'quality') return focusNode(document.getElementById('enhancement'));
      if (active.id === 'enhancement') return focusNode(document.getElementById('autoplay-next'));
      if (active.id === 'genre-filter') return focusNode(document.querySelector('.grid .media-card, .rail .media-card'));
      if (active.id === 'grid-organization') return focusNode(document.querySelector('[data-action="save-browsing"]'));
      return focusNode(document.querySelector('.settings-page button'));
    }
    if (key === 'ArrowLeft' || key === 'ArrowRight') {
      const delta = key === 'ArrowLeft' ? -1 : 1;
      active.selectedIndex = Math.max(0, Math.min(active.options.length - 1, active.selectedIndex + delta));
      active.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    }
    return false;
  }
  if (active.matches('video')) return false;

  if (active.matches('.cinematic-back')) {
    if (key === 'ArrowLeft') return focusNode(document.querySelector(`.cinematic-sidebar [data-tab="${state.tab}"]`));
    if (key === 'ArrowRight' || key === 'ArrowDown') return focusNode(document.getElementById('genre-filter') || document.querySelector('.cinematic-full-library-page .media-card, .detail-copy .primary, .detail-copy .secondary'));
    return false;
  }

  const navButtons = visibleElements('.topbar button');
  const cinematicSidebarNode = active.closest('.cinematic-sidebar');
  if (cinematicSidebarNode) {
    const buttons = visibleElements('button', cinematicSidebarNode);
    const index = buttons.indexOf(active);
    if (key === 'ArrowUp') return focusNode(buttons[index - 1]);
    if (key === 'ArrowDown') return focusNode(buttons[index + 1]);
    if (key === 'ArrowRight') {
      if (state.route.type === 'settings') return focusNode(document.getElementById('quality'));
      if (state.route.type === 'library') return focusNode(document.querySelector('.cinematic-back, #genre-filter, .cinematic-full-library-page .media-card'));
      if (state.tab === 'search') return focusNode(document.getElementById('search-input'));
      if (state.tab === 'collections') return focusNode(document.querySelector('.cinematic-collection-card'));
      return focusNode(document.querySelector('.cinematic-section-nav .active, .cinematic-hero .primary, .cinematic-hero .secondary, .cinematic-rows .media-card'));
    }
    return false;
  }
  const cinematicTabs = active.closest('.cinematic-section-nav');
  if (cinematicTabs) {
    const buttons = visibleElements('button', cinematicTabs);
    const index = buttons.indexOf(active);
    if (key === 'ArrowLeft') return focusNode(buttons[index - 1]);
    if (key === 'ArrowRight') return focusNode(buttons[index + 1]);
    if (key === 'ArrowDown') return focusNode(document.querySelector('.cinematic-hero .primary, .cinematic-hero .secondary, .cinematic-rows .media-card'));
    if (key === 'ArrowUp') return focusNode(document.querySelector(`.cinematic-sidebar [data-tab="${state.tab}"]`));
  }
  if (active.closest('.topbar')) {
    const index = navButtons.indexOf(active);
    if (key === 'ArrowLeft') return focusNode(navButtons[index - 1]);
    if (key === 'ArrowRight') return focusNode(navButtons[index + 1]);
    if (key === 'ArrowDown') {
      if (state.route.type === 'settings') return focusNode(document.getElementById('quality'));
      if (state.tab === 'home') return focusNode(document.querySelector('.home-shelves .media-card'));
      if (state.tab === 'search') return focusNode(document.getElementById('search-input'));
      if (state.tab === 'collections') return focusNode(document.querySelector('.collections-page .media-card'));
      return focusNode(document.querySelector('#genre-filter, .grid .media-card, .rail .media-card'));
    }
    return false;
  }

  const actionRow = active.closest('.actions');
  if (actionRow) {
    const actions = visibleElements('button', actionRow); const index = actions.indexOf(active);
    if (key === 'ArrowLeft') return focusNode(actions[index - 1]);
    if (key === 'ArrowRight') return focusNode(actions[index + 1]);
    if (key === 'ArrowUp') return state.route.type === 'detail' ? focusNode(document.querySelector('.cinematic-back, .back-button')) : focusHeaderFor(active);
    if (key === 'ArrowDown') return focusNode(document.querySelector('.section .media-card, .detail-section .media-card, .detail-section .credit-card'));
  }

  const seasonTabs = active.closest('.cinematic-season-tabs');
  if (seasonTabs) {
    const buttons = visibleElements('[data-action="season"]', seasonTabs);
    const index = buttons.indexOf(active);
    if (key === 'ArrowLeft') return focusNode(buttons[index - 1]);
    if (key === 'ArrowRight') return focusNode(buttons[index + 1]);
    if (key === 'ArrowUp') return focusNode(document.querySelector('.cinematic-series-detail .cinematic-actions button'));
    if (key === 'ArrowDown') return focusNode(document.querySelector('.cinematic-series-content .cinematic-episode-card'));
    return false;
  }

  const toolbar = active.closest('.toolbar');
  if (toolbar) {
    const controls = visibleElements('button', toolbar); const index = controls.indexOf(active);
    if (key === 'ArrowLeft') return focusNode(controls[index - 1]);
    if (key === 'ArrowRight') return focusNode(controls[index + 1]);
    if (key === 'ArrowUp') return focusHeaderFor(active);
    if (key === 'ArrowDown') return focusNode(document.querySelector('.grid .media-card, .rail .media-card'));
  }

  if (active.closest('.grid')) return navigateGrid(active, key);
  if (active.closest('.rail')) return navigateRail(active, key);

  if (state.route.type === 'settings') {
    const controls = visibleElements('.settings-page select, .settings-page button');
    const index = controls.indexOf(active);
    if (key === 'ArrowDown' || key === 'ArrowRight') return focusNode(controls[index + 1]);
    if (key === 'ArrowUp' || key === 'ArrowLeft') return index > 0 ? focusNode(controls[index - 1]) : focusHeaderFor(active);
  }
  return focusSpatial(key);
}

function updateHero(item) {
  state.hero = item;
  const bg = document.querySelector('.hero-bg');
  if (bg && (item.backdropPath || item.posterPath)) bg.style.backgroundImage = `url('${art(item.backdropPath || item.posterPath)}')`;
  const title = document.getElementById('hero-title');
  const meta = document.getElementById('hero-meta');
  const summary = document.getElementById('hero-summary');
  if (title) title.textContent = item.title;
  if (meta) meta.textContent = metadata(item);
  if (summary) summary.textContent = item.summary || item.tagline || '';
}

function updateCinematicHero(item) {
  state.cinematicHeroKey = item.ratingKey;
  const background = document.getElementById('cinematic-hero-bg');
  const imagePath = item.backdropPath || item.posterPath;
  if (background && imagePath) background.innerHTML = `<img src="${art(imagePath)}" alt="" aria-hidden="true">`;
  const title = document.getElementById('cinematic-hero-title');
  const meta = document.getElementById('cinematic-hero-meta');
  const summary = document.getElementById('cinematic-hero-summary');
  if (title) title.textContent = item.title || '';
  if (meta) meta.textContent = metadata(item);
  if (summary) summary.textContent = item.summary || '';
  const actions = document.querySelector('.cinematic-hero .actions');
  if (actions) actions.innerHTML = `${item.kind !== 'show' ? `<button class="primary" data-action="play" data-key="${esc(item.ratingKey)}">▶ <span>${item.progress > 0 ? 'Resume' : 'Play'}</span></button>` : ''}<button class="secondary" data-action="open" data-key="${esc(item.ratingKey)}">More info</button>`;
}

function updateCinematicEpisode(cardNode) {
  const number = document.getElementById('cinematic-episode-number');
  const title = document.getElementById('cinematic-episode-title');
  const summary = document.getElementById('cinematic-episode-summary');
  if (number) number.textContent = cardNode.dataset.episodeNumber || '';
  if (title) title.textContent = cardNode.dataset.episodeTitle || '';
  if (summary) summary.textContent = cardNode.dataset.episodeSummary || state.route.item?.summary || '';
}

async function connect(event) {
  event.preventDefault();
  const server = document.getElementById('server').value;
  const token = document.getElementById('token').value;
  state.error = null; state.loading = true; render();
  try {
    await window.minova.connect(server, token);
    state.config = await window.minova.config();
    await loadCatalog();
  } catch (error) {
    state.loading = false; state.error = errorMessage(error); render();
  }
}

async function startPlexSignIn() {
  state.error = null;
  state.plexSignIn = { status: 'starting', code: '', authorizationUrl: '', servers: [], error: null };
  render();
  try {
    const challenge = await window.minova.plexSignIn.start();
    state.plexSignIn = {
      status: 'waiting',
      code: challenge.code,
      authorizationUrl: challenge.authorizationUrl,
      servers: [],
      error: null,
    };
    render();
    const result = await window.minova.plexSignIn.awaitAuthorization();
    if (result.status === 'select-server') {
      state.plexSignIn = { ...state.plexSignIn, status: 'select-server', servers: result.servers };
      render();
      return;
    }
    state.plexSignIn = { ...state.plexSignIn, status: 'connecting', serverName: result.serverName || 'Plex' };
    state.config = await window.minova.config();
    await loadCatalog();
  } catch (error) {
    if (state.plexSignIn.status === 'idle') return;
    state.plexSignIn = { ...state.plexSignIn, status: 'error', error: errorMessage(error) };
    render();
  }
}

async function selectPlexServer(serverId) {
  const choice = state.plexSignIn.servers.find((server) => server.id === serverId);
  state.plexSignIn = { ...state.plexSignIn, status: 'connecting', serverName: choice?.name || 'Plex' };
  render();
  try {
    await window.minova.plexSignIn.selectServer(serverId);
    state.config = await window.minova.config();
    await loadCatalog();
  } catch (error) {
    state.plexSignIn = { ...state.plexSignIn, status: 'error', error: errorMessage(error) };
    render();
  }
}

async function cancelPlexSignIn() {
  await window.minova.plexSignIn.cancel().catch(() => {});
  state.plexSignIn = { status: 'idle', code: '', authorizationUrl: '', servers: [], error: null };
  render();
}

async function loadCatalog() {
  state.loading = true; render();
  try {
    state.catalog = await window.minova.loadCatalog();
    state.catalogSyncedAt = Date.now();
    state.hero = unfinishedContinueWatching(visibleContinueWatching(state.catalog))[0] || state.catalog.movies[0] || state.catalog.shows[0] || null;
    state.loading = false; state.error = null; state.route = { type: 'browse' };
    if (['movies', 'grid-click'].includes(state.config.captureView)) state.tab = 'movies';
    else if (state.config.captureView === 'series') state.tab = 'series';
    else if (state.config.captureView === 'collections') state.tab = 'collections';
    else if (state.config.captureView === 'watchlist') state.tab = 'watchlist';
    else if (state.config.captureView === 'search') { state.tab = 'search'; state.search = 'the'; }
    else if (['settings', 'update-dialog'].includes(state.config.captureView)) state.route = { type: 'settings' };
    else if (state.config.captureView === 'detail') state.route = { type: 'detail', item: state.catalog.movies[0] || state.catalog.shows[0], children: [] };
    else if (state.config.captureView === 'collection-detail') {
      state.tab = 'collections';
      const collection = state.catalog.collections?.[0];
      const members = collection ? await window.minova.collection(collection.ratingKey).catch(() => []) : [];
      state.route = { type: 'collection', collection: collection || { title: 'Collection' }, members };
    }
    else if (state.config.captureView === 'series-detail') {
      state.tab = 'series';
      const item = state.catalog.shows[0];
      const children = item ? await window.minova.children(item.ratingKey) : [];
      const seriesPlayback = item ? await resolveSeriesPlayback(item, children) : null;
      const activeSeason = children.find((season) => season.ratingKey === seriesPlayback?.episode?.parentRatingKey) || children[0];
      const episodes = activeSeason ? await window.minova.children(activeSeason.ratingKey).catch(() => []) : [];
      state.route = { type: 'detail', item, children, seriesPlayback, activeSeasonKey: activeSeason?.ratingKey || null, episodes };
    }
    if (state.config.demoMode && state.config.captureView === 'update-dialog') {
      state.update = { status: 'available', currentVersion: '1.0.3', availableVersion: '1.0.4', progress: 0, message: 'Minova Cinema 1.0.4 is available.' };
    }
    render();
  } catch (error) {
    state.loading = false; state.error = errorMessage(error);
    appRoot.innerHTML = `<div class="screen onboarding"><div class="connect-card">${logoMarkup()}<h1>Couldn’t load Plex</h1><p class="error">${esc(state.error)}</p><div class="actions"><button class="primary" data-action="retry">Try again</button><button class="secondary" data-action="settings">Connection settings</button></div></div></div>`;
  }
}

async function syncCatalog(button = null, { silent = false } = {}) {
  if (state.syncing || (!state.config?.connected && !state.config?.demoMode)) return false;
  state.syncing = true;
  const previousLabel = button?.textContent;
  if (button) { button.disabled = true; button.textContent = 'Syncing…'; }
  try {
    const catalog = await window.minova.loadCatalog();
    state.catalog = catalog;
    state.hero = unfinishedContinueWatching(visibleContinueWatching(catalog))[0] || catalog.movies[0] || catalog.shows[0] || null;
    state.catalogSyncedAt = Date.now();
    if (!silent) showToast('Plex library synced.');
    return true;
  } catch (error) {
    if (!silent) showToast(`Could not sync Plex: ${errorMessage(error)}`);
    return false;
  } finally {
    state.syncing = false;
    if (button?.isConnected) { button.disabled = false; button.textContent = previousLabel; }
  }
}

async function refreshAfterLibraryMutation() {
  const route = state.route;
  await syncCatalog(null, { silent: true });
  if (route.type === 'detail' && route.item?.ratingKey) {
    const item = await window.minova.details(route.item.ratingKey).catch(() => route.item);
    const seriesPlayback = item?.kind === 'show' ? await resolveSeriesPlayback(item, route.children || []) : route.seriesPlayback;
    state.route = { ...route, item, seriesPlayback };
  }
  render();
}

function pushRoute(route) { state.routeStack.push(state.route); state.route = route; render(); }

function goBack() {
  stopPlayback();
  state.route = state.routeStack.pop() || { type: 'browse' };
  render();
}

function findItem(key) {
  return [...state.catalog.movies, ...state.catalog.shows, ...state.catalog.continueWatching, ...state.catalog.watchlist].find((item) => item.ratingKey === key);
}

function episodeOrder(left, right) {
  const seasonValue = (item) => Number(item.seasonNumber || 0) === 0 ? 10000 : Number(item.seasonNumber || 0);
  return seasonValue(left) - seasonValue(right) || Number(left.episodeNumber || 0) - Number(right.episodeNumber || 0);
}

async function resolveSeriesPlayback(show, seasons) {
  const continueEpisodes = unfinishedContinueWatching(state.catalog.continueWatching.filter((item) => item.kind === 'episode' && item.grandparentRatingKey === show.ratingKey));
  const orderedSeasons = [...seasons].filter((item) => item.kind === 'season').sort((left, right) => episodeOrder(left, right));
  const episodeGroups = await Promise.all(orderedSeasons.map((season) => window.minova.children(season.ratingKey).catch(() => [])));
  const episodes = episodeGroups.flat().filter((item) => item.kind === 'episode').sort(episodeOrder);
  const episode = continueEpisodes.find((item) => item.viewOffsetMs > 0 && !item.isWatched)
    || continueEpisodes.find((item) => !item.isWatched)
    || episodes.find((item) => item.viewOffsetMs > 0 && !item.isWatched)
    || episodes.find((item) => !item.isWatched)
    || episodes[0]
    || continueEpisodes[0]
    || null;
  return {
    episode,
    hasProgress: Number(show.viewedCount || 0) > 0 || show.isWatched || continueEpisodes.length > 0,
  };
}

async function openDetails(key) {
  seasonSelectionRequest += 1;
  pushRoute({ type: 'detail', item: findItem(key) || { ratingKey: key, title: 'Loading…' }, children: [] });
  const pendingRoute = state.route;
  try {
    const item = await window.minova.details(key);
    const children = item?.kind === 'show' || item?.kind === 'season' ? await window.minova.children(key) : [];
    const seriesPlayback = item?.kind === 'show' ? await resolveSeriesPlayback(item, children) : null;
    const activeSeason = item?.kind === 'show' ? children.find((season) => season.ratingKey === seriesPlayback?.episode?.parentRatingKey) || children[0] : null;
    const episodes = activeSeason ? await window.minova.children(activeSeason.ratingKey).catch(() => []) : [];
    if (state.route !== pendingRoute) return;
    state.route = {
      type: 'detail',
      item: item || findItem(key) || pendingRoute.item,
      children,
      seriesPlayback,
      activeSeasonKey: activeSeason?.ratingKey || null,
      episodes,
      seasonEpisodes: activeSeason ? { [activeSeason.ratingKey]: episodes } : {},
    };
    render();
  } catch (error) {
    if (state.route !== pendingRoute) return;
    showToast(errorMessage(error));
    goBack();
  }
}

function focusSeason(key) {
  requestAnimationFrame(() => {
    const target = document.querySelector(`.cinematic-season-tabs [data-key="${CSS.escape(key)}"]`);
    if (!target) return;
    target.focus({ preventScroll: true });
    const list = target.closest('.cinematic-season-list');
    if (!list) return;
    const card = target.getBoundingClientRect();
    const rail = list.getBoundingClientRect();
    if (card.left < rail.left) list.scrollBy({ left: card.left - rail.left - 8, behavior: 'smooth' });
    else if (card.right > rail.right) list.scrollBy({ left: card.right - rail.right + 8, behavior: 'smooth' });
  });
}

async function selectSeason(key) {
  const route = state.route;
  if (route.type !== 'detail' || route.item?.kind !== 'show') return;
  const season = route.children?.find((entry) => entry.ratingKey === key);
  if (!season) return;
  if (route.activeSeasonKey === key && route.episodes?.length) {
    focusSeason(key);
    return;
  }

  const request = ++seasonSelectionRequest;
  const previousSeasonKey = route.activeSeasonKey;
  const previousEpisodes = route.episodes || [];
  const scroller = document.querySelector('.cinematic-detail-scroll');
  const scrollTop = scroller?.scrollTop || 0;
  const panel = document.querySelector('.cinematic-season-panel');
  const loading = document.querySelector('.cinematic-season-loading');
  document.querySelectorAll('.cinematic-season-card').forEach((button) => {
    const selected = button.dataset.key === key;
    button.classList.toggle('active', selected);
    button.setAttribute('aria-selected', String(selected));
  });
  panel?.classList.add('is-loading');
  panel?.setAttribute('aria-busy', 'true');
  if (loading) {
    loading.hidden = false;
    loading.textContent = `Loading ${seasonDisplayTitle(season)}…`;
  }
  state.route = { ...route, activeSeasonKey: key, episodes: previousEpisodes };
  focusSeason(key);

  try {
    const cached = route.seasonEpisodes?.[key];
    const episodes = cached || (await window.minova.children(key)).filter((item) => item.kind === 'episode');
    if (request !== seasonSelectionRequest || state.route.type !== 'detail' || state.route.activeSeasonKey !== key) return;
    state.route = {
      ...state.route,
      episodes,
      seasonEpisodes: { ...(state.route.seasonEpisodes || {}), [key]: episodes },
    };
    const livePanel = document.querySelector('.cinematic-season-panel');
    if (livePanel) {
      livePanel.innerHTML = cinematicSeasonEpisodes(state.route.item, episodes, state.route.seriesPlayback);
      bindDynamicMediaCards(livePanel);
      bindRailSections(livePanel);
      livePanel.classList.remove('is-loading');
      livePanel.classList.add('is-entering');
      livePanel.setAttribute('aria-busy', 'false');
      requestAnimationFrame(() => requestAnimationFrame(() => livePanel.classList.remove('is-entering')));
    }
    const liveLoading = document.querySelector('.cinematic-season-loading');
    if (liveLoading) { liveLoading.hidden = true; liveLoading.textContent = ''; }
    if (scroller) scroller.scrollTop = scrollTop;
    focusSeason(key);
  } catch (error) {
    if (request !== seasonSelectionRequest || state.route.type !== 'detail' || state.route.activeSeasonKey !== key) return;
    state.route = { ...state.route, activeSeasonKey: previousSeasonKey, episodes: previousEpisodes };
    document.querySelectorAll('.cinematic-season-card').forEach((button) => {
      const selected = button.dataset.key === previousSeasonKey;
      button.classList.toggle('active', selected);
      button.setAttribute('aria-selected', String(selected));
    });
    panel?.classList.remove('is-loading');
    panel?.setAttribute('aria-busy', 'false');
    if (loading) { loading.hidden = true; loading.textContent = ''; }
    if (scroller) scroller.scrollTop = scrollTop;
    if (previousSeasonKey) focusSeason(previousSeasonKey);
    showToast(`Could not load this season: ${errorMessage(error)}`);
  }
}

async function openCollection(key) {
  const collection = state.catalog.collections.find((item) => item.ratingKey === key);
  try {
    const members = await window.minova.collection(key);
    pushRoute({ type: 'collection', collection, members });
  } catch (error) { showToast(errorMessage(error)); }
}

async function play(key, { replace = false, restart = false } = {}) {
  const previousRoute = state.route;
  if (!replace) state.routeStack.push(previousRoute);
  state.route = { type: 'player', payload: null };
  render();
  try {
    const payload = await window.minova.nativePlayer.start(key, state.config.quality || 'original', restart);
    state.route = { type: 'player', payload };
    render();
  } catch (error) {
    if (!replace) state.routeStack.pop();
    state.route = previousRoute;
    render();
    showToast(errorMessage(error));
  }
}

async function openPerson(credit) {
  pushRoute({ type: 'person', profile: { ...credit, media: [], biography: 'Loading profile…' } });
  try {
    const profile = await window.minova.person(credit);
    if (state.route.type === 'person') { state.route = { type: 'person', profile }; render(); }
  } catch (error) {
    showToast(errorMessage(error));
    goBack();
  }
}

function stopPlayback() {
  if (state.route.type === 'player') window.minova.nativePlayer.stop().catch(() => {});
}

const continueWatchingMenu = bindContinueWatchingMenu({
  root: appRoot, state, findItem, render, open: openDetails,
  play: (key) => play(key, { restart: true }), notify: showToast, toast: toastNode,
});

document.addEventListener('click', async (event) => {
  const target = event.target.closest('[data-action]');
  if (!target) {
    document.querySelectorAll('.cinematic-more-menu:not([hidden])').forEach((menu) => { menu.hidden = true; });
    return;
  }
  const { action, key } = target.dataset;
  if (action !== 'more') document.querySelectorAll('.cinematic-more-menu:not([hidden])').forEach((menu) => { menu.hidden = true; });
  if (action === 'tab') { state.tab = target.dataset.tab; state.genre = null; state.route = { type: 'browse' }; render(); }
  else if (action === 'open-library') {
    const kind = target.dataset.kind === 'series' ? 'series' : 'movies';
    state.tab = kind;
    state.genre = null;
    pushRoute({ type: 'library', kind });
  }
  else if (action === 'search-filter') {
    state.searchFilter = target.dataset.filter || 'all';
    refreshCinematicSearchResults({ focusFilter: true });
  }
  else if (action === 'watchlist-filter') {
    state.watchlistFilter = target.dataset.filter || 'all';
    render();
    requestAnimationFrame(() => document.querySelector(`.cinematic-watchlist-library .cinematic-filter-chip[data-filter="${state.watchlistFilter}"]`)?.focus());
  }
  else if (action === 'open') openDetails(key);
  else if (action === 'person') openPerson({
    personId: target.dataset.personId,
    name: target.dataset.personName,
    role: target.dataset.personRole,
    imagePath: target.dataset.personImage || null,
  });
  else if (action === 'collection') openCollection(key);
  else if (action === 'play') play(key);
  else if (action === 'play-next') play(key, { replace: true });
  else if (action === 'cancel-next') {
    state.route = state.routeStack.pop() || { type: 'browse' };
    render();
  }
  else if (action === 'toggle-autoplay') {
    state.route.autoplay = !state.route.autoplay;
    state.route.seconds = 10;
    state.config.autoplayNextEpisode = state.route.autoplay;
    await window.minova.savePreferences({ autoplayNextEpisode: state.route.autoplay });
    render();
  }
  else if (action === 'external') window.minova.openExternal(target.dataset.url);
  else if (action === 'back') goBack();
  else if (action === 'settings') pushRoute({ type: 'settings' });
  else if (action === 'fullscreen') window.minova.fullscreen();
  else if (action === 'plex-sign-in') startPlexSignIn();
  else if (action === 'plex-open') window.minova.openExternal(state.plexSignIn.authorizationUrl);
  else if (action === 'plex-cancel') cancelPlexSignIn();
  else if (action === 'plex-select-server') selectPlexServer(target.dataset.serverId);
  else if (action === 'toggle-manual') { state.manualSetup = !state.manualSetup; render(); }
  else if (action === 'rail-scroll') scrollRail(target);
  else if (action === 'more') {
    const menu = target.closest('.cinematic-more-wrap')?.querySelector('.cinematic-more-menu');
    if (menu) {
      menu.hidden = !menu.hidden;
      target.setAttribute('aria-expanded', String(!menu.hidden));
      if (!menu.hidden) requestAnimationFrame(() => menu.querySelector('button')?.focus());
    }
  }
  else if (action === 'season') {
    await selectSeason(key);
  }
  else if (action === 'alpha-jump') jumpToLetter(target.dataset.letter);
  else if (action === 'sync') await syncCatalog(target);
  else if (action === 'restore-continue-watching') await restoreHiddenTitles(state, render, showToast);
  else if (action === 'check-update') {
    try {
      state.update = await window.minova.updates.check();
      refreshUpdateCard();
    } catch (error) { showToast(errorMessage(error)); }
  }
  else if (action === 'install-update') {
    dismissedUpdateVersion = null;
    try {
      const update = await window.minova.updates.install();
      if (update) state.update = update;
      refreshUpdateCard(); refreshUpdateDialog();
    }
    catch (error) { showToast(errorMessage(error)); }
  }
  else if (action === 'dismiss-update') {
    dismissedUpdateVersion = state.update?.availableVersion || null;
    refreshUpdateDialog();
  }
  else if (action === 'toggle-token') {
    const token = document.getElementById('token');
    const showing = token?.type === 'text';
    if (token) token.type = showing ? 'password' : 'text';
    target.textContent = showing ? 'Show' : 'Hide';
    target.setAttribute('aria-label', `${showing ? 'Show' : 'Hide'} Plex token`);
  }
  else if (action === 'layout') { state.layout = state.layout === 'rows' ? 'grid' : 'rows'; render(); }
  else if (action === 'genre') { state.genre = target.dataset.genre || null; render(); }
  else if (action === 'retry') loadCatalog();
  else if (action === 'save-settings') {
    state.config.quality = document.getElementById('quality').value;
    state.config.enhancement = document.getElementById('enhancement').value;
    state.config.autoplayNextEpisode = document.getElementById('autoplay-next').value === 'on';
    await window.minova.savePreferences({ quality: state.config.quality, enhancement: state.config.enhancement, autoplayNextEpisode: state.config.autoplayNextEpisode }); showToast('Native playback settings saved.');
  } else if (action === 'save-artwork-cache') {
    state.config.artworkCacheEnabled = document.getElementById('artwork-cache').value === 'on';
    await window.minova.savePreferences({ artworkCacheEnabled: state.config.artworkCacheEnabled });
    showToast(state.config.artworkCacheEnabled ? 'New artwork will be saved for offline use.' : 'New artwork will no longer be saved. Existing files were kept.');
  } else if (action === 'clear-artwork-cache') {
    const result = await window.minova.clearArtworkCache();
    state.config.artworkCacheBytes = result.bytes;
    state.config.artworkCacheEntries = result.entries;
    render();
    showToast('Saved artwork cleared. Your Plex login and preferences were kept.');
  } else if (action === 'save-browsing') {
    state.config.splitAlphabetical = document.getElementById('grid-organization').value === 'sections';
    await window.minova.savePreferences({ splitAlphabetical: state.config.splitAlphabetical });
    showToast(state.config.splitAlphabetical ? 'Grid will use separate A–Z sections.' : 'Grid will stay compact and continuous.');
  } else if (action === 'switch-ui') {
    const mode = document.getElementById('ui-mode').value;
    target.disabled = true;
    target.textContent = 'Switching…';
    await window.minova.setUiMode(mode);
  } else if (action === 'disconnect') {
    await window.minova.disconnect(); state.config = await window.minova.config(); state.catalog = null; state.routeStack = []; state.route = { type: 'browse' }; state.plexSignIn = { status: 'idle', code: '', authorizationUrl: '', servers: [], error: null }; render();
  } else if (action === 'watched') {
    try { await window.minova.setWatched(key, target.dataset.value === 'true'); showToast('Plex watched state updated.'); await refreshAfterLibraryMutation(); }
    catch (error) { showToast(errorMessage(error)); }
  } else if (action === 'watchlist') {
    try { await window.minova.setWatchlisted(target.dataset.provider, target.dataset.value === 'true'); showToast('Plex Watchlist updated.'); await refreshAfterLibraryMutation(); }
    catch (error) { showToast(errorMessage(error)); }
  }
});

function focusSpatial(direction) {
  const active = document.activeElement;
  if (!active || ['INPUT', 'SELECT', 'VIDEO'].includes(active.tagName)) return false;
  const candidates = [...document.querySelectorAll('button:not([disabled]), [tabindex="0"]')].filter((node) => node.offsetParent !== null && node !== active);
  const origin = active.getBoundingClientRect();
  const ox = origin.left + origin.width / 2, oy = origin.top + origin.height / 2;
  const vector = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[direction];
  const ranked = candidates.map((node) => {
    const rect = node.getBoundingClientRect(); const x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
    const dx = x - ox, dy = y - oy; const primary = dx * vector[0] + dy * vector[1];
    if (primary <= 3) return null;
    const cross = Math.abs(dx * vector[1] - dy * vector[0]);
    return { node, score: primary + cross * 2.6 };
  }).filter(Boolean).sort((a, b) => a.score - b.score);
  if (!ranked.length) return false;
  ranked[0].node.focus(); ranked[0].node.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'auto' }); return true;
}

document.addEventListener('pointerdown', () => document.body.classList.add('pointer-navigation'), true);

document.addEventListener('keydown', (event) => {
  if (event.key === 'Tab' || event.key === 'Enter' || event.key === ' ' || event.key.startsWith('Arrow')) {
    document.body.classList.remove('pointer-navigation');
  }
  const updateDialog = document.getElementById('update-dialog');
  if (updateDialog && !updateDialog.hidden) {
    const controls = [...updateDialog.querySelectorAll('button:not([hidden]):not([disabled])')];
    const index = controls.indexOf(document.activeElement);
    if (event.key === 'Escape' || event.key === 'Backspace') {
      event.preventDefault(); updateDialog.querySelector('[data-action="dismiss-update"]:not([hidden])')?.click(); return;
    }
    if (['ArrowLeft', 'ArrowUp'].includes(event.key)) { event.preventDefault(); controls[Math.max(0, index - 1)]?.focus(); return; }
    if (['ArrowRight', 'ArrowDown'].includes(event.key)) { event.preventDefault(); controls[Math.min(controls.length - 1, Math.max(0, index + 1))]?.focus(); return; }
  }
  const editing = ['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement?.tagName) || document.activeElement?.isContentEditable;
  if (!editing && ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'f' || (!event.ctrlKey && !event.metaKey && event.key === '/'))) {
    event.preventDefault();
    state.tab = 'search'; state.genre = null; state.route = { type: 'browse' }; render();
    return;
  }
  if (!editing && !event.ctrlKey && !event.metaKey && !event.altKey && /^[a-z]$/i.test(event.key)
    && state.route.type === 'library' && ['movies', 'series'].includes(state.route.kind)) {
    event.preventDefault();
    jumpToLetter(event.key);
    return;
  }
  if (event.key === 'F11') { event.preventDefault(); window.minova.fullscreen(); return; }
  if ((event.key === 'Escape' || event.key === 'Backspace') && !['INPUT', 'TEXTAREA'].includes(document.activeElement?.tagName)) {
    if (state.route.type !== 'browse') { event.preventDefault(); goBack(); }
    return;
  }
  if (event.key.startsWith('Arrow') && navigateDpad(event.key)) event.preventDefault();
});

window.addEventListener('resize', () => {
  document.querySelectorAll('.section').forEach((section) => updateRailArrows(section));
});

function renderWindowState(windowState = {}) {
  const maximize = document.querySelector('[data-window-action="maximize"]');
  maximize?.classList.toggle('is-maximized', Boolean(windowState.maximized));
  maximize?.setAttribute('aria-label', windowState.maximized ? 'Restore window' : 'Maximize');
  document.body.classList.toggle('fullscreen', Boolean(windowState.fullScreen));
}

document.addEventListener('click', (event) => {
  const control = event.target.closest('[data-window-action]');
  if (!control) return;
  const action = control.dataset.windowAction;
  if (action === 'minimize') window.minova.windowControls.minimize();
  else if (action === 'maximize') window.minova.windowControls.toggleMaximize().then((maximized) => renderWindowState({ maximized }));
  else if (action === 'close') window.minova.windowControls.close();
});

window.minova.windowControls.onState(renderWindowState);
window.minova.windowControls.state().then(renderWindowState);

function recordLocalViewingSignal(playback) {
  const key = playback?.kind === 'episode' ? playback.grandparentRatingKey : playback?.ratingKey;
  if (!key || !state.catalog) return;
  const item = [...state.catalog.movies, ...state.catalog.shows].find((candidate) => candidate.ratingKey === key);
  if (!item) return;
  item.lastViewedAt = Math.floor(Date.now() / 1000);
  item.viewedCount = Math.max(1, Number(item.viewedCount || 0));
}

window.minova.nativePlayer.onClosed((result = {}) => {
  if (state.route.type !== 'player') return;
  const playback = { ...(state.route.payload || {}), ...(result.completed || {}) };
  recordLocalViewingSignal(playback);
  if (result.reason === 'ended' && result.nextEpisode) {
    state.route = {
      type: 'next-up', episode: result.nextEpisode, seconds: 10,
      autoplay: result.autoplayEnabled !== false,
    };
  } else {
    state.route = state.routeStack.pop() || { type: 'browse' };
  }
  render();
  syncCatalog(null, { silent: true }).then((changed) => {
    recordLocalViewingSignal(playback);
    if (changed) render();
  });
});

window.minova.nativePlayer.onHandoffCompleted((payload) => {
  const position = Math.max(0, Number(payload?.position) || 0);
  showToast(`Position saved at ${formatClock(position)}. Continue from Plex on your other device.`);
  syncCatalog(null, { silent: true }).then(() => render());
});

window.minova.updates.onState((update) => {
  const previousStatus = state.update?.status;
  state.update = update;
  refreshUpdateCard();
  refreshUpdateDialog();
  if (update.status === 'downloaded' && previousStatus !== 'downloaded') {
    showToast(`Minova Cinema ${update.availableVersion} is ready to install.`);
  }
});

async function boot() {
  try {
    [state.config, state.update] = await Promise.all([window.minova.config(), window.minova.updates.getState()]);
    if (state.config.connected || state.config.demoMode) await loadCatalog();
    else { state.loading = false; render(); }
  } catch (error) { state.config = { connected: false, server: '', quality: 'original' }; state.loading = false; state.error = errorMessage(error); render(); }
}

window.__runMinovaQa = async function runMinovaQa() {
  const results = [];
  const wait = (ms = 80) => new Promise((resolve) => setTimeout(resolve, ms));
  const check = (name, passed, detail = '') => results.push({ name, passed: Boolean(passed), detail });
  const press = async (key) => {
    document.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    await wait();
  };
  const activeLabel = () => document.activeElement?.getAttribute('aria-label') || document.activeElement?.textContent?.trim() || document.activeElement?.id || '';

  await wait(120);
  check('Custom Minova title bar exposes all three window controls', document.querySelectorAll('.window-controls [data-window-action]').length === 3, document.querySelectorAll('.window-controls [data-window-action]').length);
  check('Initial D-pad focus lands on selected Home tab', document.activeElement?.dataset?.tab === 'home', activeLabel());
  check('Home has no redundant Movies and TV Shows switcher', !document.querySelector('.cinematic-home-page .cinematic-section-nav, .cinematic-home-page .cinematic-subnav'), document.querySelector('.cinematic-home-page .cinematic-hero')?.textContent.trim() || 'missing');
  await press('ArrowRight');
  check('Right from Home enters the featured actions', Boolean(document.activeElement?.closest('.cinematic-hero .actions')), activeLabel());
  document.querySelector('.cinematic-sidebar [data-tab="movies"]')?.click(); await wait(120);
  check('Enter/click opens the cinematic Movies library', state.tab === 'movies' && Boolean(document.querySelector('.cinematic-library-page')), state.tab);
  check('Cinematic navigation keeps every library destination available', ['search', 'movies', 'series', 'watchlist', 'collections'].every((tab) => document.querySelector(`.cinematic-sidebar [data-tab="${tab}"]`)) && Boolean(document.querySelector('.cinematic-sidebar [data-action="settings"]')), document.querySelector('.cinematic-sidebar')?.textContent.trim() || 'missing');
  const movieSectionNav = document.querySelector('.cinematic-section-nav');
  check('Movies shows only Movies and Library at the top', movieSectionNav?.querySelector('.active')?.textContent === 'Movies' && movieSectionNav?.querySelector('[data-action="open-library"]')?.textContent === 'Library' && !movieSectionNav?.querySelector('[data-tab="series"]'), movieSectionNav?.textContent.trim() || 'missing');
  check('Movies render a full-bleed artwork layer', Boolean(document.querySelector('.cinematic-hero-bg img, .cinematic-hero-fallback')), document.querySelector('.cinematic-hero-bg')?.className || 'missing');
  const cinemaTitles = [...document.querySelectorAll('.cinematic-rows .section-title')].map((title) => title.textContent);
  check('Movies expose Continue Watching and Recently Added rows', cinemaTitles.includes('Continue Watching') && cinemaTitles.includes('Recently Added'), cinemaTitles.join(', '));
  const movieActions = document.querySelector('.cinematic-library-page[data-cinematic-kind="movies"] .cinematic-hero .actions');
  const movieFirstHeading = document.querySelector('.cinematic-library-page[data-cinematic-kind="movies"] .cinematic-rows .cinematic-section-heading-copy');
  const movieHeroShelfGap = (movieFirstHeading?.getBoundingClientRect().top || 0) - (movieActions?.getBoundingClientRect().bottom || 0);
  check('Movies leave breathing room between Play and the first shelf', Boolean(movieActions && movieFirstHeading) && movieHeroShelfGap >= 24 && movieHeroShelfGap <= 90, movieHeroShelfGap);
  const firstCinemaCard = document.querySelector('.cinematic-rows .cinematic-card');
  const cinemaRect = firstCinemaCard?.getBoundingClientRect();
  check('Cinematic library cards use a wide artwork ratio', Boolean(cinemaRect) && Math.abs(cinemaRect.width / cinemaRect.height - (16 / 9)) < .08, cinemaRect?.toJSON?.() || 'missing');
  const firstPoster = document.querySelector('.cinematic-poster-section .cinematic-poster-art');
  const posterRect = firstPoster?.getBoundingClientRect();
  check('Library discovery titles use portrait poster artwork', Boolean(posterRect) && Math.abs(posterRect.width / posterRect.height - (2 / 3)) < .04, posterRect?.toJSON?.() || 'missing');
  movieSectionNav?.querySelector('[data-action="open-library"]')?.click(); await wait(140);
  check('Movies Library opens as a separate back-navigable screen', state.route.type === 'library' && state.route.kind === 'movies' && Boolean(document.querySelector('.cinematic-full-library-page .cinematic-back')), `${state.route.type}:${state.route.kind}`);
  check('Movies Library starts on its Back control', document.activeElement?.classList.contains('cinematic-back'), activeLabel());
  await press('ArrowDown');
  check('Down from Library Back reaches the genre selector', document.activeElement?.id === 'genre-filter', activeLabel());
  const originalSplitAlphabetical = state.config.splitAlphabetical;
  state.config.splitAlphabetical = false; render(); await wait(100);
  check('Continuous mode keeps every title in one compact portrait grid', Boolean(document.querySelector('.cinematic-continuous-grid')) && !document.querySelector('.cinematic-alpha-group') && document.querySelectorAll('.cinematic-continuous-grid [data-alpha-start]').length > 0, `${Boolean(document.querySelector('.cinematic-continuous-grid'))}:${document.querySelectorAll('.cinematic-continuous-grid [data-alpha-start]').length}`);
  state.config.splitAlphabetical = true; render(); await wait(100);
  check('Separate mode creates labeled A–Z sections', document.querySelectorAll('.cinematic-alpha-group').length > 1 && !document.querySelector('.cinematic-continuous-grid'), document.querySelectorAll('.cinematic-alpha-group').length);
  state.config.splitAlphabetical = originalSplitAlphabetical; render(); await wait(100);
  const movieLibraryCards = [...document.querySelectorAll('.cinematic-full-library-page .cinematic-poster-card')];
  check('Movies Library is a complete portrait grid', movieLibraryCards.length === state.catalog.movies.length && movieLibraryCards.every((cardNode) => findItem(cardNode.dataset.key)?.kind === 'movie'), `${movieLibraryCards.length}:${state.catalog.movies.length}`);
  check('Movies Library includes a right-side A–Z rail and genre selector', document.querySelectorAll('.cinematic-alpha-index button').length === 26 && Boolean(document.getElementById('genre-filter')), `${document.querySelectorAll('.cinematic-alpha-index button').length}:${Boolean(document.getElementById('genre-filter'))}`);
  const movieGenreSelect = document.getElementById('genre-filter');
  const movieGenre = movieGenreSelect?.options[1]?.value;
  if (movieGenreSelect && movieGenre) {
    movieGenreSelect.value = movieGenre;
    movieGenreSelect.dispatchEvent(new Event('change', { bubbles: true }));
    await wait(100);
  }
  const expectedGenreMovies = state.catalog.movies.filter((item) => item.genres?.includes(movieGenre)).length;
  check('Movie genre selector filters the portrait grid', Boolean(movieGenre) && document.querySelectorAll('.cinematic-full-library-page .cinematic-poster-card').length === expectedGenreMovies, `${movieGenre}:${document.querySelectorAll('.cinematic-full-library-page .cinematic-poster-card').length}:${expectedGenreMovies}`);
  document.querySelector('.cinematic-back')?.click(); await wait(120);
  check('Back from Movies Library returns to curated movie rows', state.route.type === 'browse' && state.tab === 'movies' && Boolean(document.querySelector('.cinematic-library-page .cinematic-rows')), `${state.route.type}:${state.tab}`);
  const liveFirstCinemaCard = document.querySelector('.cinematic-rows .cinematic-card');
  liveFirstCinemaCard?.focus(); await wait(80);
  const focusedCinemaItem = findItem(liveFirstCinemaCard?.dataset?.key);
  check('Focusing a title updates the selected-title hero', document.getElementById('cinematic-hero-title')?.textContent === focusedCinemaItem?.title, document.getElementById('cinematic-hero-title')?.textContent || 'missing');
  await press('ArrowRight');
  check('Right moves across a cinematic shelf', Boolean(document.activeElement?.dataset?.key) && document.activeElement !== liveFirstCinemaCard, activeLabel());

  document.activeElement.click(); await wait(220);
  check('Cinematic card opens details', state.route.type === 'detail' && Boolean(document.querySelector('.cinematic-detail-copy')), state.route.type);
  check('Details receives an action focus target', Boolean(document.activeElement?.closest('.detail-copy .actions')), activeLabel());
  check('Details reserves a cinematic artwork layer', Boolean(document.querySelector('.detail-bg')), document.querySelector('.detail-bg')?.className);
  const detailBrand = document.querySelector('.cinematic-brand-header .brand-lockup');
  const detailCopy = document.querySelector('.cinematic-detail-copy h1');
  check('Detail wordmark and overview use one left content edge', Boolean(detailBrand && detailCopy) && Math.abs(detailBrand.getBoundingClientRect().left - detailCopy.getBoundingClientRect().left) < 2, `${detailBrand?.getBoundingClientRect().left}:${detailCopy?.getBoundingClientRect().left}`);
  const detailTitleStyle = getComputedStyle(document.querySelector('.cinematic-detail-copy h1'));
  check('Movie overview uses the established desktop title type', detailTitleStyle.fontFamily.toLowerCase().includes('inter') && detailTitleStyle.textTransform === 'none' && Number(detailTitleStyle.fontWeight) >= 600, `${detailTitleStyle.fontFamily}:${detailTitleStyle.fontWeight}:${detailTitleStyle.textTransform}`);
  check('Movie Cast & Crew uses actor portrait cards', Boolean(document.querySelector('.credit-card .credit-avatar img')), document.querySelectorAll('.credit-card .credit-avatar img').length);
  const firstCreditRole = document.querySelector('.cinematic-credits');
  check('Movie detail keeps director and cast in the hero', Boolean(firstCreditRole) && firstCreditRole.getBoundingClientRect().bottom <= innerHeight, firstCreditRole?.getBoundingClientRect().bottom);
  const castHeading = document.querySelector('.cast-section > .section-title');
  const firstCastCard = document.querySelector('.cast-section > .rail .credit-card');
  const detailActions = document.querySelector('.detail-copy .actions');
  check('Cast heading aligns with the cast rail', Boolean(castHeading && firstCastCard) && Math.abs(castHeading.getBoundingClientRect().left - firstCastCard.getBoundingClientRect().left) < 3, `${castHeading?.getBoundingClientRect().left}:${firstCastCard?.getBoundingClientRect().left}`);
  check('Avatar Cast & Crew emerges directly from the movie hero', Boolean(document.querySelector('.cast-section .credit-avatar')) && document.querySelector('.cast-section').getBoundingClientRect().top < innerHeight, document.querySelector('.cast-section')?.getBoundingClientRect().top || 'missing');
  check('More Like This follows the avatar cast row', Boolean(document.querySelector('.cinematic-related .cinematic-card')) && document.querySelector('.cinematic-related').getBoundingClientRect().top > document.querySelector('.cast-section').getBoundingClientRect().top, document.querySelector('.cinematic-related')?.getBoundingClientRect().top || 'missing');
  check('More Like This uses portrait title cards', Boolean(document.querySelector('.cinematic-related .cinematic-poster-card')), document.querySelector('.cinematic-related .cinematic-card')?.className || 'missing');
  const detailScroller = document.querySelector('.cinematic-detail-scroll');
  const detailBrandTop = document.querySelector('.cinematic-brand-header')?.getBoundingClientRect().top;
  detailScroller.scrollTop = 220; await wait(80);
  check('Detail wordmark scrolls away instead of covering overview content', (document.querySelector('.cinematic-brand-header')?.getBoundingClientRect().top || 0) < detailBrandTop - 150, `${detailBrandTop}:${document.querySelector('.cinematic-brand-header')?.getBoundingClientRect().top}`);
  detailScroller.scrollTop = 0; await wait(40);
  document.querySelector('.cinematic-credit[data-action="person"]')?.click(); await wait(180);
  check('Cast card opens a Minova actor profile', state.route.type === 'person' && Boolean(document.querySelector('.person-page .person-biography')), state.route.type);
  check('Actor profile lists titles from the connected library', document.querySelectorAll('.person-page .media-card').length > 0, document.querySelectorAll('.person-page .media-card').length);
  check('Actor profile offers an IMDb link without scraping IMDb', Boolean(document.querySelector('.person-page [data-action="external"]')), document.querySelector('.person-page .person-links')?.textContent.trim() || 'missing');
  await press('Backspace');
  check('Back returns from actor profile to title details', state.route.type === 'detail' && Boolean(document.querySelector('.detail-copy')), state.route.type);
  await press('ArrowRight');
  check('Right moves across detail actions', Boolean(document.activeElement?.closest('.detail-copy .actions')), activeLabel());
  await press('Backspace');
  check('Back returns to the cinematic Movies library', state.route.type === 'browse' && state.tab === 'movies' && Boolean(document.querySelector('.cinematic-library-page')), `${state.route.type}:${state.tab}`);

  check('Movies keep the cinematic row presentation', Boolean(document.querySelector('.cinematic-rows .section .rail')), state.layout);
  check('Movie library retains a complete browse row', [...document.querySelectorAll('.section-title')].some((title) => title.textContent === 'More From Your Library'), [...document.querySelectorAll('.section-title')].map((title) => title.textContent).join(', '));
  check('Movie rows avoid the redundant All titles shelf', ![...document.querySelectorAll('.section-title')].some((title) => title.textContent === 'All titles'), [...document.querySelectorAll('.section-title')].map((title) => title.textContent).join(', '));
  check('Movie rows keep the featured hero separate from discovery shelves', Boolean(document.querySelector('.cinematic-hero-copy')) && !document.querySelector('.cinematic-hero-copy .media-card'), document.querySelector('.cinematic-hero-copy')?.textContent.trim() || 'missing');

  document.querySelector('[data-tab="home"]').click(); await wait(140);
  check('Home returns focus to selected header tab', document.activeElement?.dataset?.tab === 'home', activeLabel());
  check('Home uses the same cinematic hero as Movies and TV Shows', Boolean(document.querySelector('.cinematic-home-page .cinematic-hero')) && Boolean(document.querySelector('.cinematic-home-page .cinematic-sidebar')), document.querySelector('.cinematic-home-page') ? 'cinematic' : 'missing');
  const homeTitleNodes = [document.querySelector('.cinematic-home-page .cinematic-hero h1'), document.querySelector('.cinematic-home-page .cinematic-card-title'), document.querySelector('.cinematic-home-page .cinematic-poster-copy strong')].filter(Boolean);
  check('Featured, landscape, and poster titles share the desktop font', homeTitleNodes.length === 3 && homeTitleNodes.every((node) => { const style = getComputedStyle(node); return style.fontFamily.toLowerCase().includes('inter') && style.textTransform === 'none' && Number(style.fontWeight) >= 600; }), homeTitleNodes.map((node) => { const style = getComputedStyle(node); return `${style.fontFamily}:${style.fontWeight}:${style.textTransform}`; }).join(' / '));
  const homeTitles = [...document.querySelectorAll('.home-shelves .section-title')].map((title) => title.textContent);
  const homeActions = document.querySelector('.cinematic-home-page .cinematic-hero .actions');
  const continueHeading = document.querySelector('.home-shelves .cinematic-section-heading-copy');
  const heroShelfGap = (continueHeading?.getBoundingClientRect().top || 0) - (homeActions?.getBoundingClientRect().bottom || 0);
  check('Home leaves breathing room between Play and Continue Watching', Boolean(homeActions && continueHeading) && heroShelfGap >= 24 && heroShelfGap <= 90, heroShelfGap);
  check('Home provides discovery and personalized shelves', homeTitles.includes('New Releases') && homeTitles.includes('Top Picks for You') && homeTitles.some((title) => title.startsWith('Because you watched ')), homeTitles.join(', '));
  const becauseSections = [...document.querySelectorAll('.home-shelves .section')].filter((section) => section.querySelector('.section-title')?.textContent.startsWith('Because you watched '));
  const becauseAnchorTitle = becauseSections[0]?.querySelector('.section-title')?.textContent.replace('Because you watched ', '');
  const becauseAnchor = [...state.catalog.movies, ...state.catalog.shows].find((item) => item.title === becauseAnchorTitle);
  check('Home shows exactly one recent Because you watched shelf', becauseSections.length === 1 && becauseAnchorTitle === 'Parallel', `${becauseSections.length}:${becauseAnchorTitle}`);
  check('Because you watched never recommends the anchor itself', Boolean(becauseAnchor) && !becauseSections[0]?.querySelector(`[data-key="${becauseAnchor.ratingKey}"]`), becauseAnchor?.ratingKey || 'missing anchor');
  const topPicksSection = [...document.querySelectorAll('.home-shelves .section')].find((section) => section.querySelector('.section-title')?.textContent === 'Top Picks for You');
  const topPickKeys = new Set([...topPicksSection.querySelectorAll('.media-card')].map((cardNode) => cardNode.dataset.key));
  const becauseKeys = [...becauseSections[0].querySelectorAll('.media-card')].map((cardNode) => cardNode.dataset.key);
  const personalOverlap = becauseKeys.filter((key) => topPickKeys.has(key));
  check('Top Picks and Because you watched contain no duplicate titles', personalOverlap.length === 0, personalOverlap.join(',') || 'zero overlap');
  const topRatedSection = [...document.querySelectorAll('.home-shelves .section')].find((section) => section.querySelector('.section-title')?.textContent === 'Top Rated');
  const hiddenGemsSection = [...document.querySelectorAll('.home-shelves .section')].find((section) => section.querySelector('.section-title')?.textContent === 'Hidden Gems');
  const topRatedKeys = new Set([...(topRatedSection?.querySelectorAll('.media-card') || [])].map((cardNode) => cardNode.dataset.key));
  const hiddenGemKeys = [...(hiddenGemsSection?.querySelectorAll('.media-card') || [])].map((cardNode) => cardNode.dataset.key);
  const ratedOverlap = hiddenGemKeys.filter((key) => topRatedKeys.has(key));
  check('Top Rated and Hidden Gems contain no duplicate titles', Boolean(topRatedSection && hiddenGemsSection) && ratedOverlap.length === 0, ratedOverlap.join(',') || 'zero overlap');
  check('Home offers several distinct recommendation types', homeTitles.includes('Top Rated') && homeTitles.includes('Hidden Gems') && homeTitles.includes('Watch Again') && homeTitles.length >= 7, homeTitles.join(', '));
  check('Home does not duplicate Movies or Series library lists', !homeTitles.includes('Movies') && !homeTitles.includes('Series'), homeTitles.join(', '));
  const posterSections = [...document.querySelectorAll('.home-shelves .cinematic-poster-section')];
  const posterLeftEdges = posterSections.map((section) => section.querySelector('.cinematic-poster-card')?.getBoundingClientRect().left).filter(Number.isFinite);
  check('Every portrait shelf shares the same left content edge', posterLeftEdges.length > 2 && Math.max(...posterLeftEdges) - Math.min(...posterLeftEdges) < 2, posterLeftEdges.join(','));
  const firstPosterSection = posterSections[0];
  const firstPosterHeading = firstPosterSection?.querySelector('.cinematic-section-heading-copy');
  const firstPosterCard = firstPosterSection?.querySelector('.cinematic-poster-card');
  const firstShelfPosterWidths = [...(firstPosterSection?.querySelectorAll('.cinematic-poster-card') || [])].map((cardNode) => cardNode.getBoundingClientRect().width);
  check('Long movie and show names cannot widen portrait shelf cards', firstShelfPosterWidths.length > 2 && Math.max(...firstShelfPosterWidths) - Math.min(...firstShelfPosterWidths) < 1, firstShelfPosterWidths.join(','));
  check('Shelf headings and cards use one horizontal gutter', Boolean(firstPosterHeading && firstPosterCard) && Math.abs(firstPosterHeading.getBoundingClientRect().left - firstPosterCard.getBoundingClientRect().left) < 2, `${firstPosterHeading?.getBoundingClientRect().left}:${firstPosterCard?.getBoundingClientRect().left}`);
  const firstPosterRail = firstPosterSection?.querySelector('.rail');
  const homeSections = [...document.querySelectorAll('.home-shelves > .cinematic-section')];
  const shelfGaps = homeSections.slice(1).map((section, index) => {
    const previousCard = homeSections[index].querySelector('.media-card');
    const nextHeading = section.querySelector('.cinematic-section-heading-copy');
    return Math.round(((nextHeading?.getBoundingClientRect().top || 0) - (previousCard?.getBoundingClientRect().bottom || 0)) * 100) / 100;
  });
  check('Every Home shelf uses one compact vertical rhythm', shelfGaps.length > 0 && shelfGaps.every((gap) => gap >= 22 && gap <= 30) && Math.max(...shelfGaps) - Math.min(...shelfGaps) <= 2, shelfGaps.join(', '));
  if (firstPosterRail) firstPosterRail.scrollLeft = 0;
  firstPosterCard?.focus(); await wait(420);
  check('Focusing the first poster does not introduce a rail offset', Number(firstPosterRail?.scrollLeft || 0) < 2, firstPosterRail?.scrollLeft || 0);
  const completedContinueItem = { ...state.catalog.movies[0], ratingKey: 'qa-completed-title', title: 'Completed QA Title', isWatched: true, progress: 1, viewOffsetMs: state.catalog.movies[0]?.durationMs || 1 };
  state.catalog.continueWatching.push(completedContinueItem); render(); await wait(100);
  check('Completed titles are excluded from Continue Watching', !document.querySelector('.home-shelves .section:first-child [data-key="qa-completed-title"]'), document.querySelector('.home-shelves .section:first-child')?.textContent.trim() || 'missing');
  state.catalog.continueWatching = state.catalog.continueWatching.filter((item) => item.ratingKey !== 'qa-completed-title'); render(); await wait(100);
  const personalizedSections = [...document.querySelectorAll('.home-shelves .section')].filter((section) => {
    const title = section.querySelector('.section-title')?.textContent || '';
    return title.startsWith('Because you watched ') || title === 'Top Picks for You' || title.startsWith('More ');
  });
  const personalizedKeys = personalizedSections.map((section) => [...section.querySelectorAll('.media-card')].map((cardNode) => cardNode.dataset.key));
  const leadingSignatures = personalizedKeys.map((keys) => keys.slice(0, 8).join('|'));
  check('Personalized shelves do not repeat the same leading titles', new Set(leadingSignatures).size === leadingSignatures.length, leadingSignatures.join(' / '));
  check('Personalized shelves stay curated instead of dumping the entire library', personalizedKeys.every((keys) => keys.length <= 24), personalizedKeys.map((keys) => keys.length).join(','));
  const discoveryNames = new Set(['New Releases', 'Top Picks for You', 'Top Rated', 'Hidden Gems', 'Recently Added']);
  const discoveryKeys = [...document.querySelectorAll('.home-shelves .section')]
    .filter((section) => discoveryNames.has(section.querySelector('.section-title')?.textContent || ''))
    .map((section) => [...section.querySelectorAll('.media-card')].map((cardNode) => cardNode.dataset.key));
  const discoverySignatures = discoveryKeys.map((keys) => keys.slice(0, 8).join('|'));
  check('General discovery shelves do not repeat the same leading lineup', new Set(discoverySignatures).size === discoverySignatures.length, discoverySignatures.join(' / '));
  check('General discovery shelves are capped curated lists', discoveryKeys.every((keys) => keys.length <= 24), discoveryKeys.map((keys) => keys.length).join(','));
  const scrollableSection = [...document.querySelectorAll('.home-shelves .section')].find((section) => !section.querySelector('.rail-arrow-right')?.disabled);
  check('Scrollable shelves show a clean heading-level right arrow', Boolean(scrollableSection) && !scrollableSection.querySelector('.rail-arrow-right')?.classList.contains('is-hidden'), scrollableSection ? 'visible' : 'missing');
  check('Shelf left arrow stays hidden before moving right', scrollableSection?.querySelector('.rail-arrow-left')?.classList.contains('is-hidden'), scrollableSection?.querySelector('.rail-arrow-left')?.className || 'missing');
  const wheelRail = scrollableSection?.querySelector('.rail');
  const homePage = document.querySelector('.cinematic-home-page .cinematic-scroll');
  homePage.scrollTop = 0;
  const brandTopBeforeScroll = document.querySelector('.cinematic-brand-header')?.getBoundingClientRect().top;
  const railBeforeWheel = Number(wheelRail?.scrollLeft || 0);
  wheelRail?.dispatchEvent(new WheelEvent('wheel', { deltaY: 260, bubbles: true, cancelable: true })); await wait(100);
  check('Mouse wheel scrolls the page vertically without moving the shelf', homePage.scrollTop > 0 && Number(wheelRail?.scrollLeft || 0) === railBeforeWheel, `page=${homePage.scrollTop}; rail=${wheelRail?.scrollLeft || 0}`);
  check('Minova wordmark remains at the page top and scrolls out of view', (document.querySelector('.cinematic-brand-header')?.getBoundingClientRect().top || 0) < brandTopBeforeScroll - 100, `${brandTopBeforeScroll}:${document.querySelector('.cinematic-brand-header')?.getBoundingClientRect().top}`);
  scrollableSection?.querySelector('.rail-arrow-right')?.click(); await wait(460);
  check('Shelf left arrow appears after moving right', Number(scrollableSection?.querySelector('.rail')?.scrollLeft) > 6 && !scrollableSection?.querySelector('.rail-arrow-left')?.classList.contains('is-hidden'), scrollableSection?.querySelector('.rail')?.scrollLeft || 0);
  recordLocalViewingSignal({ kind: 'movie', ratingKey: 'demo-1' }); render(); await wait(120);
  check('A new viewing signal immediately refreshes the recommendation anchor', [...document.querySelectorAll('.home-shelves .section-title')].some((title) => title.textContent === 'Because you watched The Last Horizon'), [...document.querySelectorAll('.home-shelves .section-title')].map((title) => title.textContent).join(', '));
  check('Home remains free of category switchers after recommendation refreshes', !document.querySelector('.cinematic-home-page .cinematic-section-nav, .cinematic-home-page .cinematic-subnav'), document.querySelector('.cinematic-home-page .cinematic-hero')?.textContent.trim() || 'missing');
  document.querySelector('.cinematic-hero .primary, .cinematic-hero .secondary')?.focus();
  await press('ArrowDown');
  const firstShelfKey = document.activeElement?.dataset?.key;
  check('Down from the featured actions enters the first shelf', Boolean(firstShelfKey), activeLabel());
  await press('ArrowRight');
  check('Right moves within a shelf', Boolean(document.activeElement?.dataset?.key) && document.activeElement.dataset.key !== firstShelfKey, activeLabel());
  const upperShelfKey = document.activeElement?.dataset?.key;
  await press('ArrowDown');
  check('Down moves between shelves', Boolean(document.activeElement?.dataset?.key) && document.activeElement.dataset.key !== upperShelfKey, activeLabel());

  document.querySelector('[data-tab="watchlist"]').click(); await wait(140);
  check('Watchlist uses the same cinematic shell and one portrait library', Boolean(document.querySelector('.cinematic-watchlist-page .cinematic-sidebar')) && Boolean(document.querySelector('.cinematic-watchlist-library .cinematic-poster-grid')), document.querySelector('.cinematic-watchlist-page') ? 'cinematic' : 'missing');
  check('Watchlist offers All, Movies, and TV Shows filters without duplicate shelves', document.querySelectorAll('.cinematic-watchlist-library .cinematic-filter-chip').length === 3 && document.querySelectorAll('.cinematic-watchlist-page .section').length === 0, document.querySelector('.cinematic-watchlist-library')?.textContent.trim() || 'missing');
  document.querySelector('.cinematic-watchlist-library [data-filter="movies"]')?.click(); await wait(80);
  check('Watchlist filters update the visible portrait library', state.watchlistFilter === 'movies' && document.querySelectorAll('.cinematic-watchlist-library .cinematic-poster-card').length === 1, `${state.watchlistFilter}:${document.querySelectorAll('.cinematic-watchlist-library .cinematic-poster-card').length}`);

  document.querySelector('[data-tab="search"]').click(); await wait(140);
  check('Search opens with the text field ready', document.activeElement?.id === 'search-input', activeLabel());
  check('Search matches titles only, not unrelated summaries or genres', titleMatchesSearch({ title: 'Alice in Wonderland', summary: '' }, 'alice') && !titleMatchesSearch({ title: 'A Nightmare on Elm Street', summary: 'Alice has a nightmare', genres: ['Alice'] }, 'alice'), 'Alice in Wonderland / A Nightmare on Elm Street');
  const search = document.getElementById('search-input');
  search.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); search.focus(); await wait(40);
  check('Mouse clicks do not leave a square focus outline', document.body.classList.contains('pointer-navigation') && getComputedStyle(search).outlineStyle === 'none' && getComputedStyle(search).boxShadow === 'none', `${document.body.className}:${getComputedStyle(search).outlineStyle}:${getComputedStyle(search).boxShadow}`);
  search.value = 'horizon'; search.dispatchEvent(new Event('input', { bubbles: true })); await wait(100);
  check('Search results use portrait title cards', Boolean(document.querySelector('#search-results .cinematic-poster-card')), document.querySelector('#search-results .cinematic-card')?.className || 'missing');
  await press('ArrowDown');
  check('Down from search field enters result filters', document.activeElement?.classList.contains('cinematic-filter-chip'), activeLabel());
  await press('ArrowDown');
  check('Down from search field enters results', document.activeElement?.dataset?.key === 'demo-1', activeLabel());
  document.querySelector('.cinematic-filter-chip[data-filter="series"]')?.click(); await wait(80);
  check('Search type filters update results immediately', state.searchFilter === 'series' && document.querySelectorAll('#search-results .media-card').length === 0 && Boolean(document.querySelector('#search-empty .cinematic-empty')), `${state.searchFilter}:${document.querySelectorAll('#search-results .media-card').length}`);
  document.querySelector('.cinematic-filter-chip[data-filter="all"]')?.click(); await wait(80);

  document.querySelector('[data-tab="collections"]').click(); await wait(140);
  check('Collection folders use portrait artwork', (() => {
    const frame = document.querySelector('.cinematic-collection-card .cinematic-collection-art');
    if (!frame) return false;
    const rect = frame.getBoundingClientRect();
    return Math.abs(rect.width / rect.height - (2 / 3)) < 0.04;
  })(), document.querySelector('.cinematic-collection-card .cinematic-collection-art')?.getBoundingClientRect().toJSON?.() || 'missing');
  await press('ArrowRight');
  check('Right from Collections enters collection grid', document.activeElement?.dataset?.action === 'collection', activeLabel());
  document.activeElement?.click(); await wait(160);
  check('Collection opens its cinematic member grid', state.route.type === 'collection' && document.querySelectorAll('.cinematic-collection-detail-page .cinematic-card').length > 0, state.route.type);
  check('Collection members use portrait title cards', Boolean(document.querySelector('.cinematic-collection-detail-page .cinematic-poster-card')), document.querySelector('.cinematic-collection-detail-page .cinematic-card')?.className || 'missing');
  await press('Backspace');
  check('Back returns from a collection', state.route.type === 'browse' && state.tab === 'collections', `${state.route.type}:${state.tab}`);

  document.querySelector('[data-tab="series"]').click(); await wait(140);
  const seriesSectionNav = document.querySelector('.cinematic-section-nav');
  check('TV Shows shows only TV Shows and Library at the top', seriesSectionNav?.querySelector('.active')?.textContent === 'TV Shows' && seriesSectionNav?.querySelector('[data-action="open-library"]')?.textContent === 'Library' && !seriesSectionNav?.querySelector('[data-tab="movies"]'), seriesSectionNav?.textContent.trim() || 'missing');
  seriesSectionNav?.querySelector('[data-action="open-library"]')?.click(); await wait(140);
  const seriesLibraryCards = [...document.querySelectorAll('.cinematic-full-library-page .cinematic-poster-card')];
  check('TV Shows Library is a complete portrait grid with browsing controls', state.route.type === 'library' && state.route.kind === 'series' && seriesLibraryCards.length === state.catalog.shows.length && document.querySelectorAll('.cinematic-alpha-index button').length === 26 && Boolean(document.getElementById('genre-filter')), `${state.route.type}:${state.route.kind}:${seriesLibraryCards.length}`);
  document.querySelector('.cinematic-back')?.click(); await wait(120);
  const seriesLibraryActions = document.querySelector('.cinematic-library-page[data-cinematic-kind="series"] .cinematic-hero .actions');
  const seriesFirstHeading = document.querySelector('.cinematic-library-page[data-cinematic-kind="series"] .cinematic-rows .cinematic-section-heading-copy');
  const seriesHeroShelfGap = (seriesFirstHeading?.getBoundingClientRect().top || 0) - (seriesLibraryActions?.getBoundingClientRect().bottom || 0);
  check('TV Shows leave breathing room between More Info and Continue Watching', Boolean(seriesLibraryActions && seriesFirstHeading) && seriesHeroShelfGap >= 24 && seriesHeroShelfGap <= 90, seriesHeroShelfGap);
  const seriesContinueCards = [...document.querySelectorAll('.cinematic-rows .cinematic-section:first-child .media-card')];
  check('TV Continue Watching contains only actual in-progress episodes', seriesContinueCards.length > 0 && seriesContinueCards.every((cardNode) => cardNode.classList.contains('cinematic-episode-card') && findItem(cardNode.dataset.key)?.kind === 'episode'), seriesContinueCards.map((cardNode) => `${cardNode.dataset.key}:${findItem(cardNode.dataset.key)?.kind}`).join(','));
  check('Continue Watching episodes identify their TV show', seriesContinueCards.length > 0 && seriesContinueCards.every((cardNode) => { const item = findItem(cardNode.dataset.key); const showTitle = String(item?.secondaryTitle || '').split(/\s*•\s*/)[0]; return showTitle && cardNode.querySelector('.cinematic-card-title strong')?.textContent === showTitle && cardNode.querySelector('.cinematic-card-title small')?.textContent.includes(item.title); }), seriesContinueCards.map((cardNode) => cardNode.querySelector('.cinematic-card-title')?.textContent.trim()).join(' / '));
  check('TV library does not claim Plex titles are Minova originals', document.querySelector('.cinematic-hero .cinematic-kicker')?.textContent === 'From your TV library', document.querySelector('.cinematic-hero .cinematic-kicker')?.textContent || 'missing');
  document.querySelector('.rail .media-card[data-key="demo-6"]')?.click(); await wait(260);
  check('Series opens its detail screen', state.route.type === 'detail' && state.route.item?.kind === 'show', `${state.route.type}:${state.route.item?.kind}`);
  const seriesPrimary = document.querySelector('.detail-copy [data-series-action="true"]');
  check('Progressed series detail offers Resume', seriesPrimary?.textContent.includes('Resume'), seriesPrimary?.textContent.trim() || 'missing');
  check('Resume resolves the in-progress episode using Android logic', seriesPrimary?.dataset?.key === 'demo-6-season-1-episode-2', seriesPrimary?.dataset?.key || 'missing');
  check('Series Cast & Crew includes actor pictures', Boolean(document.querySelector('.cast-section .credit-avatar img')), document.querySelectorAll('.cast-section .credit-avatar img').length);
  const seasonLabel = document.querySelector('.cinematic-season-label');
  const seasonButtons = [...document.querySelectorAll('.cinematic-season-tabs [data-action="season"]')];
  check('Season selector uses clickable season posters', seasonLabel?.textContent === 'Seasons' && seasonButtons.length > 0 && seasonButtons.every((button) => button.querySelector('.cinematic-season-art') && button.querySelector('.cinematic-season-copy strong')?.textContent), `${seasonLabel?.textContent || 'missing'}:${seasonButtons.map((button) => button.querySelector('strong')?.textContent).join(',')}`);
  const seriesScroller = document.querySelector('.cinematic-detail-scroll');
  const seasonPicker = document.querySelector('.cinematic-season-tabs');
  if (seriesScroller && seasonPicker) seriesScroller.scrollTop = Math.max(0, seriesScroller.scrollTop + seasonPicker.getBoundingClientRect().top - 76);
  await wait(80);
  const secondSeason = seasonButtons[1];
  const secondSeasonRect = secondSeason?.getBoundingClientRect();
  const secondSeasonHit = secondSeasonRect ? document.elementFromPoint(secondSeasonRect.left + secondSeasonRect.width / 2, secondSeasonRect.top + secondSeasonRect.height / 2) : null;
  check('Season posters are not blocked by the overlapping detail panel', secondSeasonHit === secondSeason || secondSeasonHit?.closest('[data-action="season"]') === secondSeason, secondSeasonHit?.className || secondSeasonHit?.tagName || 'missing');
  const seasonScrollBefore = seriesScroller?.scrollTop || 0;
  const seasonScrollerBefore = seriesScroller;
  secondSeason?.click(); await wait(180);
  check('Selecting a season loads and displays that season', state.route.activeSeasonKey === 'demo-6-season-2' && state.route.episodes?.length === 3 && state.route.episodes.every((episode) => episode.seasonNumber === 2) && document.querySelector('.cinematic-season-tabs [data-key="demo-6-season-2"]')?.classList.contains('active'), `${state.route.activeSeasonKey}:${state.route.episodes?.map((episode) => episode.seasonNumber).join(',')}`);
  check('Season switching keeps the detail scroller and vertical position stable', document.querySelector('.cinematic-detail-scroll') === seasonScrollerBefore && Math.abs((seriesScroller?.scrollTop || 0) - seasonScrollBefore) < 3, `${seasonScrollBefore}:${seriesScroller?.scrollTop || 0}`);
  await press('ArrowRight');
  check('Left and right keys move through season posters', document.activeElement?.dataset?.key === 'demo-6-season-3', activeLabel());
  document.querySelector('.cinematic-season-tabs [data-key="demo-6-season-1"]')?.click(); await wait(180);
  const seriesActions = document.querySelector('.cinematic-series-detail .cinematic-actions');
  const seriesTabs = document.querySelector('.cinematic-season-tabs');
  const actionTabsGap = (seriesTabs?.getBoundingClientRect().top || 0) - (seriesActions?.getBoundingClientRect().bottom || 0);
  check('Series leaves breathing room between Resume and seasons', Boolean(seriesActions && seriesTabs) && actionTabsGap >= 36 && actionTabsGap <= 140, actionTabsGap);
  const seriesMoreButton = document.querySelector('.cinematic-series-detail [data-action="more"]');
  seriesMoreButton?.click(); await wait(80);
  const seriesMoreMenu = document.querySelector('.cinematic-series-detail .cinematic-more-menu:not([hidden])');
  const menuRect = seriesMoreMenu?.getBoundingClientRect();
  const menuTopElement = menuRect ? document.elementFromPoint(menuRect.left + Math.min(30, menuRect.width / 2), menuRect.top + Math.min(20, menuRect.height / 2)) : null;
  check('Series action menu renders above the season interface', Boolean(seriesMoreMenu) && Boolean(menuTopElement?.closest('.cinematic-more-menu')), menuTopElement?.className || 'missing');
  seriesMoreButton?.click(); await wait(40);
  check('TV episodes keep landscape playback cards', Boolean(document.querySelector('.cinematic-series-content .cinematic-episode-card.landscape')), document.querySelector('.cinematic-series-content .cinematic-episode-card')?.className || 'missing');
  check('Episode rail includes compact left and right scroll controls', document.querySelectorAll('.cinematic-series-content .section-controls .rail-arrow').length === 2, document.querySelectorAll('.cinematic-series-content .section-controls .rail-arrow').length);
  const seriesLeftEdges = [
    document.querySelector('.cinematic-series-detail .cinematic-detail-copy h1'),
    document.querySelector('.cinematic-season-tabs'),
    document.querySelector('.cinematic-episode-copy h2'),
    document.querySelector('.cinematic-series-content .cinematic-episode-card'),
  ].map((node) => node?.getBoundingClientRect().left).filter(Number.isFinite);
  check('Series title, seasons, episode copy, and episode rail share one left edge', seriesLeftEdges.length === 4 && Math.max(...seriesLeftEdges) - Math.min(...seriesLeftEdges) < 2, seriesLeftEdges.join(','));
  check('Show and episode content keeps avatar cast below the episodes', Boolean(document.querySelector('.cinematic-series-content + .cast-section .credit-avatar')), document.querySelector('.cast-section')?.textContent.trim() || 'missing');
  await press('Backspace');
  document.querySelector('.rail .media-card[data-key="demo-8"]')?.click(); await wait(260);
  const freshSeriesPrimary = document.querySelector('.detail-copy [data-series-action="true"]');
  check('Unwatched series detail offers Play', freshSeriesPrimary?.textContent.includes('Play') && freshSeriesPrimary?.dataset?.key === 'demo-8-season-1-episode-1', `${freshSeriesPrimary?.textContent.trim() || 'missing'}:${freshSeriesPrimary?.dataset?.key || ''}`);
  await press('Backspace');

  const nextUpEpisode = (await window.minova.children('demo-7-season-1'))[1];
  pushRoute({ type: 'next-up', episode: nextUpEpisode, seconds: 10, autoplay: true }); await wait(100);
  check('Episode completion screen offers Next Up controls', state.route.type === 'next-up' && Boolean(document.querySelector('[data-action="play-next"]')) && Boolean(document.querySelector('[data-action="cancel-next"]')), state.route.type);
  document.querySelector('[data-action="toggle-autoplay"]')?.click(); await wait(80);
  check('Autoplay can be disabled from the Next Up screen', state.route.type === 'next-up' && state.route.autoplay === false, state.route.autoplay);
  document.querySelector('[data-action="cancel-next"]')?.click(); await wait(80);
  check('Cancelling Next Up returns to Series', state.route.type === 'browse' && state.tab === 'series', `${state.route.type}:${state.tab}`);

  document.querySelector('[data-action="settings"]').click(); await wait(140);
  check('Settings receives focus on its header control', document.activeElement?.dataset?.action === 'settings', activeLabel());
  check('Settings uses a focused combined dashboard with offline artwork, interface, updates, and Library layout', document.querySelectorAll('.settings-grid .settings-card').length === 8 && Boolean(document.querySelector('[data-action="check-update"]')) && Boolean(document.getElementById('artwork-cache')) && Boolean(document.getElementById('grid-organization')) && Boolean(document.getElementById('ui-mode')), document.querySelectorAll('.settings-grid .settings-card').length);
  check('Settings keeps the Minova cinematic shell', Boolean(document.querySelector('.cinematic-settings-page .cinematic-sidebar')) && !document.querySelector('.cinematic-settings-page .topbar'), document.querySelector('.cinematic-settings-page') ? 'cinematic' : 'missing');
  check('Settings dashboard uses two columns', getComputedStyle(document.querySelector('.settings-grid')).gridTemplateColumns.split(' ').length === 2, getComputedStyle(document.querySelector('.settings-grid')).gridTemplateColumns);
  const previousUpdate = state.update;
  dismissedUpdateVersion = null;
  state.update = { status: 'available', currentVersion: '1.0.3', availableVersion: '1.0.4', progress: 0, message: 'Minova Cinema 1.0.4 is available.' };
  refreshUpdateDialog();
  check('GitHub update opens the branded in-app dialog', !document.getElementById('update-dialog').hidden, document.getElementById('update-dialog-title').textContent);
  check('Update dialog offers Update and Not now', Boolean(document.querySelector('#update-dialog [data-action="install-update"]')) && Boolean(document.querySelector('#update-dialog [data-action="dismiss-update"]')), document.querySelector('.update-dialog-actions')?.textContent.trim());
  document.querySelector('#update-dialog [data-action="dismiss-update"]')?.click(); await wait();
  check('Not now dismisses the update without leaving Settings', document.getElementById('update-dialog').hidden && state.route.type === 'settings', state.route.type);
  state.update = previousUpdate; dismissedUpdateVersion = null; refreshUpdateDialog(); refreshUpdateCard();
  await press('ArrowRight');
  check('Right enters playback quality', document.activeElement?.id === 'quality', activeLabel());
  const previousQuality = document.activeElement?.value;
  await press('ArrowRight');
  check('Right changes playback quality', document.activeElement?.value !== previousQuality, document.activeElement?.value);
  await press('ArrowDown');
  check('Down moves from quality to native GPU enhancement', document.activeElement?.id === 'enhancement', activeLabel());
  await press('ArrowDown');
  check('Down moves from enhancement to autoplay', document.activeElement?.id === 'autoplay-next', activeLabel());
  await press('ArrowDown');
  check('Down leaves autoplay for Save', document.activeElement?.dataset?.action === 'save-settings', activeLabel());
  await press('ArrowDown');
  check('Down reaches Sync Plex now', document.activeElement?.dataset?.action === 'sync', activeLabel());
  const previousSync = state.catalogSyncedAt;
  document.activeElement?.click(); await wait(180);
  check('Sync Plex now refreshes the catalog', state.catalogSyncedAt > previousSync, state.catalogSyncedAt);
  const gridOrganization = document.getElementById('grid-organization');
  check('Library settings offer Continuous grid and Separate A–Z sections', Boolean(gridOrganization) && [...gridOrganization.options].map((option) => option.value).join(',') === 'continuous,sections' && Boolean(document.querySelector('[data-action="save-browsing"]')), [...(gridOrganization?.options || [])].map((option) => option.textContent).join(', ') || 'missing');
  gridOrganization?.focus(); await press('ArrowDown');
  check('Down from alphabetical layout reaches Save browsing layout', document.activeElement?.dataset?.action === 'save-browsing', activeLabel());

  if (state.config.demoMode) await checkBrowseControls({ root: appRoot, state, check, wait });
  const failed = results.filter((result) => !result.passed);
  return { passed: failed.length === 0, total: results.length, failed: failed.length, results };
};

window.__runMinovaPersistenceSave = async function runMinovaPersistenceSave(server, token) {
  if (!document.getElementById('connect-form')) {
    document.querySelector('[data-action="toggle-manual"]')?.click();
    await new Promise((resolve) => setTimeout(resolve, 40));
  }
  const form = document.getElementById('connect-form');
  if (!form) return { connected: false, browse: false, error: 'Onboarding form was not shown.' };
  const focusSequence = [];
  const press = async (key) => {
    document.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    await new Promise((resolve) => setTimeout(resolve, 40));
    focusSequence.push(
      document.activeElement?.id || document.activeElement?.dataset?.action ||
      (document.activeElement?.matches('.connect-button') ? 'connect' : 'none'),
    );
  };
  document.getElementById('server').focus();
  document.getElementById('server').value = server;
  await press('ArrowDown');
  document.getElementById('token').value = token;
  await press('ArrowRight');
  await press('ArrowLeft');
  await press('ArrowDown');
  const focusChecksPassed = focusSequence.join(',') === 'token,toggle-token,token,connect';
  document.activeElement?.click();
  for (let attempt = 0; attempt < 100 && !state.catalog && !state.error; attempt += 1) {
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return {
    connected: Boolean(state.config?.connected),
    browse: Boolean(state.catalog && document.querySelector('.app-shell')),
    onboarding: Boolean(document.getElementById('connect-form')),
    focusChecksPassed,
    focusSequence,
    error: state.error,
  };
};

window.__runMinovaPersistenceCheck = async function runMinovaPersistenceCheck() {
  for (let attempt = 0; attempt < 100 && state.loading; attempt += 1) {
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return {
    connected: Boolean(state.config?.connected),
    browse: Boolean(state.catalog && document.querySelector('.app-shell')),
    onboarding: Boolean(document.getElementById('connect-form')),
    error: state.error,
  };
};

window.__showPlexSignInPreview = function showPlexSignInPreview(status) {
  state.plexSignIn = status === 'select-server'
    ? {
      status: 'select-server', code: 'A1B2', authorizationUrl: 'https://plex.tv/link/?pin=A1B2', error: null,
      servers: [
        { id: 'living-room', name: 'Living Room Plex', owned: true },
        { id: 'family', name: 'Family Shared Server', owned: false },
      ],
    }
    : { status: 'waiting', code: 'A1B2', authorizationUrl: 'https://plex.tv/link/?pin=A1B2', servers: [], error: null };
  render();
};

window.addEventListener('focus', () => {
  if (state.config?.connected && state.catalog && Date.now() - state.catalogSyncedAt > 15000) {
    syncCatalog(null, { silent: true }).then((changed) => { if (changed) render(); });
  }
});

boot();
