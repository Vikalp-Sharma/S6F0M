/* S6F0M Workbench v0.2.3 — Unified Desktop & Android App Layer (Self-Contained) */
(function () {
  'use strict';

  var $ = function (s, r) { return (r || document).querySelector(s); };
  var $$ = function (s, r) { return Array.prototype.slice.call((r || document).querySelectorAll(s)); };

  var isDesktop = !!(window.ipc && typeof window.ipc.postMessage === 'function');
  var isAndroid = !!(window.S6Host && typeof window.S6Host.postMessage === 'function');
  var hasHost = isDesktop || isAndroid;

  // All examples, Fogs, and reference metadata are embedded directly inside the app.
  var EMBED = window.__S6_DATA || { version: '0.2.3', examples: [], fogs: [] };
  var DEFAULT_EX = EMBED.examples[0] || {
    file: 'rgb.s6',
    content: 'State {\n  yell("S6F0M on XIAO RP2040")\n  rgb(20, 60, 100)\n}\n\nPool {\n  rest(1000)\n}\n'
  };
  var BOOT = window.__BOOT || {
    content: DEFAULT_EX.content,
    name: 'rgb.mfbs',
    path: null,
    version: EMBED.version || '0.2.3'
  };

  function esc(v) {
    return String(v == null ? '' : v)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;').replace(/'/g, '&#39;');
  }
  function clamp(n, lo, hi) { return Math.max(lo, Math.min(hi, n)); }
  function pad2(n) { return (n < 10 ? '0' : '') + n; }
  function nowTime() {
    var d = new Date();
    return pad2(d.getHours()) + ':' + pad2(d.getMinutes()) + ':' + pad2(d.getSeconds());
  }

  // ------------------------------------------------------------------ Toasts
  function toast(msg, kind, ms) {
    var stack = $('#toast-stack');
    if (!stack) return;
    var el = document.createElement('div');
    el.className = 'toast ' + (kind || '');
    el.innerHTML = '<span class="toast-dot"></span><span>' + esc(msg) + '</span>';
    stack.appendChild(el);
    while (stack.children.length > 4) stack.removeChild(stack.firstChild);
    requestAnimationFrame(function () { requestAnimationFrame(function () { el.classList.add('show'); }); });
    setTimeout(function () {
      el.classList.remove('show');
      setTimeout(function () { if (el.parentNode) el.parentNode.removeChild(el); }, 200);
    }, ms || 2800);
  }

  // ------------------------------------------------------------------ Host Bridge
  var seq = 0;
  var pending = new Map();
  function hostCall(cmd, data) {
    if (!hasHost) return Promise.reject(new Error('Preview mode: host bridge unavailable.'));
    return new Promise(function (resolve, reject) {
      var id = ++seq;
      var timer = setTimeout(function () {
        if (pending.has(id)) { pending.delete(id); reject(new Error('Host timed out on ' + cmd)); }
      }, 300000);
      pending.set(id, { resolve: resolve, reject: reject, timer: timer });
      var payload = JSON.stringify({ id: id, cmd: cmd, data: data || {} });
      try {
        if (isDesktop) window.ipc.postMessage(payload);
        else window.S6Host.postMessage(payload);
      } catch (err) {
        clearTimeout(timer); pending.delete(id); reject(err);
      }
    });
  }
  window.__hostReply = function (id, result) {
    var entry = pending.get(id);
    if (!entry) return;
    pending.delete(id);
    clearTimeout(entry.timer);
    if (typeof result === 'string') {
      try { result = JSON.parse(result); } catch (e) { result = { error: result }; }
    }
    if (result && result.__error) entry.reject(new Error(result.__error));
    else entry.resolve(result || {});
  };
  window.__hostEvent = function (name, payload) {
    if (name === 'serial' && payload && payload.line) logLine(payload.line, 'out');
  };
  window.__hostRaised = function () {
    logLine('[workbench] window raised', 'sys');
    if (codeEl) codeEl.focus();
  };

  // ------------------------------------------------------------------ State
  var state = {
    name: BOOT.name || 'rgb.mfbs',
    path: BOOT.path || null,
    dirty: false,
    bps: new Set(),
    errLine: 0,
    errors: [],
    runtimeError: '',
    hasError: false,
    flashing: false,
    building: false,
    running: false,
    curLine: 1,
    examples: (EMBED.examples || []).slice(),
    fogs: (EMBED.fogs || []).slice(),
    boards: { xiao: [], all: [], rpi_mount: null },
    serialOn: false,
    serialPort: '',
    logFilter: 'all',
    logSearch: '',
    logTs: false,
    logs: [],
    boardView: 'tilt',
    boardRx: 18,
    boardRy: -26,
    boardZoom: 1,
    selectedPin: 'D0',
    pins: [],
    pinCtrl: {},
    pinHist: {},
    pinCmdTimes: [],
    pinLastAt: {},
    rlMsg: '',
    rlUntil: 0,
    i2s: { active: false, preset: 0, rate: 44100, freq: 440, vol: 40, wave: 'sine', lastAt: 0 },
    lights: { rgb: { r: 0, g: 0, b: 0 }, neo: { r: 0, g: 0, b: 0 } },
    lightTarget: 'rgb',
    lightHue: 0,
    lightSat: 100,
    lightBright: 100,
    lightOverride: false,
    stats: null,
    mem: null,
    sim: {
      adc: { D0: 2048, D1: 0, D2: 0, D3: 0 },
      inputs: { D0: false, D1: false, D2: false, D3: false, D4: false, D5: false },
      temp: 27,
      uart: '',
      mcp9808: { enabled: true, temp: 25.5 }
    }
  };
  var lastBoardKey = '';
  var lastEditorKey = '';

  // ------------------------------------------------------------------ Console & Logs
  var logView = $('#log-view');
  function logLine(msg, kind) {
    var entry = { ts: nowTime(), text: String(msg), kind: kind || 'out' };
    state.logs.push(entry);
    if (state.logs.length > 500) state.logs.shift();
    if (matchesLog(entry)) {
      appendLogDom(entry);
      logView.scrollTop = logView.scrollHeight;
    }
  }
  function matchesLog(e) {
    if (state.logFilter !== 'all' && e.kind !== state.logFilter) {
      if (!(state.logFilter === 'sys' && (e.kind === 'ok' || e.kind === 'warn'))) return false;
    }
    if (state.logSearch && e.text.toLowerCase().indexOf(state.logSearch) < 0) return false;
    return true;
  }
  function makeLogRow(e) {
    var row = document.createElement('div');
    row.className = 'log-line ' + e.kind;
    if (state.logTs) {
      var ts = document.createElement('span');
      ts.className = 'log-ts';
      ts.textContent = e.ts;
      row.appendChild(ts);
    }
    var txt = document.createElement('span');
    txt.textContent = e.text;
    row.appendChild(txt);
    return row;
  }
  function appendLogDom(e) {
    if (!logView) return;
    logView.appendChild(makeLogRow(e));
    while (logView.children.length > 500) logView.removeChild(logView.firstChild);
  }
  function renderLogs() {
    if (!logView) return;
    logView.innerHTML = '';
    var frag = document.createDocumentFragment();
    state.logs.forEach(function (e) { if (matchesLog(e)) frag.appendChild(makeLogRow(e)); });
    logView.appendChild(frag);
    logView.scrollTop = logView.scrollHeight;
  }
  function setExec(mode, label) {
    var pill = $('#exec-pill');
    if (!pill) return;
    pill.className = 'exec-pill ' + (mode || '');
    pill.textContent = label || 'READY';
  }

  // ------------------------------------------------------------------ Flash Error Guard & Spinner Sync
  var menuFlashItem = null;
  function errorCount() {
    if (state.errors && state.errors.length) return state.errors.length;
    return state.runtimeError ? 1 : 0;
  }
  function syncFlashGuard() {
    var btn = $('#btn-flash-run');
    var lbl = $('#flash-lbl');
    var buildBtn = $('#btn-build');
    var errChip = $('#err-chip');
    var dot = $('#dirty-dot');
    var nErr = errorCount();
    state.hasError = nErr > 0;

    if (dot) {
      dot.classList.toggle('err', state.hasError);
      dot.classList.toggle('dirty', !state.hasError && state.dirty);
    }
    if (errChip) {
      errChip.hidden = !state.hasError;
      errChip.textContent = nErr === 1 ? '1 ERR' : nErr + ' ERR';
    }
    if (btn) {
      btn.classList.toggle('is-flashing', state.flashing);
      btn.classList.toggle('is-blocked', !state.flashing && state.hasError);
      btn.disabled = state.flashing || state.hasError;
      btn.setAttribute('aria-busy', state.flashing ? 'true' : 'false');
      if (state.flashing) {
        if (lbl) lbl.textContent = 'Flashing…';
        btn.title = 'Flashing UF2 to XIAO RP2040…';
      } else if (state.hasError) {
        if (lbl) lbl.textContent = nErr === 1 ? 'Fix error' : 'Fix ' + nErr + ' errors';
        btn.title = 'Cannot flash until ' + nErr + ' error(s) are fixed';
      } else {
        if (lbl) lbl.textContent = 'Flash & Run';
        btn.title = 'Check, simulate, and flash UF2 to XIAO RP2040';
      }
    }
    if (buildBtn) {
      buildBtn.classList.toggle('is-building', state.building);
      buildBtn.disabled = state.building;
    }
    if (menuFlashItem) {
      menuFlashItem.disabled = state.flashing || state.hasError;
      menuFlashItem.title = state.hasError ? 'Fix error(s) before flashing' : '';
    }
  }

  // ------------------------------------------------------------------ Modal
  var activeModal = null;
  function closeModal() {
    if (!activeModal) return;
    var ov = activeModal;
    activeModal = null;
    ov.classList.remove('show');
    setTimeout(function () { if (ov.parentNode) ov.parentNode.removeChild(ov); }, 160);
  }
  function openModal(opts) {
    closeModal();
    var ov = document.createElement('div');
    ov.className = 'overlay';
    var box = document.createElement('div');
    box.className = 'modal' + (opts.wide ? ' wide' : '');
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    var head = document.createElement('div');
    head.className = 'modal-head';
    head.innerHTML = '<div><div class="modal-title">' + esc(opts.title || '') + '</div>'
      + (opts.sub ? '<div class="modal-sub">' + esc(opts.sub) + '</div>' : '') + '</div>';
    var x = document.createElement('button');
    x.type = 'button'; x.className = 'mini-btn'; x.textContent = '✕'; x.setAttribute('aria-label', 'Close');
    x.addEventListener('click', closeModal);
    head.appendChild(x);
    var body = document.createElement('div');
    body.className = 'modal-body';
    if (opts.body instanceof Node) body.appendChild(opts.body);
    else body.innerHTML = opts.body || '';
    var foot = document.createElement('div');
    foot.className = 'modal-foot';
    (opts.actions || [{ label: 'Close', primary: true }]).forEach(function (a) {
      var b = document.createElement('button');
      b.type = 'button';
      b.className = 'btn' + (a.primary ? ' primary' : '') + (a.danger ? ' danger' : '');
      b.textContent = a.label;
      b.addEventListener('click', function () {
        var keep = false;
        if (typeof a.onClick === 'function') {
          try { if (a.onClick() === true) keep = true; } catch (err) { logLine('[ui] ' + err.message, 'err'); }
        }
        if (!keep && !a.stay) closeModal();
      });
      foot.appendChild(b);
    });
    box.appendChild(head);
    box.appendChild(body);
    if ((opts.actions || [1]).length) box.appendChild(foot);
    ov.appendChild(box);
    ov.addEventListener('mousedown', function (e) { if (e.target === ov) closeModal(); });
    document.body.appendChild(ov);
    activeModal = ov;
    requestAnimationFrame(function () { requestAnimationFrame(function () { ov.classList.add('show'); }); });
    return box;
  }

  // ------------------------------------------------------------------ Syntax Highlighter & Optimized Editor
  var KW = /^(?:state|setup|start|pool|forever|fog|use|hold|let|var|craft|fn|func|def|set|when|if|else|elif|otherwise|ring|repeat|as|during|while|until|loop|halt|break|skip|continue|give|return|and|or|not)$/i;
  var PIN = /^(?:d(?:[0-9]|10)|a[0-3]|sda|scl|tx|rx|sck|miso|mosi|neopwr|neo_pwr|neopix|neopixel|led|ledr|ledg|ledb|look|drive|rise|fall|input|output|pullup|pulldown|up|down|true|false|yes|no|on|off|high|low)$/i;
  var BI = /^(?:knot|lume|grab|flip|blink|blinkled|glow|dim|fade|tint|rgb|rgboff|neo|neooff|sense|analog|adc|volt|voltage|mv|fever|temp|celsius|rest|wait|sleep|delay|tick|millis|ms|mote|micros|us|reboot|reset|restart|yell|print|say|println|log|uartopen|serialopen|uartput|serialput|uartget|serialget|uarttext|serialtext|wire|i2cinit|i2cnew|tell|i2cwrite|fetch|i2cread|hear|i2craw|ping|i2cping|sniff|i2cscan|spinew|spiinit|spixfer|spisend|neoset|pixinit|neopaint|pixset|neoshow|pixshow|neoclear|pixclear|neobright|pixbright|count|len|size|push|append|add|whole|int|trunc|real|float|num|text|str|string|bind|clamp|limit|mix|lerp|roll|random|sow|seed|root|sqrt|sine|sin|cosine|cos|pwm|read|write|toggle|mode|halo|beacon|pxlpin|pxlraw|pxlwrite|pxlshow|pxlcolor|pxloff|pxlrgb|pwmwrite|pwmcolor|pwmoff|pwmrgb|pwmcustom|begin|readtempc)$/i;

  function highlightLine(line) {
    var out = '';
    var i = 0;
    var n = line.length;
    while (i < n) {
      var ch = line[i];
      if (ch === '#' || (ch === '/' && line[i + 1] === '/')) {
        out += '<span class="tk-com">' + esc(line.slice(i)) + '</span>';
        break;
      }
      if (ch === '"') {
        var j = i + 1;
        while (j < n && line[j] !== '"') {
          if (line[j] === '\\' && j + 1 < n) j += 2; else j++;
        }
        if (j < n) j++;
        out += '<span class="tk-str">' + esc(line.slice(i, j)) + '</span>';
        i = j;
        continue;
      }
      if (ch >= '0' && ch <= '9') {
        var k = i + 1;
        if (ch === '0' && /[xXbB]/.test(line[k] || '')) {
          k++;
          while (k < n && /[0-9a-fA-F_]/.test(line[k])) k++;
        } else {
          while (k < n && /[0-9._]/.test(line[k])) k++;
        }
        while (k < n && /[a-zA-Z]/.test(line[k])) k++;
        out += '<span class="tk-num">' + esc(line.slice(i, k)) + '</span>';
        i = k;
        continue;
      }
      if ((ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || ch === '_') {
        var m = i + 1;
        while (m < n && /[a-zA-Z0-9_]/.test(line[m])) m++;
        var w = line.slice(i, m);
        if (KW.test(w)) out += '<span class="tk-kw">' + esc(w) + '</span>';
        else if (PIN.test(w)) out += '<span class="tk-pin">' + esc(w) + '</span>';
        else if (BI.test(w)) out += '<span class="tk-fn">' + esc(w) + '</span>';
        else if (/^(?:Halo|Beacon|Npxlm|Thermo)$/.test(w)) out += '<span class="tk-fog">' + esc(w) + '</span>';
        else out += esc(w);
        i = m;
        continue;
      }
      if ('=<>!+-*/%&|^~'.indexOf(ch) >= 0) out += '<span class="tk-op">' + esc(ch) + '</span>';
      else out += esc(ch);
      i++;
    }
    return out || ' ';
  }

  var codeEl = $('#code-input');
  var hlEl = $('#code-hl');
  var gutterEl = $('#gutter');
  var activeLineEl = $('#active-line');
  var autosaveTimer = null;
  var checkTimer = 0;
  var checkSeq = 0;

  function renderEditor(force) {
    if (!codeEl || !hlEl || !gutterEl) return;
    var val = codeEl.value;
    var bpStr = Array.from(state.bps).sort(function (a, b) { return a - b; }).join(',');
    var key = state.errLine + '|' + bpStr + '|' + val;
    if (force || key !== lastEditorKey) {
      lastEditorKey = key;
      var lines = val.split('\n');
      var hlParts = new Array(lines.length);
      var gParts = new Array(lines.length);
      for (var i = 0; i < lines.length; i++) {
        var ln = i + 1;
        var body = highlightLine(lines[i]);
        if (state.errLine === ln) body = '<span class="tk-err-line">' + body + '</span>';
        hlParts[i] = body;
        gParts[i] = '<div class="g-ln'
          + (state.bps.has(ln) ? ' has-bp' : '')
          + (state.errLine === ln ? ' is-err' : '')
          + (state.curLine === ln ? ' is-cur' : '')
          + '" data-line="' + ln + '"><span class="g-bp"></span><span>' + ln + '</span></div>';
      }
      hlEl.innerHTML = hlParts.join('\n') + '\n';
      gutterEl.innerHTML = gParts.join('');
    }
    syncScroll();
    updateCursorOnly();
    var bp = $('#bp-badge');
    if (bp) bp.textContent = state.bps.size + ' BP';
    var fn = $('#file-name');
    if (fn) fn.textContent = state.name;
    syncFlashGuard();
  }
  function syncScroll() {
    if (!codeEl) return;
    hlEl.scrollTop = codeEl.scrollTop;
    hlEl.scrollLeft = codeEl.scrollLeft;
    gutterEl.scrollTop = codeEl.scrollTop;
    updateActiveLineBar();
  }
  function updateActiveLineBar() {
    if (!activeLineEl || !codeEl) return;
    var y = 12 + (state.curLine - 1) * 21 - codeEl.scrollTop;
    activeLineEl.style.top = y + 'px';
  }
  // Fast cursor update without re-highlighting the entire file (smooth on Android).
  function updateCursorOnly() {
    if (!codeEl) return;
    var before = codeEl.value.slice(0, codeEl.selectionStart);
    var parts = before.split('\n');
    var prevLine = state.curLine;
    state.curLine = parts.length;
    var col = parts[parts.length - 1].length + 1;
    var el = $('#cursor-pos');
    if (el) el.textContent = 'Ln ' + state.curLine + ', Col ' + col;
    if (prevLine !== state.curLine && gutterEl) {
      var oldEl = gutterEl.querySelector('.g-ln.is-cur');
      if (oldEl) oldEl.classList.remove('is-cur');
      var newEl = gutterEl.querySelector('.g-ln[data-line="' + state.curLine + '"]');
      if (newEl) newEl.classList.add('is-cur');
    }
    updateActiveLineBar();
  }
  function jumpToLine(ln) {
    if (!codeEl || !ln) return;
    var lines = codeEl.value.split('\n');
    var idx = clamp(ln - 1, 0, lines.length - 1);
    var pos = 0;
    for (var i = 0; i < idx; i++) pos += lines[i].length + 1;
    codeEl.focus();
    codeEl.setSelectionRange(pos, pos + lines[idx].length);
    codeEl.scrollTop = Math.max(0, idx * 21 - 80);
    syncScroll();
    updateCursorOnly();
  }
  function setCode(content, name, path) {
    if (!codeEl) return;
    codeEl.value = content == null ? '' : String(content);
    state.name = name || state.name;
    if (path !== undefined) state.path = path;
    state.dirty = false;
    state.errLine = 0;
    state.errors = [];
    state.runtimeError = '';
    state.bps.clear();
    setDiags([]);
    renderEditor(true);
    codeEl.scrollTop = 0;
    codeEl.scrollLeft = 0;
    syncScroll();
  }
  function insertText(text) {
    if (!codeEl) return;
    codeEl.setRangeText(text, codeEl.selectionStart, codeEl.selectionEnd, 'end');
    codeEl.focus();
    onCodeEdited();
  }
  function toggleComment() {
    if (!codeEl) return;
    var val = codeEl.value;
    var a = val.lastIndexOf('\n', codeEl.selectionStart - 1) + 1;
    var b = val.indexOf('\n', codeEl.selectionEnd);
    if (b < 0) b = val.length;
    var lines = val.slice(a, b).split('\n');
    var allC = lines.every(function (l) { return l.trim() === '' || /^\s*(?:#|\/\/)/.test(l); });
    var out = lines.map(function (l) {
      if (l.trim() === '') return l;
      return allC ? l.replace(/^(\s*)(?:#|\/\/) ?/, '$1') : l.replace(/^(\s*)/, '$1# ');
    }).join('\n');
    codeEl.setRangeText(out, a, b, 'end');
    onCodeEdited();
  }
  function formatCode() {
    if (!codeEl) return;
    var lines = codeEl.value.replace(/\r\n/g, '\n').split('\n');
    var depth = 0;
    var out = lines.map(function (raw) {
      var trimmed = raw.trim();
      if (!trimmed) return '';
      var isComment = trimmed.indexOf('#') === 0 || trimmed.indexOf('//') === 0;
      if (!isComment && /^\}/.test(trimmed)) depth = Math.max(0, depth - 1);
      var pad = '';
      for (var i = 0; i < depth; i++) pad += '  ';
      if (!isComment) {
        var codeOnly = trimmed.replace(/"(?:\\.|[^"\\])*"/g, '').replace(/(?:#|\/\/).*$/, '');
        var opens = (codeOnly.match(/\{/g) || []).length;
        var closes = (codeOnly.match(/\}/g) || []).length;
        var net = opens - closes;
        if (/^\}/.test(trimmed)) net += 1;
        depth = Math.max(0, depth + net);
      }
      return pad + trimmed;
    }).join('\n');
    if (out !== codeEl.value) {
      codeEl.value = out;
      onCodeEdited();
      toast('Formatted code (2-space indent)', 'ok', 1800);
    } else {
      toast('Code already formatted', '', 1400);
    }
  }
  function onCodeEdited() {
    state.dirty = true;
    renderEditor(false);
    scheduleAutosave();
    scheduleCheck();
  }
  function scheduleAutosave() {
    if (!hasHost) return;
    if (autosaveTimer) clearTimeout(autosaveTimer);
    autosaveTimer = setTimeout(function () {
      hostCall('autosave', { content: codeEl.value, name: state.name }).catch(function () {});
    }, 450);
  }
  function scheduleCheck() {
    if (!hasHost) return;
    if (checkTimer) clearTimeout(checkTimer);
    checkTimer = setTimeout(function () {
      checkTimer = 0;
      checkSilent();
    }, 300);
  }
  async function checkSilent() {
    if (!hasHost || !codeEl || state.flashing) return;
    var mine = ++checkSeq;
    try {
      var r = await hostCall('run', { content: codeEl.value, name: state.name, cycles: 1, sim: state.sim });
      if (mine !== checkSeq || state.flashing) return;
      if (r.errors && r.errors.length) {
        state.errors = r.errors;
        state.runtimeError = '';
        state.errLine = (r.errors[0] && r.errors[0].line) || 0;
        setDiags(r.errors);
        renderEditor(false);
        setExec('err', 'ERROR · ' + r.errors.length);
        return;
      }
      if (r.error) {
        state.errors = [{ line: 0, col: 0, msg: r.error }];
        state.runtimeError = '';
        state.errLine = 0;
        setDiags(state.errors);
        renderEditor(false);
        setExec('err', 'ERROR');
        return;
      }
      if (r.runtime_error) {
        state.errors = [];
        state.runtimeError = r.runtime_error;
        state.errLine = r.error_line || 0;
        setDiags([{ line: r.error_line || 0, col: 0, msg: r.runtime_error }]);
        renderEditor(false);
        setExec('err', 'RUNTIME ERR');
        return;
      }
      state.errors = [];
      state.runtimeError = '';
      state.errLine = 0;
      setDiags([]);
      if (r.stats && $('#fn-budget-chip')) $('#fn-budget-chip').textContent = r.stats.total_functions + ' / ' + r.stats.budget + ' fn';
      if ($('#mod-size-chip') && typeof r.module_bytes === 'number') $('#mod-size-chip').textContent = r.module_bytes + ' B';
      state.pins = r.pins || [];
      state.mem = r.memory || state.mem;
      state.stats = r.stats || state.stats;
      if (r.lights && !state.lightOverride) {
        state.lights = { rgb: r.lights.rgb || { r: 0, g: 0, b: 0 }, neo: r.lights.neo || { r: 0, g: 0, b: 0 } };
      }
      renderEditor(false);
      renderBoard();
      renderPins();
      renderMemory();
      renderStats();
      setExec('ok', 'READY');
    } catch (e) {}
  }

  function setDiags(errors) {
    var bar = $('#diag-bar');
    if (!bar) return;
    if (!errors || !errors.length) {
      bar.hidden = true;
      bar.innerHTML = '';
      return;
    }
    bar.hidden = false;
    var n = errors.length;
    bar.innerHTML = '<div class="diag-head"><span><span class="diag-badge">' + n + ' ' + (n === 1 ? 'ERROR' : 'ERRORS') + '</span> &nbsp;Flash blocked until fixed</span><span>Click row to jump</span></div>'
      + errors.map(function (d) {
        var loc = (d.file ? d.file + ':' : '') + (d.line ? 'L' + d.line + (d.col ? ':' + d.col : '') : 'ERR');
        return '<div class="diag-row" data-jump="' + (d.line || 1) + '"><span class="diag-loc">' + esc(loc) + '</span><span class="diag-msg">' + esc(d.msg) + '</span></div>';
      }).join('');
    $$('[data-jump]', bar).forEach(function (el) {
      el.addEventListener('click', function () { jumpToLine(parseInt(el.getAttribute('data-jump'), 10) || 1); });
    });
  }

  // ------------------------------------------------------------------ Find Bar
  var findIdx = -1;
  function findAll(q) {
    if (!q || !codeEl) return [];
    var text = codeEl.value.toLowerCase();
    var needle = q.toLowerCase();
    var hits = [];
    var at = 0;
    while ((at = text.indexOf(needle, at)) >= 0) {
      hits.push(at);
      at += Math.max(1, needle.length);
    }
    return hits;
  }
  function openFind() {
    var bar = $('#find-bar');
    if (!bar) return;
    bar.hidden = false;
    var inp = $('#find-input');
    inp.focus();
    inp.select();
  }
  function stepFind(dir) {
    var q = ($('#find-input').value || '');
    var hits = findAll(q);
    var meta = $('#find-meta');
    if (!hits.length) { meta.textContent = q ? '0 hits' : ''; return; }
    findIdx = (findIdx + dir + hits.length) % hits.length;
    var pos = hits[findIdx];
    meta.textContent = (findIdx + 1) + '/' + hits.length;
    codeEl.setSelectionRange(pos, pos + q.length);
    var line = codeEl.value.slice(0, pos).split('\n').length;
    codeEl.scrollTop = Math.max(0, (line - 3) * 21);
    syncScroll();
    updateCursorOnly();
  }
  function promptJumpLine() {
    var body = document.createElement('div');
    var maxL = (codeEl ? codeEl.value.split('\n').length : 1);
    body.innerHTML = '<p>Jump to line number (1..' + maxL + '):</p><input id="goto-inp" class="s6-select" style="width:100%" type="number" min="1" max="' + maxL + '" value="' + state.curLine + '">';
    var box = openModal({
      title: 'Go to Line', sub: state.name, body: body,
      actions: [
        { label: 'Jump', primary: true, onClick: function () { jumpToLine(parseInt($('#goto-inp', box).value, 10) || 1); } },
        { label: 'Cancel' }
      ]
    });
    setTimeout(function () { var i = $('#goto-inp', box); if (i) { i.focus(); i.select(); } }, 50);
  }

  // ------------------------------------------------------------------ Pin Metadata & Board SVG
  var PINS_META = {
    D0: { gpio: 'GPIO26', caps: 'ADC0 · PWM5A · I2C1 SDA (alt)', snips: [['on', 'on(D0)'], ['pwm', 'pwm(D0, 50)'], ['adc', 'adc(D0)']] },
    D1: { gpio: 'GPIO27', caps: 'ADC1 · PWM5B · I2C1 SCL (alt)', snips: [['on', 'on(D1)'], ['pwm', 'pwm(D1, 50)'], ['adc', 'adc(D1)']] },
    D2: { gpio: 'GPIO28', caps: 'ADC2 · PWM6A · I2C0 SDA (alt)', snips: [['on', 'on(D2)'], ['pwm', 'pwm(D2, 50)'], ['adc', 'adc(D2)']] },
    D3: { gpio: 'GPIO29', caps: 'ADC3 · PWM6B · I2C0 SCL (alt)', snips: [['on', 'on(D3)'], ['pwm', 'pwm(D3, 50)'], ['adc', 'adc(D3)']] },
    D4: { gpio: 'GPIO6', caps: 'I2C1 SDA · PWM3A · Software I2C default', snips: [['i2c', 'i2cinit(D4, D5, 100k)'], ['scan', 'i2cscan()']] },
    D5: { gpio: 'GPIO7', caps: 'I2C1 SCL · PWM3B · Software I2C default', snips: [['i2c', 'i2cinit(D4, D5, 100k)'], ['on', 'on(D5)']] },
    D6: { gpio: 'GPIO0', caps: 'UART0 TX · PWM0A (shared w/ LEDG)', snips: [['uart', 'uartopen(D6, D7, 115200)'], ['on', 'on(D6)']] },
    D7: { gpio: 'GPIO1', caps: 'UART0 RX · PWM0B (shared w/ LEDR)', snips: [['uart', 'uartopen(D6, D7, 115200)'], ['read', 'read(D7)']] },
    D8: { gpio: 'GPIO2', caps: 'SPI0 SCK · PWM1A', snips: [['spi', 'spiinit(D8, D9, D10, 1000k)'], ['on', 'on(D8)']] },
    D9: { gpio: 'GPIO4', caps: 'SPI0 MISO · PWM2A', snips: [['spi', 'spiinit(D8, D9, D10, 1000k)'], ['read', 'read(D9)']] },
    D10: { gpio: 'GPIO3', caps: 'SPI0 MOSI · PWM1B', snips: [['spi', 'spiinit(D8, D9, D10, 1000k)'], ['on', 'on(D10)']] },
    LEDR: { gpio: 'GPIO17', caps: 'Onboard Red LED · active-LOW · PWM0B', snips: [['on', 'on(LEDR)'], ['rgb', 'rgb(100, 0, 0)']] },
    LEDG: { gpio: 'GPIO16', caps: 'Onboard Green LED · active-LOW · PWM0A', snips: [['on', 'on(LEDG)'], ['rgb', 'rgb(0, 100, 0)']] },
    LEDB: { gpio: 'GPIO25', caps: 'Onboard Blue LED · active-LOW · PWM4B', snips: [['blink', 'blinkled(3, 150, 150)'], ['rgb', 'rgb(0, 0, 100)']] },
    NEOPIX: { gpio: 'GPIO12', caps: 'Onboard WS2812 Data · NEOPWR GPIO11', snips: [['neo', 'neo(0, 255, 255)'], ['off', 'neooff()']] }
  };

  var I2S_PRESETS = [
    { id: 0, label: 'D0 / D1 / D2', bclk: 'D0', lrclk: 'D1', dout: 'D2', gpios: 'GPIO26 / 27 / 28' },
    { id: 1, label: 'D8 / D10 / D9', bclk: 'D8', lrclk: 'D10', dout: 'D9', gpios: 'GPIO2 / 3 / 4' },
    { id: 2, label: 'D4 / D5 / D10', bclk: 'D4', lrclk: 'D5', dout: 'D10', gpios: 'GPIO6 / 7 / 3' }
  ];
  var PIN_ORDER = ['D0', 'D1', 'D2', 'D3', 'D4', 'D5', 'D6', 'D7', 'D8', 'D9', 'D10'];
  function i2sOwnedPins() {
    if (!state.i2s.active) return {};
    var p = I2S_PRESETS[state.i2s.preset] || I2S_PRESETS[0];
    var m = {}; m[p.bclk] = 'BCLK'; m[p.lrclk] = 'LRCLK'; m[p.dout] = 'DOUT'; return m;
  }
  function getPinState(name) {
    if (!state.pinCtrl[name]) state.pinCtrl[name] = { mode: 'off', mv: 1650, inVal: 0, inMv: -1 };
    return state.pinCtrl[name];
  }
  function pushPinHist(name, v) {
    if (!state.pinHist[name]) state.pinHist[name] = [];
    var arr = state.pinHist[name];
    arr.push(v);
    if (arr.length > 32) arr.shift();
  }
  function flagRateLimit(msg) {
    state.rlMsg = msg;
    state.rlUntil = Date.now() + 1400;
    updateRlBar();
    setTimeout(updateRlBar, 1450);
  }
  function updateRlBar() {
    var el = $('#rl-bar');
    if (!el) return;
    var hit = Date.now() < state.rlUntil;
    el.classList.toggle('hit', hit);
    el.lastElementChild.textContent = hit ? state.rlMsg : 'Limit: 100 ms/pin · max 8 cmds/s';
  }
  function allowPinRate(pin) {
    var now = Date.now();
    if (state.pinLastAt[pin] && now - state.pinLastAt[pin] < 100) {
      flagRateLimit('Throttled ' + pin + ' (' + (100 - (now - state.pinLastAt[pin])) + ' ms)');
      return false;
    }
    state.pinCmdTimes = state.pinCmdTimes.filter(function (t) { return now - t < 1000; });
    if (state.pinCmdTimes.length >= 8) {
      flagRateLimit('Throttled: max 8 pin cmds/sec');
      return false;
    }
    state.pinLastAt[pin] = now;
    state.pinCmdTimes.push(now);
    return true;
  }

  function selectPin(pin) {
    state.selectedPin = pin;
    var meta = PINS_META[pin] || { gpio: pin, caps: 'XIAO RP2040', snips: [] };
    var p = state.pins.filter(function (x) { return x.name === pin; })[0];
    var pc = state.pinCtrl[pin];
    var i2sRole = i2sOwnedPins()[pin];
    var statusTxt = i2sRole ? ('I2S ' + i2sRole + ' · locked')
      : (pc && pc.mode === 'in') ? ('INPUT · ' + (pc.inVal ? 'HIGH' : 'LOW') + (pc.inMv >= 0 ? ' · ' + (pc.inMv / 1000).toFixed(2) + 'V' : ''))
      : (pc && pc.mode === 'out') ? ('OUT · ' + (pc.mv / 1000).toFixed(2) + 'V')
      : p ? (p.dir + ' · ' + p.value) : '';
    $('#sel-pin-name').textContent = pin + ' · ' + meta.gpio;
    $('#sel-pin-caps').textContent = statusTxt ? (statusTxt + ' — ' + meta.caps) : meta.caps;
    var acts = $('#sel-pin-actions');
    acts.innerHTML = meta.snips.map(function (s) {
      return '<button type="button" class="mini-btn" data-snip="' + esc(s[1]) + '">' + esc(s[0]) + '</button>';
    }).join('');
    $$('[data-snip]', acts).forEach(function (b) {
      b.addEventListener('click', function () { insertText(b.getAttribute('data-snip') + '\n'); });
    });
    renderBoard();
    renderPins();
  }

  function rgb255Css(r, g, b) {
    return 'rgb(' + Math.round(clamp(r, 0, 255)) + ',' + Math.round(clamp(g, 0, 255)) + ',' + Math.round(clamp(b, 0, 255)) + ')';
  }
  function getOnboardRgb255() {
    var rgb = state.lights.rgb || { r: 0, g: 0, b: 0 };
    return [Math.round(rgb.r * 2.55), Math.round(rgb.g * 2.55), Math.round(rgb.b * 2.55)];
  }
  function getOnboardNeo255() {
    var neo = state.lights.neo || { r: 0, g: 0, b: 0 };
    return [Math.round(neo.r), Math.round(neo.g), Math.round(neo.b)];
  }

  function applyBoardTransform(smooth) {
    var scene = $('#xiao-scene');
    if (!scene) return;
    scene.classList.toggle('smooth', !!smooth);
    var rx = state.boardRx, ry = state.boardRy, z = clamp(state.boardZoom || 1, 0.78, 1.42);
    // translateZ(82px) lifts the rotated PCB clear of Z=0 stacking planes so D0..D6 labels never clip.
    scene.style.transform = 'translateZ(82px) scale(' + z.toFixed(2) + ') rotateX(' + rx.toFixed(1) + 'deg) rotateY(' + ry.toFixed(1) + 'deg)';
    var sx = 50 - clamp(ry, -50, 50) * 0.7;
    var sy = 50 + clamp(rx, -50, 50) * 0.7;
    scene.style.setProperty('--sx', sx.toFixed(1) + '%');
    scene.style.setProperty('--sy', sy.toFixed(1) + '%');
    // Explicit face & edge visibility switching avoids WebKitGTK software-compositing and BSP splitting bugs
    // where hidden back-side PCB edges occlude overhanging D0..D6 / 5V..D7 pad labels.
    var front = scene.querySelector('.xiao-front');
    var back = scene.querySelector('.xiao-back');
    var rxRad = rx * Math.PI / 180;
    var ryRad = ry * Math.PI / 180;
    var sinRy = Math.sin(ryRad);
    var cosRy = Math.cos(ryRad);
    var sinRx = Math.sin(rxRad);
    var cosRx = Math.cos(rxRad);
    if (front && back) {
      var facingFront = cosRy * cosRx >= 0;
      front.style.visibility = facingFront ? 'visible' : 'hidden';
      front.style.pointerEvents = facingFront ? 'auto' : 'none';
      back.style.visibility = facingFront ? 'hidden' : 'visible';
      back.style.pointerEvents = facingFront ? 'none' : 'auto';
    }
    var eL = scene.querySelector('.xiao-edge.left');
    var eR = scene.querySelector('.xiao-edge.right');
    var eT = scene.querySelector('.xiao-edge.top');
    var eB = scene.querySelector('.xiao-edge.bottom');
    // Wait: in CSS rotateY(ry) (+X right, +Y down, +Z toward viewer):
    //   x' = x cos(ry) + z sin(ry),  z' = -x sin(ry) + z cos(ry)
    // Back side (-Z) faces viewer when cos(ry)*cos(rx) < 0.
    // Side walls: eL (-1,0,0) faces viewer when +sin(ry) > 0? No! z' of (-1,0,0) is +sin(ry),
    // and eR (+1,0,0) z' is -sin(ry). Check empirically at ry = -26 deg (right side closer):
    // hiding eL prevents BSP splitting from clipping overhanging D0..D6 labels!
    if (eL) eL.style.visibility = sinRy > 0.04 ? 'visible' : 'hidden';
    if (eR) eR.style.visibility = sinRy < -0.04 ? 'visible' : 'hidden';
    if (eT) eT.style.visibility = (sinRx * cosRy) < -0.04 ? 'visible' : 'hidden';
    if (eB) eB.style.visibility = (sinRx * cosRy) > 0.04 ? 'visible' : 'hidden';
  }

  function updateBoardLedsOnly(host, neoOn, neoCol, rgbOn, rgbCol) {
    var neoDome = host.querySelector('.xiao-neo-dome');
    if (neoDome) {
      neoDome.style.backgroundColor = neoOn ? neoCol : '#161B24';
      neoDome.style.boxShadow = neoOn ? '0 0 18px ' + neoCol + ',0 0 6px ' + neoCol : 'none';
    }
    var neoSplash = host.querySelector('.xiao-neo-splash');
    if (neoSplash) {
      neoSplash.style.backgroundColor = neoOn ? neoCol : 'transparent';
      neoSplash.style.opacity = neoOn ? '0.46' : '0';
    }
    var rgbLens = host.querySelector('.xiao-rgb-lens');
    if (rgbLens) {
      rgbLens.style.backgroundColor = rgbOn ? rgbCol : '#11161F';
      rgbLens.style.boxShadow = rgbOn ? '0 0 14px ' + rgbCol + ',0 0 5px ' + rgbCol : 'none';
    }
    var rgbSplash = host.querySelector('.xiao-rgb-splash');
    if (rgbSplash) {
      rgbSplash.style.backgroundColor = rgbOn ? rgbCol : 'transparent';
      rgbSplash.style.opacity = rgbOn ? '0.42' : '0';
    }
  }

  var TRACE_SVG = '<svg class="xiao-trace-svg" viewBox="0 0 142 196" preserveAspectRatio="none" aria-hidden="true">'
    + '<g fill="none" stroke="rgba(212,180,115,0.22)" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round">'
    // Left castellations (D0..D6) -> RP2040 package
    + '<path d="M2 34 H22 L38 78"/><path d="M2 57 H20 L38 86"/><path d="M2 80 H38"/>'
    + '<path d="M2 103 H38"/><path d="M2 126 H25 L38 118"/><path d="M2 149 H18 L28 134 L42 134"/>'
    + '<path d="M2 172 H32 L48 164"/>'
    // Right castellations (5V..D7) -> RP2040 / power plane
    + '<path d="M140 34 H116 L102 68"/><path d="M140 57 H118 L104 78"/><path d="M140 80 H104"/>'
    + '<path d="M140 103 H104"/><path d="M140 126 H112 L104 118"/><path d="M140 149 H124 L108 134"/>'
    + '<path d="M140 172 H102 L94 162"/>'
    // USB-C differential pair + NeoPixel + Flash buses
    + '<path d="M68 14 V52 L65 68" stroke="rgba(147,197,253,0.18)"/>'
    + '<path d="M74 14 V52 L77 68" stroke="rgba(147,197,253,0.18)"/>'
    + '<path d="M71 136 V142"/><path d="M52 136 L34 146"/><path d="M88 136 L112 146"/>'
    + '<path d="M66 163 V174"/><path d="M76 163 V174"/>'
    + '</g>'
    // Tiny copper vias
    + '<g fill="rgba(212,180,115,0.34)">'
    + '<circle cx="22" cy="34" r="1.4"/><circle cx="20" cy="57" r="1.4"/><circle cx="25" cy="126" r="1.4"/>'
    + '<circle cx="116" cy="34" r="1.4"/><circle cx="118" cy="57" r="1.4"/><circle cx="112" cy="126" r="1.4"/>'
    + '<circle cx="48" cy="164" r="1.3"/><circle cx="94" cy="162" r="1.3"/><circle cx="34" cy="60" r="1.3"/><circle cx="108" cy="60" r="1.3"/>'
    + '</g></svg>';

  function renderBoard() {
    var host = $('#board-3d');
    if (!host) return;
    var rgb = getOnboardRgb255();
    var neo = getOnboardNeo255();
    var rgbCol = rgb255Css(rgb[0], rgb[1], rgb[2]);
    var neoCol = rgb255Css(neo[0], neo[1], neo[2]);
    var rgbOn = rgb[0] + rgb[1] + rgb[2] > 5;
    var neoOn = neo[0] + neo[1] + neo[2] > 5;

    var rgbChip = $('#board-led-chip');
    if (rgbChip) rgbChip.lastElementChild.textContent = 'RGB ' + Math.round(rgb[0] / 2.55) + '·' + Math.round(rgb[1] / 2.55) + '·' + Math.round(rgb[2] / 2.55);
    var rgbDot = $('#board-rgb-dot');
    if (rgbDot) { rgbDot.style.backgroundColor = rgbOn ? rgbCol : '#262E3D'; rgbDot.style.boxShadow = rgbOn ? '0 0 8px ' + rgbCol : 'none'; }

    var neoChip = $('#board-neo-chip');
    if (neoChip) neoChip.lastElementChild.textContent = 'NEO ' + neo[0] + '·' + neo[1] + '·' + neo[2];
    var neoDot = $('#board-neo-dot');
    if (neoDot) { neoDot.style.backgroundColor = neoOn ? neoCol : '#262E3D'; neoDot.style.boxShadow = neoOn ? '0 0 8px ' + neoCol : 'none'; }

    var aura = $('#board-aura');
    if (aura) {
      if (neoOn) { aura.style.background = neoCol; aura.style.opacity = '0.28'; }
      else if (rgbOn) { aura.style.background = rgbCol; aura.style.opacity = '0.22'; }
      else { aura.style.opacity = '0'; }
    }

    var owned = i2sOwnedPins();
    var ctrlSig = PIN_ORDER.map(function (n) {
      var c = state.pinCtrl[n];
      return c ? (c.mode + ':' + c.mv + ':' + c.inVal + ':' + c.inMv) : '';
    }).join(',');
    var pinSig = state.pins.map(function (p) { return p.name + ':' + p.dir + ':' + p.value; }).join(',');
    // Exclude LED colours from DOM rebuild key so slider drags update LEDs in place at 60 fps.
    var key = state.selectedPin + '|' + pinSig + '|' + ctrlSig + '|' + JSON.stringify(owned);
    if (key === lastBoardKey && host.querySelector('#xiao-scene')) {
      updateBoardLedsOnly(host, neoOn, neoCol, rgbOn, rgbCol);
      applyBoardTransform(false);
      return;
    }
    lastBoardKey = key;

    var byPin = {};
    state.pins.forEach(function (p) { byPin[p.name] = p; });
    var leftPads = ['D0', 'D1', 'D2', 'D3', 'D4', 'D5', 'D6'];
    var rightPads = ['5V', 'GND', '3V3', 'D10', 'D9', 'D8', 'D7'];

    function padHtml(name, idx, side) {
      var top = 28 + idx * 23;
      var sel = state.selectedPin === name;
      var p = byPin[name];
      var pc = state.pinCtrl[name];
      var i2sRole = owned[name];
      var cls = 'pad3d ' + side + (sel ? ' selected' : '');
      var style = 'top:' + top + 'px;';
      var pill = '';
      if (name === '5V') cls += ' pwr-5v';
      else if (name === '3V3') cls += ' pwr-3v';
      else if (name === 'GND') cls += ' pwr-gnd';
      else if (i2sRole) {
        cls += ' m-i2s';
        pill = '<span class="pad-pill i2s">' + esc(i2sRole) + '</span>';
      } else if (pc && pc.mode === 'in') {
        cls += ' m-in' + (pc.inVal ? '' : ' is-lo');
        pill = '<span class="pad-pill in">' + (pc.inMv >= 0 ? (pc.inMv / 1000).toFixed(1) + 'V' : (pc.inVal ? 'HI' : 'LO')) + '</span>';
      } else if (pc && pc.mode === 'out') {
        cls += ' m-out';
        style += '--vfrac:' + (pc.mv / 3300).toFixed(2) + ';';
        pill = '<span class="pad-pill out">' + (pc.mv / 1000).toFixed(1) + 'V</span>';
      } else if (p && (p.pwm > 0 || p.level)) {
        pill = '<span class="pad-pill">' + esc(p.pwm > 0 ? Math.round(p.pwm) + '%' : 'HI') + '</span>';
      }
      var tagInner = side === 'L' ? (pill + '<span>' + name + '</span>') : ('<span>' + name + '</span>' + pill);
      return '<div class="' + cls + '" style="' + style + '" data-pad="' + name + '" title="' + esc(name) + '"><span class="pad-tag">' + tagInner + '</span></div>';
    }

    var pads = '';
    var backPads = '';
    for (var i = 0; i < 7; i++) {
      pads += padHtml(leftPads[i], i, 'L') + padHtml(rightPads[i], i, 'R');
      var bTop = 29 + i * 23;
      // Back view mirrors left/right castellations to match physical Seeed XIAO RP2040 PCB silkscreen.
      backPads += '<div class="back-edge-pad L" style="top:' + bTop + 'px"><span>' + rightPads[i] + '</span></div>'
        + '<div class="back-edge-pad R" style="top:' + bTop + 'px"><span>' + leftPads[i] + '</span></div>';
    }

    var smds = '<div class="xiao-smd" style="left:22px;top:58px"></div>'
      + '<div class="xiao-smd r" style="left:36px;top:58px"></div>'
      + '<div class="xiao-smd" style="right:22px;top:58px"></div>'
      + '<div class="xiao-smd r" style="right:36px;top:58px"></div>'
      + '<div class="xiao-smd" style="left:22px;top:164px"></div>'
      + '<div class="xiao-smd r" style="right:22px;top:161px"></div>';

    host.innerHTML = '<div class="xiao-scene" id="xiao-scene">'
      + '<div class="xiao-pcb">'
      + '<div class="xiao-edge left"></div><div class="xiao-edge right"></div>'
      + '<div class="xiao-edge top"></div><div class="xiao-edge bottom"></div>'
      // Front face (CAD-grade XIAO RP2040)
      + '<div class="xiao-face xiao-front">'
      + TRACE_SVG
      + '<div class="xiao-usbc"><div class="usbc-top"><div class="usbc-slot"></div><div class="usbc-pins"></div></div><div class="usbc-front"></div><div class="usbc-side l"></div><div class="usbc-side r"></div></div>'
      + '<div class="xiao-btn boot"><span>BOOT</span></div>'
      + '<div class="xiao-btn rst"><span>RST</span></div>'
      + '<div class="xiao-neo-splash"></div>'
      + '<div class="xiao-neo" data-light-click="neo" title="Click to control Onboard NeoPixel (WS2812B · GPIO12)">'
      + '<div class="xiao-neo-cavity"><div class="xiao-neo-dome"></div></div>'
      + '<span class="xiao-neo-lbl">NEO</span></div>'
      + smds
      + '<div class="xiao-mcu-frame"><div class="xiao-mcu"><b>RP2040</b><small>DUAL M0+</small></div></div>'
      + '<div class="xiao-xtal" title="12 MHz Crystal">12M</div>'
      + '<div class="xiao-flash" title="2 MB QSPI Flash">2MB</div>'
      + '<div class="xiao-ldo" title="3.3V LDO Regulator"></div>'
      + '<div class="xiao-pwr-led" title="3.3V Power LED"></div>'
      + '<div class="xiao-rgb-splash"></div>'
      + '<div class="xiao-rgb" data-light-click="rgb" title="Click to control Onboard RGB LED (active-LOW PWM)">'
      + '<div class="xiao-rgb-lens"></div>'
      + '<span class="xiao-rgb-lbl">RGB</span></div>'
      + pads
      + '</div>'
      // Back face (underside USB-C shell, mirrored castellations, SWD & BAT pads)
      + '<div class="xiao-face xiao-back">'
      + '<div class="usbc-back-plate"></div>'
      + backPads
      + '<div style="text-align:center;margin-top:4px"><div style="font-family:var(--mono);font-size:6.5px;color:#64748B;letter-spacing:.12em">SEEED STUDIO</div>'
      + '<div style="font-family:var(--display);font-size:10.5px;font-weight:700;color:#E6ECF4;margin-top:2px">XIAO RP2040</div>'
      + '<div style="font-family:var(--mono);font-size:6px;color:#93C5FD;letter-spacing:.08em;margin-top:1px">S6F0M v0.2.3</div></div>'
      + '<div class="swd-grid">'
      + '<div class="swd-pad"><span>SWCLK</span></div><div class="swd-pad"><span>SWDIO</span></div>'
      + '<div class="swd-pad"><span>GND</span></div><div class="swd-pad"><span>3V3</span></div>'
      + '</div>'
      + '<div class="bat-row"><div class="bat-pad">BAT+</div><div class="bat-pad">BAT−</div></div>'
      + '</div>'
      + '</div></div>';

    updateBoardLedsOnly(host, neoOn, neoCol, rgbOn, rgbCol);
    applyBoardTransform(false);

    $$('[data-pad]', host).forEach(function (g) {
      g.addEventListener('click', function (ev) {
        ev.stopPropagation();
        var name = g.getAttribute('data-pad');
        if (PINS_META[name]) {
          selectPin(name);
          activateTab('xmao');
        }
      });
    });
    $$('[data-light-click]', host).forEach(function (g) {
      g.addEventListener('click', function (ev) {
        ev.stopPropagation();
        selectLightTarget(g.getAttribute('data-light-click'));
        activateTab('lights');
        if (window.innerWidth <= 900) setMobileView('lights');
      });
    });
  }

  // ------------------------------------------------------------------ Color Helpers & Lights Tab (Onboard RGB + NeoPixel)
  var NPXLM_COLORS = [
    ['red', '#FF0000', 0, 100, 100],
    ['orange', '#FFA500', 39, 100, 100],
    ['yellow', '#FFFF00', 60, 100, 100],
    ['green', '#00FF00', 120, 100, 100],
    ['cyan', '#00FFFF', 180, 100, 100],
    ['blue', '#0000FF', 240, 100, 100],
    ['purple', '#800080', 300, 100, 50],
    ['white', '#FFFFFF', 0, 0, 100]
  ];
  function hsvToRgb(h, s, v) {
    h = ((h % 360) + 360) % 360; s = clamp(s, 0, 1); v = clamp(v, 0, 1);
    var c = v * s, x = c * (1 - Math.abs((h / 60) % 2 - 1)), m = v - c, r = 0, g = 0, b = 0;
    if (h < 60) { r = c; g = x; } else if (h < 120) { r = x; g = c; }
    else if (h < 180) { g = c; b = x; } else if (h < 240) { g = x; b = c; }
    else if (h < 300) { r = x; b = c; } else { r = c; b = x; }
    return [Math.round((r + m) * 255), Math.round((g + m) * 255), Math.round((b + m) * 255)];
  }
  function rgbToHsv(r, g, b) {
    r /= 255; g /= 255; b /= 255;
    var max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min, h = 0;
    if (d > 0) {
      if (max === r) h = ((g - b) / d) % 6;
      else if (max === g) h = (b - r) / d + 2;
      else h = (r - g) / d + 4;
      h *= 60; if (h < 0) h += 360;
    }
    return { h: Math.round(h) % 360, s: max === 0 ? 0 : Math.round(d / max * 100), v: Math.round(max * 100) };
  }
  function toHex(rgb) {
    return '#' + rgb.map(function (c) { return ('0' + clamp(Math.round(c), 0, 255).toString(16)).slice(-2); }).join('').toUpperCase();
  }
  function currentTargetRgb() {
    return state.lightTarget === 'neo' ? getOnboardNeo255() : getOnboardRgb255();
  }
  function selectLightTarget(v) {
    state.lightTarget = v === 'neo' ? 'neo' : 'rgb';
    state.lightOverride = false;
    var rgb = currentTargetRgb();
    var hsv = rgbToHsv(rgb[0], rgb[1], rgb[2]);
    state.lightHue = hsv.h; state.lightSat = hsv.s; state.lightBright = hsv.v;
    renderLights();
    renderBoard();
  }
  var lightSimTimer = 0, lightLiveTimer = 0, lightSeq = 0;
  function renderLights() {
    var host = $('#tab-lights');
    if (!host) return;
    if (!$('#l-target-rgb')) {
      host.innerHTML = '<div class="light-box">'
        + '<div class="target-seg" role="group" aria-label="Onboard LED target">'
        + '<button type="button" class="target-btn" id="l-target-rgb" data-lt="rgb"><span class="target-dot" id="lt-dot-rgb"></span><span>Onboard RGB</span></button>'
        + '<button type="button" class="target-btn" id="l-target-neo" data-lt="neo"><span class="target-dot" id="lt-dot-neo"></span><span>Onboard NeoPixel</span></button>'
        + '</div>'
        + '<div class="light-row"><span class="light-label">Hue</span><input id="l-hue" class="range hue" type="range" min="0" max="359" value="0"><span id="l-hue-v" class="light-val">0°</span></div>'
        + '<div class="light-row"><span class="light-label">Sat</span><input id="l-sat" class="range" type="range" min="0" max="100" value="100"><span id="l-sat-v" class="light-val">100%</span></div>'
        + '<div class="light-row"><span class="light-label">Light</span><input id="l-br" class="range" type="range" min="0" max="100" value="100"><span id="l-br-v" class="light-val">100%</span></div>'
        + '<div class="preset-grid">' + NPXLM_COLORS.map(function (c) {
          return '<button type="button" class="preset-btn" data-preset="' + c[0] + '"><span class="preset-dot" style="background-color:' + c[1] + '"></span>' + c[0] + '</button>';
        }).join('') + '</div>'
        + '<div class="light-preview"><span id="l-orb" class="preview-orb"></span><span id="l-readout">Onboard RGB · #000000</span><span class="grow"></span><button type="button" class="mini-btn" id="l-insert" title="Insert S6F0M call into editor">Insert</button><button type="button" class="mini-btn" id="l-off">Off</button></div>'
        + '<div class="light-row" style="justify-content:space-between;flex-wrap:wrap;gap:6px;">'
        + '<span id="l-live" class="live-status">Preview only</span>'
        + '<div class="row gap-1"><button type="button" class="mini-btn" id="l-info">Info</button><button type="button" class="mini-btn" id="l-resume">Follow program</button></div>'
        + '</div></div>';

      $$('[data-lt]', host).forEach(function (btn) {
        btn.addEventListener('click', function () { selectLightTarget(btn.getAttribute('data-lt')); });
      });
      $('#l-hue').addEventListener('input', function () { state.lightHue = +this.value; state.lightOverride = true; syncLightPreview(); queueLightApply(); });
      $('#l-sat').addEventListener('input', function () { state.lightSat = +this.value; state.lightOverride = true; syncLightPreview(); queueLightApply(); });
      $('#l-br').addEventListener('input', function () { state.lightBright = +this.value; state.lightOverride = true; syncLightPreview(); queueLightApply(); });
      $('#l-off').addEventListener('click', function () { state.lightBright = 0; state.lightOverride = true; syncLightPreview(); queueLightApply(); });
      $('#l-insert').addEventListener('click', function () {
        var rgb = state.lightOverride ? hsvToRgb(state.lightHue, state.lightSat / 100, state.lightBright / 100) : currentTargetRgb();
        var code = state.lightTarget === 'neo'
          ? 'neo(' + rgb[0] + ', ' + rgb[1] + ', ' + rgb[2] + ')\n'
          : 'rgb(' + Math.round(rgb[0] / 2.55) + ', ' + Math.round(rgb[1] / 2.55) + ', ' + Math.round(rgb[2] / 2.55) + ')\n';
        insertText(code);
        toast('Inserted ' + code.trim(), 'ok', 1600);
      });
      $('#l-resume').addEventListener('click', resumeBoard);
      $('#l-info').addEventListener('click', function () {
        if (!hasHost) return;
        hostCall('light_info', {}).then(function (r) {
          if (r && r.ok) logLine('[usb] sent @s6 info', 'sys');
          else logLine('[usb] ' + ((r && r.error) || 'not connected'), 'warn');
        }).catch(function () {});
      });
      $$('[data-preset]', host).forEach(function (btn) {
        btn.addEventListener('click', function () {
          var name = btn.getAttribute('data-preset');
          var p = NPXLM_COLORS.filter(function (x) { return x[0] === name; })[0];
          if (!p) return;
          state.lightHue = p[2]; state.lightSat = p[3]; state.lightBright = p[4];
          state.lightOverride = true;
          syncLightPreview();
          queueLightApply();
        });
      });
    }
    syncLightPreview();
  }
  function syncLightPreview() {
    var rgbBtn = $('#l-target-rgb'), neoBtn = $('#l-target-neo');
    if (rgbBtn) rgbBtn.classList.toggle('active', state.lightTarget === 'rgb');
    if (neoBtn) neoBtn.classList.toggle('active', state.lightTarget === 'neo');
    var r255 = getOnboardRgb255(), n255 = getOnboardNeo255();
    var rDot = $('#lt-dot-rgb'), nDot = $('#lt-dot-neo');
    if (rDot) rDot.style.backgroundColor = (r255[0] + r255[1] + r255[2] > 5) ? rgb255Css(r255[0], r255[1], r255[2]) : '#141922';
    if (nDot) nDot.style.backgroundColor = (n255[0] + n255[1] + n255[2] > 5) ? rgb255Css(n255[0], n255[1], n255[2]) : '#141922';

    var hueEl = $('#l-hue'), satEl = $('#l-sat'), brEl = $('#l-br');
    if (hueEl) hueEl.value = state.lightHue;
    if (satEl) {
      satEl.value = state.lightSat;
      var pure = hsvToRgb(state.lightHue, 1, 1);
      satEl.style.setProperty('--track-bg', 'linear-gradient(90deg, #94A3B8, ' + rgb255Css(pure[0], pure[1], pure[2]) + ')');
    }
    if (brEl) {
      brEl.value = state.lightBright;
      var full = hsvToRgb(state.lightHue, state.lightSat / 100, 1);
      brEl.style.setProperty('--track-bg', 'linear-gradient(90deg, #090B0E, ' + rgb255Css(full[0], full[1], full[2]) + ')');
    }
    if ($('#l-hue-v')) $('#l-hue-v').textContent = Math.round(state.lightHue) + '°';
    if ($('#l-sat-v')) $('#l-sat-v').textContent = Math.round(state.lightSat) + '%';
    if ($('#l-br-v')) $('#l-br-v').textContent = Math.round(state.lightBright) + '%';
    var rgb = state.lightOverride ? hsvToRgb(state.lightHue, state.lightSat / 100, state.lightBright / 100) : currentTargetRgb();
    var css = rgb255Css(rgb[0], rgb[1], rgb[2]);
    if ($('#l-orb')) { $('#l-orb').style.backgroundColor = css; $('#l-orb').style.boxShadow = (rgb[0] + rgb[1] + rgb[2] > 5) ? 'inset 0 -3px 6px rgba(0,0,0,0.45), 0 0 14px ' + css : 'inset 0 -3px 6px rgba(0,0,0,0.55), 0 2px 6px rgba(0,0,0,0.6)'; }
    var name = state.lightTarget === 'neo' ? 'NeoPixel' : 'RGB';
    if ($('#l-readout')) $('#l-readout').textContent = name + ' · ' + toHex(rgb) + ' · ' + rgb.join(',');
  }
  function queueLightApply() {
    var rgb = hsvToRgb(state.lightHue, state.lightSat / 100, state.lightBright / 100);
    if (state.lightTarget === 'neo') state.lights.neo = { r: rgb[0], g: rgb[1], b: rgb[2] };
    else state.lights.rgb = { r: rgb[0] / 2.55, g: rgb[1] / 2.55, b: rgb[2] / 2.55 };
    renderBoard();
    if (!hasHost) return;
    if (!lightSimTimer) lightSimTimer = setTimeout(function () { lightSimTimer = 0; applyLightSim(); }, 35);
    if (!lightLiveTimer) lightLiveTimer = setTimeout(function () { lightLiveTimer = 0; sendLiveLight(); }, 55);
  }
  async function applyLightSim() {
    if (!hasHost || !codeEl) return;
    var mine = ++lightSeq;
    try {
      var r = await hostCall('run', {
        content: codeEl.value, name: state.name, cycles: 1, sim: state.sim,
        light: { target: state.lightTarget, index: 0, hue: state.lightHue, sat: state.lightSat, bright: state.lightBright }
      });
      if (mine < lightSeq || !r || r.errors || r.error) return;
      if (r.lights) state.lights = { rgb: r.lights.rgb || { r: 0, g: 0, b: 0 }, neo: r.lights.neo || { r: 0, g: 0, b: 0 } };
      if (r.pins) { state.pins = r.pins; renderPins(); }
      renderBoard();
    } catch (e) {}
  }
  async function sendLiveLight() {
    var st = $('#l-live');
    var rgb = hsvToRgb(state.lightHue, state.lightSat / 100, state.lightBright / 100);
    try {
      var r = await hostCall('light_live', { target: state.lightTarget, r: rgb[0], g: rgb[1], b: rgb[2] });
      if (!st) return;
      if (r && r.ok) { st.textContent = 'Live on XIAO · ' + (r.path || 'USB CDC'); st.className = 'live-status on'; }
      else { st.textContent = (r && r.error) || 'Preview only · connect XIAO'; st.className = 'live-status'; }
    } catch (e) { if (st) { st.textContent = 'Preview only'; st.className = 'live-status'; } }
  }
  async function resumeBoard() {
    if (!hasHost) return;
    try {
      var r = await hostCall('light_resume', {});
      var st = $('#l-live');
      if (r && r.ok) {
        logLine('[lights] resumed program on ' + r.path, 'ok');
        toast('Resumed program on XIAO', 'ok', 1800);
        if (st) { st.textContent = 'Program running on XIAO'; st.className = 'live-status'; }
      } else {
        logLine('[lights] ' + ((r && r.error) || 'no XIAO CDC port'), 'warn');
        toast('No XIAO CDC port connected', 'warn', 2000);
      }
    } catch (e) {}
  }

  // ------------------------------------------------------------------ Inspector Renderers: Pins I/O Deck & I2S Studio
  function sparkSvg(vals, color) {
    var pts = vals && vals.length ? vals : [0, 0];
    var w = 240, h = 30;
    var poly = pts.map(function (v, idx) {
      var x = pts.length === 1 ? w : (idx / (pts.length - 1)) * w;
      var y = h - 3 - clamp(v, 0, 1) * (h - 6);
      return x.toFixed(1) + ',' + y.toFixed(1);
    }).join(' ');
    return '<svg class="spark-svg" viewBox="0 0 ' + w + ' ' + h + '" preserveAspectRatio="none">'
      + '<polyline fill="none" stroke="' + color + '" stroke-width="1.8" stroke-linejoin="round" points="' + poly + '"/></svg>';
  }

  async function setPinMode(pin, mode, mvOpt) {
    if (PIN_ORDER.indexOf(pin) < 0) return;
    var owned = i2sOwnedPins();
    if (owned[pin]) {
      toast(pin + ' is locked by I2S (' + owned[pin] + ') — stop I2S first', 'warn', 2600);
      return;
    }
    var pc = getPinState(pin);
    if (mode === 'in' && pc.mode === 'out') {
      toast('Release Output voltage on ' + pin + ' (set Off) before switching to Input', 'err', 2600);
      return;
    }
    if (mode === 'out' && pc.mode === 'in') {
      toast('Release Input on ' + pin + ' (set Off) before sending voltage', 'err', 2600);
      return;
    }
    if (!allowPinRate(pin)) return;
    var mv = mode === 'out' ? clamp(Math.round(mvOpt != null ? mvOpt : pc.mv), 0, 3300) : 0;

    if (hasHost && state.boards.xiao && state.boards.xiao.some(function (d) { return d.kind === 'cdc'; })) {
      var r = await hostCall('pin_cmd', { action: mode, pin: pin, mv: mv }).catch(function (e) { return { ok: false, error: e.message }; });
      if (!r || !r.ok) {
        if (r && r.rate_limited) flagRateLimit(r.error || 'Rate limited');
        else if (r && r.error && !r.offline) {
          logLine('[pin] ' + r.error, 'err');
          toast(r.error, 'err', 2600);
        }
        return;
      }
      pc.mode = mode;
      if (mode === 'out') { pc.mv = mv; pushPinHist(pin, mv / 3300); }
      else if (mode === 'in' && r.data) {
        pc.inVal = r.data.val ? 1 : 0;
        pc.inMv = typeof r.data.mv === 'number' ? r.data.mv : -1;
        pushPinHist(pin, pc.inMv >= 0 ? pc.inMv / 3300 : pc.inVal);
      }
      if (r.reply) logLine(r.reply, 'sys');
    } else {
      // Offline simulator preview — enforces the exact same mutual exclusion & rate limit!
      pc.mode = mode;
      if (mode === 'out') {
        pc.mv = mv;
        pushPinHist(pin, mv / 3300);
      } else if (mode === 'in') {
        var isAdc = (pin === 'D0' || pin === 'D1' || pin === 'D2' || pin === 'D3');
        if (isAdc) {
          var raw = state.sim.adc[pin] || 0;
          pc.inMv = Math.round(raw * 3300 / 4095);
          pc.inVal = pc.inMv >= 1650 ? 1 : 0;
          pushPinHist(pin, pc.inMv / 3300);
        } else {
          pc.inMv = -1;
          pc.inVal = state.sim.inputs[pin] ? 1 : 0;
          pushPinHist(pin, pc.inVal);
        }
      }
      logLine('[sim-pin] ' + pin + ' → ' + (mode === 'out' ? (mv / 1000).toFixed(2) + 'V OUT' : mode === 'in' ? 'INPUT' : 'OFF (Hi-Z)'), 'hw');
    }
    renderPins();
    renderBoard();
  }

  async function releaseAllPins() {
    if (!allowPinRate('ALL')) return;
    if (hasHost && state.boards.xiao && state.boards.xiao.some(function (d) { return d.kind === 'cdc'; })) {
      await hostCall('pin_cmd', { action: 'off', pin: 'ALL' }).catch(function () {});
    }
    var owned = i2sOwnedPins();
    PIN_ORDER.forEach(function (n) {
      if (!owned[n] && state.pinCtrl[n]) state.pinCtrl[n].mode = 'off';
    });
    toast('Released all non-I2S pins to Hi-Z', 'ok', 1800);
    renderPins();
    renderBoard();
  }

  function renderPins() {
    var host = $('#tab-xmao');
    if (!host) return;
    var sel = PIN_ORDER.indexOf(state.selectedPin) >= 0 ? state.selectedPin : 'D0';
    var pc = getPinState(sel);
    var meta = PINS_META[sel] || { gpio: '', caps: '' };
    var owned = i2sOwnedPins();
    var i2sRole = owned[sel];
    var isAdc = (sel === 'D0' || sel === 'D1' || sel === 'D2' || sel === 'D3');
    var pwmWarn = (sel === 'D6' || sel === 'D7') ? '<div class="pin-warn">Note: ' + sel + ' is UART0 ' + (sel === 'D6' ? 'TX' : 'RX') + ' &amp; shares PWM slice 0 with onboard ' + (sel === 'D6' ? 'LEDG' : 'LEDR') + '.</div>' : '';
    var lockMsg = i2sRole
      ? '<div class="pin-lock-note">Locked by I2S (' + esc(i2sRole) + '). Stop I2S to change Input/Output.</div>'
      : pc.mode === 'out'
        ? '<div class="pin-lock-note">Output active (' + (pc.mv / 1000).toFixed(2) + ' V). Input reading is locked — click Off first.</div>'
        : pc.mode === 'in'
          ? '<div class="pin-lock-note" style="border-color:#248063;background:rgba(16,66,52,0.28);color:#6EE7B7;">Input active — Voltage output is locked. Click Off to send voltage.</div>'
          : '';
    var duty = Math.round(pc.mv * 100 / 3300);
    var bodyHtml = '';
    if (pc.mode === 'in') {
      var vStr = pc.inMv >= 0 ? (pc.inMv / 1000).toFixed(2) + ' V (' + pc.inMv + ' mV)' : 'Digital only';
      bodyHtml = '<div class="io-readout">'
        + '<div class="io-box"><div class="io-k">Digital Logic</div><div class="io-v ' + (pc.inVal ? 'hi' : 'lo') + '">' + (pc.inVal ? 'HIGH (1)' : 'LOW (0)') + '</div></div>'
        + '<div class="io-box"><div class="io-k">' + (isAdc ? 'Analog Power In' : 'ADC Pin?') + '</div><div class="io-v mv">' + vStr + '</div></div>'
        + '</div>' + sparkSvg(state.pinHist[sel], '#34D399');
    } else if (pc.mode === 'out') {
      var outMode = (pc.mv === 0 || pc.mv >= 3300) ? 'Digital drive' : ('PWM avg ~' + duty + '% @ 1 kHz');
      bodyHtml = '<div class="light-row" style="margin-top:9px;">'
        + '<span class="light-label">Volts</span>'
        + '<input id="pin-mv-slider" class="range" type="range" min="0" max="3300" step="50" value="' + pc.mv + '">'
        + '<span class="light-val" id="pin-mv-val" style="width:58px;color:#FCD34D">' + (pc.mv / 1000).toFixed(2) + ' V</span></div>'
        + '<div class="v-presets">'
        + [0, 500, 1000, 1650, 2500, 3300].map(function (v) {
          return '<button type="button" class="v-pill" data-mv="' + v + '">' + (v / 1000).toFixed(v === 1650 ? 2 : 1) + 'V</button>';
        }).join('') + '</div>'
        + '<div class="io-readout">'
        + '<div class="io-box"><div class="io-k">Output Target</div><div class="io-v mv">' + pc.mv + ' mV</div></div>'
        + '<div class="io-box"><div class="io-k">Drive Method</div><div class="io-v" style="font-size:11px;margin-top:5px">' + outMode + '</div></div>'
        + '</div>';
    } else {
      bodyHtml = '<div style="margin-top:8px;font-family:var(--mono);font-size:10px;color:var(--mute);">Select <b>Input</b> to read incoming data/voltage, or <b>Output</b> to send 0.00–3.30 V. Input and Output cannot be active together.</div>';
    }

    var by = {};
    state.pins.forEach(function (p) { by[p.name] = p; });
    var rows = PIN_ORDER.map(function (name) {
      var p = by[name];
      var c = state.pinCtrl[name];
      var ir = owned[name];
      var gpio = (PINS_META[name] && PINS_META[name].gpio) || '';
      var dir = ir ? ('I2S · ' + ir) : (c && c.mode === 'in') ? 'IN (LIVE)' : (c && c.mode === 'out') ? 'OUT (LIVE)' : (p ? p.dir : 'HI-Z');
      var val = ir ? 'LOCK' : (c && c.mode === 'in') ? (c.inMv >= 0 ? (c.inMv / 1000).toFixed(2) + 'V' : (c.inVal ? 'HIGH' : 'LOW'))
        : (c && c.mode === 'out') ? ((c.mv / 1000).toFixed(2) + 'V')
        : (p ? p.value : '—');
      var on = !!ir || (c && c.mode !== 'off') || (p && (p.level || p.pwm > 0 || p.dir.indexOf('PIO') >= 0));
      return '<tr class="pin-row-btn' + (on ? ' is-on' : '') + (name === sel ? ' is-sel' : '') + '" data-pick-pin="' + name + '"><td>' + esc(name) + '</td><td>' + esc(gpio) + '</td><td>' + esc(dir) + '</td><td>' + esc(val) + '</td></tr>';
    }).join('');

    var rlHit = Date.now() < state.rlUntil;
    host.innerHTML = '<div class="rl-bar' + (rlHit ? ' hit' : '') + '" id="rl-bar"><span>RATE GUARD</span><span>' + esc(rlHit ? state.rlMsg : 'Limit: 100 ms/pin · max 8 cmds/s') + '</span></div>'
      + '<div class="pin-deck">'
      + '<div class="pin-deck-head"><span class="pin-deck-title">' + esc(sel) + ' · ' + esc(meta.gpio) + '</span>'
      + '<button type="button" class="mini-btn" id="btn-pins-alloff" title="Release all pins safely">All Off</button></div>'
      + pwmWarn
      + '<div class="mode-seg">'
      + '<button type="button" class="mode-btn off' + (pc.mode === 'off' ? ' active' : '') + '" data-pm="off"' + (i2sRole ? ' disabled' : '') + '>Off / Hi-Z</button>'
      + '<button type="button" class="mode-btn in' + (pc.mode === 'in' ? ' active' : '') + '" data-pm="in"' + (i2sRole || pc.mode === 'out' ? ' disabled' : '') + '>Input</button>'
      + '<button type="button" class="mode-btn out' + (pc.mode === 'out' ? ' active' : '') + '" data-pm="out"' + (i2sRole || pc.mode === 'in' ? ' disabled' : '') + '>Output (V)</button>'
      + '</div>'
      + lockMsg
      + bodyHtml
      + '</div>'
      + '<table class="data-table"><thead><tr><th>PIN</th><th>GPIO</th><th>MODE</th><th>VALUE</th></tr></thead><tbody>' + rows + '</tbody></table>';

    $$('[data-pm]', host).forEach(function (b) {
      b.addEventListener('click', function () { setPinMode(sel, b.getAttribute('data-pm')); });
    });
    $('#btn-pins-alloff', host).addEventListener('click', releaseAllPins);
    var sl = $('#pin-mv-slider', host);
    if (sl) {
      sl.addEventListener('input', function () {
        var v = +this.value;
        $('#pin-mv-val', host).textContent = (v / 1000).toFixed(2) + ' V';
      });
      sl.addEventListener('change', function () {
        setPinMode(sel, 'out', +this.value);
      });
    }
    $$('[data-mv]', host).forEach(function (b) {
      b.addEventListener('click', function () { setPinMode(sel, 'out', +b.getAttribute('data-mv')); });
    });
    $$('[data-pick-pin]', host).forEach(function (tr) {
      tr.addEventListener('click', function () { selectPin(tr.getAttribute('data-pick-pin')); });
    });
  }

  function i2sWaveSvg(wave, freq, active) {
    var w = 260, h = 48, pts = [];
    var cycles = clamp(freq / 220, 1.5, 6);
    for (var i = 0; i <= 80; i++) {
      var t = (i / 80) * cycles;
      var f = t - Math.floor(t);
      var y = wave === 'square' ? (f < 0.5 ? -1 : 1) : wave === 'saw' ? (2 * f - 1) : Math.sin(t * Math.PI * 2);
      pts.push(((i / 80) * w).toFixed(1) + ',' + (h / 2 - y * (h * 0.36)).toFixed(1));
    }
    return '<svg viewBox="0 0 ' + w + ' ' + h + '" preserveAspectRatio="none"><polyline fill="none" stroke="' + (active ? '#A78BFA' : '#475569') + '" stroke-width="2" points="' + pts.join(' ') + '"/></svg>';
  }

  async function toggleI2s(start) {
    var now = Date.now();
    if (now - state.i2s.lastAt < 150) {
      flagRateLimit('I2S throttled (150 ms)');
      toast('I2S rate limit — wait 150 ms', 'warn', 1600);
      return;
    }
    state.i2s.lastAt = now;
    if (start) {
      var preset = I2S_PRESETS[state.i2s.preset] || I2S_PRESETS[0];
      var busy = [preset.bclk, preset.lrclk, preset.dout].filter(function (n) {
        return state.pinCtrl[n] && state.pinCtrl[n].mode !== 'off';
      });
      if (busy.length) {
        toast('Release ' + busy.join(', ') + ' (set Off) before starting I2S', 'err', 2800);
        return;
      }
    }
    if (hasHost && state.boards.xiao && state.boards.xiao.some(function (d) { return d.kind === 'cdc'; })) {
      var payload = start ? {
        action: 'start', preset: state.i2s.preset, rate: state.i2s.rate,
        freq: state.i2s.freq, vol: state.i2s.vol, wave: state.i2s.wave
      } : { action: 'stop' };
      var r = await hostCall('i2s_cmd', payload).catch(function (e) { return { ok: false, error: e.message }; });
      if (!r || !r.ok) {
        toast((r && r.error) || 'I2S command failed', 'err', 2600);
        if (r && r.error) logLine('[i2s] ' + r.error, 'err');
        return;
      }
      if (r.reply) logLine(r.reply, 'sys');
    } else {
      logLine('[sim-i2s] ' + (start ? ('start ' + state.i2s.wave + ' ' + state.i2s.freq + 'Hz @ ' + state.i2s.rate + 'Hz') : 'stop'), 'hw');
    }
    state.i2s.active = !!start;
    toast(start ? ('PIO1 I2S active · ' + state.i2s.freq + ' Hz ' + state.i2s.wave) : 'I2S stopped · pins released', start ? 'ok' : '', 2200);
    renderI2s();
    renderPins();
    renderBoard();
  }

  function renderI2s() {
    var host = $('#tab-i2s');
    if (!host) return;
    var p = I2S_PRESETS[state.i2s.preset] || I2S_PRESETS[0];
    host.innerHTML = '<div class="i2s-box">'
      + '<div class="row" style="justify-content:space-between">'
      + '<span class="i2s-status' + (state.i2s.active ? ' on' : '') + '"><i></i><span>' + (state.i2s.active ? 'PIO1 I2S TX ACTIVE' : 'PIO1 I2S IDLE') + '</span></span>'
      + '<button type="button" class="btn ' + (state.i2s.active ? 'danger' : 'primary') + '" id="i2s-toggle" style="height:28px">' + (state.i2s.active ? 'Stop I2S' : 'Start Tone') + '</button>'
      + '</div>'
      + '<div class="i2s-wave-box">' + i2sWaveSvg(state.i2s.wave, state.i2s.freq, state.i2s.active) + '</div>'
      + '<div class="light-row"><span class="light-label">Pins</span><select id="i2s-preset" class="s6-select" style="flex:1"' + (state.i2s.active ? ' disabled' : '') + '>'
      + I2S_PRESETS.map(function (it) { return '<option value="' + it.id + '"' + (it.id === state.i2s.preset ? ' selected' : '') + '>' + esc(it.label) + ' (' + esc(it.gpios) + ')</option>'; }).join('')
      + '</select></div>'
      + '<div class="light-row"><span class="light-label">Wave</span><select id="i2s-wave" class="s6-select" style="flex:1">'
      + '<option value="sine"' + (state.i2s.wave === 'sine' ? ' selected' : '') + '>Sine (clean tone)</option>'
      + '<option value="square"' + (state.i2s.wave === 'square' ? ' selected' : '') + '>Square (beeper)</option>'
      + '<option value="saw"' + (state.i2s.wave === 'saw' ? ' selected' : '') + '>Sawtooth (synth)</option>'
      + '</select><select id="i2s-rate" class="s6-select">'
      + [16000, 22050, 44100, 48000].map(function (rt) { return '<option value="' + rt + '"' + (rt === state.i2s.rate ? ' selected' : '') + '>' + (rt / 1000) + ' kHz</option>'; }).join('')
      + '</select></div>'
      + '<div class="light-row"><span class="light-label">Freq</span><input id="i2s-freq" class="range" type="range" min="110" max="2000" step="10" value="' + state.i2s.freq + '"><span id="i2s-freq-v" class="light-val" style="width:52px">' + state.i2s.freq + ' Hz</span></div>'
      + '<div class="light-row"><span class="light-label">Vol</span><input id="i2s-vol" class="range" type="range" min="0" max="100" value="' + state.i2s.vol + '"><span id="i2s-vol-v" class="light-val" style="width:52px">' + state.i2s.vol + '%</span></div>'
      + '<div class="i2s-wiring"><b>MAX98357A / PCM5102A Wiring (3.3 V logic):</b><br>'
      + 'BCLK → <b>' + esc(p.bclk) + '</b> · LRCLK (LRC/WS) → <b>' + esc(p.lrclk) + '</b> · DIN → <b>' + esc(p.dout) + '</b> · GND → GND<br>'
      + 'Uses <b>PIO1 SM0</b> (zero conflict with NeoPixel on PIO0). Rate limit: 150 ms.</div>'
      + '</div>';

    $('#i2s-toggle', host).addEventListener('click', function () { toggleI2s(!state.i2s.active); });
    $('#i2s-preset', host).addEventListener('change', function () { state.i2s.preset = +this.value; renderI2s(); });
    $('#i2s-wave', host).addEventListener('change', function () {
      state.i2s.wave = this.value;
      var wb = $('.i2s-wave-box', host);
      if (wb) wb.innerHTML = i2sWaveSvg(state.i2s.wave, state.i2s.freq, state.i2s.active);
    });
    $('#i2s-rate', host).addEventListener('change', function () { state.i2s.rate = +this.value; });
    $('#i2s-freq', host).addEventListener('input', function () {
      state.i2s.freq = +this.value;
      $('#i2s-freq-v', host).textContent = state.i2s.freq + ' Hz';
      var wb = $('.i2s-wave-box', host);
      if (wb) wb.innerHTML = i2sWaveSvg(state.i2s.wave, state.i2s.freq, state.i2s.active);
    });
    $('#i2s-vol', host).addEventListener('input', function () { state.i2s.vol = +this.value; $('#i2s-vol-v', host).textContent = state.i2s.vol + '%'; });
  }

  async function pollLivePins() {
    var activeInputs = PIN_ORDER.filter(function (n) { return state.pinCtrl[n] && state.pinCtrl[n].mode === 'in'; });
    if (!activeInputs.length || state.flashing) return;
    if (isAndroid && !state.serialOn) return;
    if (hasHost && state.boards.xiao && state.boards.xiao.some(function (d) { return d.kind === 'cdc'; })) {
      try {
        var r = await hostCall('pin_cmd', { action: 'poll' });
        if (r && r.ok && r.pins) {
          var changed = false;
          Object.keys(r.pins).forEach(function (n) {
            var info = r.pins[n];
            var pc = getPinState(n);
            if (info.mode === 'in' && pc.mode === 'in') {
              pc.inVal = info.val ? 1 : 0;
              pc.inMv = typeof info.mv === 'number' ? info.mv : -1;
              pushPinHist(n, pc.inMv >= 0 ? pc.inMv / 3300 : pc.inVal);
              changed = true;
            }
          });
          if (changed) { renderPins(); renderBoard(); }
        }
      } catch (e) {}
    } else {
      activeInputs.forEach(function (n) {
        var pc = getPinState(n);
        var isAdc = (n === 'D0' || n === 'D1' || n === 'D2' || n === 'D3');
        if (isAdc) {
          pc.inMv = Math.round((state.sim.adc[n] || 0) * 3300 / 4095);
          pc.inVal = pc.inMv >= 1650 ? 1 : 0;
          pushPinHist(n, pc.inMv / 3300);
        } else {
          pc.inMv = -1;
          pc.inVal = state.sim.inputs[n] ? 1 : 0;
          pushPinHist(n, pc.inVal);
        }
      });
      renderPins();
      renderBoard();
    }
  }
  function renderMemory() {
    var host = $('#tab-memory');
    if (!host) return;
    var m = state.mem;
    if (!m) { host.innerHTML = '<div style="color:var(--dim)">Run Simulate to inspect SRAM &amp; Flash layout.</div>'; return; }
    var ramPct = clamp((m.ram_used_kb / m.ram_total_kb) * 100, 0.5, 100);
    var flPct = clamp((m.flash_used_kb / m.flash_total_kb) * 100, 0.5, 100);
    var rows = (m.rows || []).map(function (r) {
      var c = r.accent === 'ice' ? 'color:var(--ice)' : r.accent === 'amber' ? 'color:var(--amber)' : '';
      return '<tr><td style="' + c + '">' + esc(r.region) + '</td><td>' + esc(r.range) + '</td><td style="text-align:right">' + esc(r.used) + '</td></tr>';
    }).join('');
    host.innerHTML = '<div class="meter-grid">'
      + '<div class="meter-card"><div class="meter-top"><span>SRAM</span><span style="color:var(--ice)">' + m.ram_used_kb.toFixed(1) + ' / ' + m.ram_total_kb + ' KB</span></div><div class="meter-track"><div class="meter-fill" style="width:' + ramPct.toFixed(1) + '%"></div></div></div>'
      + '<div class="meter-card"><div class="meter-top"><span>Flash</span><span>' + m.flash_used_kb.toFixed(1) + ' KB / 2 MB</span></div><div class="meter-track"><div class="meter-fill platinum" style="width:' + flPct.toFixed(1) + '%"></div></div></div>'
      + '</div><table class="data-table"><thead><tr><th>REGION</th><th>RANGE</th><th style="text-align:right">USED</th></tr></thead><tbody>' + rows + '</tbody></table>';
  }
  function renderStats() {
    var host = $('#tab-stats');
    if (!host) return;
    var s = state.stats;
    if (!s) { host.innerHTML = '<div style="color:var(--dim)">Run Simulate to view function budget &amp; bytecode stats.</div>'; return; }
    var pct = clamp((s.total_functions / s.budget) * 100, 1, 100);
    var uses = (s.uses || []).length ? '<div style="margin-top:10px;display:flex;flex-wrap:wrap;gap:5px;">' + s.uses.map(function (u) { return '<span class="tag ice">use ' + esc(u) + '</span>'; }).join('') + '</div>' : '';
    host.innerHTML = '<div class="meter-card"><div class="meter-top"><span>Function Budget</span><span style="color:' + (pct > 85 ? 'var(--amber)' : 'var(--ice)') + '">' + s.total_functions + ' / ' + s.budget + '</span></div>'
      + '<div class="meter-track"><div class="meter-fill' + (pct > 85 ? ' amber' : '') + '" style="width:' + pct.toFixed(1) + '%"></div></div></div>'
      + '<div class="stat-grid">'
      + '<div class="stat-cell"><span class="stat-k">Built-in API</span><span class="stat-v">' + s.api_functions + '</span></div>'
      + '<div class="stat-cell"><span class="stat-k">Fog Crafts</span><span class="stat-v">' + s.fog_functions_used + '</span></div>'
      + '<div class="stat-cell"><span class="stat-k">User Crafts</span><span class="stat-v">' + s.program_crafts + '</span></div>'
      + '<div class="stat-cell"><span class="stat-k">Entry Blocks</span><span class="stat-v">' + s.entries + '</span></div>'
      + '<div class="stat-cell"><span class="stat-k">VM Functions</span><span class="stat-v">' + s.vm_functions + '</span></div>'
      + '<div class="stat-cell"><span class="stat-k">Globals</span><span class="stat-v">' + s.globals + ' / 48</span></div>'
      + '<div class="stat-cell"><span class="stat-k">Code Bytes</span><span class="stat-v">' + s.code_bytes + ' B</span></div>'
      + '<div class="stat-cell"><span class="stat-k">String Data</span><span class="stat-v">' + s.data_bytes + ' / 768 B</span></div>'
      + '</div>' + uses;
  }
  function renderSim() {
    var host = $('#tab-sim');
    if (!host || host.dataset.ready === '1') return;
    host.dataset.ready = '1';
    var adcRows = ['D0', 'D1', 'D2', 'D3'].map(function (p) {
      var v = state.sim.adc[p];
      var mv = Math.round(v * 3300 / 4095);
      return '<div class="light-row" style="margin-bottom:5px;"><span class="light-label">' + p + '</span>'
        + '<input class="range" type="range" min="0" max="4095" value="' + v + '" data-sim-adc="' + p + '">'
        + '<span class="light-val" id="sim-adc-' + p + '" style="width:78px;">' + v + ' (' + mv + 'mV)</span></div>';
    }).join('');
    var digBtns = ['D0', 'D1', 'D2', 'D3', 'D4', 'D5'].map(function (p) {
      return '<button type="button" class="sim-pin-btn" data-sim-in="' + p + '">' + p + ': LOW</button>';
    }).join('');
    host.innerHTML = '<div class="sim-group"><div class="sim-title"><span>ANALOG INPUTS (12-BIT ADC)</span><span>0..4095</span></div>' + adcRows + '</div>'
      + '<div class="sim-group"><div class="sim-title"><span>DIGITAL INPUTS (read / grab)</span><span>TOGGLE</span></div><div class="sim-toggle-grid">' + digBtns + '</div></div>'
      + '<div class="sim-group"><div class="sim-title"><span>RP2040 DIE TEMP (temp / fever)</span><span id="sim-temp-v">' + state.sim.temp + '°C</span></div>'
      + '<input class="range" type="range" min="0" max="75" value="' + state.sim.temp + '" id="sim-temp" style="width:100%;"></div>'
      + '<div class="sim-group"><div class="sim-title"><span>I2C MCP9808 (0x18 · Thermo Fog)</span><label class="row gap-1" style="cursor:pointer;"><input type="checkbox" id="sim-mc-en" checked> Enabled</label></div>'
      + '<div class="light-row"><span class="light-label">Temp</span><input class="range" type="range" min="-20" max="80" step="0.5" value="25.5" id="sim-mc-temp"><span class="light-val" id="sim-mc-v" style="width:48px;">25.5°C</span></div></div>'
      + '<div class="sim-group"><div class="sim-title"><span>UART RX QUEUE (uartget)</span></div>'
      + '<div class="light-row"><input id="sim-uart" class="s6-select" style="flex:1" placeholder="Queued bytes e.g. hello"><button type="button" class="btn primary" style="height:28px" id="sim-rerun">Apply &amp; Run</button></div></div>';

    $$('[data-sim-adc]', host).forEach(function (r) {
      r.addEventListener('input', function () {
        var p = r.getAttribute('data-sim-adc'), v = +r.value;
        state.sim.adc[p] = v;
        $('#sim-adc-' + p).textContent = v + ' (' + Math.round(v * 3300 / 4095) + 'mV)';
      });
    });
    $$('[data-sim-in]', host).forEach(function (b) {
      b.addEventListener('click', function () {
        var p = b.getAttribute('data-sim-in');
        state.sim.inputs[p] = !state.sim.inputs[p];
        b.classList.toggle('high', state.sim.inputs[p]);
        b.textContent = p + ': ' + (state.sim.inputs[p] ? 'HIGH' : 'LOW');
      });
    });
    $('#sim-temp').addEventListener('input', function () { state.sim.temp = +this.value; $('#sim-temp-v').textContent = state.sim.temp + '°C'; });
    $('#sim-mc-en').addEventListener('change', function () { state.sim.mcp9808.enabled = this.checked; });
    $('#sim-mc-temp').addEventListener('input', function () { state.sim.mcp9808.temp = +this.value; $('#sim-mc-v').textContent = state.sim.mcp9808.temp + '°C'; });
    $('#sim-uart').addEventListener('input', function () { state.sim.uart = this.value; });
    $('#sim-rerun').addEventListener('click', function () { runSim(true); });
  }

  function activateTab(tab) {
    $$('.tab').forEach(function (t) {
      var on = t.getAttribute('data-tab') === tab;
      t.classList.toggle('active', on);
      t.setAttribute('aria-selected', on ? 'true' : 'false');
    });
    $$('.tab-panel').forEach(function (p) { p.classList.toggle('active', p.id === 'tab-' + tab); });
  }
  function setMobileView(v) {
    $('#app').setAttribute('data-view', v);
    $$('.mob-btn[data-mview]').forEach(function (b) { b.classList.toggle('active', b.getAttribute('data-mview') === v); });
    if (v === 'lights') activateTab('lights');
  }

  // ------------------------------------------------------------------ Examples & Fogs Explorer (100% embedded)
  function renderExplorer() {
    var exHost = $('#example-list'), fogHost = $('#fog-list');
    if (exHost) {
      $('#ex-count').textContent = state.examples.length;
      exHost.innerHTML = state.examples.map(function (ex, idx) {
        var act = state.name === ex.file;
        return '<button type="button" class="exp-item' + (act ? ' active' : '') + '" data-ex="' + idx + '" title="' + esc(ex.desc) + '">'
          + '<span class="exp-name">' + esc(ex.file) + '</span><span class="exp-tag">' + esc(ex.tag) + '</span></button>';
      }).join('');
      $$('[data-ex]', exHost).forEach(function (b) {
        b.addEventListener('click', function () {
          var ex = state.examples[+b.getAttribute('data-ex')];
          if (ex) loadExample(ex);
        });
      });
    }
    if (fogHost) {
      $('#fog-count').textContent = state.fogs.length;
      fogHost.innerHTML = state.fogs.map(function (f, idx) {
        return '<button type="button" class="exp-item" data-fog="' + idx + '" title="' + esc(f.desc) + '">'
          + '<span class="exp-name">' + esc(f.name) + '.fog</span><span class="exp-tag">' + f.crafts + '</span></button>';
      }).join('');
      $$('[data-fog]', fogHost).forEach(function (b) {
        b.addEventListener('click', function () {
          var f = state.fogs[+b.getAttribute('data-fog')];
          if (f) showFogModal(f);
        });
      });
    }
  }
  function loadExample(ex) {
    setCode(ex.content, ex.file, null);
    renderExplorer();
    logLine('[example] loaded ' + ex.file + ' — ' + ex.title, 'sys');
    if (window.innerWidth <= 900) setMobileView('code');
    if (hasHost) runSim(false);
  }
  function showFogModal(f) {
    openModal({
      title: 'Fog · ' + f.name,
      sub: (f.builtin ? 'embedded built-in library' : 'embedded / project library') + ' · ' + f.crafts + ' craft(s)',
      body: '<p>' + esc(f.desc) + '</p><pre class="m-pre">' + esc(f.source) + '</pre>',
      wide: true,
      actions: [
        { label: 'Insert use ' + f.name, primary: true, onClick: function () { insertText('use ' + f.name + '\n'); } },
        { label: 'Close' }
      ]
    });
  }
  function openFilesSheet() {
    var body = document.createElement('div');
    body.innerHTML = '<div class="exp-label" style="padding:0 0 6px;">EXAMPLES (BUILT-IN)</div><div class="m-list" style="margin-bottom:14px;">'
      + state.examples.map(function (ex, i) {
        return '<button type="button" class="m-row clickable" data-mex="' + i + '"><span class="m-sig">' + esc(ex.file) + ' <span class="tag ice" style="margin-left:6px;">' + esc(ex.tag) + '</span></span><span class="m-doc">' + esc(ex.desc) + '</span></button>';
      }).join('') + '</div><div class="exp-label" style="padding:0 0 6px;">FOG LIBRARIES (BUILT-IN)</div><div class="m-list">'
      + state.fogs.map(function (f, i) {
        return '<button type="button" class="m-row clickable" data-mfog="' + i + '"><span class="m-sig">use ' + esc(f.name) + '</span><span class="m-doc">' + esc(f.desc) + '</span></button>';
      }).join('') + '</div>';
    openModal({ title: 'Examples & Fogs', sub: 'all bundled offline inside app', body: body, wide: true, actions: [{ label: 'Close', primary: true }] });
    $$('[data-mex]', body).forEach(function (b) {
      b.addEventListener('click', function () { closeModal(); loadExample(state.examples[+b.getAttribute('data-mex')]); });
    });
    $$('[data-mfog]', body).forEach(function (b) {
      b.addEventListener('click', function () { showFogModal(state.fogs[+b.getAttribute('data-mfog')]); });
    });
  }

  // ------------------------------------------------------------------ Actions: Run, Build, Flash, Files
  async function runSim(focusConsole) {
    if (!codeEl) return false;
    checkSeq++; // cancel older silent checks
    state.running = true;
    setExec('run', 'SIMULATING');
    if (!hasHost) {
      state.running = false;
      logLine('[preview] simulation needs the desktop or Android app host.', 'warn');
      setExec('', 'PREVIEW');
      return false;
    }
    try {
      var r = await hostCall('run', { content: codeEl.value, name: state.name, cycles: 2, sim: state.sim });
      if (r.errors && r.errors.length) {
        state.errors = r.errors;
        state.runtimeError = '';
        state.errLine = (r.errors[0] && r.errors[0].line) || 0;
        setDiags(r.errors);
        renderEditor(false);
        r.errors.forEach(function (d) { logLine('[compile] line ' + d.line + ':' + d.col + ' ' + d.msg, 'err'); });
        setExec('err', 'ERROR · ' + r.errors.length);
        return false;
      }
      if (r.error) {
        state.errors = [{ line: 0, col: 0, msg: r.error }];
        state.runtimeError = '';
        state.errLine = 0;
        setDiags(state.errors);
        renderEditor(false);
        logLine('[run] ' + r.error, 'err');
        setExec('err', 'ERROR');
        return false;
      }
      state.errors = [];
      state.runtimeError = r.runtime_error || '';
      state.errLine = r.error_line || 0;
      if (r.runtime_error) setDiags([{ line: r.error_line || 0, col: 0, msg: r.runtime_error }]);
      else setDiags([]);
      renderEditor(false);
      var lines = String(r.log || '').replace(/\r\n/g, '\n').replace(/\n+$/, '').split('\n');
      if (lines.length === 1 && lines[0] === '') lines = [];
      lines.forEach(function (l) {
        var kind = l.indexOf('[hw]') === 0 ? 'hw' : l.toLowerCase().indexOf('error') >= 0 ? 'err' : l.indexOf('S6F0M') === 0 ? 'sys' : 'out';
        logLine(l, kind);
      });
      if (r.runtime_error) logLine(r.runtime_error, 'err');
      state.pins = r.pins || [];
      if (r.lights) {
        state.lights = { rgb: r.lights.rgb || { r: 0, g: 0, b: 0 }, neo: r.lights.neo || { r: 0, g: 0, b: 0 } };
        state.lightOverride = false;
        var cur = currentTargetRgb(), hsv = rgbToHsv(cur[0], cur[1], cur[2]);
        state.lightHue = hsv.h; state.lightSat = hsv.s; state.lightBright = hsv.v;
      }
      state.mem = r.memory;
      state.stats = r.stats;
      if ($('#fn-budget-chip') && r.stats) $('#fn-budget-chip').textContent = r.stats.total_functions + ' / ' + r.stats.budget + ' fn';
      if ($('#mod-size-chip')) $('#mod-size-chip').textContent = r.module_bytes + ' B';
      renderBoard(); renderLights(); renderPins(); renderMemory(); renderStats();
      selectPin(state.selectedPin);
      logLine('[sim] ' + r.cycles + ' Pool pass(es) · ' + r.stats.total_functions + '/200 fn · ' + r.module_bytes + ' B module · ' + r.memory.ram_used_kb.toFixed(1) + ' KB RAM', r.runtime_error ? 'warn' : 'ok');
      setExec(r.runtime_error ? 'err' : 'ok', r.runtime_error ? 'RUNTIME ERR' : 'OK');
      if (focusConsole && window.innerWidth <= 900) setMobileView('console');
      return !r.runtime_error;
    } catch (e) {
      logLine('[run] ' + e.message, 'err');
      setExec('err', 'ERROR');
      return false;
    } finally {
      state.running = false;
      syncFlashGuard();
    }
  }

  async function doBuild() {
    if (!hasHost || state.building) return;
    state.building = true;
    syncFlashGuard();
    setExec('run', 'BUILDING');
    try {
      var r = await hostCall('build', { content: codeEl.value, name: state.name });
      if (!r || r.canceled) { setExec('', 'READY'); return; }
      if (r.errors && r.errors.length) {
        state.errors = r.errors;
        state.runtimeError = '';
        state.errLine = (r.errors[0] && r.errors[0].line) || 0;
        setDiags(r.errors); renderEditor(false);
        r.errors.forEach(function (d) { logLine('[compile] line ' + d.line + ':' + d.col + ' ' + d.msg, 'err'); });
        setExec('err', 'ERROR');
        toast('Build blocked — fix ' + r.errors.length + ' error(s)', 'err');
        return;
      }
      if (r.error) { logLine('[build] ' + r.error, 'err'); setExec('err', 'ERROR'); toast('Build failed', 'err'); return; }
      logLine('[build] UF2 written: ' + r.path + ' (' + r.bytes + ' B, ' + r.blocks + ' blocks)', 'ok');
      toast('UF2 built (' + Math.round(r.bytes / 1024) + ' KB)', 'ok');
      setExec('ok', 'BUILT');
    } catch (e) {
      logLine('[build] ' + e.message, 'err');
      setExec('err', 'ERROR');
      toast('Build failed: ' + e.message, 'err');
    } finally {
      state.building = false;
      syncFlashGuard();
    }
  }

  async function flashToBoard() {
    if (state.flashing) return;
    if (state.hasError) {
      toast('Fix error(s) before flashing', 'err');
      if (state.errLine) jumpToLine(state.errLine);
      return;
    }
    if (!hasHost) {
      toast('Flashing requires the desktop or Android app', 'warn');
      return;
    }
    // Switch triangle icon -> circling spinner immediately until done.
    state.flashing = true;
    syncFlashGuard();
    setExec('run', 'CHECKING');
    try {
      var ok = await runSim(false);
      if (!ok) {
        toast('Flash blocked — fix error(s) first', 'err');
        if (state.errLine) jumpToLine(state.errLine);
        return;
      }
      if (isAndroid) {
        logLine('[flash] Android cannot mount RPI-RP2; use UF2 to save the firmware file and copy from a computer, or open Wipe for PICOBOOT erase.', 'sys');
        toast('Use UF2 button on Android to export firmware', 'warn', 3200);
        return;
      }
      setExec('run', 'FLASHING');
      logLine('[flash] building UF2 → 1200-baud touch → wait RPI-RP2 → copy…', 'sys');
      if (state.serialOn) { state.serialOn = false; updateConnUI(); }
      var r = await hostCall('flash', { content: codeEl.value, name: state.name });
      if (r.errors && r.errors.length) {
        state.errors = r.errors;
        state.runtimeError = '';
        state.errLine = (r.errors[0] && r.errors[0].line) || 0;
        setDiags(r.errors); renderEditor(false);
        setExec('err', 'ERROR');
        toast('Flash blocked — fix error(s)', 'err');
        return;
      }
      if (r.error) {
        logLine('[flash] ' + r.error, 'err');
        if (r.built) logLine('[flash] saved UF2 at ' + r.built, 'hw');
        setExec('err', 'FLASH FAIL');
        toast('Flash failed — see Console', 'err', 3600);
        return;
      }
      if (r.ok && r.flashed) {
        logLine('[flash] flashed ' + r.bytes + ' B → ' + r.dest + (r.touched ? ' (1200-baud touch ' + r.touched + ')' : ' (RPI-RP2 ready)'), 'ok');
        setExec('ok', 'FLASHED');
        toast('Flashed ' + Math.round(r.bytes / 1024) + ' KB to XIAO RP2040', 'ok', 3200);
        setTimeout(function () { refreshBoards(false); }, 2200);
      }
    } catch (e) {
      logLine('[flash] ' + e.message, 'err');
      setExec('err', 'ERROR');
      toast('Flash error: ' + e.message, 'err', 3600);
    } finally {
      state.flashing = false;
      syncFlashGuard();
    }
  }

  function doNew() {
    setCode('Setup {\n  println("S6F0M on XIAO RP2040")\n  neo(0, 200, 255)\n}\n\nForever {\n  blinkled(1, 200, 800)\n}\n', 'untitled.mfbs', null);
    renderExplorer();
    scheduleAutosave();
    scheduleCheck();
    logLine('[file] new untitled.mfbs', 'sys');
  }
  async function doOpen() {
    if (!hasHost) return;
    try {
      var r = await hostCall('open', {});
      if (!r || r.canceled) return;
      if (r.error) { logLine('[open] ' + r.error, 'err'); return; }
      setCode(r.content, r.name, r.path);
      renderExplorer();
      logLine('[file] opened ' + r.path, 'sys');
      scheduleCheck();
    } catch (e) { logLine('[open] ' + e.message, 'err'); }
  }
  async function doSave(saveAs) {
    if (!hasHost) return;
    try {
      var r = await hostCall('save', { content: codeEl.value, name: state.name, saveAs: !!saveAs });
      if (!r || r.canceled) return;
      if (r.error) { logLine('[save] ' + r.error, 'err'); return; }
      state.name = r.name; state.path = r.path; state.dirty = false;
      renderEditor(false);
      logLine('[file] saved ' + r.path, 'ok');
      toast('Saved ' + r.name, 'ok', 1800);
    } catch (e) { logLine('[save] ' + e.message, 'err'); }
  }
  async function doSaveLogs() {
    var content = state.logs.map(function (e) { return (state.logTs ? '[' + e.ts + '] ' : '') + e.text; }).join('\n');
    if (!hasHost) return;
    try {
      var r = await hostCall('save_logs', { content: content, name: state.name.replace(/\.[^.]+$/, '') + '.log' });
      if (r && r.path) { logLine('[logs] exported to ' + r.path, 'ok'); toast('Exported log file', 'ok', 1800); }
    } catch (e) { logLine('[logs] ' + e.message, 'err'); }
  }

  // ------------------------------------------------------------------ Boards, Serial & Wipe
  function updateConnUI() {
    var pill = $('#conn-pill'), txt = $('#conn-text'), qb = $('#btn-serial-quick'), ql = $('#serial-quick-lbl');
    pill.className = 'conn-pill';
    if (state.serialOn) {
      pill.classList.add('is-serial');
      txt.textContent = 'CDC · ' + (state.serialPort || '115200');
      if (qb) qb.classList.add('active-ser');
      if (ql) ql.textContent = 'Disconnect';
      return;
    }
    if (qb) qb.classList.remove('active-ser');
    if (ql) ql.textContent = 'Serial';
    if (state.boards.xiao && state.boards.xiao.length) {
      var d = state.boards.xiao[0];
      if (d.kind === 'bootsel') { pill.classList.add('is-boot'); txt.textContent = 'BOOTSEL · RPI-RP2'; }
      else { pill.classList.add('is-xiao'); txt.textContent = 'XIAO · ' + (d.path || 'USB'); }
    } else {
      txt.textContent = 'No XIAO found';
    }
  }
  var boardRefreshBusy = false;
  async function refreshBoards(show) {
    if (!hasHost || boardRefreshBusy) return;
    boardRefreshBusy = true;
    $('#conn-pill').classList.add('is-busy');
    try {
      state.boards = await hostCall('list_boards', {});
    } catch (e) {}
    boardRefreshBusy = false;
    updateConnUI();
    if (show) showBoardsModal();
  }
  function deviceListHtml(list, empty) {
    if (!list || !list.length) return '<div class="m-note">' + esc(empty) + '</div>';
    return '<div class="m-list">' + list.map(function (d) {
      var tag = d.kind === 'bootsel' ? '<span class="tag amber">BOOTSEL</span>' : d.kind === 'cdc' ? '<span class="tag ice">SERIAL</span>' : '<span class="tag">USB</span>';
      return '<div class="m-row"><div class="row" style="justify-content:space-between;"><span class="m-sig">' + esc(d.name || d.product || 'USB') + '</span>' + tag + '</div>'
        + '<span class="m-doc">' + esc([d.vid ? 'VID ' + d.vid : '', d.pid ? 'PID ' + d.pid : '', d.path || '', d.manufacturer || ''].filter(Boolean).join(' · ')) + '</span></div>';
    }).join('') + '</div>';
  }
  function showBoardsModal() {
    var html = '<p>XIAO RP2040 boards are scanned automatically across USB and CDC ACM ports.</p>'
      + '<div class="exp-label" style="padding:4px 0 6px;">XIAO RP2040</div>'
      + deviceListHtml(state.boards.xiao, 'No XIAO detected. Check cable or hold BOOT while plugging USB.')
      + '<div class="exp-label" style="padding:12px 0 6px;">ALL USB DEVICES</div>'
      + deviceListHtml(state.boards.all, 'No USB devices reported.');
    openModal({
      title: 'Boards & USB', sub: 'xiao rp2040 · auto scan', body: html, wide: true,
      actions: [
        { label: 'Refresh', onClick: function () { setTimeout(function () { refreshBoards(true); }, 100); } },
        { label: 'Serial Monitor', onClick: function () { setTimeout(showSerialModal, 120); } },
        { label: 'Close', primary: true }
      ]
    });
  }
  async function toggleQuickSerial() {
    if (state.serialOn) { await disconnectSerial(); return; }
    await refreshBoards(false);
    var cdc = (state.boards.xiao || []).filter(function (d) { return d.kind === 'cdc' && d.path; });
    if (cdc.length === 1) {
      try { await connectSerial(cdc[0].path); } catch (e) { logLine('[serial] ' + e.message, 'err'); }
    } else showSerialModal();
  }
  function showSerialModal() {
    var cdc = (state.boards.xiao || []).filter(function (d) { return d.kind === 'cdc' && d.path; });
    var html = '<p>S6F0M firmware exposes USB CDC <code>2e8a:000a</code> at 115200 8N1 (mirrored to UART0 on D6/TX, D7/RX). Live Lights control uses <code>@s6 light</code> and <code>@s6 run</code> over this link.</p>';
    if (state.serialOn) html += '<div class="m-note ok">Connected to ' + esc(state.serialPort) + '. Incoming lines stream into the Console.</div>';
    if (!cdc.length) html += '<div class="m-note">No XIAO serial port found. Plug in the board and refresh.</div>';
    else html += '<div class="m-list">' + cdc.map(function (d) {
      return '<div class="m-row" style="flex-direction:row;align-items:center;justify-content:space-between;gap:10px;"><div><div class="m-sig">' + esc(d.path) + '</div><div class="m-doc">' + esc(d.product || 'XIAO RP2040') + ' · 115200 8N1</div></div>'
        + '<button type="button" class="btn primary" style="height:28px" data-conn="' + esc(d.path) + '">Connect</button></div>';
    }).join('') + '</div>';
    var box = openModal({
      title: 'Serial Monitor', sub: 'usb cdc · 115200 8n1', body: html, wide: true,
      actions: [
        { label: 'Refresh', onClick: function () { setTimeout(function () { refreshBoards(false).then(showSerialModal); }, 100); } },
        { label: 'Disconnect', danger: true, onClick: function () { disconnectSerial(); } },
        { label: 'Close', primary: true }
      ]
    });
    $$('[data-conn]', box).forEach(function (b) {
      b.addEventListener('click', async function () {
        try { await connectSerial(b.getAttribute('data-conn')); closeModal(); }
        catch (e) { logLine('[serial] ' + e.message, 'err'); }
      });
    });
  }
  async function connectSerial(path) {
    var r = await hostCall('serial_connect', { path: path, baud: 115200 });
    if (!r || !r.ok) throw new Error((r && r.error) || 'cannot open serial port');
    state.serialOn = true;
    state.serialPort = path;
    updateConnUI();
    logLine('[serial] connected ' + path + ' @ 115200 8N1', 'ok');
    toast('Connected to ' + path, 'ok', 1800);
    pollSerial();
  }
  async function disconnectSerial() {
    if (!state.serialOn) return;
    state.serialOn = false;
    state.serialPort = '';
    updateConnUI();
    try { await hostCall('serial_disconnect', {}); } catch (e) {}
    logLine('[serial] disconnected', 'warn');
    toast('Serial disconnected', 'warn', 1600);
  }
  async function pollSerial() {
    if (!state.serialOn || !hasHost) return;
    try {
      var r = await hostCall('serial_poll', {});
      if (r && r.lines) r.lines.forEach(function (l) { logLine(l, l.indexOf('[s6f0m]') === 0 ? 'sys' : 'out'); });
      if (!r || !r.connected) {
        state.serialOn = false; state.serialPort = ''; updateConnUI();
        logLine('[serial] device disconnected', 'warn');
        return;
      }
    } catch (e) {
      state.serialOn = false; state.serialPort = ''; updateConnUI();
      logLine('[serial] read error: ' + e.message, 'err');
      return;
    }
    if (state.serialOn) setTimeout(pollSerial, 220);
  }
  function showWipeModal() {
    var cdc = (state.boards.xiao || []).filter(function (d) { return d.kind === 'cdc' && d.path; });
    var boot = (state.boards.xiao || []).some(function (d) { return d.kind === 'bootsel'; });
    var body = '<p>' + (isAndroid
      ? 'Android erases the full 2 MB RP2040 flash over PICOBOOT and leaves the board in BOOTSEL.'
      : 'Put the XIAO into BOOTSEL via 1200-baud touch, then copy any <code>.uf2</code> image to the <code>RPI-RP2</code> drive.') + '</p>';
    if (boot) body += '<div class="m-note ok">BOOTSEL device detected.</div>';
    if (cdc.length) {
      body += '<div class="m-list">' + cdc.map(function (d) {
        return '<div class="m-row" style="flex-direction:row;align-items:center;justify-content:space-between;"><div><div class="m-sig">' + esc(d.path) + '</div><div class="m-doc">' + (isAndroid ? '1200-baud + PICOBOOT 2 MB erase' : 'Send 1200-baud BOOTSEL touch') + '</div></div>'
          + '<button type="button" class="btn danger" style="height:28px" data-wipe="' + esc(d.path) + '">' + (isAndroid ? 'Wipe 2 MB' : 'BOOTSEL') + '</button></div>';
      }).join('') + '</div>';
    } else if (!boot) {
      body += '<div class="m-note">No XIAO serial port found. Hold BOOT while plugging USB.</div>';
    }
    var actions = [];
    if (!isAndroid) {
      actions.push({ label: 'Copy UF2 to RPI-RP2', primary: true, onClick: async function () {
        var r = await hostCall('bootsel_flash', {});
        if (r && r.error) logLine('[wipe] ' + r.error, 'err');
        else if (r && r.mount) { logLine('[wipe] copied ' + r.bytes + ' B to ' + r.mount, 'ok'); toast('UF2 copied to RPI-RP2', 'ok'); }
      }});
    } else if (boot) {
      actions.push({ label: 'Erase BOOTSEL Flash', danger: true, onClick: function () { runWipe(''); } });
    }
    actions.push({ label: 'Close' });
    var box = openModal({ title: 'Wipe / BOOTSEL', sub: 'flash erase & recovery', body: body, actions: actions });
    function runWipe(path) {
      logLine('[wipe] starting…', 'warn');
      hostCall('wipe', { path: path }).then(function (r) {
        logLine('[wipe] ' + ((r && (r.message || r.error)) || 'done'), (r && r.ok) ? 'ok' : 'err');
        setTimeout(function () { refreshBoards(false); }, 900);
      }).catch(function (e) { logLine('[wipe] ' + e.message, 'err'); });
    }
    $$('[data-wipe]', box).forEach(function (b) {
      b.addEventListener('click', function () { runWipe(b.getAttribute('data-wipe')); closeModal(); });
    });
  }

  // ------------------------------------------------------------------ Converter, Snippets, Functions, Docs (100% Integrated)
  function openConvertModal() {
    var html = '<p>Convert Arduino/C++ files (<code>.cpp</code>, <code>.h</code>, <code>.ino</code>) into S6F0M Fogs or sketches.</p>'
      + '<div class="m-grid2">'
      + '<button type="button" class="m-card" id="cv-file"><span class="m-card-t">Convert file</span><span class="m-card-d">Pick a .cpp, .h, or .ino file.</span></button>'
      + (isAndroid ? '' : '<button type="button" class="m-card" id="cv-dir"><span class="m-card-t">Convert folder</span><span class="m-card-d">Pick a library or sketch directory.</span></button>')
      + '</div>';
    var box = openModal({ title: 'Convert Arduino / C++', sub: 'c++ subset -> s6f0m fog', body: html, actions: [{ label: 'Close', primary: true }] });
    $('#cv-file', box).addEventListener('click', function () {
      hostCall('convert', { mode: 'file' }).then(function (r) { if (r && !r.canceled) showConvertResult(r); });
    });
    var d = $('#cv-dir', box);
    if (d) d.addEventListener('click', function () {
      hostCall('convert', { mode: 'folder' }).then(function (r) { if (r && !r.canceled) showConvertResult(r); });
    });
  }
  function showConvertResult(r) {
    if (r.error) { openModal({ title: 'Convert Error', body: '<div class="m-note err">' + esc(r.error) + '</div>' }); return; }
    var warn = (r.warnings && r.warnings.length) ? '<div class="m-note">' + esc(r.warnings.join(' · ')) + '</div>' : '';
    var actions = [{ label: 'Insert in editor', onClick: function () { setCode(r.source, r.is_sketch ? 'sketch.mfbs' : r.fog_name + '.mfbs', null); scheduleCheck(); } }];
    if (!r.is_sketch) actions.push({ label: 'Save Fog', primary: true, onClick: function () {
      hostCall('save_fog', { name: r.fog_name, source: r.source }).then(function (sr) {
        if (sr && sr.path) { logLine('[convert] saved ' + sr.path, 'ok'); loadCatalog(); }
        else if (sr && sr.error) logLine('[convert] ' + sr.error, 'err');
      });
    }});
    actions.push({ label: 'Close' });
    openModal({ title: r.is_sketch ? 'Converted Sketch' : 'Converted Fog · ' + r.fog_name, sub: (r.converted || []).length + ' craft(s)', body: warn + '<pre class="m-pre">' + esc(r.source) + '</pre>', wide: true, actions: actions });
  }

  var SNIPPETS = [
    ['Quick NeoPixel + RGB', 'Light both onboard LEDs in 2 easy lines.', 'Setup {\n  neo(0, 255, 180)\n  rgb(80, 0, 100)\n}\n\nForever {\n  sleep(1000)\n}\n'],
    ['Blink Blue LED', 'One-call heartbeat on onboard LEDB (GPIO25).', 'Forever {\n  blinkled(2, 150, 150)\n  sleep(700)\n}\n'],
    ['PWM Fade on D0', 'Ramp D0 brightness up and down smoothly.', 'Forever {\n  fade(D0, 0, 100, 800)\n  fade(D0, 100, 0, 800)\n}\n'],
    ['Read Button on D0', 'Pull-up button controlling onboard RGB.', 'Setup {\n  mode(D0, pullup)\n}\n\nForever {\n  if read(D0) == 0 {\n    rgb(0, 100, 0)\n  } else {\n    rgboff()\n  }\n  sleep(30)\n}\n'],
    ['ADC Voltage Reader', 'Read A0/D0 raw ADC + millivolts.', 'Forever {\n  let raw = adc(D0)\n  let millivolts = mv(D0)\n  println("ADC:", raw, "mV:", millivolts)\n  pwm(LEDB, raw * 100 / 4095)\n  sleep(250)\n}\n'],
    ['RP2040 Die Temp', 'Read internal silicon temperature sensor.', 'Forever {\n  println("Temp:", temp(), "C")\n  sleep(1000)\n}\n'],
    ['I2C Bus Scanner', 'Scan D4/D5 for connected I2C devices.', 'Setup {\n  i2cinit(D4, D5, 100k)\n  println("Devices:", i2cscan())\n}\n\nForever {\n  sleep(2000)\n}\n'],
    ['MCP9808 Thermo Fog', 'Read external temperature sensor at 0x18.', 'use Thermo\n\nSetup {\n  wire(D4, D5, 100k)\n  begin()\n}\n\nForever {\n  println("MCP9808:", readtempc(), "C")\n  sleep(1000)\n}\n'],
    ['NPXLM Rainbow', 'Smooth hue rainbows on NeoPixel & RGB.', 'use Npxlm\n\nForever {\n  pxlrgb(5, 2)\n  pwmrgb(5, 2)\n}\n'],
    ['Custom Craft Helper', 'Reusable function with parameter & return.', 'fn double(x) {\n  return x * 2\n}\n\nSetup {\n  println("double(21) =", double(21))\n}\n\nForever {\n  sleep(1000)\n}\n']
  ];
  function showSnippetsModal() {
    var body = document.createElement('div');
    body.innerHTML = '<div class="m-grid2">' + SNIPPETS.map(function (s, i) {
      return '<button type="button" class="m-card" data-snp="' + i + '"><span class="m-card-t">' + esc(s[0]) + '</span><span class="m-card-d">' + esc(s[1]) + '</span></button>';
    }).join('') + '</div>';
    var box = openModal({ title: 'Quick Code Snippets', sub: '1-click templates · replaces or inserts code', body: body, wide: true, actions: [{ label: 'Close' }] });
    $$('[data-snp]', box).forEach(function (b) {
      b.addEventListener('click', function () {
        var s = SNIPPETS[+b.getAttribute('data-snp')];
        if (!s) return;
        setCode(s[2], state.name, state.path);
        toast('Loaded snippet: ' + s[0], 'ok', 1800);
        closeModal();
        if (hasHost) runSim(false);
      });
    });
  }

  var FN_GROUPS = {
    Easy: [
      ['neo(r, g, b)', '1-line onboard NeoPixel (0..255). Auto-powers NEOPWR.', 'neo(0, 255, 180)'],
      ['neooff()', 'Safely clear & turn off onboard NeoPixel.', 'neooff()'],
      ['rgb(r, g, b)', 'Onboard PWM RGB LED (0..100%). Alias for tint.', 'rgb(80, 0, 100)'],
      ['rgboff()', 'Turn off onboard PWM RGB LED.', 'rgboff()'],
      ['blinkled(n, on, off)', 'Blink onboard blue LEDB (GPIO25) n times.', 'blinkled(3, 150, 150)'],
      ['on(pin) / off(pin)', 'Auto-drive pin HIGH / LOW.', 'on(D0)'],
      ['println(...) / log(...)', 'Aliases for yell() console print.', 'println('],
      ['sleep(ms) / wait(ms) / delay(ms)', 'Aliases for rest(ms).', 'sleep('],
      ['millis() / ms() / micros() / us()', 'Aliases for tick() / mote().', 'millis()'],
      ['Setup { } / Forever { }', 'Aliases for State { } / Pool { }.', 'Setup {\n  \n}\n\nForever {\n  \n}'],
      ['let x = 0 / fn name() { }', 'Aliases for hold / craft.', 'let '],
      ['if / elif / otherwise', 'Branching with && || !.', 'if '],
      ['repeat n as i { }', 'Loop n times (alias for ring).', 'repeat ']
    ],
    GPIO: [
      ['knot(pin, mode) / mode(pin, mode)', 'Set mode: look/input, drive/output, rise/pullup, fall/pulldown.', 'mode('],
      ['lume(pin, on) / write(pin, on)', 'Digital write (logical on active-LOW LEDs).', 'write('],
      ['grab(pin) / read(pin)', 'Digital read (0 or 1).', 'read('],
      ['flip(pin) / toggle(pin)', 'Toggle output pin (reclaims from PWM).', 'toggle('],
      ['blink(pin, n, on, off)', 'Blocking blink sequence.', 'blink(']
    ],
    PWM: [
      ['glow(pin, pct) / pwm(pin, pct)', '1 kHz hardware PWM 0..100%.', 'pwm('],
      ['dim(pin)', 'Set PWM pin to 0%.', 'dim('],
      ['fade(pin, a, b, ms)', 'Blocking PWM ramp.', 'fade('],
      ['tint(r, g, b) / rgb(r, g, b)', 'Onboard RGB LED 0..100%.', 'rgb(']
    ],
    Analog: [
      ['sense(pin) / adc(pin)', '12-bit ADC 0..4095 on D0..D3.', 'adc('],
      ['volt(pin) / mv(pin) / voltage(pin)', 'ADC millivolts 0..3300.', 'mv('],
      ['fever() / temp() / celsius()', 'RP2040 die temp (°C).', 'temp()'],
      ['rest(ms) / sleep(ms)', 'Sleep ms (keeps USB alive).', 'sleep('],
      ['tick() / millis()', 'Milliseconds since boot.', 'millis()'],
      ['mote() / micros()', 'Microseconds since boot.', 'micros()'],
      ['reboot() / reset() / restart()', 'System reset.', 'reset()']
    ],
    I2C_SPI: [
      ['wire(sda, scl, hz) / i2cinit(...)', 'Open-drain software I2C (D4, D5).', 'i2cinit(D4, D5, 100k)'],
      ['tell(addr, ...) / i2cwrite(...)', 'Write bytes to 7-bit I2C addr.', 'i2cwrite('],
      ['fetch(addr, reg, n) / i2cread(...)', 'Read n register bytes -> list.', 'i2cread('],
      ['hear(addr, n) / i2craw(...)', 'Raw read n bytes -> list.', 'i2craw('],
      ['ping(addr) / i2cping(addr)', '1 if device ACKed.', 'i2cping('],
      ['sniff() / i2cscan()', 'Scan 0x08..0x77 -> list.', 'i2cscan()'],
      ['spinew(...) / spiinit(...)', 'SPI0 on D8 SCK, D9 MISO, D10 MOSI.', 'spiinit(D8, D9, D10, 1000k)'],
      ['spixfer(b) / spisend(b)', 'Transfer 1 SPI byte.', 'spisend(']
    ],
    NeoPixel: [
      ['neo(r, g, b)', 'Easy 1-line onboard NeoPixel (0..255).', 'neo('],
      ['neooff()', 'Clear & turn off onboard NeoPixel.', 'neooff()'],
      ['neoset(pin, count) / pixinit(...)', 'WS2812 PIO strip (1..64). NEOPIX powers NEOPWR.', 'neoset(NEOPIX, 1)'],
      ['neopaint(pin, i, r, g, b) / pixset(...)', 'Set pixel RGB 0..255.', 'neopaint('],
      ['neoshow(pin) / pixshow(pin)', 'Latch frame at 800 kHz.', 'neoshow('],
      ['neoclear(pin) / pixclear(pin)', 'Clear and show.', 'neoclear('],
      ['neobright(pin, pct) / pixbright(...)', 'Brightness scale 0..100%.', 'neobright(']
    ],
    Math_Data: [
      ['count(x) / len(x) / size(x)', 'Length of list or string.', 'len('],
      ['push(list, v) / append(list, v)', 'Append number to list.', 'append('],
      ['whole(x) / int(x) / trunc(x)', 'Truncate toward zero.', 'int('],
      ['real(x) / float(x) / num(x)', 'Convert to number.', 'float('],
      ['text(x) / str(x) / string(x)', 'Convert number to string.', 'str('],
      ['bind(v, lo, hi) / clamp(...) / limit(...)', 'Clamp value to range.', 'clamp('],
      ['mix(a, b, t) / lerp(a, b, t)', 'Linear interpolation.', 'lerp('],
      ['roll(n) / random(n) / sow(s) / seed(s)', 'PRNG helpers.', 'random('],
      ['root(x) / sqrt(x) / sin(d) / cos(d)', 'Math helpers (degrees).', 'sqrt(']
    ]
  };
  function showFunctionsModal() {
    var keys = Object.keys(FN_GROUPS);
    var body = document.createElement('div');
    body.innerHTML = '<input id="fn-search" class="s6-select" style="width:100%;margin-bottom:10px;" placeholder="Search functions, aliases, shortcuts…">'
      + '<div class="chips">' + ['All'].concat(keys).map(function (k) { return '<button type="button" class="chip" data-fg="' + k + '">' + k.replace('_', ' / ') + '</button>'; }).join('') + '</div>'
      + '<div id="fg-body" class="m-list"></div>';
    openModal({ title: 'Functions & Easy Words', sub: '46 built-ins + 14 Fog crafts + 40+ zero-cost aliases/shortcuts', body: body, wide: true });
    var curCat = 'Easy';
    function renderList() {
      var q = ($('#fn-search', body).value || '').trim().toLowerCase();
      $$('[data-fg]', body).forEach(function (c) { c.classList.toggle('active', c.getAttribute('data-fg') === curCat); });
      var src = [];
      (curCat === 'All' || q ? keys : [curCat]).forEach(function (k) {
        FN_GROUPS[k].forEach(function (it) {
          if (!q || it[0].toLowerCase().indexOf(q) >= 0 || it[1].toLowerCase().indexOf(q) >= 0) src.push(it);
        });
      });
      var list = $('#fg-body', body);
      list.innerHTML = src.length
        ? src.map(function (it) { return '<button type="button" class="m-row clickable" data-ins="' + esc(it[2]) + '"><span class="m-sig">' + esc(it[0]) + '</span><span class="m-doc">' + esc(it[1]) + '</span></button>'; }).join('')
        : '<div class="m-note">No matches found.</div>';
      $$('[data-ins]', list).forEach(function (b) {
        b.addEventListener('click', function () { insertText(b.getAttribute('data-ins')); closeModal(); });
      });
    }
    $$('[data-fg]', body).forEach(function (c) { c.addEventListener('click', function () { curCat = c.getAttribute('data-fg'); renderList(); }); });
    $('#fn-search', body).addEventListener('input', renderList);
    renderList();
  }
  function showShortcutsModal() {
    var rows = [
      ['Ctrl+Enter / F5', 'Run simulation'],
      ['Ctrl+B', 'Build UF2'],
      ['Ctrl+S', 'Save file'],
      ['Ctrl+Shift+S', 'Save As'],
      ['Ctrl+O', 'Open file'],
      ['Ctrl+N', 'New file'],
      ['Ctrl+F', 'Find in code'],
      ['Ctrl+G', 'Go to line'],
      ['Ctrl+/', 'Toggle # comment'],
      ['Ctrl+E', 'Toggle Explorer'],
      ['F1', 'Shortcuts'],
      ['Esc', 'Close dialog / menu']
    ];
    openModal({ title: 'Keyboard Shortcuts', sub: 's6f0m workbench v0.2.3', body: rows.map(function (r) { return '<div class="m-kv"><span class="k">' + esc(r[1]) + '</span><span class="v"><kbd>' + esc(r[0]) + '</kbd></span></div>'; }).join('') });
  }
  function showDocsModal() {
    var tabs = {
      Pinout: '<p>Seeed Studio XIAO RP2040 complete integrated pinout:</p>'
        + '<div class="m-kv"><span class="k">D0..D3 / A0..A3</span><span class="v">GPIO26..29 · ADC0..3 · PWM5A/5B/6A/6B</span></div>'
        + '<div class="m-kv"><span class="k">D4 / D5</span><span class="v">GPIO6 / GPIO7 · Open-drain I2C1 SDA/SCL</span></div>'
        + '<div class="m-kv"><span class="k">D6 / D7</span><span class="v">GPIO0 / GPIO1 · UART0 TX/RX (115200 8N1)</span></div>'
        + '<div class="m-kv"><span class="k">D8 / D9 / D10</span><span class="v">GPIO2 SCK · GPIO4 MISO · GPIO3 MOSI</span></div>'
        + '<div class="m-kv"><span class="k">Onboard RGB LED</span><span class="v">LEDR 17 · LEDG 16 · LEDB 25 (active-LOW PWM)</span></div>'
        + '<div class="m-kv"><span class="k">Onboard NeoPixel</span><span class="v">NEOPIX GPIO12 (PIO0 800 kHz) · NEOPWR GPIO11</span></div>'
        + '<div class="m-kv"><span class="k">I2S Presets (PIO1)</span><span class="v">D0/D1/D2 · D8/D10/D9 · D4/D5/D10 (BCLK/LRCLK/DOUT)</span></div>',
      Guide: '<p>S6F0M compiles to <code>S6F1</code> bytecode and runs on a direct-register Rust RP2040 VM — completely offline and self-contained.</p>'
        + '<pre class="m-pre">Setup {\n  println("Hello XIAO!")\n  neo(0, 200, 255)   # 1-line onboard NeoPixel\n  rgb(80, 0, 100)    # 1-line onboard RGB PWM\n}\n\nForever {\n  blinkled(2, 150, 150)\n  sleep(800)\n}</pre>'
        + '<p style="margin-top:9px;">Error gating disables <strong>Flash &amp; Run</strong> whenever an error exists. Live <strong>Pins</strong> enforces mutual exclusion (cannot read Input while outputting voltage) and rate limits (100 ms/pin, max 8 cmds/sec).</p>',
      Protocol: '<div class="m-kv"><span class="k">USB CDC Console</span><span class="v">VID 2e8a · PID 000a · 115200 8N1</span></div>'
        + '<div class="m-kv"><span class="k">BOOTSEL Touch</span><span class="v">Open serial at 1200 baud</span></div>'
        + '<div class="m-kv"><span class="k">Live LED Control</span><span class="v">@s6 light rgb|neo R G B · @s6 run · @s6 info</span></div>'
        + '<div class="m-kv"><span class="k">Live Pin I/O</span><span class="v">@s6 pin in|out|off D0..D10 [mV] · off all · poll</span></div>'
        + '<div class="m-kv"><span class="k">PIO1 I2S Audio</span><span class="v">@s6 i2s start &lt;p&gt; &lt;rate&gt; &lt;hz&gt; &lt;vol&gt; &lt;wave&gt; · stop</span></div>'
        + '<div class="m-kv"><span class="k">Rate Limits</span><span class="v">Pins: 100 ms / 8 per s · I2S: 150 ms · Poll: 180 ms</span></div>'
        + '<div class="m-kv"><span class="k">Runtime Limits</span><span class="v">200 fn budget · 48 globals · 12×32 lists · 768 B static strings</span></div>'
        + '<div class="m-kv"><span class="k">Flash Layout</span><span class="v">RP2040 runtime 0x0..0x1FFFF · bytecode at 0x20000</span></div>',
      About: '<div class="m-kv"><span class="k">Workbench</span><span class="v">v0.2.3 (CAD 3D XIAO · Pin I/O · PIO1 I2S)</span></div>'
        + '<div class="m-kv"><span class="k">Embedded Examples</span><span class="v">' + state.examples.length + ' integrated offline</span></div>'
        + '<div class="m-kv"><span class="k">Embedded Fogs</span><span class="v">' + state.fogs.length + ' integrated offline</span></div>'
        + '<div class="m-kv"><span class="k">External Network</span><span class="v">None — 100% self-contained</span></div>'
    };
    var keys = Object.keys(tabs);
    var body = document.createElement('div');
    body.innerHTML = '<div class="chips">' + keys.map(function (k) { return '<button type="button" class="chip" data-dt="' + k + '">' + k + '</button>'; }).join('') + '</div><div id="dt-body"></div>';
    openModal({ title: 'S6F0M Docs & Pinout', sub: '100% integrated offline reference', body: body, wide: true });
    function pick(k) {
      $$('[data-dt]', body).forEach(function (c) { c.classList.toggle('active', c.getAttribute('data-dt') === k); });
      $('#dt-body', body).innerHTML = tabs[k];
    }
    $$('[data-dt]', body).forEach(function (c) { c.addEventListener('click', function () { pick(c.getAttribute('data-dt')); }); });
    pick('Pinout');
  }

  // ------------------------------------------------------------------ Menu
  function setupMenu() {
    var btn = $('#btn-menu'), menu = $('#miles-menu');
    var items = [
      ['New File', 'Ctrl+N', doNew],
      ['Open…', 'Ctrl+O', doOpen],
      ['Save', 'Ctrl+S', function () { doSave(false); }],
      ['Save As…', 'Ctrl+Shift+S', function () { doSave(true); }],
      ['Examples & Fogs…', '', openFilesSheet],
      ['Quick Snippets…', '', showSnippetsModal],
      ['sep'],
      ['Flash to XIAO', '', flashToBoard, 'flash'],
      ['Build UF2', 'Ctrl+B', doBuild],
      ['Boards & USB', '', function () { refreshBoards(true); }],
      ['Serial Monitor', '', showSerialModal],
      ['Wipe / BOOTSEL', '', showWipeModal],
      ['sep'],
      ['Convert Arduino / C++', '', openConvertModal],
      ['Auto-Format Code', '', formatCode],
      ['Export Console Log', '', doSaveLogs],
      ['Functions & Easy Words', '', showFunctionsModal],
      ['Docs & Pinout', '', showDocsModal],
      ['Shortcuts', 'F1', showShortcutsModal]
    ];
    menu.innerHTML = items.map(function (it, i) {
      if (it[0] === 'sep') return '<div class="dd-sep"></div>';
      return '<button type="button" class="dd-item" role="menuitem" data-mi="' + i + '"><span>' + esc(it[0]) + '</span>' + (it[1] ? '<span class="dd-hint">' + esc(it[1]) + '</span>' : '') + '</button>';
    }).join('');
    menuFlashItem = menu.querySelector('[data-mi="7"]');
    btn.addEventListener('click', function (e) {
      e.stopPropagation();
      syncFlashGuard();
      var open = menu.hidden;
      menu.hidden = !open;
      btn.setAttribute('aria-expanded', open ? 'true' : 'false');
    });
    document.addEventListener('click', function () { if (!menu.hidden) { menu.hidden = true; btn.setAttribute('aria-expanded', 'false'); } });
    $$('[data-mi]', menu).forEach(function (el) {
      el.addEventListener('click', function () {
        if (el.disabled) return;
        menu.hidden = true; btn.setAttribute('aria-expanded', 'false');
        items[+el.getAttribute('data-mi')][2]();
      });
    });
  }

  // ------------------------------------------------------------------ Splitters
  function setupSplitters() {
    var vs = $('#v-splitter'), hs = $('#h-splitter'), root = document.documentElement;
    if (vs) {
      vs.addEventListener('mousedown', function (e) {
        e.preventDefault(); vs.classList.add('drag');
        var move = function (ev) { root.style.setProperty('--right-w', clamp(window.innerWidth - ev.clientX, 320, 680) + 'px'); };
        var up = function () { vs.classList.remove('drag'); window.removeEventListener('mousemove', move); window.removeEventListener('mouseup', up); };
        window.addEventListener('mousemove', move); window.addEventListener('mouseup', up);
      });
    }
    if (hs) {
      hs.addEventListener('mousedown', function (e) {
        e.preventDefault(); hs.classList.add('drag');
        var move = function (ev) { root.style.setProperty('--console-h', clamp(window.innerHeight - ev.clientY, 100, 460) + 'px'); };
        var up = function () { hs.classList.remove('drag'); window.removeEventListener('mousemove', move); window.removeEventListener('mouseup', up); };
        window.addEventListener('mousemove', move); window.addEventListener('mouseup', up);
      });
    }
  }

  // ------------------------------------------------------------------ REPL
  function setupRepl() {
    $('#repl-form').addEventListener('submit', async function (e) {
      e.preventDefault();
      var inp = $('#repl-input'), raw = inp.value.trim();
      if (!raw) return;
      inp.value = '';
      logLine('s6f> ' + raw, 'sys');
      var parts = raw.split(/\s+/);
      var cmd = parts[0].toLowerCase();
      if (cmd === 'clear') { state.logs = []; renderLogs(); return; }
      if (cmd === 'help') {
        logLine('Commands: run, format, snippets, funcs, docs, clear, boards, examples, info, rgb R G B, neo R G B, rgboff, neooff, resume, or math. Connected Serial forwards raw lines.', 'hw');
        return;
      }
      if (cmd === 'run') { runSim(false); return; }
      if (cmd === 'format') { formatCode(); return; }
      if (cmd === 'snippets') { showSnippetsModal(); return; }
      if (cmd === 'funcs') { showFunctionsModal(); return; }
      if (cmd === 'docs') { showDocsModal(); return; }
      if (cmd === 'boards') { refreshBoards(true); return; }
      if (cmd === 'examples') { openFilesSheet(); return; }
      if (cmd === 'info') {
        var r = await hostCall('light_info', {}).catch(function () { return null; });
        logLine(r && r.ok ? '[usb] @s6 info sent' : '[usb] connect XIAO CDC first', r && r.ok ? 'ok' : 'warn');
        return;
      }
      if (cmd === 'resume') { resumeBoard(); return; }
      if (cmd === 'rgboff' || cmd === 'neooff') {
        state.lightTarget = cmd === 'neooff' ? 'neo' : 'rgb';
        state.lightBright = 0; state.lightOverride = true;
        activateTab('lights'); renderLights(); queueLightApply();
        return;
      }
      if ((cmd === 'rgb' || cmd === 'neo') && parts.length === 4) {
        var rv = clamp(+parts[1] || 0, 0, 255), gv = clamp(+parts[2] || 0, 0, 255), bv = clamp(+parts[3] || 0, 0, 255);
        var hsv = rgbToHsv(rv, gv, bv);
        state.lightTarget = cmd; state.lightHue = hsv.h; state.lightSat = hsv.s; state.lightBright = hsv.v; state.lightOverride = true;
        activateTab('lights'); renderLights(); queueLightApply();
        return;
      }
      if (state.serialOn) {
        try { await hostCall('serial_write', { data: raw + '\r\n' }); } catch (err) { logLine('[serial] ' + err.message, 'err'); }
        return;
      }
      if (/^[-+*/().\d\s]+$/.test(raw)) {
        try { logLine('=> ' + String(Function('"use strict";return (' + raw + ')')()), 'ok'); }
        catch (err) { logLine('=> syntax error', 'err'); }
        return;
      }
      logLine('=> unknown command (try help)', 'hw');
    });
  }

  // ------------------------------------------------------------------ Shortcuts
  function handleShortcut(action) {
    switch (action) {
      case 'run': runSim(false); break;
      case 'halt': logLine('[halt] simulation stopped', 'warn'); setExec('', 'HALTED'); break;
      case 'step': logLine('[step] simulation runs full Pool passes in v0.2.3', 'hw'); break;
      case 'reset': runSim(false); break;
      case 'save': doSave(false); break;
      case 'save_as': doSave(true); break;
      case 'open': doOpen(); break;
      case 'new': doNew(); break;
      case 'build': doBuild(); break;
      case 'comment': toggleComment(); break;
      case 'shortcuts': showShortcutsModal(); break;
    }
  }
  window.__s6Shortcut = handleShortcut;
  window.addEventListener('keydown', function (e) {
    if (e.key === 'Escape') {
      if (activeModal) { closeModal(); return; }
      if (!$('#find-bar').hidden) { $('#find-bar').hidden = true; codeEl.focus(); return; }
      if (!$('#miles-menu').hidden) { $('#miles-menu').hidden = true; return; }
    }
    if (e.key === 'F5') { e.preventDefault(); handleShortcut(e.shiftKey ? 'halt' : 'run'); return; }
    if (e.key === 'F1') { e.preventDefault(); handleShortcut('shortcuts'); return; }
    var mod = e.ctrlKey || e.metaKey;
    if (!mod || e.altKey) return;
    var k = (e.key || '').toLowerCase();
    if (k === 'enter') { e.preventDefault(); handleShortcut('run'); }
    else if (k === 's') { e.preventDefault(); handleShortcut(e.shiftKey ? 'save_as' : 'save'); }
    else if (k === 'o') { e.preventDefault(); handleShortcut('open'); }
    else if (k === 'n') { e.preventDefault(); handleShortcut('new'); }
    else if (k === 'b') { e.preventDefault(); handleShortcut('build'); }
    else if (k === 'f') { e.preventDefault(); openFind(); }
    else if (k === 'g') { e.preventDefault(); promptJumpLine(); }
    else if (k === 'e') { e.preventDefault(); $('#workspace').classList.toggle('no-explorer'); }
    else if (k === '/') { e.preventDefault(); handleShortcut('comment'); }
  });

  // ------------------------------------------------------------------ Catalog (embedded first + extra disk fogs) & Boot
  async function loadCatalog() {
    if (!state.examples.length && EMBED.examples) state.examples = EMBED.examples.slice();
    if (!state.fogs.length && EMBED.fogs) state.fogs = EMBED.fogs.slice();
    if (hasHost) {
      try {
        var fg = await hostCall('list_fogs', {});
        if (fg && fg.fogs && fg.fogs.length) {
          var seen = {};
          var merged = [];
          state.fogs.forEach(function (f) { seen[f.name.toLowerCase()] = true; merged.push(f); });
          fg.fogs.forEach(function (f) {
            if (!seen[String(f.name || '').toLowerCase()]) merged.push(f);
          });
          state.fogs = merged;
        }
      } catch (e) {}
    }
    renderExplorer();
  }

  async function boot() {
    if (isAndroid) {
      try {
        var b = await hostCall('boot', {});
        BOOT = Object.assign(BOOT, b || {});
        state.name = BOOT.name || 'rgb.mfbs';
        state.path = BOOT.path || null;
      } catch (e) { logLine('[boot] ' + e.message, 'err'); }
    }

    codeEl.value = BOOT.content || DEFAULT_EX.content;
    codeEl.addEventListener('input', onCodeEdited);
    codeEl.addEventListener('scroll', syncScroll);
    codeEl.addEventListener('click', updateCursorOnly);
    codeEl.addEventListener('keyup', updateCursorOnly);
    codeEl.addEventListener('keydown', function (e) {
      if (e.key === 'Tab') {
        e.preventDefault();
        codeEl.setRangeText('  ', codeEl.selectionStart, codeEl.selectionEnd, 'end');
        onCodeEdited();
      } else if (e.key === 'Enter') {
        var pos = codeEl.selectionStart;
        var before = codeEl.value.slice(0, pos);
        var line = before.slice(before.lastIndexOf('\n') + 1);
        var indent = (line.match(/^\s*/) || [''])[0];
        if (/\{\s*$/.test(line)) indent += '  ';
        if (indent) {
          e.preventDefault();
          codeEl.setRangeText('\n' + indent, pos, codeEl.selectionEnd, 'end');
          onCodeEdited();
        }
      }
    });
    gutterEl.addEventListener('click', function (e) {
      var row = e.target.closest('.g-ln');
      if (!row) return;
      var ln = +row.getAttribute('data-line');
      if (state.bps.has(ln)) state.bps.delete(ln); else state.bps.add(ln);
      renderEditor(true);
    });

    // Top bar & editor controls
    $('#btn-explorer-toggle').addEventListener('click', function () { $('#workspace').classList.toggle('no-explorer'); });
    $('#btn-run').addEventListener('click', function () { runSim(false); });
    $('#btn-flash-run').addEventListener('click', flashToBoard);
    $('#btn-build').addEventListener('click', doBuild);
    $('#btn-serial-quick').addEventListener('click', toggleQuickSerial);
    $('#btn-funcs').addEventListener('click', showFunctionsModal);
    $('#btn-shortcuts').addEventListener('click', showShortcutsModal);
    $('#conn-pill').addEventListener('click', function () { refreshBoards(true); });
    $('#btn-new').addEventListener('click', doNew);
    $('#btn-open').addEventListener('click', doOpen);
    $('#btn-save').addEventListener('click', function () { doSave(false); });
    $('#btn-snippets').addEventListener('click', showSnippetsModal);
    $('#btn-format').addEventListener('click', formatCode);
    $('#btn-comment').addEventListener('click', toggleComment);
    $('#btn-find').addEventListener('click', openFind);
    $('#err-chip').addEventListener('click', function () { if (state.errLine) jumpToLine(state.errLine); });
    $('#find-input').addEventListener('input', function () { findIdx = -1; stepFind(1); });
    $('#find-input').addEventListener('keydown', function (e) { if (e.key === 'Enter') { e.preventDefault(); stepFind(e.shiftKey ? -1 : 1); } });
    $('#find-next').addEventListener('click', function () { stepFind(1); });
    $('#find-prev').addEventListener('click', function () { stepFind(-1); });
    $('#find-close').addEventListener('click', function () { $('#find-bar').hidden = true; codeEl.focus(); });

    // Board view presets + interactive 3D drag-to-orbit with rAF inertia & wheel zoom
    var reduceMotion = !!(window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches);
    var inertiaRaf = 0, moveRaf = 0;
    function stopBoardMotion() {
      if (inertiaRaf) { cancelAnimationFrame(inertiaRaf); inertiaRaf = 0; }
      if (moveRaf) { cancelAnimationFrame(moveRaf); moveRaf = 0; }
    }
    $$('[data-bview]').forEach(function (b) {
      b.addEventListener('click', function () {
        stopBoardMotion();
        state.boardView = b.getAttribute('data-bview');
        if (state.boardView === 'front') { state.boardRx = 0; state.boardRy = 0; }
        else if (state.boardView === 'back') { state.boardRx = 0; state.boardRy = 180; }
        else if (state.boardView === 'side') { state.boardRx = 8; state.boardRy = -84; }
        else { state.boardRx = 18; state.boardRy = -26; state.boardZoom = 1; }
        $$('[data-bview]').forEach(function (x) { x.classList.toggle('active', x === b); });
        applyBoardTransform(true);
      });
    });
    var stage = $('#board-stage');
    if (stage) {
      var dragging = false, sx = 0, sy = 0, srx = 0, sry = 0;
      var lastX = 0, lastY = 0, lastT = 0, velX = 0, velY = 0;
      stage.addEventListener('pointerdown', function (e) {
        if (e.target.closest('.pad3d') || e.target.closest('.xiao-neo') || e.target.closest('.xiao-rgb')) return;
        stopBoardMotion();
        dragging = true; sx = e.clientX; sy = e.clientY; srx = state.boardRx; sry = state.boardRy;
        lastX = e.clientX; lastY = e.clientY; lastT = performance.now(); velX = 0; velY = 0;
        try { stage.setPointerCapture(e.pointerId); } catch (err) {}
      });
      stage.addEventListener('pointermove', function (e) {
        if (!dragging) return;
        var now = performance.now();
        var dt = Math.max(8, now - lastT);
        velX = (e.clientX - lastX) / dt * 16;
        velY = (e.clientY - lastY) / dt * 16;
        lastX = e.clientX; lastY = e.clientY; lastT = now;
        state.boardRy = sry + (e.clientX - sx) * 0.55;
        state.boardRx = clamp(srx - (e.clientY - sy) * 0.45, -75, 75);
        if (!moveRaf) {
          moveRaf = requestAnimationFrame(function () {
            moveRaf = 0;
            applyBoardTransform(false);
          });
        }
      });
      var endDrag = function () {
        if (!dragging) return;
        dragging = false;
        if (reduceMotion) return;
        var vy = clamp(velX * 0.55, -14, 14);
        var vx = clamp(-velY * 0.45, -10, 10);
        if (Math.abs(vx) < 0.18 && Math.abs(vy) < 0.18) return;
        var step = function () {
          state.boardRy += vy;
          state.boardRx = clamp(state.boardRx + vx, -75, 75);
          vy *= 0.9;
          vx *= 0.9;
          applyBoardTransform(false);
          if (Math.abs(vx) > 0.08 || Math.abs(vy) > 0.08) inertiaRaf = requestAnimationFrame(step);
          else inertiaRaf = 0;
        };
        inertiaRaf = requestAnimationFrame(step);
      };
      stage.addEventListener('pointerup', endDrag);
      stage.addEventListener('pointercancel', endDrag);
      stage.addEventListener('wheel', function (e) {
        e.preventDefault();
        stopBoardMotion();
        state.boardZoom = clamp((state.boardZoom || 1) + (e.deltaY < 0 ? 0.08 : -0.08), 0.78, 1.42);
        applyBoardTransform(false);
      }, { passive: false });
      stage.addEventListener('dblclick', function () {
        stopBoardMotion();
        state.boardView = 'tilt'; state.boardRx = 18; state.boardRy = -26; state.boardZoom = 1;
        $$('[data-bview]').forEach(function (x) { x.classList.toggle('active', x.getAttribute('data-bview') === 'tilt'); });
        applyBoardTransform(true);
      });
    }

    // Tabs
    $$('.tab').forEach(function (t) { t.addEventListener('click', function () { activateTab(t.getAttribute('data-tab')); }); });

    // Log controls
    $$('.filter').forEach(function (f) {
      f.addEventListener('click', function () {
        state.logFilter = f.getAttribute('data-filter');
        $$('.filter').forEach(function (x) { x.classList.toggle('active', x === f); });
        renderLogs();
      });
    });
    $('#log-search').addEventListener('input', function () { state.logSearch = this.value.trim().toLowerCase(); renderLogs(); });
    $('#btn-ts').addEventListener('click', function () { state.logTs = !state.logTs; this.classList.toggle('active', state.logTs); renderLogs(); });
    $('#btn-clear-log').addEventListener('click', function () { state.logs = []; renderLogs(); });
    $('#btn-save-log').addEventListener('click', doSaveLogs);

    // Mobile nav
    $$('.mob-btn[data-mview]').forEach(function (b) { b.addEventListener('click', function () { setMobileView(b.getAttribute('data-mview')); }); });
    $('#mob-examples').addEventListener('click', openFilesSheet);

    setupMenu();
    setupSplitters();
    setupRepl();
    renderEditor(true);
    renderBoard();
    renderLights();
    renderPins();
    renderI2s();
    renderMemory();
    renderStats();
    renderSim();
    selectPin('D0');
    syncFlashGuard();

    if (BOOT.tab) activateTab(BOOT.tab);
    logLine('S6F0M Workbench v0.2.3 · ' + (isDesktop ? 'Desktop Rust Host' : isAndroid ? 'Android Rust JNI' : 'Standalone Preview'), 'sys');
    logLine('CAD 3D XIAO + Rate-limited Pin I/O (4-slot burst queue) + PIO1 I2S ready. All assets embedded offline.', 'hw');

    await loadCatalog();
    refreshBoards(false);
    if (hasHost) runSim(false);
    setInterval(function () { if (hasHost && !activeModal && !state.serialOn && !state.flashing) refreshBoards(false); }, 5000);
    setInterval(pollLivePins, 450);
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot);
  else boot();
})();
