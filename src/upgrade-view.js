// Both Electron layouts use this final, opt-in offer. No background update polling.
function createUpgradeView(state) {
  const api = window.minova.updates;
  const dialog = document.getElementById('update-dialog');
  const app = document.getElementById('app');
  const support = 'This is the final Electron release. It will receive no more updates or security fixes.';
  dialog.innerHTML = `
    <div class="update-dialog-card">
      <div class="update-dialog-brand"><img src="../assets/minova-symbol-color.png" alt=""> MINOVA CINEMA</div>
      <span class="update-dialog-kicker">Windows · Version 2.0.0</span>
      <h2 id="update-dialog-title">Switch to the new Minova Cinema?</h2>
      <p id="upgrade-intro">The new Windows app is built in Rust. Choosing <strong>Switch to Rust</strong> downloads and verifies the installer, then closes Minova Cinema. Setup will ask you to confirm before replacing Electron.</p>
      <p id="upgrade-data">Your Plex server keeps your watch history. Local preferences won’t transfer, and you may need to sign in again.</p>
      <div class="upgrade-support" id="upgrade-support"><strong>Prefer to stay on Electron?</strong>
        <p>${support} Choose <strong>Stay on Electron</strong> to stop these reminders. You can still switch from Settings.</p>
      </div>
      <progress aria-label="Download progress" max="100" hidden></progress>
      <p id="upgrade-status" role="status" hidden></p>
      <div class="update-dialog-actions">
        <button type="button" class="secondary" data-action="stay-electron">Stay on Electron</button>
        <button type="button" class="secondary" data-action="dismiss-update">Not now</button>
        <button type="button" class="primary" data-action="install-update">Switch to Rust</button>
      </div>
    </div>`;
  const dismiss = dialog.querySelector('[data-action="dismiss-update"]');
  const stay = dialog.querySelector('[data-action="stay-electron"]');
  const install = dialog.querySelector('[data-action="install-update"]');
  const progress = dialog.querySelector('progress');
  const message = dialog.querySelector('#upgrade-status');
  let previousFocus;

  function settingsCard() {
    return `
      <section class="settings-card update-card">
        <div class="settings-card-head"><span class="settings-icon">↗</span><div><span class="settings-kicker">Windows</span><h2>Switch to Rust</h2></div></div>
        <p>${support} You can switch to Minova Cinema 2.0.0 at any time.</p>
        <small class="update-version" data-update-version></small>
        <button type="button" class="primary settings-button" data-action="review-update">Review upgrade</button>
      </section>`;
  }

  function refresh() {
    const { status, currentVersion } = state.update;
    const review = document.querySelector('[data-action="review-update"]');
    if (review) {
      review.disabled = status === 'disabled';
      const label = status === 'declined' ? 'Reminders off' :
        status === 'disabled' ? 'Available in installed builds' : 'Final release';
      document.querySelector('[data-update-version]').textContent = `Electron ${currentVersion} · ${label}`;
    }
    const transferring = ['downloading', 'verifying'].includes(status);
    const busy = transferring || status === 'launching';
    const visible = (busy || ['offer', 'error'].includes(status))
      && !state.loading && !['player', 'next-up'].includes(state.route.type);
    if (!visible) {
      if (!dialog.hidden) {
        dialog.hidden = true;
        app.inert = false;
        if (previousFocus?.isConnected) previousFocus.focus({ preventScroll: true });
      }
      return;
    }
    if (dialog.hidden) {
      previousFocus = document.activeElement;
      app.inert = true;
      dialog.hidden = false;
    }
    const percent = state.update.progress;
    progress.hidden = !transferring;
    if (Number.isFinite(percent)) progress.value = percent;
    else progress.removeAttribute('value');
    message.hidden = !busy && status !== 'error';
    message.textContent = ({
      downloading: Number.isFinite(percent) ? `Downloading setup… ${percent}%` : 'Downloading setup…',
      verifying: 'Verifying the installer…',
      launching: 'Opening setup…',
      error: state.update.message,
    })[status] || '';
    message.classList.toggle('failed', status === 'error');
    stay.hidden = busy;
    dismiss.hidden = status === 'launching';
    dismiss.textContent = transferring ? 'Cancel' : 'Not now';
    install.disabled = busy;
    if (!dialog.contains(document.activeElement) || document.activeElement.disabled || document.activeElement.hidden) {
      dismiss.focus({ preventScroll: true });
    }
  }

  async function choose(action) {
    const command = ({
      'review-update': api.review,
      'stay-electron': api.stay,
      'dismiss-update': api.defer,
      'install-update': api.install,
    })[action];
    if (!command) return;
    try {
      // Only the main process can start a transfer or choose its source.
      await command();
    } catch {
      message.hidden = false;
      message.textContent = 'Couldn’t complete your request. Please try again.';
    }
  }

  function handleKey(event) {
    if (dialog.hidden) return false;
    if (event.key === 'Escape' || event.key === 'Backspace') {
      event.preventDefault();
      if (!dismiss.hidden) dismiss.click();
    } else if (event.key === 'Tab' || event.key.startsWith('Arrow')) {
      event.preventDefault();
      const buttons = [...dialog.querySelectorAll('button:not([hidden]):not([disabled])')];
      const index = buttons.indexOf(document.activeElement);
      const reverse = ['ArrowLeft', 'ArrowUp'].includes(event.key) || (event.key === 'Tab' && event.shiftKey);
      if (buttons.length) buttons[(index + buttons.length + (reverse ? -1 : 1)) % buttons.length].focus();
    }
    return true;
  }

  api.onState(update => {
    state.update = update;
    refresh();
  });
  return { settingsCard, refresh, choose, handleKey };
}

async function checkUpgradeView(check, wait) {
  const dialog = document.getElementById('update-dialog');
  const review = document.querySelector('[data-action="review-update"]');
  review.click();
  await wait();
  check('Review shows setup and end of security support before the switch', !dialog.hidden
    && dialog.textContent.includes('security fixes') && dialog.textContent.includes('watch history'));
  check('Not now is the keyboard default', document.activeElement?.dataset.action === 'dismiss-update');
  check('The three upgrade choices fit the dialog', [...dialog.querySelectorAll('button')].every(button => {
    const b = button.getBoundingClientRect();
    return b.width && b.bottom <= window.innerHeight && b.right <= window.innerWidth;
  }));
  dialog.querySelector('[data-action="dismiss-update"]').click();
  await wait();
  check('Not now leaves the user in Settings', dialog.hidden && !document.getElementById('app').inert && !!review.isConnected);
  review.click();
  await wait();
  dialog.querySelector('[data-action="stay-electron"]').click();
  await wait();
  check('Stay on Electron turns reminders off', dialog.hidden && (await window.minova.updates.getState()).status === 'declined');
  review.click();
  await wait();
  check('Settings allows a switch after declining', !dialog.hidden && !dialog.querySelector('[data-action="install-update"]').disabled);
  dialog.querySelector('[data-action="dismiss-update"]').click();
  await wait();
  check('Reviewing the switch keeps the choice to stay', (await window.minova.updates.getState()).status === 'declined');
}
