'use strict';

/* HBBatchBeast — ETA estimation helpers (pure functions; browser global + Node module). */
(function (root, factory) {
  const api = factory();
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  if (root) root.HBBEta = api;
})(typeof window !== 'undefined' ? window : null, function () {
  function itemEta(elapsedSec, pct, minPct = 2) {
    const e = Number(elapsedSec);
    const p = Number(pct);
    if (!Number.isFinite(e) || !Number.isFinite(p)) return null;
    if (p < minPct) return null;
    if (p >= 100) return 0;
    return Math.max(0, Math.max(0, e) * (100 - p) / p);
  }

  function overallEta(opts) {
    const o = opts || {};
    const minPct = o.minPct === undefined ? 2 : Number(o.minPct);
    const workerCount = Math.max(1, Math.floor(Number(o.workerCount) || 1));
    const queued = Math.max(0, Math.floor(Number(o.queued) || 0));
    const durations = (o.completedDurations || []).map(Number).filter((x) => Number.isFinite(x) && x > 0);
    const active = (o.active || []).filter((a) => a && Number.isFinite(Number(a.elapsedSec)));

    let avgDur = durations.length ? durations.reduce((a, b) => a + b, 0) / durations.length : null;
    if (avgDur === null && active.length) {
      const totals = [];
      active.forEach((a) => {
        const p = Number(a.pct);
        const e = Math.max(0, Number(a.elapsedSec));
        if (Number.isFinite(p) && p >= minPct) totals.push(e / (p / 100));
      });
      if (totals.length) avgDur = totals.reduce((a, b) => a + b, 0) / totals.length;
    }

    const remainders = [];
    for (let i = 0; i < active.length; i++) {
      const a = active[i];
      const e = Math.max(0, Number(a.elapsedSec));
      const p = Number(a.pct);
      let rem = itemEta(e, p, minPct);
      if (rem === null) {
        if (avgDur === null) return null;
        rem = Math.max(0, avgDur - e);
      }
      remainders.push(rem);
    }
    if (queued > 0 && avgDur === null) return null;

    let slots;
    if (!remainders.length) {
      slots = new Array(workerCount).fill(0);
    } else if (remainders.length < workerCount) {
      slots = remainders.concat(new Array(workerCount - remainders.length).fill(0));
    } else {
      slots = remainders.slice();
    }
    for (let i = 0; i < queued; i++) {
      let minIdx = 0;
      for (let j = 1; j < slots.length; j++) {
        if (slots[j] < slots[minIdx]) minIdx = j;
      }
      slots[minIdx] += avgDur;
    }
    return slots.length ? Math.max.apply(null, slots) : 0;
  }

  return { itemEta, overallEta };
});
