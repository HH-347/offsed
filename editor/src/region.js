// How dates are written where the person is: 23/12/2026 or 12/23/2026.
//
// Typed dates are read this way. The desktop app knows the setting of the system
// (as Excel uses it); a browser only tells its language and the time zone.

let known = null;

// `pattern` is the system's short date, such as "dd/MM/yyyy"; `tag` a language tag.
export function setRegion({ pattern, tag } = {}) {
  known = (pattern && orderOf(pattern)) || (tag && orderOfTag(tag)) || null;
}

function orderOf(pattern) {
  const d = pattern.search(/d/i);
  const m = pattern.search(/M/);
  if (d < 0 || m < 0) return null;
  return d < m ? 'dmy' : 'mdy';
}

function orderOfTag(tag) {
  try {
    const parts = new Intl.DateTimeFormat(tag).formatToParts(new Date(2026, 11, 23)).map((p) => p.type);
    return parts.indexOf('day') < parts.indexOf('month') ? 'dmy' : 'mdy';
  } catch { return null; }
}

// Where people write the month first (or the year first, then the month).
const MONTH_FIRST = /^(America\/|US\/|Pacific\/(Honolulu|Guam|Pago_Pago|Saipan)|Asia\/(Shanghai|Urumqi|Chongqing|Harbin|Taipei|Tokyo|Seoul|Pyongyang|Manila|Ulaanbaatar))/;

export function guess(tag, zone) {
  const byTag = orderOfTag(tag) || 'mdy';
  // Plain "English" or "English (United States)" is what many systems are set to
  // all over the world, so there the time zone says more.
  if (/^en(-US)?$/i.test(tag) && zone && !/^(UTC|GMT|Etc\/)/.test(zone)) return MONTH_FIRST.test(zone) ? 'mdy' : 'dmy';
  return byTag;
}

export function dateOrder() {
  if (known) return known;
  let zone = '';
  try { zone = Intl.DateTimeFormat().resolvedOptions().timeZone; } catch { /* unknown */ }
  return guess(navigator.language || 'en', zone);
}
