// Both desktop interfaces share the same playback and Next Up lifecycle.
let nextUpTimer;
function scheduleNextEpisode(route, play) {
  clearTimeout(nextUpTimer);
  if (route.type !== 'next-up' || !route.episode || !route.autoplay) return;
  const countdown = document.getElementById('next-countdown');
  function tick() {
    if (!countdown.isConnected || !route.autoplay) return;
    if (route.seconds <= 1) {
      play(route.episode.ratingKey, { replace: true });
      return;
    }
    route.seconds -= 1;
    countdown.textContent = route.seconds;
    nextUpTimer = setTimeout(tick, 1000);
  }
  nextUpTimer = setTimeout(tick, 1000);
}

function bindPlaybackTransition({ state, render, syncCatalog, recordLocalViewingSignal, showToast }) {
  function refresh(playback) {
    syncCatalog(null, { silent: true }).then((changed) => {
      if (playback) recordLocalViewingSignal(playback);
      if (changed && !['player', 'next-up'].includes(state.route.type)) render();
    });
  }

  window.minova.nativePlayer.onClosed((result = {}) => {
    if (state.route.type !== 'player') return;
    const playback = { ...(state.route.payload || {}), ...(result.completed || {}) };
    recordLocalViewingSignal(playback);
    if (result.reason === 'ended' && (result.nextEpisode || result.pending)) {
      state.route = {
        type: 'next-up', episode: result.nextEpisode, seconds: 10,
        sequence: result.sequence, autoplay: result.autoplayEnabled !== false,
      };
    } else {
      state.route = state.routeStack.pop() || { type: 'browse' };
    }
    render();
    if (result.reason !== 'ended') refresh(playback);
  });

  window.minova.nativePlayer.onNext(({ sequence, episode }) => {
    const route = state.route;
    if (route.type !== 'next-up' || route.sequence !== sequence || route.episode) return;
    state.route = episode ? { ...route, episode } : state.routeStack.pop() || { type: 'browse' };
    render();
  });

  window.minova.nativePlayer.onSynced(({ watched, completed }) => {
    if (!watched) showToast('Playback finished, but Plex could not mark it watched.');
    refresh(completed);
  });
}
