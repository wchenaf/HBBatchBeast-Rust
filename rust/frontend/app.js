'use strict';

/* HBBatchBeast — modern frontend (Tauri v2 static, bilingual zh-CN / en) */

const inv = (cmd, args) => window.__TAURI__.core.invoke(cmd, args || {});
const $ = (id) => document.getElementById(id);

/* ---------- constants ---------- */

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

const PAGE_META = {
  batch: { title: 'pageBatchTitle', subtitle: 'pageBatchSubtitle' },
  health: { title: 'pageHealthTitle', subtitle: 'pageHealthSubtitle' },
  results: { title: 'pageResultsTitle', subtitle: 'pageResultsSubtitle' },
  tools: { title: 'pageToolsTitle', subtitle: 'pageToolsSubtitle' },
  help: { title: 'pageHelpTitle', subtitle: 'pageHelpSubtitle' },
};

const LOG_BUTTONS = [
  { label: 'logMaster', type: 'MasterLog' },
  { label: 'logConversion', type: 'fileConversionLog' },
  { label: 'logError', type: 'ErrorLog' },
  { label: 'logCommand', type: 'CommandList' },
  { label: 'logScans', type: 'Scans' },
  { label: 'logReplaced', type: 'originalFileReplacedList' },
  { label: 'logHealthy', type: 'healthyFileList' },
  { label: 'logHistory', type: 'History' },
];

const KIND_COLORS = {
  success: '#22c55e',
  error: '#ef4444',
  cancelled: '#f59e0b',
  other: '#fb923c',
  remaining: '#64748b',
};

const QUEUE_FILTERS = [
  { key: 'success', label: 'statSuccess' },
  { key: 'error', label: 'statErrors' },
  { key: 'cancelled', label: 'statCancelled' },
  { key: 'other', label: 'filterOther' },
  { key: 'remaining', label: 'filterQueuedRemaining' },
];

const RESULT_FILTERS = [
  { key: 'success', label: 'statSuccess' },
  { key: 'error', label: 'statErrors' },
  { key: 'cancelled', label: 'statCancelled' },
  { key: 'other', label: 'statOther' },
];

/* ---------- state ---------- */

const state = {
  boot: null,
  lang: 'zh-CN',
  page: 'batch',
  phase: 'idle',
  mode: 'scanandconvert',
  queue: [],
  scanResult: null,
  legacyTotalFound: 0,
  unConvertedFiles: 0,
  counters: { success: 0, error: 0, cancel: 0, other: 0 },
  sourceFileSize: 0,
  outputFileSize: 0,
  sessionNumber: 0,
  fullErrorLogs: [],
  rowByIndex: {},
  sourceByIndex: {},
  ffprobeOkByIndex: {},
  workersUi: false,
  workerIndex: {},
  workerCards: {},
  workerItems: {},
  completedDurations: [],
  sizeByIndex: {},
  mediaByIndex: {},
  workerPaths: {},
  drainingStop: false,
  queueFilters: { success: true, error: true, cancelled: true, other: true, remaining: true },
  resultFilters: { success: true, error: true, cancelled: true, other: true },
  startTime: null,
  endTime: null,
  summaryOpen: null,
  manifests: { skipped: [], failed: [] },
  selectedFailed: new Set(),
  consoleLines: 0,
  consoleOpen: false,
  runtimeTimer: null,
  tickTimer: null,
  queueViewHidden: false,
  backfillRunning: false,
  hbUpdate: { current: '', latest: '', info: null, busy: false, statusKey: 'hbUpdateStatusIdle', statusParams: null, statusKind: '' },
  encoderHint: null,
  defaultPresetCommand: '',
};

/* ---------- i18n ---------- */

function normalizeLang(lang) {
  return String(lang || '').toLowerCase().startsWith('zh') ? 'zh-CN' : 'en';
}

function t(key, params) {
  const dict = (window.HBB_I18N && window.HBB_I18N[state.lang]) || {};
  const fallback = (window.HBB_I18N && window.HBB_I18N.en) || {};
  let text = dict[key];
  if (text === undefined) text = fallback[key];
  if (text === undefined) text = key;
  if (params) {
    text = text.replace(/\{(\w+)\}/g, (m, k) => (params[k] !== undefined && params[k] !== null ? String(params[k]) : m));
  }
  return text;
}

function validationTexts() {
  const all = window.HBB_VALIDATION || {};
  return all[state.lang] || all.en || {};
}

function applyLanguage() {
  document.documentElement.lang = state.lang;
  document.querySelectorAll('[data-i18n]').forEach((node) => { node.textContent = t(node.dataset.i18n); });
  document.querySelectorAll('[data-i18n-html]').forEach((node) => { node.innerHTML = t(node.dataset.i18nHtml); });
  document.querySelectorAll('[data-i18n-title]').forEach((node) => { node.title = t(node.dataset.i18nTitle); });
  document.querySelectorAll('[data-i18n-placeholder]').forEach((node) => { node.placeholder = t(node.dataset.i18nPlaceholder); });
  document.querySelectorAll('[data-i18n-aria-label]').forEach((node) => { node.setAttribute('aria-label', t(node.dataset.i18nAriaLabel)); });
  const sel = $('langSelect');
  if (sel && sel.value !== state.lang) sel.value = state.lang;
}

function localizeFilterReason(reason) {
  let out = String(reason || '');
  if (!out) return out;
  if (out === "Excluded, does not meet 'Include' conditions") return t('reasonExcluded');
  if (out.startsWith('Include: ')) out = t('reasonIncludePrefix') + out.slice('Include: '.length);
  if (out.startsWith('Exclude: ')) out = t('reasonExcludePrefix') + out.slice('Exclude: '.length);
  out = out.replace(/File below minimum MB size /g, t('reasonBelowMin'));
  out = out.replace(/File above maximum MB size /g, t('reasonAboveMax'));
  return out;
}

function localizeStatusText(text) {
  const s = String(text || '');
  if (s === 'Skipped: Not selected') return t('statusSkippedNotSelected');
  if (s.startsWith('Skipped: File property filter:')) {
    return t('statusSkippedPropertyPrefix') + localizeFilterReason(s.slice('Skipped: File property filter:'.length));
  }
  if (s === 'Original not replaced: New file is larger') return t('eventOriginalNotReplacedLarger');
  if (s === 'File repaired. Please inspect files.') return t('eventFileRepaired');
  if (s === 'Unable to repair file') return t('eventUnableToRepair');
  if (s === 'Paused by user') return t('statusPausedByUser');
  if (s === 'Paused by daily scan scheduler') return t('statusPausedByDaily');
  return s;
}

async function changeLanguage(lang) {
  const next = normalizeLang(lang);
  const sel = $('langSelect');
  if (next === state.lang) return;
  if (['scanning', 'running', 'paused'].includes(state.phase)) {
    const ok = await uiConfirm(t('confirmLangMsg'), t('confirmLangTitle'), t('confirmLangOk'));
    if (!ok) {
      if (sel) sel.value = state.lang;
      return;
    }
  }
  try {
    await inv('set_language', { lang: next });
  } catch (e) {
    toast(t('toastLangFailed', { err: e }), 'error');
    if (sel) sel.value = state.lang;
    return;
  }
  window.location.reload();
}

/* ---------- DOM helpers ---------- */

function el(tag, attrs, ...children) {
  const node = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === null || v === undefined || v === false) continue;
      if (k === 'class') node.className = v;
      else if (k === 'text') node.textContent = v;
      else if (k === 'html') node.innerHTML = v;
      else if (k === 'dataset') {
        for (const [dk, dv] of Object.entries(v)) node.dataset[dk] = dv;
      } else if (k.startsWith('on') && typeof v === 'function') {
        node.addEventListener(k.slice(2).toLowerCase(), v);
      } else if (v === true) {
        node.setAttribute(k, '');
      } else {
        node.setAttribute(k, v);
      }
    }
  }
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    node.appendChild(typeof c === 'string' ? document.createTextNode(c) : c);
  }
  return node;
}

function nowTime() {
  const d = new Date();
  const p = (n) => (n < 10 ? '0' + n : '' + n);
  return p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds());
}

function dateNow() {
  const d = new Date();
  return (d.getDate() < 10 ? '0' + d.getDate() : '' + d.getDate()) + '-' + MONTHS[d.getMonth()] + '-' + d.getFullYear();
}

function nowDateTime() {
  return dateNow() + ' ' + nowTime();
}

function timeStringFor(d) {
  const p = (n) => (n < 10 ? '0' + n : '' + n);
  return p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds());
}

function fancyTime(totalSeconds) {
  const t = Math.max(0, Math.round(totalSeconds));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = t % 60;
  let out = '';
  if (h > 0) out += h + ':' + (m < 10 ? '0' : '');
  out += m + ':' + (s < 10 ? '0' : '') + s;
  return out;
}

/* ---------- source folder helpers ---------- */

function baseName(path) {
  const s = String(path || '');
  const idx = Math.max(s.lastIndexOf('\\'), s.lastIndexOf('/'));
  return idx >= 0 ? s.slice(idx + 1) : s;
}

function parentDir(path) {
  const s = String(path || '');
  if (!s) return '';
  const idx = Math.max(s.lastIndexOf('\\'), s.lastIndexOf('/'));
  if (idx < 0) return '';
  if (idx === 0) return s[0];
  const dir = s.slice(0, idx);
  if (/^[A-Za-z]:$/.test(dir)) return dir + (s[idx] === '/' ? '/' : '\\');
  return dir;
}

async function openContainingFolder(path) {
  const dir = parentDir(path);
  if (!dir) {
    toast(t('toastFolderOpenFailed'), 'warn');
    return;
  }
  try {
    const ok = await inv('view_folder', { folder: dir });
    if (!ok) toast(t('toastFolderOpenFailed'), 'warn');
  } catch (e) {
    toast(t('toastFolderOpenFailed'), 'warn');
  }
}

function folderButton(pathOrGetter) {
  const title = t('openContainingFolder');
  const svg = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>';
  return el('button', {
    class: 'folder-btn',
    type: 'button',
    title,
    'aria-label': title,
    html: svg,
    onclick: (e) => {
      if (e && e.stopPropagation) e.stopPropagation();
      const path = typeof pathOrGetter === 'function' ? pathOrGetter() : pathOrGetter;
      openContainingFolder(path);
    },
  });
}

function pathCell(path) {
  const p = String(path || '');
  const td = el('td', { class: 'path-cell' });
  if (!p) {
    td.textContent = '—';
    return td;
  }
  td.appendChild(
    el('div', { class: 'path-cell-inner' }, el('span', { class: 'path-text', title: p, text: p }), folderButton(p))
  );
  return td;
}

/* ---------- toast / modal ---------- */

function toast(message, kind) {
  const host = $('toastHost');
  if (!host) return;
  const t = el('div', { class: 'toast' + (kind ? ' ' + kind : ''), text: message });
  host.appendChild(t);
  setTimeout(() => {
    t.style.transition = 'opacity .25s';
    t.style.opacity = '0';
    setTimeout(() => t.remove(), 280);
  }, 3200);
}

let modalResolve = null;

function showModal(title, bodyNode, buttons) {
  return new Promise((resolve) => {
    modalResolve = resolve;
    $('modalTitle').textContent = title || '';
    const body = $('modalBody');
    body.innerHTML = '';
    body.appendChild(bodyNode);
    const footer = $('modalFooter');
    footer.innerHTML = '';
    (buttons || [{ label: t('commonOk'), value: true, cls: 'btn primary' }]).forEach((b) => {
      footer.appendChild(el('button', { class: b.cls || 'btn', text: b.label, onclick: () => finishModal(b.value) }));
    });
    $('modalOverlay').classList.remove('hidden');
    const first = footer.querySelector('button');
    if (first) first.focus();
  });
}

function finishModal(result) {
  $('modalOverlay').classList.add('hidden');
  const r = modalResolve;
  modalResolve = null;
  if (r) r(result);
}

async function uiAlert(message, title) {
  const body = el('div', { class: 'modal-message', text: message || '' });
  await showModal(title || t('commonNotice'), body, [{ label: t('commonOk'), value: true, cls: 'btn primary' }]);
}

async function uiConfirm(message, title, okLabel, danger) {
  const body = el('div', { class: 'modal-message', text: message || '' });
  const r = await showModal(title || t('commonConfirm'), body, [
    { label: t('commonCancel'), value: false, cls: 'btn ghost' },
    { label: okLabel || t('commonOk'), value: true, cls: danger ? 'btn danger' : 'btn primary' },
  ]);
  return r === true;
}

function showTextModal(title, text) {
  const pre = el('pre', { class: 'modal-text', text: text || '' });
  showModal(title || '', pre, [{ label: t('commonClose'), value: true, cls: 'btn primary' }]);
}

/* ---------- navigation ---------- */

function showPage(page) {
  if (!PAGE_META[page]) page = 'batch';
  state.page = page;
  document.querySelectorAll('.page').forEach((s) => s.classList.toggle('hidden', s.id !== 'page-' + page));
  document.querySelectorAll('.nav-item').forEach((b) => b.classList.toggle('active', b.dataset.page === page));
  $('pageTitle').textContent = t(PAGE_META[page].title);
  $('pageSubtitle').textContent = t(PAGE_META[page].subtitle);
  if (page === 'tools') refreshManifests();
}

/* ---------- form mapping ---------- */

function val(id) {
  const e = $(id);
  return e ? e.value : '';
}

function chk(id) {
  const e = $(id);
  return !!(e && e.checked);
}

function presetOptionText() {
  const sel = $('preset');
  if (!sel || sel.selectedIndex < 0) return '';
  return sel.options[sel.selectedIndex].text;
}

function collectForm() {
  return {
    corruptDestinationPath: val('corruptDestinationPath'),
    moveCorruptFilesToggle: chk('moveCorruptFilesToggle'),
    repairAttempt: chk('repairAttempt'),
    crfRepairValue: val('crfRepairValue'),
    sourcePath: val('sourcePath'),
    destinationPath: val('destinationPath'),
    tempDestinationPath: val('tempDestinationPath'),
    tempToggle: chk('tempToggle'),
    handbrakeMode: chk('handbrakeMode'),
    ffmpegMode: chk('ffmpegMode'),
    customPresetToggle: chk('customPresetRadio'),
    preset: val('preset') || '0',
    customPresetString: val('customPresets'),
    container: val('container'),
    periodicScanningToggle: chk('periodicScanningToggle'),
    dailyScanningToggle: chk('dailyScanningToggle'),
    periodicScanInterval: val('periodicScanInterval'),
    dailyRunTime: val('dailyRunTime'),
    dailyRunTimeEnd: val('dailyRunTimeEnd'),
    fileNameSuffix: val('fileNameSuffix'),
    fileNameSuffixToggle: chk('fileNameSuffixToggle'),
    includedFileTypes: val('includedFileTypes'),
    minFileSizeFilterToggle: chk('minFileSizeFilterToggle'),
    maxFileSizeFilterToggle: chk('maxFileSizeFilterToggle'),
    minFileSizeFilter: val('minFileSizeFilter'),
    maxFileSizeFilter: val('maxFileSizeFilter'),
    titleWordFilter: val('titleWordFilter'),
    includedPropertyFilter: val('includedPropertyFilter'),
    excludedPropertyFilter: val('excludedPropertyFilter'),
    includedPropertyFilterAnyToggle: chk('includedPropertyFilterAnyToggle'),
    includedPropertyFilterAllToggle: chk('includedPropertyFilterAllToggle'),
    excludedPropertyFilterAnyToggle: chk('excludedPropertyFilterAnyToggle'),
    excludedPropertyFilterAllToggle: chk('excludedPropertyFilterAllToggle'),
    copyFilteredFilesToggle: chk('copyFilteredFilesToggle'),
    deleteSourceFilesToggle: chk('deleteSourceFilesToggle'),
    replaceOriginalFileIfConvertedIsSmallerToggle: chk('replaceOriginalFileIfConvertedIsSmallerToggle'),
    replaceOriginalFileAlwaysToggle: chk('replaceOriginalFileAlwaysToggle'),
    copySrtFilesToggle: chk('copySrtFilesToggle'),
    autoCreateFoldersToggle: chk('autoCreateFoldersToggle'),
    customBatPath: val('customBatPath'),
    lowProcessPriorityToggle: chk('lowProcessPriorityToggle'),
    removeFilenameApostrophes: chk('removeFilenameApostrophes'),
    reverseFileQueue: chk('reverseFileQueue'),
    autoHwDecodingToggle: chk('autoHwDecodingToggle'),
    autoDeinterlaceToggle: chk('autoDeinterlaceToggle'),
    workerInstanceNumber: val('workerInstanceNumber'),
    maxQueueViewSize: val('maxQueueViewSize'),
    runOnProgramStartupToggle: chk('runOnProgramStartupToggle'),
    saveWorkerLogsToggle: chk('saveWorkerLogsToggle'),
    autoCheckHandbrakeUpdatesToggle: chk('autoCheckHandbrakeUpdatesToggle'),
    presetOptionText: presetOptionText(),
  };
}

function setVal(id, v) {
  const e = $(id);
  if (e) e.value = v === null || v === undefined ? '' : String(v);
}

function setChk(id, v) {
  const e = $(id);
  if (e) e.checked = !!v;
}

function formToDom(f) {
  setVal('corruptDestinationPath', f.corruptDestinationPath);
  setChk('moveCorruptFilesToggle', f.moveCorruptFilesToggle);
  setChk('repairAttempt', f.repairAttempt);
  setVal('crfRepairValue', f.crfRepairValue || '23');
  setVal('sourcePath', f.sourcePath);
  setVal('healthSourcePath', f.sourcePath);
  setVal('destinationPath', f.destinationPath);
  setVal('tempDestinationPath', f.tempDestinationPath);
  setChk('tempToggle', f.tempToggle);

  let handbrake = !!f.handbrakeMode;
  let ffmpeg = !!f.ffmpegMode;
  if (!handbrake && !ffmpeg) handbrake = true;
  setChk('handbrakeMode', handbrake);
  setChk('ffmpegMode', ffmpeg);
  setChk('customPresetRadio', !!f.customPresetToggle);
  setChk('standardPresetRadio', !f.customPresetToggle);

  const sel = $('preset');
  sel.value = f.preset && Array.from(sel.options).some((o) => o.value === String(f.preset)) ? String(f.preset) : '0';
  setVal('customPresets', f.customPresetString);
  setVal('container', f.container);
  setChk('periodicScanningToggle', f.periodicScanningToggle);
  setChk('dailyScanningToggle', f.dailyScanningToggle);
  setVal('periodicScanInterval', f.periodicScanInterval || '300');
  setVal('dailyRunTime', f.dailyRunTime);
  setVal('dailyRunTimeEnd', f.dailyRunTimeEnd);
  setVal('fileNameSuffix', f.fileNameSuffix);
  setChk('fileNameSuffixToggle', f.fileNameSuffixToggle);
  setVal('includedFileTypes', f.includedFileTypes);
  setChk('minFileSizeFilterToggle', f.minFileSizeFilterToggle);
  setChk('maxFileSizeFilterToggle', f.maxFileSizeFilterToggle);
  setVal('minFileSizeFilter', f.minFileSizeFilter);
  setVal('maxFileSizeFilter', f.maxFileSizeFilter);
  setVal('titleWordFilter', f.titleWordFilter);
  setVal('includedPropertyFilter', f.includedPropertyFilter);
  setVal('excludedPropertyFilter', f.excludedPropertyFilter);
  setChk('includedPropertyFilterAnyToggle', f.includedPropertyFilterAnyToggle);
  setChk('includedPropertyFilterAllToggle', f.includedPropertyFilterAllToggle);
  setChk('excludedPropertyFilterAnyToggle', f.excludedPropertyFilterAnyToggle);
  setChk('excludedPropertyFilterAllToggle', f.excludedPropertyFilterAllToggle);
  setChk('copyFilteredFilesToggle', f.copyFilteredFilesToggle);
  setChk('deleteSourceFilesToggle', f.deleteSourceFilesToggle);
  setChk('replaceOriginalFileIfConvertedIsSmallerToggle', f.replaceOriginalFileIfConvertedIsSmallerToggle);
  setChk('replaceOriginalFileAlwaysToggle', f.replaceOriginalFileAlwaysToggle);
  setChk('copySrtFilesToggle', f.copySrtFilesToggle);
  setChk('autoCreateFoldersToggle', f.autoCreateFoldersToggle !== false);
  setVal('customBatPath', f.customBatPath);
  setChk('lowProcessPriorityToggle', f.lowProcessPriorityToggle);
  setChk('removeFilenameApostrophes', f.removeFilenameApostrophes);
  setChk('reverseFileQueue', f.reverseFileQueue);
  setChk('autoHwDecodingToggle', f.autoHwDecodingToggle !== false);
  setChk('autoDeinterlaceToggle', f.autoDeinterlaceToggle !== false);
  setVal('workerInstanceNumber', f.workerInstanceNumber || '4');
  setVal('maxQueueViewSize', f.maxQueueViewSize || '1000');
  setChk('runOnProgramStartupToggle', f.runOnProgramStartupToggle);
  setChk('saveWorkerLogsToggle', f.saveWorkerLogsToggle);
  setChk('autoCheckHandbrakeUpdatesToggle', f.autoCheckHandbrakeUpdatesToggle);
  updateVisibility();
}

function replaceSourceEnabled() {
  return chk('replaceOriginalFileIfConvertedIsSmallerToggle') || chk('replaceOriginalFileAlwaysToggle');
}

function updateVisibility() {
  $('tempFolderField').classList.toggle('hidden', !chk('tempToggle'));
  const replaceOn = replaceSourceEnabled();
  const destLabel = $('destFolderLabel');
  if (destLabel) destLabel.textContent = t(replaceOn ? 'batchStagingLabel' : 'batchDestLabel');
  const destHint = $('destFolderHint');
  if (destHint) destHint.textContent = t(replaceOn ? 'batchStagingHint' : 'batchDestHint');
  const flowNote = $('replaceFlowNote');
  if (flowNote) flowNote.classList.toggle('hidden', !replaceOn);
  const custom = chk('customPresetRadio');
  $('standardPresetField').classList.toggle('hidden', custom);
  $('customPresetField').classList.toggle('hidden', !custom);
  $('corruptDestField').classList.toggle('hidden', !chk('moveCorruptFilesToggle'));
}

function runtimeFromForm(f) {
  return {
    autoHwDecoding: f.autoHwDecodingToggle,
    autoDeinterlace: f.autoDeinterlaceToggle,
    copyFilteredFiles: f.copyFilteredFilesToggle,
    replaceSmaller: f.replaceOriginalFileIfConvertedIsSmallerToggle,
    replaceAlways: f.replaceOriginalFileAlwaysToggle,
    deleteSourceFiles: f.deleteSourceFilesToggle,
    customBatPath: f.customBatPath,
    handbrakeMode: f.handbrakeMode,
    ffmpegMode: f.ffmpegMode,
    tempToggle: f.tempToggle,
    runPriority: f.lowProcessPriorityToggle,
    saveWorkerLogs: f.saveWorkerLogsToggle,
    repairAttempt: f.repairAttempt,
    crfRepairValue: f.crfRepairValue,
    moveCorrupt: f.moveCorruptFilesToggle,
    corruptDir: f.corruptDestinationPath,
    minSizeOn: f.minFileSizeFilterToggle,
    minSizeMb: parseFloat(f.minFileSizeFilter) || 0,
    maxSizeOn: f.maxFileSizeFilterToggle,
    maxSizeMb: parseFloat(f.maxFileSizeFilter) || 0,
    includeFilter: f.includedPropertyFilter,
    excludeFilter: f.excludedPropertyFilter,
    includeAny: f.includedPropertyFilterAnyToggle,
    includeAll: f.includedPropertyFilterAllToggle,
    excludeAny: f.excludedPropertyFilterAnyToggle,
    excludeAll: f.excludedPropertyFilterAllToggle,
    copySrt: f.copySrtFilesToggle,
  };
}

function scheduleRuntimeSync() {
  if (state.runtimeTimer) clearTimeout(state.runtimeTimer);
  state.runtimeTimer = setTimeout(() => {
    inv('update_runtime_settings', { settings: runtimeFromForm(collectForm()) }).catch(() => {});
  }, 250);
}

function handleFieldChange(target) {
  if (!target || !target.id) return;
  if (target.id === 'sourcePath' && $('healthSourcePath').value !== target.value) {
    $('healthSourcePath').value = target.value;
  } else if (target.id === 'healthSourcePath' && $('sourcePath').value !== target.value) {
    $('sourcePath').value = target.value;
  }
  if (target.name === 'encoder' && chk('ffmpegMode') && chk('standardPresetRadio')) {
    $('standardPresetRadio').checked = false;
    $('customPresetRadio').checked = true;
  }
  updateVisibility();
  scheduleRuntimeSync();
}

async function saveConfig() {
  const form = collectForm();
  try {
    await inv('save_config', { form });
    toast(t('toastConfigSaved'), 'success');
  } catch (e) {
    toast(t('toastConfigSaveFailed', { err: e }), 'error');
  }
}

/* ---------- default preset probe (first run) ---------- */

let presetProbePromise = null;

function probeDefaultPreset(force) {
  if (presetProbePromise && !force) return presetProbePromise;
  presetProbePromise = (async () => {
    if (!state.boot || !state.boot.firstRun) return null;
    try {
      const res = await inv('resolve_default_preset');
      if (!res || !res.command) return null;
      state.encoderHint = res.encoder;
      const cur = val('customPresets').trim();
      const prev = state.defaultPresetCommand;
      if (!cur || cur === prev || cur === res.command) {
        setVal('customPresets', res.command);
        setChk('standardPresetRadio', false);
        setChk('customPresetRadio', true);
        setChk('handbrakeMode', true);
        setChk('ffmpegMode', false);
        updateVisibility();
      }
      state.defaultPresetCommand = res.command;
      return res;
    } catch (e) {
      console.error('resolve_default_preset failed', e);
      return null;
    }
  })();
  return presetProbePromise;
}

/* ---------- quick start wizard ---------- */

function wizardNormPath(p) {
  let t = String(p || '').trim().replace(/\//g, '\\').toLowerCase();
  while (t.endsWith('\\') && t.length > 1) t = t.slice(0, -1);
  return t;
}

function wizardPathInside(child, parent) {
  const c = wizardNormPath(child);
  const p = wizardNormPath(parent);
  if (!p || c === p) return false;
  return c.startsWith(p + '\\');
}

function wizardValidateDirs(sourceText, destText) {
  const sources = String(sourceText || '').split('\n').map((s) => s.trim()).filter(Boolean);
  const dests = String(destText || '').split('\n').map((s) => s.trim()).filter(Boolean);
  if (!sources.length) return t('wizardErrNoSource');
  if (!dests.length) return t('wizardErrNoDest');
  if (sources.length !== dests.length) return t('wizardErrCountMismatch');
  for (let i = 0; i < sources.length; i++) {
    if (wizardPathInside(dests[i], sources[i])) return t('wizardErrDestInsideSource');
  }
  return '';
}

function wizardFieldRow(labelText, ta) {
  const field = el('div', { class: 'field' });
  field.appendChild(el('label', { text: labelText }));
  const row = el('div', { class: 'input-with-btn' });
  row.appendChild(ta);
  row.appendChild(
    el('button', {
      class: 'icon-btn',
      type: 'button',
      text: '…',
      title: t('commonChooseFolder'),
      onclick: async () => {
        const p = await inv('pick_folder');
        if (p) ta.value = p;
      },
    })
  );
  field.appendChild(row);
  return field;
}

async function openQuickStartWizard() {
  const draft = {
    source: val('sourcePath') || '',
    dest: val('destinationPath') || '',
    replace: chk('replaceOriginalFileIfConvertedIsSmallerToggle') || chk('replaceOriginalFileAlwaysToggle'),
  };
  let step = 1;
  let errorText = '';
  while (step >= 1 && step <= 3) {
    if (step === 1) {
      const body = el('div', { class: 'wizard-body' });
      body.appendChild(el('p', { class: 'wizard-lead', text: t('wizardStep1Lead') }));
      const srcTa = el('textarea', { rows: 2, class: 'mono', spellcheck: 'false', placeholder: 'D:\\Videos' });
      srcTa.value = draft.source;
      const dstTa = el('textarea', { rows: 2, class: 'mono', spellcheck: 'false', placeholder: 'D:\\Converted' });
      dstTa.value = draft.dest;
      body.appendChild(wizardFieldRow(t('wizardSourceLabel'), srcTa));
      body.appendChild(wizardFieldRow(t('wizardDestLabel'), dstTa));
      if (errorText) body.appendChild(el('div', { class: 'wizard-error', text: errorText }));
      const res = await showModal(t('wizardTitle') + ' · 1/3', body, [
        { label: t('commonCancel'), value: 'cancel', cls: 'btn ghost' },
        { label: t('wizardNext'), value: 'next', cls: 'btn primary' },
      ]);
      if (res !== 'next') return false;
      draft.source = srcTa.value;
      draft.dest = dstTa.value;
      const err = wizardValidateDirs(draft.source, draft.dest);
      if (err) {
        errorText = err;
        continue;
      }
      errorText = '';
      step = 2;
    } else if (step === 2) {
      if (state.boot && state.boot.firstRun) await probeDefaultPreset();
      const destLines = String(draft.dest || '').split('\n').map((s) => s.trim()).filter(Boolean);
      const destKey = destLines[0] || '';
      if (!draft.rec || draft.recKey !== destKey) {
        draft.rec = null;
        draft.recKey = destKey;
        try {
          draft.rec = await inv('recommend_settings', { outputDir: destKey });
        } catch (e) {
          draft.rec = null;
        }
        if (draft.applyRec === undefined) draft.applyRec = true;
      }
      const body = el('div', { class: 'wizard-body' });
      body.appendChild(el('p', { class: 'wizard-quality-title', text: t('wizardQualityTitle') }));
      body.appendChild(el('p', { class: 'wizard-lead', text: t('wizardQualityDesc') }));
      const encKey =
        state.encoderHint === 'nvenc'
          ? 'wizardEncoderNvenc'
          : state.encoderHint === 'cpu'
            ? 'wizardEncoderCpu'
            : state.encoderHint === 'unprobed'
              ? 'wizardEncoderUnprobed'
              : 'wizardEncoderPending';
      body.appendChild(el('p', { class: 'wizard-encoder', text: t('wizardEncoderLabel') + ' ' + t(encKey) }));
      if (draft.rec) {
        const m = draft.rec.machine || {};
        const encShort =
          m.encoder === 'nvenc'
            ? t('wizardEncoderShortNvenc')
            : m.encoder === 'cpu'
              ? t('wizardEncoderShortCpu')
              : t('wizardEncoderShortUnprobed');
        body.appendChild(el('p', { class: 'wizard-section-title', text: t('wizardMachineTitle') }));
        body.appendChild(
          el('p', {
            class: 'wizard-encoder',
            text: t('wizardMachineLine', {
              threads: m.cpuThreads || '?',
              ram: m.ramTotalMb ? Math.round(m.ramTotalMb / 1024) : '—',
              encoder: encShort,
              free: m.diskFreeGb != null ? m.diskFreeGb.toFixed(1) : '—',
            }),
          })
        );
        if (m.diskFreeGb != null && m.diskFreeGb < 20) {
          body.appendChild(el('p', { class: 'wizard-error', text: t('wizardLowDiskWarning', { free: m.diskFreeGb.toFixed(1) }) }));
        }
        const recBox = el('div', { class: 'wizard-rec' });
        recBox.appendChild(el('div', { class: 'wizard-rec-title', text: t('wizardRecommendTitle') }));
        recBox.appendChild(el('div', { class: 'wizard-rec-line', text: t('wizardRecommendWorkers', { workers: draft.rec.workers }) }));
        recBox.appendChild(
          el('div', {
            class: 'wizard-rec-line',
            text: t('wizardRecommendHw', { state: draft.rec.autoHwDecoding ? t('wizardRecommendOn') : t('wizardRecommendOff') }),
          })
        );
        const applyLab = el('label', { class: 'inline-check' });
        const applyChk = el('input', { type: 'checkbox' });
        applyChk.checked = draft.applyRec !== false;
        applyChk.addEventListener('change', () => {
          draft.applyRec = applyChk.checked;
        });
        applyLab.appendChild(applyChk);
        applyLab.appendChild(el('span', { text: t('wizardRecommendApply') }));
        recBox.appendChild(applyLab);
        body.appendChild(recBox);
        body.appendChild(el('p', { class: 'wizard-hint muted', text: t('wizardRecommendHint') }));
      }
      body.appendChild(el('p', { class: 'wizard-hint muted', text: t('wizardQualityHint') }));
      const res = await showModal(t('wizardTitle') + ' · 2/3', body, [
        { label: t('wizardPrev'), value: 'prev', cls: 'btn ghost' },
        { label: t('wizardNext'), value: 'next', cls: 'btn primary' },
      ]);
      if (res === 'prev') {
        step = 1;
        errorText = '';
      } else if (res === 'next') {
        step = 3;
      } else {
        return false;
      }
    } else {
      const body = el('div', { class: 'wizard-body' });
      body.appendChild(el('p', { class: 'wizard-lead', text: t('wizardStep3Lead') }));
      const mkOpt = (value, titleKey, descKey, checked) => {
        const lab = el('label', { class: 'wizard-option' });
        const input = el('input', { type: 'radio', name: 'wizardReplaceChoice', value });
        input.checked = checked;
        lab.appendChild(input);
        const txt = el('span', { class: 'wizard-option-text' });
        txt.appendChild(el('span', { class: 'wizard-option-title', text: t(titleKey) }));
        txt.appendChild(el('span', { class: 'wizard-option-desc', text: t(descKey) }));
        lab.appendChild(txt);
        return { lab, input };
      };
      const optKeep = mkOpt('keep', 'wizardKeepTitle', 'wizardKeepDesc', !draft.replace);
      const optReplace = mkOpt('replace', 'wizardReplaceTitle', 'wizardReplaceDesc', !!draft.replace);
      body.appendChild(optKeep.lab);
      body.appendChild(optReplace.lab);
      const res = await showModal(t('wizardTitle') + ' · 3/3', body, [
        { label: t('wizardPrev'), value: 'prev', cls: 'btn ghost' },
        { label: t('commonCancel'), value: 'cancel', cls: 'btn ghost' },
        { label: t('wizardStart'), value: 'start', cls: 'btn primary' },
      ]);
      draft.replace = optReplace.input.checked;
      if (res === 'prev') {
        step = 2;
      } else if (res === 'start') {
        applyQuickStartDraft(draft);
        return true;
      } else {
        return false;
      }
    }
  }
  return false;
}

function applyQuickStartDraft(draft) {
  setVal('sourcePath', draft.source);
  if ($('healthSourcePath')) $('healthSourcePath').value = draft.source;
  setVal('destinationPath', draft.dest);
  setChk('replaceOriginalFileIfConvertedIsSmallerToggle', !!draft.replace);
  setChk('replaceOriginalFileAlwaysToggle', false);
  if (draft.replace) {
    setChk('fileNameSuffixToggle', true);
    if (!val('fileNameSuffix').trim()) setVal('fileNameSuffix', '_av1');
  }
  if (draft.rec && draft.applyRec !== false) {
    if (draft.rec.workers) setVal('workerInstanceNumber', String(draft.rec.workers));
    setChk('autoHwDecodingToggle', !!draft.rec.autoHwDecoding);
  }
  updateVisibility();
  scheduleRuntimeSync();
}

async function startQuickStart() {
  const ok = await openQuickStartWizard();
  if (ok) await convertFiles('scanandconvert');
}

/* ---------- helper tools status / download ---------- */

function renderToolsStatus(status) {
  const host = $('toolsStatusList');
  if (!host) return;
  host.innerHTML = '';
  const items = [
    { label: 'HandBrakeCLI.exe', path: status && status.handbrake },
    { label: 'ffmpeg.exe', path: status && status.ffmpeg },
    { label: 'ffprobe.exe', path: status && status.ffprobe },
  ];
  items.forEach((it) => {
    const ok = !!(status && status.ok && it.path);
    const row = el('div', { class: 'tools-status-row' });
    row.appendChild(el('span', { class: 'tools-status-name', text: it.label }));
    row.appendChild(el('span', { class: 'tools-status-value' + (ok ? ' ok' : ' missing'), text: ok ? it.path : t('toolsStatusMissing') }));
    host.appendChild(row);
  });
  if (status && status.targetDir) {
    host.appendChild(el('p', { class: 'muted tools-status-hint', text: t('toolsStatusTargetHint', { dir: status.targetDir }) }));
  }
  const dl = $('btnDownloadTools');
  if (dl) dl.classList.toggle('hidden', !!(status && status.ok));
}

async function refreshToolsUi(status) {
  let s = status;
  if (!s) {
    try {
      s = await inv('tools_status');
    } catch (e) {
      s = null;
    }
  }
  if (s && state.boot) {
    state.boot.binsError = s.ok ? null : s.error || '';
    renderToolsStatus(s);
  }
  return s;
}

async function refreshBinariesAndUi() {
  try {
    await inv('refresh_binaries');
  } catch (e) {
    // refresh_binaries stores the new error in EngineState; tools_status below reports it.
  }
  const s = await refreshToolsUi();
  if (s && s.ok) {
    toast(t('toastToolsFound'), 'success');
    loadHandbrakeVersion();
    if (state.boot && state.boot.firstRun && state.encoderHint === 'unprobed') probeDefaultPreset(true);
  } else {
    toast(t('toastToolsMissing'), 'warn');
  }
  return s;
}

async function runToolsDownload() {
  const body = el('div', { class: 'modal-message', text: t('toolsDownloading') });
  showModal(t('toolsDownloadTitle'), body, []);
  let res;
  try {
    res = await inv('download_missing_tools');
  } catch (e) {
    res = { installed: [], errors: [String(e)] };
  }
  finishModal(null);
  const status = await refreshBinariesAndUi();
  if (status && status.ok) {
    toast(t('toolsDownloadDone', { installed: (res.installed || []).join(', ') }), 'success');
    return status;
  }
  const msg = res.errors && res.errors.length ? res.errors.join('\n') : state.boot && state.boot.binsError ? state.boot.binsError : '';
  await uiAlert(t('toolsDownloadFailed', { err: msg }), t('bootMissingBinsTitle'));
  return status;
}

async function missingBinsFlow() {
  while (state.boot && state.boot.binsError) {
    const body = el('div', { class: 'modal-message' });
    body.appendChild(el('p', { text: t('bootMissingBinsHint') }));
    body.appendChild(el('pre', { class: 'modal-text', text: state.boot.binsError || '' }));
    const choice = await showModal(t('bootMissingBinsTitle'), body, [
      { label: t('toolsDownloadButton'), value: 'download', cls: 'btn primary' },
      { label: t('toolsRetryCheck'), value: 'retry', cls: 'btn' },
      { label: t('commonClose'), value: 'close', cls: 'btn ghost' },
    ]);
    if (choice === 'download') {
      const status = await runToolsDownload();
      if (status && status.ok) break;
    } else if (choice === 'retry') {
      const status = await refreshBinariesAndUi();
      if (status && status.ok) break;
      await uiAlert(t('toolsStillMissing', { err: (state.boot && state.boot.binsError) || '' }), t('bootMissingBinsTitle'));
    } else {
      break;
    }
  }
}

/* ---------- HandBrake engine update ---------- */

function renderHbUpdateStatus() {
  const node = $('hbUpdateStatus');
  if (!node) return;
  const hb = state.hbUpdate;
  node.textContent = t(hb.statusKey, hb.statusParams || undefined);
  node.className = 'hb-update-status' + (hb.statusKind ? ' ' + hb.statusKind : '');
}

function setHbUpdateStatus(key, params, kind) {
  const hb = state.hbUpdate;
  hb.statusKey = key;
  hb.statusParams = params || null;
  hb.statusKind = kind || '';
  renderHbUpdateStatus();
}

function renderHbVersions() {
  const hb = state.hbUpdate;
  if ($('hbCurrentVersion')) $('hbCurrentVersion').textContent = hb.current || '—';
  if ($('hbLatestVersion')) $('hbLatestVersion').textContent = hb.latest || '—';
  const install = $('btnInstallHbUpdate');
  if (install) install.classList.toggle('hidden', !(hb.info && hb.info.updateAvailable) || hb.busy);
}

function hbPresetOverride() {
  const form = collectForm();
  if (form.customPresetToggle) {
    const line = String(form.customPresetString || '')
      .split(/\r?\n/)
      .map((s) => s.trim())
      .find(Boolean);
    if (line) return line;
  }
  const sel = $('preset');
  if (sel && sel.selectedIndex >= 0) {
    const name = sel.options[sel.selectedIndex].text;
    if (name) return '-Z "' + name.replace(/"/g, '\\"') + '"';
  }
  return null;
}

async function loadHandbrakeVersion() {
  try {
    const version = await inv('handbrake_version');
    state.hbUpdate.current = version || '';
    if (!state.hbUpdate.latest) state.hbUpdate.latest = '—';
    renderHbVersions();
  } catch (e) {
    console.warn('handbrake_version failed', e);
  }
}

async function checkHandbrakeUpdate(auto = false) {
  const hb = state.hbUpdate;
  if (hb.busy) return;
  hb.busy = true;
  const btn = $('btnCheckHbUpdate');
  if (btn) {
    btn.disabled = true;
    btn.textContent = t('hbChecking');
  }
  setHbUpdateStatus('hbUpdateStatusChecking', null, '');
  try {
    const info = await inv('check_handbrake_update');
    hb.info = info;
    hb.current = info.currentVersion || hb.current;
    hb.latest = info.latestVersion || '—';
    if (info.updateAvailable) {
      setHbUpdateStatus('hbUpdateStatusAvailable', { latest: info.latestVersion, current: info.currentVersion }, 'warn');
      if (auto) toast(t('toastHbUpdateAvailable', { version: info.latestVersion, current: info.currentVersion }), 'info');
    } else {
      setHbUpdateStatus('hbUpdateStatusUpToDate', { version: info.currentVersion }, 'ok');
      if (!auto) toast(t('toastHbAlreadyLatest', { version: info.currentVersion }), 'success');
    }
  } catch (e) {
    const err = typeof e === 'string' ? e : (e && e.message) || String(e);
    setHbUpdateStatus('hbUpdateStatusError', { err }, 'error');
    if (!auto) toast(t('toastHbCheckFailed', { err }), 'error');
  } finally {
    hb.busy = false;
    if (btn) {
      btn.disabled = false;
      btn.textContent = t('hbCheckUpdate');
    }
    renderHbVersions();
  }
}

async function installHandbrakeUpdate() {
  const hb = state.hbUpdate;
  if (hb.busy) return;
  if (['running', 'paused', 'scanning'].includes(state.phase)) {
    toast(t('toastHbBusy'), 'warn');
    return;
  }
  if (!hb.info || !hb.info.updateAvailable) return;
  const ok = await uiConfirm(
    t('hbConfirmInstallMsg', { current: hb.info.currentVersion, latest: hb.info.latestVersion }),
    t('hbConfirmInstallTitle'),
    t('hbConfirmInstallOk')
  );
  if (!ok) return;
  hb.busy = true;
  const checkBtn = $('btnCheckHbUpdate');
  const installBtn = $('btnInstallHbUpdate');
  if (checkBtn) checkBtn.disabled = true;
  if (installBtn) {
    installBtn.disabled = true;
    installBtn.textContent = t('hbUpdating');
  }
  setHbUpdateStatus('hbUpdateStatusInstalling', { version: hb.info.latestVersion }, 'warn');
  try {
    const res = await inv('update_handbrake', { presetText: hbPresetOverride() });
    hb.current = res.version;
    hb.latest = res.version;
    hb.info = Object.assign({}, hb.info || {}, { currentVersion: res.version, latestVersion: res.version, updateAvailable: false });
    setHbUpdateStatus('hbUpdateStatusInstalled', { old: res.oldVersion, version: res.version, backup: res.backupPath }, 'ok');
    toast(t('toastHbInstallDone', { version: res.version }), 'success');
  } catch (e) {
    const err = typeof e === 'string' ? e : (e && e.message) || String(e);
    setHbUpdateStatus('hbUpdateStatusInstallError', { err }, 'error');
    toast(t('toastHbInstallFailed', { err }), 'error');
  } finally {
    hb.busy = false;
    if (checkBtn) checkBtn.disabled = false;
    if (installBtn) {
      installBtn.disabled = false;
      installBtn.textContent = t('hbInstallUpdate');
    }
    renderHbVersions();
  }
}

/* ---------- flows ---------- */

async function convertFiles(mode) {
  if (!['scanandconvert', 'scanonly', 'healthCheck'].includes(mode)) mode = 'scanandconvert';
  resetRunUi(mode);
  showPage('results');
  state.mode = mode;
  await inv('update_runtime_settings', { settings: runtimeFromForm(collectForm()) }).catch(() => {});
  const form = collectForm();
  let outcome;
  try {
    outcome = await inv('validate_job', { form, mode, alertTexts: validationTexts() });
  } catch (e) {
    setRunHero(t('heroCouldNotStart'), t('heroValidationUnexpected'));
    setLiveTimer(null);
    setSidebarStatus('idle', t('statusIdle'));
    await uiAlert(t('toastValidationFailed', { err: e }), t('commonError'));
    return;
  }
  if (outcome.result === 'error') {
    setRunHero(t('heroNotStarted'), t('heroFixConfig'));
    setLiveTimer(null);
    setSidebarStatus('idle', t('statusIdle'));
    await uiAlert(outcome.message, t('alertCheckSettings'));
    return;
  }
  if (outcome.result === 'deferred') {
    state.phase = 'waiting';
    setRunHero(t('heroWaitingWindow'), t('heroWaitingWindowSub', { time: outcome.start_time }));
    setLiveTimer(t('timerScheduledFor', { time: outcome.start_time }));
    setSidebarStatus('paused', t('statusWaiting'));
    return;
  }
  try {
    await inv('save_config', { form });
    await inv('start_scan', { job: outcome.job });
  } catch (e) {
    setRunHero(t('heroCouldNotStart'), t('heroFailedStart'));
    setLiveTimer(null);
    setSidebarStatus('idle', t('statusIdle'));
    await uiAlert(t('toastStartFailed', { err: e }), t('commonError'));
  }
}

function resetRunUi(mode) {
  state.queue = [];
  state.scanResult = null;
  state.legacyTotalFound = 0;
  state.unConvertedFiles = 0;
  state.counters = { success: 0, error: 0, cancel: 0, other: 0 };
  state.sourceFileSize = 0;
  state.outputFileSize = 0;
  state.sessionNumber = 0;
  state.fullErrorLogs = [];
  state.rowByIndex = {};
  state.sourceByIndex = {};
  state.ffprobeOkByIndex = {};
  state.workersUi = false;
  state.workerIndex = {};
  state.workerCards = {};
  state.workerItems = {};
  state.completedDurations = [];
  state.sizeByIndex = {};
  state.mediaByIndex = {};
  state.workerPaths = {};
  state.drainingStop = false;
  state.queueFilters = { success: true, error: true, cancelled: true, other: true, remaining: true };
  state.resultFilters = { success: true, error: true, cancelled: true, other: true };
  state.startTime = Date.now();
  state.endTime = null;
  state.phase = 'scanning';
  state.summaryOpen = null;
  state.queueViewHidden = false;

  ['workerGrid', 'queueTableWrap', 'resultsTableWrap', 'summaryBody', 'queueNotice', 'healthStats', 'queueFilterChips', 'resultsFilterChips', 'runMeta'].forEach((id) => {
    const e = $(id);
    if (e) e.innerHTML = '';
  });
  $('queueCount').textContent = '0';
  $('resultsCount').textContent = '0';
  ['healthStatsCard', 'summaryCard', 'workersCard', 'queueCard', 'resultsCard'].forEach((id) => { $(id).hidden = true; });
  $('statsRow').classList.remove('hidden');
  $('chartsRow').classList.remove('hidden');
  $('barCard').classList.toggle('hidden', mode === 'healthCheck');
  updateActions({});
  setLiveTimer(t('statusSearching'));
  setSidebarStatus('running', t('statusScanning'));
  updateStats();
  renderCharts();
  renderFilterChips();
}

function updateActions(opts) {
  const o = opts || {};
  $('btnConvertSelected').hidden = !o.convertSelected;
  $('btnPause').hidden = !o.pause;
  $('btnContinue').hidden = !o['continue'];
  if ($('btnStopAfter')) $('btnStopAfter').hidden = !o.stopAfter;
  $('btnStop').hidden = !o.stop;
}

function buildWorkerCard(w) {
  const folderBtn = folderButton(() => state.workerPaths[w] || '');
  folderBtn.id = 'workerFolder' + w;
  folderBtn.hidden = true;
  return el(
    'div',
    { class: 'worker-card', id: 'workerCard' + w },
    el('div', { class: 'worker-head' }, el('span', { class: 'worker-name', text: t('workerName', { n: w }) }), el('span', { class: 'worker-badge', id: 'workerBadge' + w, text: t('statusWorkerIdle') })),
    el(
      'div',
      { class: 'worker-file-row' },
      el('span', { class: 'worker-file', id: 'workerFile' + w, text: t('statusWaitingForWork') }),
      folderBtn
    ),
    el('div', { class: 'worker-meta', id: 'workerMeta' + w, hidden: true }),
    el('div', { class: 'progress-track' }, el('div', { class: 'progress-fill', id: 'workerBar' + w })),
    el(
      'div',
      { class: 'worker-foot' },
      el('span', { class: 'worker-pct', id: 'workerPct' + w, text: '—' }),
      el('span', { class: 'worker-eta', id: 'workerEta' + w, text: '—' }),
      el('button', { class: 'btn small danger-ghost', id: 'workerCancel' + w, text: t('statusCancelItem'), hidden: true, onclick: () => cancelWorker(w) })
    )
  );
}

function setupWorkerCards() {
  if (state.workersUi) return;
  state.workersUi = true;
  const n = Math.max(1, parseInt(val('workerInstanceNumber'), 10) || 1);
  const grid = $('workerGrid');
  grid.innerHTML = '';
  for (let w = 1; w <= n; w++) {
    const card = buildWorkerCard(w);
    grid.appendChild(card);
    state.workerCards[w] = card;
  }
  $('workersCard').hidden = false;
}

function ensureWorkerCard(w) {
  setupWorkerCards();
  if (!$('workerCard' + w)) {
    const grid = $('workerGrid');
    const card = buildWorkerCard(w);
    grid.appendChild(card);
    state.workerCards[w] = card;
  }
}

function workerBadge(w, text, cls) {
  const b = $('workerBadge' + w);
  if (!b) return;
  b.textContent = text;
  b.className = 'worker-badge' + (cls ? ' ' + cls : '');
}

function updateWorkerEta(w, now) {
  const item = state.workerItems ? state.workerItems[w] : null;
  const etaEl = $('workerEta' + w);
  if (!etaEl) return null;
  if (!item) {
    etaEl.textContent = '—';
    return null;
  }
  const elapsed = Math.max(0, ((now || Date.now()) - item.startAt) / 1000);
  const eta = window.HBBEta ? window.HBBEta.itemEta(elapsed, item.pct) : null;
  etaEl.textContent = eta === null || eta === undefined ? t('etaCalculating') : t('etaValue', { time: fancyTime(eta) });
  return eta;
}

function updateEtaUi() {
  if (!state.workerItems) return;
  const now = Date.now();
  Object.keys(state.workerItems).forEach((w) => updateWorkerEta(Number(w), now));
}

function overallEtaSeconds() {
  if (!window.HBBEta) return null;
  const now = Date.now();
  const active = [];
  Object.values(state.workerItems || {}).forEach((item) => {
    active.push({ elapsedSec: Math.max(0, (now - item.startAt) / 1000), pct: item.pct });
  });
  const c = state.counters;
  const done = c.success + c.error + c.cancel + c.other;
  const queued = state.drainingStop ? 0 : Math.max(0, state.queue.length - done - active.length);
  let workerCount = Object.keys(state.workerCards || {}).length;
  if (!workerCount) workerCount = Math.max(1, parseInt(val('workerInstanceNumber'), 10) || 1);
  return window.HBBEta.overallEta({
    active,
    queued,
    completedDurations: state.completedDurations || [],
    workerCount,
  });
}

function workerProgress(w, output) {
  const pct = parsePercent(output);
  const item = state.workerItems ? state.workerItems[w] : null;
  if (item) {
    item.lastOutput = String(output || '');
    if (pct !== null) {
      item.pct = Math.max(0, Math.min(100, pct));
      item.sawProgress = true;
    }
  }
  const bar = $('workerBar' + w);
  if (bar && pct !== null) bar.style.width = pct + '%';
  const pctEl = $('workerPct' + w);
  if (pctEl) pctEl.textContent = pct !== null ? pct.toFixed(2) + '%' : String(output || '—');
  const eta = updateWorkerEta(w, Date.now());
  if (item) {
    const row = state.rowByIndex[item.index];
    if (row) {
      const etaPart = eta !== null && eta !== undefined ? ' · ' + t('etaValue', { time: fancyTime(eta) }) : '';
      row.statusCell.textContent = item.label + (output || '') + etaPart;
    }
  }
  updateMeta();
}

function cancelWorker(w) {
  const btn = $('workerCancel' + w);
  if (btn) {
    btn.disabled = true;
    btn.textContent = t('statusCancelling');
  }
  inv('cancel_item', { workerNo: w }).catch(() => {});
}

function parsePercent(output) {
  const m = String(output || '').match(/(\d+(?:\.\d+)?)\s*%/);
  return m ? parseFloat(m[1]) : null;
}

/* ---------- queue table ---------- */

function copyLabel(kind) {
  if (kind === 'title') return t('queueCopyTitle');
  if (kind === 'srt') return t('queueCopySrt');
  return null;
}

function renderQueueTable() {
  const wrap = $('queueTableWrap');
  wrap.innerHTML = '';
  const notice = $('queueNotice');
  notice.innerHTML = '';
  const limit = parseInt(val('maxQueueViewSize'), 10) || 0;
  state.queueViewHidden = limit > 0 && state.legacyTotalFound >= limit;
  if (state.queueViewHidden) {
    notice.appendChild(el('div', { class: 'queue-notice', text: t('queueLimitExceeded', { limit }) }));
    renderFilterChips();
    return;
  }
  if (state.queue.length === 0) {
    wrap.appendChild(el('div', { class: 'table-empty', text: t('queueEmpty') }));
    renderFilterChips();
    return;
  }
  const table = el('table');
  const thead = el('thead');
  const hr = el('tr');
  ['tableNum', 'tableSource', 'tablePreset', 'tableWorker', 'tableFfprobe', 'tableStatus', 'tableProcess', 'tableFinishTime', 'tableOldGb', 'tableNewGb'].forEach((h) => hr.appendChild(el('th', { text: t(h) })));
  thead.appendChild(hr);
  table.appendChild(thead);
  const tbody = el('tbody');
  state.queue.forEach((item, i) => {
    const presetCell = el('td', { class: 'preset-cell', title: item.preset });
    const cl = copyLabel(item.copyKind);
    if (cl) presetCell.appendChild(el('span', { class: 'badge other', text: cl }));
    else presetCell.textContent = item.preset;
    const ffprobeCell = el('td', { class: 'nowrap', text: '—' });
    const workerCell = el('td', { class: 'nowrap', text: '' });
    const statusCell = el('td', { class: 'nowrap' });
    statusCell.appendChild(el('span', { class: 'badge remaining', text: t('statusQueued') }));
    const cb = el('input', {
      type: 'checkbox',
      onchange: () => {
        inv('set_items_checked', { indices: [i], checked: cb.checked }).catch(() => {});
      },
    });
    cb.checked = !!item.checked;
    const finishCell = el('td', { class: 'num-cell', text: '—' });
    const oldCell = el('td', { class: 'num-cell', text: '—' });
    const newCell = el('td', { class: 'num-cell', text: '—' });
    const tr = el(
      'tr',
      { class: '', dataset: { kind: 'remaining' } },
      el('td', { class: 'num-cell', text: String(i + 1) }),
      pathCell(item.source),
      presetCell,
      workerCell,
      ffprobeCell,
      statusCell,
      el('td', {}, cb),
      finishCell,
      oldCell,
      newCell
    );
    state.rowByIndex[i] = { tr, workerCell, presetCell, ffprobeCell, statusCell, finishCell, oldCell, newCell, checkbox: cb };
    tbody.appendChild(tr);
  });
  table.appendChild(tbody);
  wrap.appendChild(table);
  applyQueueFilters();
  renderFilterChips();
}

function setRowKind(row, kind) {
  row.tr.dataset.kind = kind;
  row.tr.className = kind === 'remaining' ? '' : 'row-' + kind;
}

function filterButtonBadge(text, kind, onClick) {
  const b = el('button', { class: 'badge ' + kind + ' clickable', type: 'button', text, title: t('tableClickDetails') });
  b.addEventListener('click', onClick);
  return b;
}

/* ---------- results table ---------- */

function ensureResultsTable() {
  const wrap = $('resultsTableWrap');
  if (wrap.querySelector('table')) return wrap.querySelector('tbody');
  const table = el('table');
  const thead = el('thead');
  const hr = el('tr');
  ['tableNum', 'tableSource', 'tablePreset', 'tableResolution', 'tableDuration', 'tableFfprobe', 'tableStatus', 'tableFinishTime', 'tableOldGb', 'tableNewGb'].forEach((h) => hr.appendChild(el('th', { text: t(h) })));
  thead.appendChild(hr);
  table.appendChild(thead);
  const tbody = el('tbody');
  table.appendChild(tbody);
  wrap.appendChild(table);
  return tbody;
}

function makeFfprobeBadge(index) {
  const ok = state.ffprobeOkByIndex[index];
  if (ok === undefined) return document.createTextNode('—');
  const b = el('button', { type: 'button', class: 'badge ' + (ok ? 'success' : 'error') + ' clickable', text: ok ? t('ffprobeOk') : t('ffprobeFail') });
  b.addEventListener('click', () => showAlert3(state.sourceByIndex[index] || ''));
  return b;
}

function appendResultRow(item) {
  const tbody = ensureResultsTable();
  const tr = el('tr', { dataset: { kind: item.kind } });
  const statusCell = el('td', { class: 'nowrap' });
  if (item.clickableError) {
    statusCell.appendChild(filterButtonBadge(item.text, item.kind, () => showAlert2(item.sn)));
  } else {
    statusCell.appendChild(el('span', { class: 'badge ' + item.kind, text: item.text }));
  }
  const src = state.queue[item.index] ? state.queue[item.index].source : '';
  tr.appendChild(el('td', { class: 'num-cell', text: String(item.sn) }));
  tr.appendChild(pathCell(src));
  tr.appendChild(el('td', { class: 'preset-cell', title: item.preset, text: item.preset }));
  const media = state.mediaByIndex ? state.mediaByIndex[item.index] : null;
  tr.appendChild(el('td', { class: 'num-cell', text: mediaResolution(media) || '—' }));
  tr.appendChild(el('td', { class: 'num-cell', text: mediaDuration(media) || '—' }));
  tr.appendChild(el('td', { class: 'nowrap' }, makeFfprobeBadge(item.index)));
  tr.appendChild(statusCell);
  tr.appendChild(el('td', { class: 'num-cell', text: item.finishTime }));
  tr.appendChild(el('td', { class: 'num-cell', text: item.oldSize || '—' }));
  tr.appendChild(el('td', { class: 'num-cell', text: item.newSize || '—' }));
  tbody.appendChild(tr);
  applyResultFilters();
  renderFilterChips();
}

/* ---------- filters ---------- */

function applyQueueFilters() {
  Object.values(state.rowByIndex).forEach((row) => {
    const kind = row.tr.dataset.kind || 'remaining';
    row.tr.classList.toggle('row-hidden', !state.queueFilters[kind]);
  });
}

function applyResultFilters() {
  const wrap = $('resultsTableWrap');
  wrap.querySelectorAll('tbody tr').forEach((tr) => {
    const kind = tr.dataset.kind || 'success';
    tr.classList.toggle('row-hidden', !state.resultFilters[kind]);
  });
}

function countRowKinds(rows) {
  const counts = { success: 0, error: 0, cancelled: 0, other: 0, remaining: 0 };
  rows.forEach((tr) => {
    const k = tr.dataset.kind || 'remaining';
    if (counts[k] === undefined) counts[k] = 0;
    counts[k]++;
  });
  return counts;
}

function renderChips(hostId, defs, filterState, applyFn) {
  const host = $(hostId);
  if (!host) return;
  host.innerHTML = '';
  let counts;
  if (hostId === 'queueFilterChips') {
    counts = state.queueViewHidden ? { success: 0, error: 0, cancelled: 0, other: 0, remaining: state.queue.length } : countRowKinds(Object.values(state.rowByIndex).map((r) => r.tr));
  } else {
    counts = countRowKinds(Array.from($('resultsTableWrap').querySelectorAll('tbody tr')));
  }
  defs.forEach((def) => {
    const active = !!filterState[def.key];
    const label = t(def.label);
    const chip = el('button', { class: 'chip' + (active ? ' active' : ''), type: 'button', title: t('filterToggle', { label }) });
    chip.appendChild(el('span', { class: 'chip-dot', html: '', style: 'background:' + (KIND_COLORS[def.key] || '#64748b') }));
    chip.appendChild(el('span', { text: label }));
    chip.appendChild(el('span', { class: 'chip-count', text: String(counts[def.key] || 0) }));
    chip.addEventListener('click', () => {
      filterState[def.key] = !filterState[def.key];
      applyFn();
      renderFilterChips();
    });
    host.appendChild(chip);
  });
}

function renderFilterChips() {
  renderChips('queueFilterChips', QUEUE_FILTERS, state.queueFilters, applyQueueFilters);
  renderChips('resultsFilterChips', RESULT_FILTERS, state.resultFilters, applyResultFilters);
}

/* ---------- stats & charts ---------- */

function updateStats() {
  const c = state.counters;
  const done = c.success + c.error + c.cancel + c.other;
  const total = Math.max(state.queue.length, done);
  const remaining = Math.max(0, total - done);
  $('statSuccess').textContent = String(c.success);
  $('statError').textContent = String(c.error);
  $('statCancelled').textContent = String(c.cancel);
  $('statOther').textContent = String(c.other);
  $('statRemaining').textContent = String(remaining);
  const badge = $('navRunBadge');
  if (state.phase === 'running' || state.phase === 'paused') {
    badge.hidden = false;
    badge.textContent = done + '/' + total;
  } else {
    badge.hidden = true;
  }
}

function renderCharts() {
  const c = state.counters;
  const done = c.success + c.error + c.cancel + c.other;
  const total = Math.max(state.queue.length, done);
  const remaining = Math.max(0, total - done);
  const parts = [
    { key: 'success', label: t('statSuccess'), value: c.success, color: '#22c55e' },
    { key: 'error', label: t('statErrors'), value: c.error, color: '#ef4444' },
    { key: 'cancelled', label: t('statCancelled'), value: c.cancel, color: '#f59e0b' },
    { key: 'other', label: t('statOther'), value: c.other, color: '#fb923c' },
    { key: 'remaining', label: t('statRemaining'), value: remaining, color: '#334155' },
  ];
  const svgNS = 'http://www.w3.org/2000/svg';
  const donutHost = $('donutChart');
  donutHost.innerHTML = '';
  const size = 190, cx = 95, cy = 95, r = 72, sw = 20;
  const circ = 2 * Math.PI * r;
  const svg = document.createElementNS(svgNS, 'svg');
  svg.setAttribute('viewBox', '0 0 190 190');
  svg.setAttribute('width', '190');
  svg.setAttribute('height', '190');
  const mkCircle = (stroke, width, dash, offset) => {
    const circle = document.createElementNS(svgNS, 'circle');
    circle.setAttribute('cx', cx);
    circle.setAttribute('cy', cy);
    circle.setAttribute('r', r);
    circle.setAttribute('fill', 'none');
    circle.setAttribute('stroke', stroke);
    circle.setAttribute('stroke-width', width);
    if (dash) circle.setAttribute('stroke-dasharray', dash);
    if (offset) circle.setAttribute('stroke-dashoffset', String(offset));
    circle.setAttribute('transform', 'rotate(-90 ' + cx + ' ' + cy + ')');
    return circle;
  };
  svg.appendChild(mkCircle('#172433', sw));
  if (total > 0) {
    let offset = 0;
    parts.forEach((p) => {
      if (p.value <= 0) return;
      const dash = (p.value / total) * circ;
      svg.appendChild(mkCircle(p.color, sw, dash + ' ' + (circ - dash), -offset));
      offset += dash;
    });
  }
  const addText = (x, y, text, attrs) => {
    const t = document.createElementNS(svgNS, 'text');
    t.setAttribute('x', x);
    t.setAttribute('y', y);
    t.setAttribute('text-anchor', 'middle');
    for (const [k, v] of Object.entries(attrs)) t.setAttribute(k, v);
    t.textContent = text;
    svg.appendChild(t);
  };
  addText(cx, cy - 2, total > 0 ? Math.round((done / total) * 100) + '%' : '—', { fill: '#e8f0f7', 'font-size': '26', 'font-weight': '700', 'font-family': 'var(--font)' });
  addText(cx, cy + 18, total > 0 ? t('chartProcessed', { done, total }) : t('chartNoTasks'), { fill: '#8fa3b8', 'font-size': '11', 'font-family': 'var(--font)' });
  const legend = el('div', { class: 'legend' });
  parts.forEach((p) => {
    const pct = total > 0 ? Math.round((p.value / total) * 100) : 0;
    legend.appendChild(
      el(
        'div',
        { class: 'legend-item' },
        el('span', { class: 'legend-dot', style: 'background:' + p.color + (p.key === 'remaining' ? ';opacity:.55' : '') }),
        el('span', { class: 'legend-label', text: p.label }),
        el('span', { class: 'legend-value', text: p.value + '  (' + pct + '%)' })
      )
    );
  });
  donutHost.appendChild(el('div', { class: 'donut-wrap' }, svg, legend));

  const barHost = $('barChart');
  barHost.innerHTML = '';
  const oldGb = state.sourceFileSize;
  const newGb = state.outputFileSize;
  if (!oldGb && !newGb) {
    barHost.appendChild(el('div', { class: 'muted', text: t('chartSizeHint') }));
    return;
  }
  const max = Math.max(oldGb, newGb, 1e-9);
  const fmt = (v) => parseFloat(v.toPrecision(4));
  const wrap = el('div', { class: 'bars-wrap' });
  const row = (label, valGb, cls) => {
    const pct = Math.max(2, Math.round((valGb / max) * 100));
    wrap.appendChild(
      el(
        'div',
        { class: 'bar-row' },
        el('div', { class: 'bar-head' }, el('span', { text: label }), el('strong', { text: fmt(valGb) + ' GB' })),
        el('div', { class: 'bar-track' }, el('div', { class: 'bar-fill ' + cls, style: 'width:' + pct + '%' }))
      )
    );
  };
  row(t('chartOldSize'), oldGb, 'old');
  row(t('chartNewSize'), newGb, 'new');
  if (oldGb > 0 && newGb > 0) {
    const saved = ((1 - newGb / oldGb) * 100).toFixed(1);
    wrap.appendChild(el('div', { class: 'size-saved', html: '' }, t('chartSpaceSaved'), el('strong', { text: saved + '%' })));
  }
  barHost.appendChild(wrap);
}

/* ---------- summary ---------- */

function formatBytes(bytes) {
  const v = Number(bytes) || 0;
  if (v >= 1e9) return (v / 1e9).toFixed(2) + ' GB';
  if (v >= 1e6) return (v / 1e6).toFixed(1) + ' MB';
  if (v >= 1e3) return (v / 1e3).toFixed(1) + ' KB';
  return Math.round(v) + ' B';
}

function mediaResolution(media) {
  if (!media) return '';
  const w = Number(media.width) || 0;
  const h = Number(media.height) || 0;
  return w > 0 && h > 0 ? w + '×' + h : '';
}

function mediaDuration(media) {
  if (!media) return '';
  const d = Number(media.duration);
  return Number.isFinite(d) && d > 0 ? fancyTime(d) : '';
}

function mediaLabel(media) {
  return [mediaResolution(media), mediaDuration(media)].filter(Boolean).join(' · ');
}

function renderSummary(scan) {
  const host = $('summaryBody');
  host.innerHTML = '';
  const b = scan.buckets || {};
  const s = scan.summary || {};
  const isHealth = state.mode === 'healthCheck';

  if (!isHealth && s.total) {
    const total = s.total || { folders: 0, videos: 0 };
    const conv = s.converted || { folders: 0, videos: 0 };
    const queued = s.queued || { folders: 0, videos: 0 };
    const tiles = el('div', { class: 'summary-tiles' });
    const addTile = (cls, label, value, sub) => {
      const tile = el('div', { class: 'summary-tile ' + cls });
      tile.appendChild(el('div', { class: 'summary-tile-label', text: label }));
      tile.appendChild(el('div', { class: 'summary-tile-value', text: value }));
      if (sub) tile.appendChild(el('div', { class: 'summary-tile-sub', text: sub }));
      tiles.appendChild(tile);
    };
    addTile(
      'titles',
      t('summaryFolders'),
      String(total.folders || 0),
      s.unfolderedVideos ? t('summaryUnfolderedVideos', { n: s.unfolderedVideos }) : t('summaryFoldersHint')
    );
    addTile('videos', t('summaryVideos'), String(total.videos || 0), t('summaryVideosHint', { files: scan.scannedTotal || 0 }));
    addTile(
      'converted',
      t('summaryConverted'),
      t('summaryPair', { folders: conv.folders || 0, videos: conv.videos || 0 }),
      t('summaryConvertedHint')
    );
    const queuedSize = formatBytes(s.queuedBytes || 0);
    addTile(
      'queued',
      t('summaryPending'),
      t('summaryPair', { folders: queued.folders || 0, videos: queued.videos || 0 }),
      s.partialFolders
        ? t('summaryPendingSizePartial', { size: queuedSize, n: s.partialFolders })
        : t('summaryPendingSize', { size: queuedSize })
    );
    host.appendChild(tiles);
  }

  const pair = (c, fallbackCount) => {
    if (c && !isHealth) return t('summaryCountPair', { videos: c.videos || 0, folders: c.folders || 0 });
    return String(fallbackCount || 0);
  };
  const queuedList = state.queue.filter((q) => !q.copyKind).map((q) => q.source);
  const defs = [
    { key: 'newTasks', label: t('summaryNewTasks'), countText: pair(s.queued, b.newTasks), count: b.newTasks || 0, list: queuedList },
    { key: 'copyTasks', label: t('summaryCopyTasks'), countText: t('summaryCopyCount', { n: s.copyFiles !== undefined ? s.copyFiles : b.copyTasks || 0 }), count: b.copyTasks || 0 },
    { key: 'alreadyConverted', label: t('summaryAlreadyConverted'), countText: pair(s.alreadyConverted, (b.alreadyConverted || []).length), count: (b.alreadyConverted || []).length, list: b.alreadyConverted || [] },
    { key: 'alreadyReplaced', label: t('summaryAlreadyReplaced'), countText: pair(s.alreadyReplaced, (b.alreadyReplaced || []).length), count: (b.alreadyReplaced || []).length, list: b.alreadyReplaced || [] },
    { key: 'titleSkipped', label: t('summaryTitleFiltered'), countText: pair(s.titleFiltered, (b.titleSkipped || []).length), count: (b.titleSkipped || []).length, list: b.titleSkipped || [] },
    { key: 'excludedManifest', label: t('summaryExcludedManifest'), countText: pair(s.excluded, (b.excludedManifest || []).length), count: (b.excludedManifest || []).length, list: b.excludedManifest || [] },
    { key: 'failedArchived', label: t('summaryFailedArchived'), countText: pair(s.failed, (b.failedArchived || []).length), count: (b.failedArchived || []).length, list: b.failedArchived || [] },
    { key: 'av1xMarked', label: t('summaryAv1xMarked'), countText: pair(s.av1xMarked, (b.av1xMarked || []).length), count: (b.av1xMarked || []).length, list: b.av1xMarked || [] },
    { key: 'duplicatesMerged', label: t('summaryDuplicatesMerged'), countText: pair(s.duplicatesMerged, (b.duplicatesMerged || []).length), count: (b.duplicatesMerged || []).length, list: b.duplicatesMerged || [] },
  ];
  if (b.healthySkipped) defs.push({ key: 'healthySkipped', label: t('summaryHealthyCached'), countText: '', count: b.healthySkipped });
  const bar = el('div', { class: 'summary-bar' });
  defs.forEach((d) => {
    const clickable = d.list && d.list.length > 0;
    const chip = el('button', { class: 'summary-chip' + (clickable ? ' clickable' : '') + (state.summaryOpen === d.key ? ' active' : ''), type: 'button' });
    chip.appendChild(el('span', { text: d.label }));
    chip.appendChild(el('strong', { text: d.countText || String(d.count) }));
    if (clickable) {
      chip.addEventListener('click', () => {
        state.summaryOpen = state.summaryOpen === d.key ? null : d.key;
        renderSummary(scan);
      });
    } else {
      chip.disabled = true;
      chip.style.cursor = 'default';
    }
    bar.appendChild(chip);
  });
  host.appendChild(bar);
  if (state.summaryOpen) {
    const d = defs.find((x) => x.key === state.summaryOpen && x.list);
    if (d) {
      const box = el('div', { class: 'summary-detail' });
      box.appendChild(el('div', { class: 'summary-detail-head', text: t('summaryDetailHead', { label: d.label, n: d.list.length }) }));
      const list = el('div', { class: 'summary-list' });
      d.list.forEach((p) => list.appendChild(el('div', { text: p })));
      box.appendChild(list);
      host.appendChild(box);
    }
  }
}

/* ---------- workers / results event handling ---------- */

function informationUpdate(workerNo, preset, errorLog, index, kind, text, clickableError) {
  state.sessionNumber++;
  const sn = state.sessionNumber;
  state.fullErrorLogs[sn - 1] = errorLog || '';
  const finishTime = nowDateTime();
  const row = state.rowByIndex[index];
  let oldSize = '';
  let newSize = '';
  if (row) {
    row.presetCell.textContent = preset || '';
    row.presetCell.title = preset || '';
    row.workerCell.textContent = '';
    row.statusCell.innerHTML = '';
    if (clickableError) row.statusCell.appendChild(filterButtonBadge(text, kind, () => showAlert2(sn)));
    else row.statusCell.appendChild(el('span', { class: 'badge ' + kind, text }));
    row.finishCell.textContent = finishTime;
    setRowKind(row, kind);
    applyQueueFilters();
  }
  const sz = state.sizeByIndex ? state.sizeByIndex[index] : null;
  if (sz) {
    oldSize = sz.old || '';
    newSize = sz.new || '';
  } else if (row) {
    oldSize = row.oldCell.textContent === '—' ? '' : row.oldCell.textContent;
    newSize = row.newCell.textContent === '—' ? '' : row.newCell.textContent;
  }
  appendResultRow({ sn, index, preset: preset || '', kind, text, clickableError: !!clickableError, finishTime, oldSize, newSize, source: state.sourceByIndex[index] || '' });
  $('resultsCard').hidden = false;
  $('resultsCount').textContent = String(state.sessionNumber);
  updateStats();
  updateMeta();
}

function finishWorkerItem(ev, spec) {
  const w0 = ev.worker;
  const active = state.workerItems ? state.workerItems[w0] : null;
  if (active) {
    const dur = Math.max(0, (Date.now() - active.startAt) / 1000);
    const q = state.queue[active.index];
    const isCopy = !!(q && q.copyKind);
    if (!isCopy && (active.sawProgress || dur >= 2)) {
      state.completedDurations.push(dur);
      if (state.completedDurations.length > 200) state.completedDurations.splice(0, state.completedDurations.length - 200);
    }
    delete state.workerItems[w0];
  }
  const etaEl = $('workerEta' + w0);
  if (etaEl) etaEl.textContent = '—';
  state.counters[spec.counter]++;
  const row = state.rowByIndex[ev.index];
  const preset = ev.preset || (row && state.queue[ev.index] ? state.queue[ev.index].preset : '');
  informationUpdate(ev.worker, preset, ev.error, ev.index, spec.kind, spec.text, spec.clickableError);
  if (row && ev.preset) {
    row.presetCell.textContent = preset;
  }
  const w = ev.worker;
  workerBadge(w, spec.text, spec.kind);
  const cancel = $('workerCancel' + w);
  if (cancel) cancel.hidden = true;
  const bar = $('workerBar' + w);
  if (bar && spec.kind === 'success') bar.style.width = '100%';
  if (bar && spec.kind === 'success') bar.classList.add('success');
  if (bar && spec.kind === 'error') bar.classList.add('error');
  if (bar && spec.kind === 'cancelled') bar.classList.add('cancelled');
  const pct = $('workerPct' + w);
  if (pct) pct.textContent = spec.text;
  renderCharts();
}

const FINAL_EVENTS = {
  success: { kind: 'success', textKey: 'eventCompleted', counter: 'success' },
  error: { kind: 'error', textKey: 'eventError', counter: 'error', clickableError: true },
  cancelled: { kind: 'cancelled', textKey: 'eventCancelled', counter: 'cancel' },
  skipped: { kind: 'other', textKey: 'eventSkipped', counter: 'other' },
  copied: { kind: 'success', textKey: 'eventCopied', counter: 'success' },
  copiedFail: { kind: 'error', textKey: 'eventCopyFailed', counter: 'error', clickableError: true },
  originalReplaced: { kind: 'success', textKey: 'eventOriginalReplaced', counter: 'success' },
  originalNotReplaced: { kind: 'other', textKey: 'eventOriginalNotReplaced', counter: 'success' },
  repaired: { kind: 'success', textKey: 'eventFileRepaired', counter: 'success' },
  unableToRepair: { kind: 'error', textKey: 'eventUnableToRepair', counter: 'error', clickableError: true },
};

function handleWorkerEvent(ev) {
  const w = ev.worker;
  const index = ev.index;
  switch (ev.event) {
    case 'processing': {
      ensureWorkerCard(w);
      state.workerIndex[w] = index;
      state.workerItems[w] = { index, startAt: Date.now(), pct: 0, sawProgress: false, lastOutput: '0%', label: '' };
      const etaStartEl = $('workerEta' + w);
      if (etaStartEl) etaStartEl.textContent = t('etaCalculating');
      if (ev.source !== undefined) state.sourceByIndex[index] = ev.source;
      const fileEl = $('workerFile' + w);
      if (fileEl) {
        fileEl.textContent = baseName(ev.source) || ev.source || '';
        fileEl.title = ev.source || '';
      }
      state.workerPaths[w] = ev.source || '';
      const folderBtn = $('workerFolder' + w);
      if (folderBtn) folderBtn.hidden = !ev.source;
      const metaEl = $('workerMeta' + w);
      if (metaEl) {
        metaEl.textContent = '';
        metaEl.hidden = true;
      }
      workerBadge(w, t('statusRunning'), 'running');
      const bar = $('workerBar' + w);
      if (bar) {
        bar.style.width = '0%';
        bar.className = 'progress-fill';
      }
      const pct = $('workerPct' + w);
      if (pct) pct.textContent = '0%';
      const cancel = $('workerCancel' + w);
      if (cancel) {
        cancel.hidden = false;
        cancel.disabled = false;
        cancel.textContent = t('statusCancelItem');
      }
      const row = state.rowByIndex[index];
      if (row) {
        row.workerCell.textContent = t('workerName', { n: w });
        row.statusCell.innerHTML = '';
        row.statusCell.appendChild(el('span', { class: 'badge remaining', text: t('statusRunning') }));
        setRowKind(row, 'other');
        applyQueueFilters();
      }
      updateMeta();
      break;
    }
    case 'percentage':
    case 'repairPercentage': {
      const label = ev.event === 'repairPercentage' ? t('eventRepairProgress') : '';
      const active = state.workerItems ? state.workerItems[w] : null;
      if (active) active.label = label;
      workerProgress(w, ev.output);
      if (!active) {
        const row = state.rowByIndex[index];
        if (row) row.statusCell.textContent = label + (ev.output || '');
      }
      break;
    }
    case 'ffprobe': {
      state.ffprobeOkByIndex[index] = !!ev.ok;
      if (ev.source !== undefined) state.sourceByIndex[index] = ev.source;
      const media = {
        width: Number(ev.width) || 0,
        height: Number(ev.height) || 0,
        duration: ev.duration === null || ev.duration === undefined ? null : Number(ev.duration),
      };
      if (ev.ok && (mediaResolution(media) || mediaDuration(media))) {
        state.mediaByIndex[index] = media;
        if (state.workerIndex[w] === index) {
          const metaEl = $('workerMeta' + w);
          if (metaEl) {
            metaEl.textContent = mediaLabel(media);
            metaEl.hidden = false;
          }
        }
      }
      const row = state.rowByIndex[index];
      if (row) {
        row.ffprobeCell.innerHTML = '';
        row.ffprobeCell.appendChild(makeFfprobeBadge(index));
      }
      break;
    }
    case 'fileSizes': {
      const srcGb = parseFloat(ev.source_size_gb);
      const dstGb = parseFloat(ev.dest_size_gb);
      state.sourceFileSize += srcGb || 0;
      state.outputFileSize += dstGb || 0;
      const oldText = Number.isFinite(srcGb) ? srcGb.toPrecision(3) : '';
      const newText = Number.isFinite(dstGb) ? dstGb.toPrecision(3) : '';
      state.sizeByIndex[index] = { old: oldText, new: newText };
      const row = state.rowByIndex[index];
      if (row) {
        row.oldCell.textContent = oldText || '—';
        row.newCell.textContent = newText || '—';
      }
      renderCharts();
      break;
    }
    case 'deleteThisFile':
    case 'exitRequest':
      break;
    default: {
      const spec = FINAL_EVENTS[ev.event];
      if (spec) {
        let text = t(spec.textKey);
        if (ev.event === 'skipped' && ev.status_text) text = localizeStatusText(ev.status_text);
        if (ev.event === 'originalNotReplaced') text = t('eventOriginalNotReplacedLarger');
        finishWorkerItem(ev, { kind: spec.kind, text, counter: spec.counter, clickableError: !!spec.clickableError });
      }
      break;
    }
  }
}

/* ---------- hero / status / timers ---------- */

function setRunHero(title, subtitle) {
  $('runStatusTitle').textContent = title || '';
  $('runStatusSub').textContent = subtitle || '';
}

function setLiveTimer(text) {
  const t = $('liveTimer');
  if (!text) {
    t.classList.add('hidden');
    t.textContent = '';
  } else {
    t.classList.remove('hidden');
    t.textContent = text;
  }
}

function setSidebarStatus(kind, text) {
  const pill = $('sidebarStatus');
  pill.className = 'status-pill' + (kind ? ' ' + kind : '');
  $('sidebarStatusText').textContent = text;
}

function updateMeta() {
  const host = $('runMeta');
  if (!host) return;
  host.innerHTML = '';
  if (state.startTime) {
    host.appendChild(el('span', { class: 'meta-chip', text: t('metaStarted', { time: timeStringFor(new Date(state.startTime)) }) }));
  }
  if (state.startTime && (state.endTime || ['running', 'paused'].includes(state.phase))) {
    const secs = ((state.endTime || Date.now()) - state.startTime) / 1000;
    host.appendChild(el('span', { class: 'meta-chip', text: t('metaDuration', { time: fancyTime(secs) }) }));
  }
  if (state.phase === 'running' && state.startTime && !state.endTime) {
    const eta = overallEtaSeconds();
    const etaText = eta === null || eta === undefined ? t('metaEtaCalculating') : t('metaEta', { time: fancyTime(eta) });
    host.appendChild(el('span', { class: 'meta-chip eta', text: etaText }));
  }
  if (state.endTime) {
    host.appendChild(el('span', { class: 'meta-chip', text: t('metaFinished', { time: timeStringFor(new Date(state.endTime)) }) }));
  }
}

function handleRunState(ev) {
  state.phase = ev.phase;
  if (ev.mode) state.mode = ev.mode;
  switch (ev.phase) {
    case 'scanning':
      setRunHero(t('heroScanningTitle'), t('heroScanningSub'));
      setLiveTimer(t('statusSearching'));
      updateActions({});
      setSidebarStatus('running', t('statusScanning'));
      break;
    case 'scanned':
      if (state.mode === 'scanonly') {
        updateActions({ convertSelected: true });
        setLiveTimer(t('statusSearchingFiles'));
        setSidebarStatus('finished', t('statusWaiting'));
      }
      break;
    case 'running':
      setupWorkerCards();
      updateActions({ pause: true, stop: true, stopAfter: true });
      setRunHero(
        state.mode === 'healthCheck' ? t('heroCheckingTitle') : t('heroConvertingTitle'),
        state.mode === 'healthCheck' ? t('heroCheckingSub') : t('heroConvertingSub')
      );
      setLiveTimer(t('statusRunning'));
      setSidebarStatus('running', state.mode === 'healthCheck' ? t('statusChecking') : t('statusRunning'));
      updateMeta();
      break;
    case 'paused':
      updateActions({ continue: true, stop: true });
      setRunHero(t('heroPausedTitle'), ev.status_text ? localizeStatusText(ev.status_text) : t('statusPaused'));
      setSidebarStatus('paused', t('statusPaused'));
      break;
    case 'finished': {
      state.endTime = Date.now();
      updateActions({});
      const c = state.counters;
      if (state.mode === 'scanonly' && state.sessionNumber === 0 && state.queue.length > 0) {
        // scan-only run does not auto-launch
        break;
      }
      setRunHero(t('heroFinishedTitle'), t('heroFinishedSub', { success: c.success, error: c.error, cancelled: c.cancel, other: c.other }));
      setLiveTimer(null);
      setSidebarStatus(c.error > 0 ? 'error' : 'finished', c.error > 0 ? t('statusFinishedWithErrors') : t('statusFinished'));
      if (state.sessionNumber > 0) {
        $('resultsCard').hidden = false;
        $('resultsCount').textContent = String(state.sessionNumber);
      }
      updateMeta();
      refreshManifests();
      updateStats();
      renderCharts();
      break;
    }
    default:
      break;
  }
}

/* ---------- console ---------- */

function appendConsoleLine(time, message) {
  const host = $('consoleLines');
  if (!host) return;
  const low = String(message || '').toLowerCase();
  let cls = '';
  if (low.includes('error') || low.includes('fail') || low.includes('alert')) cls = ' err';
  else if (low.includes('warn') || low.includes('migration')) cls = ' warn';
  else if (low.includes('success') || low.includes('completed') || low.includes('finished')) cls = ' good';
  host.appendChild(el('div', { class: 'console-line' + cls, text: '[' + time + '] ' + message }));
  state.consoleLines++;
  while (host.children.length > 200) host.removeChild(host.firstChild);
  if (state.consoleOpen) host.scrollTop = host.scrollHeight;
}

function setConsoleOpen(open) {
  state.consoleOpen = !!open;
  $('consoleDrawer').classList.toggle('collapsed', !state.consoleOpen);
  $('btnConsoleCollapse').textContent = state.consoleOpen ? t('consoleHide') : t('consoleShow');
  $('consoleToggle').textContent = state.consoleOpen ? t('consoleToggleHide') : t('consoleToggleShow');
  if (state.consoleOpen) {
    const lines = $('consoleLines');
    lines.scrollTop = lines.scrollHeight;
  }
}

/* ---------- error & media modals ---------- */

function showAlert2(sn) {
  showTextModal(t('alertErrorDetails', { sn }), state.fullErrorLogs[sn - 1] || '');
}

async function showAlert3(source) {
  showTextModal(t('alertMediaInfo'), t('commonLoading'));
  let text = '';
  try {
    text = await inv('load_media_info', { path: source });
  } catch (e) {
    text = t('alertCouldNotExtract', { err: e });
  }
  $('modalTitle').textContent = t('alertMediaInfo');
  $('modalBody').innerHTML = '';
  $('modalBody').appendChild(el('pre', { class: 'modal-text', text }));
}

/* ---------- manifests ---------- */

async function refreshManifests() {
  try {
    const lists = await inv('manifest_lists');
    state.manifests = { skipped: lists.skipped || [], failed: lists.failed || [] };
    state.selectedFailed.clear();
    renderManifests();
  } catch (e) {
    // ignore when not available
  }
}

function renderManifests() {
  const exHost = $('excludedList');
  const failHost = $('failedList');
  if (!exHost || !failHost) return;
  $('excludedCount').textContent = String(state.manifests.skipped.length);
  $('failedCount').textContent = String(state.manifests.failed.length);

  exHost.innerHTML = '';
  if (state.manifests.skipped.length === 0) {
    exHost.appendChild(el('div', { class: 'empty-state', text: t('manifestExcludedEmpty') }));
  } else {
    state.manifests.skipped.forEach((p) => {
      const btn = el('button', { class: 'btn small ghost', text: t('manifestRestore') });
      btn.addEventListener('click', async () => {
        await inv('unexclude_file', { path: p });
        toast(t('toastFileRestored'), 'success');
        refreshManifests();
      });
      exHost.appendChild(el('div', { class: 'manifest-row' }, el('div', { class: 'manifest-main' }, el('div', { class: 'manifest-path', text: p })), folderButton(p), btn));
    });
  }

  failHost.innerHTML = '';
  if (state.manifests.failed.length === 0) {
    failHost.appendChild(el('div', { class: 'empty-state', text: t('manifestFailedEmpty') }));
  } else {
    state.manifests.failed.forEach((entry) => {
      const cb = el('input', {
        type: 'checkbox',
        onchange: () => {
          if (cb.checked) state.selectedFailed.add(entry.path);
          else state.selectedFailed.delete(entry.path);
        },
      });
      if (state.selectedFailed.has(entry.path)) cb.checked = true;
      const main = el('div', { class: 'manifest-main' }, el('div', { class: 'manifest-path', text: entry.path }), el('div', { class: 'manifest-meta', text: entry.time + ' · ' + (entry.preset || '') }));
      if (entry.error) main.appendChild(el('div', { class: 'manifest-error', text: entry.error }));
      failHost.appendChild(el('div', { class: 'manifest-row' }, cb, main, folderButton(entry.path)));
    });
  }
}

/* ---------- event handler ---------- */

function onEvent(e) {
  const ev = e.payload;
  if (!ev || !ev.kind) return;
  try {
    switch (ev.kind) {
      case 'console':
        appendConsoleLine(ev.time, ev.message);
        break;
      case 'scan_total':
        setLiveTimer(t('timerFilesFound', { count: ev.count }));
        break;
      case 'scan_build_queue':
        setLiveTimer(t('timerBuildingQueue', { count: ev.count }));
        break;
      case 'scan_complete': {
        state.scanResult = ev;
        state.queue = ev.queue || [];
        state.legacyTotalFound = ev.legacyTotalFound || 0;
        state.unConvertedFiles = ev.unConvertedFiles || 0;
        $('summaryCard').hidden = false;
        renderSummary(ev);
        renderQueueTable();
        $('queueCard').hidden = false;
        $('queueCount').textContent = String(state.queue.length);
        const sm = ev.summary || {};
        const smTotal = sm.total || { folders: 0, videos: 0 };
        const smConv = sm.converted || { folders: 0, videos: 0 };
        const smQueued = sm.queued || { folders: 0, videos: 0 };
        const scanParams = {
          folders: smTotal.folders || 0,
          videos: smTotal.videos || 0,
          convFolders: smConv.folders || 0,
          convVideos: smConv.videos || 0,
          queuedFolders: smQueued.folders || 0,
          queuedVideos: smQueued.videos || 0,
        };
        if (state.mode === 'scanonly') {
          updateActions({ convertSelected: true });
          setRunHero(t('heroScanFinishedTitle'), t('heroScanFinishedSub', scanParams));
          setLiveTimer(t('statusSearchingFiles'));
          setSidebarStatus('finished', t('statusWaiting'));
        } else if (state.mode === 'healthCheck') {
          setRunHero(t('heroHealthStartTitle'), t('heroHealthStartSub', { queued: state.queue.length, total: ev.scannedTotal }));
        } else {
          setRunHero(t('heroConvStartTitle'), t('heroConvStartSub', scanParams));
        }
        updateMeta();
        updateStats();
        renderCharts();
        renderFilterChips();
        refreshManifests();
        break;
      }
      case 'worker':
        handleWorkerEvent(ev);
        break;
      case 'run_state':
        handleRunState(ev);
        break;
      case 'timer':
        setLiveTimer(t('timerNextScan', { remaining: ev.remaining }));
        break;
      case 'history_backfill':
        if (state.backfillRunning) {
          $('btnBackfillHistory').textContent = t('backfillProgress', { done: ev.done, total: ev.total });
        }
        break;
      case 'rescan_due':
        if (state.phase !== 'scanning') convertFiles(ev.mode || 'scanandconvert');
        break;
      case 'daily_window_open':
        convertFiles('scanandconvert');
        break;
      case 'draining_stop':
        state.drainingStop = true;
        setRunHero(t('heroStoppingAfterCurrentTitle'), t('heroStoppingAfterCurrentSub'));
        updateActions({ stop: true });
        updateMeta();
        updateEtaUi();
        break;
      case 'health_stats': {
        $('healthStatsCard').hidden = false;
        const host = $('healthStats');
        host.innerHTML = '';
        host.appendChild(
          el(
            'div',
            { class: 'health-tile healthy' },
            el('div', { class: 'label', text: t('healthHealthyFiles') }),
            el('div', { class: 'value', text: String(ev.healthy) })
          )
        );
        host.appendChild(
          el('div', { class: 'health-tile corrupt' }, el('div', { class: 'label', text: t('healthCorruptFiles') }), el('div', { class: 'value', text: String(ev.corrupt) }))
        );
        host.appendChild(
          el('div', { class: 'health-tile health' }, el('div', { class: 'label', text: t('healthHealthPercent') }), el('div', { class: 'value', text: ev.percent + '%' }))
        );
        break;
      }
      case 'close_requested':
        uiConfirm(t('confirmCloseMsg'), t('confirmCloseTitle'), t('confirmCloseOk'), true).then((ok) => {
          if (ok) inv('window_action', { action: 'close_confirmed' });
        });
        break;
      default:
        break;
    }
  } catch (err) {
    console.error('event handling error', err, ev);
  }
}

/* ---------- static event wiring ---------- */

function wireStaticEvents() {
  document.querySelectorAll('.nav-item').forEach((btn) => {
    btn.addEventListener('click', () => showPage(btn.dataset.page));
  });
  document.querySelectorAll('[data-goto]').forEach((btn) => {
    btn.addEventListener('click', () => showPage(btn.dataset.goto));
  });
  document.querySelectorAll('[data-pick]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const target = $(btn.dataset.pick);
      if (!target) return;
      const p = await inv('pick_folder');
      if (p) {
        target.value = p;
        target.dispatchEvent(new Event('input', { bubbles: true }));
      }
    });
  });
  document.querySelectorAll('[data-pick-file]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const target = $(btn.dataset.pickFile);
      if (!target) return;
      const p = await inv('pick_file');
      if (p) {
        target.value = p;
        target.dispatchEvent(new Event('input', { bubbles: true }));
      }
    });
  });

  const onField = (e) => handleFieldChange(e.target);
  document.addEventListener('input', onField);
  document.addEventListener('change', onField);

  $('btnSaveConfig').addEventListener('click', saveConfig);
  if ($('btnCheckHbUpdate')) $('btnCheckHbUpdate').addEventListener('click', () => checkHandbrakeUpdate(false));
  if ($('btnInstallHbUpdate')) $('btnInstallHbUpdate').addEventListener('click', installHandbrakeUpdate);
  if ($('btnRefreshTools')) $('btnRefreshTools').addEventListener('click', refreshBinariesAndUi);
  if ($('btnDownloadTools')) $('btnDownloadTools').addEventListener('click', runToolsDownload);
  if ($('btnQuickStart')) $('btnQuickStart').addEventListener('click', startQuickStart);
  if ($('btnHelpQuickStart')) $('btnHelpQuickStart').addEventListener('click', startQuickStart);
  $('btnScanOnly').addEventListener('click', () => convertFiles('scanonly'));
  $('btnScanConvert').addEventListener('click', () => convertFiles('scanandconvert'));
  $('btnHealthCheck').addEventListener('click', () => convertFiles('healthCheck'));
  $('btnConvertSelected').addEventListener('click', launchConvertSelected);
  $('langSelect').addEventListener('change', (e) => changeLanguage(e.target.value));
  $('btnPause').addEventListener('click', async () => {
    if (await uiConfirm(t('confirmPauseMsg'), t('confirmPauseTitle'), t('confirmPauseOk'))) {
      await inv('pause_queue');
      toast(t('toastPauseRequested'), 'info');
    }
  });
  $('btnContinue').addEventListener('click', async () => {
    await inv('continue_queue');
    toast(t('toastResumed'), 'info');
  });
  $('btnStopAfter').addEventListener('click', async () => {
    if (await uiConfirm(t('confirmStopAfterMsg'), t('confirmStopAfterTitle'), t('confirmStopAfterOk'))) {
      await inv('stop_after_current');
      toast(t('toastStopAfterRequested'), 'info');
    }
  });
  $('btnStop').addEventListener('click', async () => {
    if (await uiConfirm(t('confirmStopMsg'), t('confirmStopTitle'), t('confirmStopOk'), true)) {
      await inv('stop_queue');
      toast(t('toastStopRequested'), 'warn');
    }
  });
  $('btnSelectAll').addEventListener('click', () => setAllChecked(true));
  $('btnDeselectAll').addEventListener('click', () => setAllChecked(false));
  $('btnInvertAll').addEventListener('click', invertChecked);

  $('consoleToggle').addEventListener('click', () => setConsoleOpen(!state.consoleOpen));
  $('btnConsoleCollapse').addEventListener('click', () => setConsoleOpen(!state.consoleOpen));
  $('btnConsoleClear').addEventListener('click', () => {
    $('consoleLines').innerHTML = '';
    state.consoleLines = 0;
  });

  $('modalClose').addEventListener('click', () => finishModal(null));
  $('modalOverlay').addEventListener('click', (e) => {
    if (e.target === $('modalOverlay')) finishModal(null);
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !$('modalOverlay').classList.contains('hidden')) finishModal(null);
  });

  const titlebar = $('windowTitlebar');
  if (titlebar) {
    titlebar.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || e.target.closest('.titlebar-controls')) return;
      inv('window_action', { action: 'start_drag' }).catch(() => {});
    });
    titlebar.addEventListener('dblclick', (e) => {
      if (e.target.closest('.titlebar-controls')) return;
      inv('window_action', { action: 'toggle_maximize' }).catch(() => {});
    });
  }
  if ($('winMinimize')) $('winMinimize').addEventListener('click', () => inv('window_action', { action: 'minimize' }).catch(() => {}));
  if ($('winMaximize')) $('winMaximize').addEventListener('click', () => inv('window_action', { action: 'toggle_maximize' }).catch(() => {}));
  if ($('winClose')) $('winClose').addEventListener('click', () => inv('window_action', { action: 'close' }).catch(() => {}));

  $('btnOpenLogsFolder').addEventListener('click', async () => {
    const ok = await inv('view_folder', { folder: null });
    if (!ok) toast(t('toastLogFolderFailed'), 'warn');
  });
  $('btnMediaInfo').addEventListener('click', async () => {
    const p = await inv('pick_file');
    if (p) showAlert3(p);
  });
  $('btnClearHealthy').addEventListener('click', async () => {
    if (await uiConfirm(t('confirmClearHealthyMsg'), t('confirmClearHealthyTitle'), t('confirmClearOk'), true)) {
      await inv('clear_healthy_cache');
      toast(t('toastHealthyCleared'), 'success');
    }
  });
  $('btnClearReplaced').addEventListener('click', async () => {
    if (await uiConfirm(t('confirmClearReplacedMsg'), t('confirmClearReplacedTitle'), t('confirmClearOk'), true)) {
      await inv('clear_replaced_cache');
      toast(t('toastReplacedCleared'), 'success');
    }
  });
  $('btnBackfillHistory').addEventListener('click', async () => {
    if (state.backfillRunning) return;
    if (!(await uiConfirm(t('confirmBackfillMsg'), t('confirmBackfillTitle'), t('confirmBackfillOk')))) return;
    const btn = $('btnBackfillHistory');
    state.backfillRunning = true;
    btn.disabled = true;
    btn.textContent = t('backfillRunningGeneric');
    try {
      const summary = await inv('backfill_conversion_history');
      toast(
        t('toastBackfillDone', { recorded: summary.recorded, skipped: summary.skipped, failed: summary.failed, total: summary.total }),
        summary.failed > 0 ? 'warn' : 'success'
      );
    } catch (e) {
      toast(t('toastBackfillFailed', { err: e }), 'error');
    } finally {
      state.backfillRunning = false;
      btn.disabled = false;
      btn.textContent = t('toolsBackfillHistory');
    }
  });
  $('btnRefreshManifests').addEventListener('click', refreshManifests);
  $('btnRetrySelected').addEventListener('click', async () => {
    const paths = Array.from(state.selectedFailed);
    if (paths.length === 0) {
      toast(t('toastSelectFailedFirst'), 'warn');
      return;
    }
    await inv('retry_failed', { paths });
    toast(t('toastQueuedRetry', { n: paths.length }), 'success');
    await refreshManifests();
    convertFiles('scanonly');
  });
  $('btnRetryAll').addEventListener('click', async () => {
    if (state.manifests.failed.length === 0) return;
    const n = state.manifests.failed.length;
    await inv('retry_failed', { paths: null });
    toast(t('toastRetrying', { n }), 'success');
    await refreshManifests();
    convertFiles('scanonly');
  });

  $('btnHelpGitHub').addEventListener('click', () => inv('open_url', { url: 'https://github.com/HaveAGitGat/HBBatchBeast' }));
  $('btnHelpFolder').addEventListener('click', async () => {
    const ok = await inv('view_folder', { folder: state.boot ? state.boot.dataDir : null });
    if (!ok) toast(t('toastDataFolderFailed'), 'warn');
  });
}

function setAllChecked(checked) {
  const indices = [];
  state.queue.forEach((item, i) => {
    item.checked = checked;
    const row = state.rowByIndex[i];
    if (row && row.checkbox) row.checkbox.checked = checked;
    indices.push(i);
  });
  if (indices.length) inv('set_items_checked', { indices, checked }).catch(() => {});
}

function invertChecked() {
  const trueIdx = [];
  const falseIdx = [];
  state.queue.forEach((item, i) => {
    const next = !item.checked;
    item.checked = next;
    const row = state.rowByIndex[i];
    if (row && row.checkbox) row.checkbox.checked = next;
    if (next) trueIdx.push(i);
    else falseIdx.push(i);
  });
  if (trueIdx.length) inv('set_items_checked', { indices: trueIdx, checked: true }).catch(() => {});
  if (falseIdx.length) inv('set_items_checked', { indices: falseIdx, checked: false }).catch(() => {});
}

function launchConvertSelected() {
  if (state.queue.length === 0) return;
  state.mode = 'scanandconvert';
  setupWorkerCards();
  updateActions({ pause: true, stop: true, stopAfter: true });
  setRunHero(t('heroConvertingTitle'), t('heroConvertingSub'));
  setLiveTimer(t('statusRunning'));
  inv('launch_workers').catch((e) => toast(t('toastWorkersFailed', { err: e }), 'error'));
}

function renderLogButtons() {
  const host = $('logButtons');
  if (!host) return;
  host.innerHTML = '';
  LOG_BUTTONS.forEach((b) => {
    const btn = el('button', { class: 'btn secondary', text: t(b.label) });
    btn.addEventListener('click', async () => {
      const ok = await inv('view_logs', { logType: b.type });
      if (!ok) toast(t('toastLogMissing'), 'warn');
    });
    host.appendChild(btn);
  });
}

/* ---------- startup ---------- */

async function bootApp() {
  try {
    await window.__TAURI__.event.listen('hbb-event', onEvent);
  } catch (e) {
    console.error('event listen failed', e);
  }
  let boot;
  try {
    boot = await inv('bootstrap');
  } catch (e) {
    await uiAlert(t('bootStartFailed', { err: e }), t('commonError'));
    return;
  }
  state.boot = boot;
  state.lang = normalizeLang(boot.lang);
  applyLanguage();
  $('appVersion').textContent = 'v' + boot.version + ' · Tauri';
  formToDom(boot.form);
  if (boot.firstRun) {
    state.defaultPresetCommand = boot.form && boot.form.customPresetString ? boot.form.customPresetString : '';
    probeDefaultPreset();
  }
  if (boot.dataDir) $('dataFolderPath').textContent = boot.dataDir;
  wireStaticEvents();
  renderLogButtons();
  renderHbUpdateStatus();
  loadHandbrakeVersion().then(() => {
    if (boot.form.autoCheckHandbrakeUpdatesToggle && !boot.binsError) checkHandbrakeUpdate(true);
  });
  updateVisibility();
  updateStats();
  renderCharts();
  renderFilterChips();
  setSidebarStatus('idle', t('statusIdle'));
  showPage('batch');
  state.tickTimer = setInterval(() => {
    if (state.startTime && ['running', 'paused'].includes(state.phase)) {
      updateEtaUi();
      updateMeta();
    }
  }, 500);
  await refreshManifests();
  await refreshToolsUi();
  if (boot.binsError) {
    await missingBinsFlow();
  }
  if (boot.configAlert === 'corrupt') {
    await uiAlert(t('bootCorruptConfig'), t('bootConfigTitle'));
  }
  if (boot.firstRun) {
    await startQuickStart();
  }
  if (!boot.firstRun && boot.autoStart) {
    convertFiles('scanandconvert');
  }
}

window.addEventListener('DOMContentLoaded', bootApp);
window.addEventListener('error', (e) => {
  if (e && e.message) toast(t('toastUiError', { msg: e.message }), 'error');
});
