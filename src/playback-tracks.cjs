function normalizedLanguage(value) {
  const language = String(value || '').trim().toLowerCase();
  if (!language || language === 'und') return '';
  try { return new Intl.Locale(language.replaceAll('_', '-')).language; }
  catch { return language; }
}

function trackSignature(track) {
  const title = String(track.name || '').trim().toLowerCase();
  const role = /commentary/.test(title) ? 'commentary'
    : track.forced || /\bforced\b/.test(title) ? 'forced'
    : track.hearingImpaired || /\b(sdh|closed captions?)\b/.test(title) ? 'hearing-impaired'
    : track.visualImpaired || /\b(audio description|descriptive audio)\b/.test(title) ? 'descriptive' : 'regular';
  return {
    title, role, language: normalizedLanguage(track.language),
    codec: track.codec || '', channels: track.channelCount || 0,
    external: Boolean(track.external),
  };
}

function matchRememberedTrack(tracks, type, preference) {
  if (!preference || preference.off) return null;
  const candidates = tracks.filter((track) => track.type === type).map((track) => ({
    track, signature: trackSignature(track),
  })).filter(({ signature }) => signature.role === preference.role
    && (preference.language
      ? signature.language === preference.language
      : preference.title && signature.title === preference.title));
  const ranked = candidates.map(({ track, signature }) => ({
    track,
    score: (preference.title && signature.title === preference.title ? 8 : 0)
      + (signature.external === preference.external ? 4 : 0)
      + (preference.channels && signature.channels === preference.channels ? 2 : 0)
      + (preference.codec && signature.codec === preference.codec ? 1 : 0),
  })).sort((a, b) => b.score - a.score);
  if (!ranked.length) return null;
  const best = ranked.filter((candidate) => candidate.score === ranked[0].score);
  return (best.length === 1 ? best[0].track : best.find(({ track }) => track.selected)?.track) || null;
}

function videoSignal(params, tracks) {
  const video = tracks.find((track) => track.type === 'video' && track.selected);
  if (!params) return '';
  if (params.colormatrix === 'dolbyvision' || video?.dolbyVisionProfile) return 'Dolby Vision';
  if (params.gamma === 'pq') return 'PQ HDR';
  if (params.gamma === 'hlg') return 'HLG HDR';
  return params.gamma && params.gamma !== 'auto' ? 'SDR' : '';
}

module.exports = { matchRememberedTrack, trackSignature, videoSignal };
