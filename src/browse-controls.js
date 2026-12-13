function createBrowsePosition(root, state) {
  const positions = new WeakMap();
  let restoringFocus = false;
  let displayedRoute;
  let displayedView;

  function pageScroller() {
    return root.querySelector('.browse-scroll, .cinematic-scroll, .cinematic-detail-scroll, .cinematic-utility-scroll')
      || root.querySelector('.detail-page, .search-page, .collections-page, .person-page');
  }

  function rails() {
    const result = new Map();
    for (const rail of root.querySelectorAll('.rail, .cinematic-season-list')) {
      const heading = rail.closest('.section')?.querySelector('.section-title')?.textContent || rail.className;
      const key = result.has(heading) ? `${heading}:${rail.querySelector('[data-key]')?.dataset.key}` : heading;
      result.set(key, rail);
    }
    return result;
  }

  function capture() {
    if (!displayedRoute || ['player', 'next-up'].includes(displayedRoute.type)) return;
    const card = document.activeElement?.closest('[data-key][data-action]');
    const scroll = pageScroller();
    if (!scroll) return;
    const currentRails = rails();
    const offsets = [...currentRails].map(([key, rail]) => [key, rail.scrollLeft]);
    const shelf = card?.closest('.rail, .cinematic-season-list');
    const cards = shelf ? [...shelf.querySelectorAll('[data-key][data-action]')] : [];
    positions.set(displayedRoute, {
      view: displayedView, top: scroll.scrollTop, offsets,
      focus: card && root.contains(card) ? {
        key: card.dataset.key, action: card.dataset.action,
        shelf: [...currentRails].find(([, rail]) => rail === shelf)?.[0],
        index: cards.indexOf(card),
      } : null,
    });
  }

  function restore() {
    displayedRoute = state.route;
    displayedView = JSON.stringify([state.tab, state.layout, state.genre, state.search, state.searchFilter, state.watchlistFilter]);
    const position = positions.get(displayedRoute);
    if (!position || position.view !== displayedView) return;
    const scroller = pageScroller();
    if (!scroller) return;
    const currentRails = rails();
    const focus = position.focus;
    if (focus) {
      const shelf = currentRails.get(focus.shelf);
      const selector = `[data-key="${CSS.escape(focus.key)}"][data-action="${CSS.escape(focus.action)}"]`;
      const target = (shelf || root).querySelector(selector);
      const neighbors = shelf?.querySelectorAll('[data-key][data-action]');
      const neighbor = neighbors?.[Math.min(focus.index, neighbors.length - 1)];
      restoringFocus = true;
      try { (target || neighbor)?.focus({ preventScroll: true }); }
      finally { restoringFocus = false; }
    }
    for (const [key, left] of position.offsets) {
      const rail = currentRails.get(key);
      if (rail) rail.scrollLeft = left;
    }
    scroller.scrollTop = position.top;
  }

  return { capture, restore, isRestoringFocus: () => restoringFocus };
}

function visibleContinueWatching(catalog, items = catalog.continueWatching) {
  const hidden = new Set(catalog.hiddenContinueWatching || []);
  return items.filter((item) => !hidden.has(item.ratingKey));
}

async function restoreHiddenTitles(state, render, notify) {
  try {
    if (!await window.minova.restoreContinueWatching()) return;
    if (!state.catalog) return;
    state.catalog.hiddenContinueWatching = [];
    render();
    notify('Hidden Continue Watching titles restored.');
  } catch {
    notify('Could not restore Continue Watching titles.');
  }
}

function bindContinueWatchingMenu({ root, state, findItem, render, play, open, notify, toast }) {
  const menu = document.createElement('div');
  menu.className = 'continue-watching-menu';
  menu.setAttribute('role', 'menu');
  menu.setAttribute('aria-label', 'Continue Watching actions');
  menu.hidden = true;
  document.body.appendChild(menu);
  let anchor;

  function close(restoreFocus = false) {
    menu.hidden = true;
    if (restoreFocus && anchor?.isConnected) anchor.focus({ preventScroll: true });
    anchor = null;
  }

  async function setHidden(key, hidden) {
    try {
      if (!await window.minova.hideContinueWatching(key, hidden)) return;
      if (!state.catalog) return;
      const keys = new Set(state.catalog.hiddenContinueWatching || []);
      if (hidden) keys.add(key);
      else keys.delete(key);
      state.catalog.hiddenContinueWatching = [...keys];
      if (hidden && state.hero?.ratingKey === key) {
        state.hero = visibleContinueWatching(state.catalog)[0] || state.catalog.movies[0] || state.catalog.shows[0] || null;
      }
      if (hidden && state.cinematicHeroKey === key) state.cinematicHeroKey = null;
      render();
      notify(hidden ? 'Hidden from Continue Watching on this PC.' : 'Restored to Continue Watching.', hidden ? 8000 : 2600);
      if (!hidden) return;
      const undo = document.createElement('button');
      undo.type = 'button';
      undo.textContent = 'Undo';
      undo.className = 'continue-watching-undo';
      undo.addEventListener('click', () => setHidden(key, false), { once: true });
      toast.append(' ', undo);
    } catch {
      notify('Could not update Continue Watching.');
    }
  }

  function show(card, x, y) {
    const item = findItem(card.dataset.key);
    if (!item) return;
    anchor = card;
    card.focus({ preventScroll: true });
    menu.replaceChildren();
    function add(label, action) {
      const button = document.createElement('button');
      button.type = 'button';
      button.setAttribute('role', 'menuitem');
      button.textContent = label;
      button.addEventListener('click', () => { close(true); action(); });
      menu.appendChild(button);
    }
    add('Start over', () => play(item.ratingKey));
    if (item.kind === 'episode' && item.grandparentRatingKey) add('Go to series', () => open(item.grandparentRatingKey));
    add('Hide from Continue Watching', () => setHidden(item.ratingKey, true));
    menu.hidden = false;
    menu.style.left = `${Math.max(8, Math.min(x, innerWidth - menu.offsetWidth - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(y, innerHeight - menu.offsetHeight - 8))}px`;
    menu.firstElementChild.focus({ preventScroll: true });
  }

  root.addEventListener('contextmenu', (event) => {
    const card = event.target.closest('[data-continue-watching] .media-card[data-key]');
    if (!card) return;
    event.preventDefault();
    show(card, event.clientX, event.clientY);
  });
  document.addEventListener('pointerdown', (event) => { if (!menu.contains(event.target)) close(); });
  window.addEventListener('resize', () => close(true));
  document.addEventListener('keydown', (event) => {
    if (!menu.hidden && menu.contains(document.activeElement)) {
      const buttons = [...menu.children];
      const index = buttons.indexOf(document.activeElement);
      if (event.key === 'Tab') { close(true); return; }
      if (event.key === 'Escape') {
        close(true);
      } else if (['ArrowDown', 'ArrowUp'].includes(event.key)) {
        buttons[(index + buttons.length + (event.key === 'ArrowDown' ? 1 : -1)) % buttons.length]?.focus();
      } else if (['Enter', ' '].includes(event.key)) {
        document.activeElement.click();
      } else return;
      event.preventDefault();
      event.stopImmediatePropagation();
      return;
    }
    if (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return;
    const card = document.activeElement?.closest('[data-continue-watching] .media-card[data-key]');
    if (!card) return;
    const rect = card.getBoundingClientRect();
    event.preventDefault();
    event.stopImmediatePropagation();
    show(card, rect.left + 12, rect.top + 12);
  }, true);
  return { close };
}

async function checkBrowseControls({ root, state, check, wait }) {
  root.querySelector('[data-tab="home"]')?.click();
  await wait(100);
  const rail = root.querySelector('[data-continue-watching] .rail');
  const card = rail?.querySelector('.media-card[data-key]');
  const page = root.querySelector('.browse-scroll, .cinematic-scroll');
  if (!card || !page) {
    check('Continue Watching is available for browse verification', false, 'missing shelf');
    return;
  }
  const key = card.dataset.key;
  card.focus({ preventScroll: true });
  await wait(350);
  page.scrollTop = 300;
  rail.scrollLeft = 85;
  const before = [page.scrollTop, rail.scrollLeft];
  card.click();
  await wait(220);
  root.querySelector('[data-action="back"]')?.click();
  await wait(180);
  const after = [root.querySelector('.browse-scroll, .cinematic-scroll')?.scrollTop, root.querySelector('[data-continue-watching] .rail')?.scrollLeft];
  check('Back restores vertical scroll, shelf scroll, and the original poster', before.every((value, i) => value > 0 && Math.abs(value - after[i]) <= 1) && document.activeElement?.dataset.key === key, `${before} → ${after}`);
  const selector = `[data-continue-watching] .media-card[data-key="${CSS.escape(key)}"]`;
  root.querySelector(selector)?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 400, clientY: 400 }));
  const menu = document.querySelector('.continue-watching-menu');
  check('Continue Watching opens its quick actions', !menu.hidden && menu.firstElementChild?.textContent === 'Start over', menu.textContent);
  menu.lastElementChild?.click();
  await wait(140);
  const synced = await window.minova.loadCatalog();
  check('Hide persists locally while retaining Plex resume progress', !root.querySelector(selector) && synced.hiddenContinueWatching.includes(key) && synced.continueWatching.some((item) => item.ratingKey === key && item.viewOffsetMs > 0), key);
  document.querySelector('.continue-watching-undo')?.click();
  await wait(140);
  check('Undo restores the Continue Watching card', Boolean(root.querySelector(selector)) && !state.catalog.hiddenContinueWatching.includes(key), key);
  const episode = state.catalog.continueWatching.find((item) => item.kind === 'episode');
  const episodeCard = root.querySelector(`[data-continue-watching] .media-card[data-key="${CSS.escape(episode.ratingKey)}"]`);
  episodeCard?.focus({ preventScroll: true });
  episodeCard?.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', shiftKey: true, cancelable: true, bubbles: true }));
  [...menu.children].find((button) => button.textContent === 'Go to series')?.click();
  await wait(260);
  check('Go to series opens the parent show from an episode quick menu', state.route.item?.ratingKey === episode.grandparentRatingKey, state.route.item?.ratingKey || 'missing');
}
