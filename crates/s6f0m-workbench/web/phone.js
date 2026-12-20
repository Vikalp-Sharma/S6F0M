/* S6F0M Workbench phone app layer: editor, .mfbs files, Rust/JNI host, Miles pop-ups, USB/serial/wipe. */
(function () {
  'use strict';
  var $ = function (s, r) { return (r || document).querySelector(s); };
  var $$ = function (s, r) { return Array.prototype.slice.call((r || document).querySelectorAll(s)); };
  var hasHost = !!(window.S6Host && typeof window.S6Host.postMessage === 'function');
  var BOOT = { content: '', name: 'rgb.mfbs', path: null, version: '0.1.0', fogs: [] };
  var DEFAULT_SRC = 'State {\n  yell("S6F0M on XIAO RP2040")\n}\n\nPool {\n  rest(1000)\n}\n';

  function esc(v) { return String(v == null ? '' : v).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;'); }
  function withMfbs(name) {
    var n = String(name || 'untitled').trim() || 'untitled';
    return /\.mfbs$/i.test(n) ? n : n.replace(/\.[^.]+$/, '') + '.mfbs';
  }

  // ---------------------------------------------------------------- host bridge
  var seq = 0;
  var pending = new Map();
  function hostCall(cmd, data) {
    if (!hasHost) return Promise.reject(new Error('Android host bridge is not available.'));
    return new Promise(function (resolve, reject) {
      var id = ++seq;
      var timer = setTimeout(function () { if (pending.has(id)) { pending.delete(id); reject(new Error('Host timed out on ' + cmd)); } }, 300000);
      pending.set(id, { resolve: resolve, reject: reject, timer: timer });
      try { window.S6Host.postMessage(JSON.stringify({ id: id, cmd: cmd, data: data || {} })); }
      catch (err) { clearTimeout(timer); pending.delete(id); reject(err); }
    });
  }
  window.__hostReply = function (id, result) {
    var entry = pending.get(id);
    if (!entry) return;
    pending.delete(id); clearTimeout(entry.timer);
    if (typeof result === 'string') { try { result = JSON.parse(result); } catch (e) { result = { error: result }; } }
    if (result && result.__error) entry.reject(new Error(result.__error));
    else entry.resolve(result || {});
  };

  // ---------------------------------------------------------------- UART log
  var uartLog = $('#m-uart-log');
  function appendLog(msg, cls) {
    if (!uartLog) return;
    var line = document.createElement('div');
    line.className = cls || 'text-dark-on-surface';
    line.setAttribute('data-design-text-token', 'mono-sm');
    line.textContent = msg;
    uartLog.appendChild(line);
    while (uartLog.children.length > 300) uartLog.removeChild(uartLog.firstChild);
    uartLog.scrollTop = uartLog.scrollHeight;
  }

  // ---------------------------------------------------------------- Modal
  var activeModal = null;
  function closeModal() {
    if (!activeModal) return;
    var m = activeModal; activeModal = null;
    m.overlay.classList.remove('show'); m.overlay.style.pointerEvents = 'none';
    var finish = function () { if (m.overlay.parentNode) m.overlay.parentNode.removeChild(m.overlay); };
    var reduce = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    if (reduce) finish(); else setTimeout(finish, 180);
  }
  function openModal(opts) {
    closeModal();
    return new Promise(function (resolve) {
      var overlay = document.createElement('div'); overlay.className = 'wb-overlay';
      var modal = document.createElement('div'); modal.className = 'wb-modal'; modal.setAttribute('role', 'dialog'); modal.setAttribute('aria-modal', 'true');
      var head = document.createElement('div'); head.className = 'wb-modal-head';
      head.innerHTML = '<div><div class="wb-modal-title">' + esc(opts.title || '') + '</div>' + (opts.subtitle ? '<div class="wb-modal-sub">' + esc(opts.subtitle) + '</div>' : '') + '</div>';
      var x = document.createElement('button'); x.type = 'button'; x.className = 'wb-x'; x.setAttribute('aria-label', 'Close dialog');
      x.innerHTML = '<span class="material-symbols-outlined" aria-hidden="true">close</span>'; x.addEventListener('click', closeModal); head.appendChild(x);
      var body = document.createElement('div'); body.className = 'wb-modal-body';
      if (opts.body instanceof Node) body.appendChild(opts.body); else body.innerHTML = opts.body || '';
      var foot = document.createElement('div'); foot.className = 'wb-modal-foot';
      (opts.actions || [{ label: 'Close' }]).forEach(function (a) {
        var b = document.createElement('button'); b.type = 'button';
        b.className = 'wb-btn' + (a.primary ? ' primary' : '') + (a.danger ? ' danger' : '') + (a.ghost ? ' ghost' : '');
        b.textContent = a.label;
        b.addEventListener('click', function () {
          var keep = false;
          try { if (typeof a.onClick === 'function') { var r = a.onClick(); if (r === true) keep = true; } }
          catch (e) { appendLog('[ui] ' + e.message, 'wb-log-err'); }
          if (!keep && !a.stay) closeModal();
        });
        foot.appendChild(b);
      });
      modal.appendChild(head); modal.appendChild(body); if ((opts.actions || [1]).length) modal.appendChild(foot);
      overlay.appendChild(modal);
      overlay.addEventListener('mousedown', function (e) { if (e.target === overlay) closeModal(); });
      document.body.appendChild(overlay);
      activeModal = { overlay: overlay, resolve: resolve };
      requestAnimationFrame(function () { requestAnimationFrame(function () { overlay.classList.add('show'); }); });
    });
  }
  document.addEventListener('keydown', function (e) { if (e.key === 'Escape' && activeModal) closeModal(); });

  // ---------------------------------------------------------------- Editor
  var codeEl = null, gutterEl = null, bps = new Set(), errLine = 0;
  var currentName = 'rgb.mfbs', currentPath = null, autosaveTimer = null;
  function setupEditor() {
    var panel = $('#m-panel-code');
    if (!panel) return;
    panel.innerHTML = '<div class="m-wb-editor"><div class="m-wb-gutter" id="m-gutter" aria-label="Line numbers and breakpoints"></div>'
      + '<textarea id="m-code" spellcheck="false" autocomplete="off" autocapitalize="off" wrap="off" aria-label="S6F0M source code" placeholder="Write S6F0M code here..."></textarea></div>';
    gutterEl = $('#m-gutter'); codeEl = $('#m-code');
    codeEl.value = BOOT.content || DEFAULT_SRC;
    gutterEl.addEventListener('click', function (e) {
      var row = e.target.closest('.m-wb-ln'); if (!row) return;
      var n = parseInt(row.getAttribute('data-line'), 10); if (!n) return;
      if (bps.has(n)) bps.delete(n); else bps.add(n);
      renderGutter();
    });
    codeEl.addEventListener('scroll', function () { if (gutterEl) gutterEl.scrollTop = codeEl.scrollTop; });
    codeEl.addEventListener('input', function () { renderGutter(); scheduleAutosave(); });
    codeEl.addEventListener('keydown', function (e) {
      if (e.key === 'Tab') { e.preventDefault(); var s = codeEl.selectionStart; codeEl.setRangeText('  ', s, codeEl.selectionEnd, 'end'); renderGutter(); scheduleAutosave(); }
    });
    renderGutter();
  }
  function renderGutter() {
    if (!gutterEl || !codeEl) return;
    var n = Math.max(1, codeEl.value.split('\n').length), html = '';
    for (var i = 1; i <= n; i++) html += '<div class="m-wb-ln' + (bps.has(i) ? ' has-bp' : '') + (errLine === i ? ' is-err' : '') + '" data-line="' + i + '"><span class="m-wb-bp"></span><span>' + i + '</span></div>';
    gutterEl.innerHTML = html; gutterEl.scrollTop = codeEl.scrollTop;
    var bp = $('#m-bp-label');
    if (bp) bp.textContent = (bps.size ? 'BP' + Math.min.apply(null, Array.from(bps)) : 'BP0') + ' · ' + currentName;
  }
  function setEditor(content, name) {
    if (!codeEl) return;
    codeEl.value = content == null ? '' : String(content);
    currentName = name || withMfbs(currentName);
    bps.clear(); errLine = 0; renderGutter(); codeEl.scrollTop = 0; codeEl.scrollLeft = 0;
  }
  function insertSnippet(text) {
    if (!codeEl) return;
    codeEl.setRangeText(text, codeEl.selectionStart, codeEl.selectionEnd, 'end');
    codeEl.focus(); renderGutter(); scheduleAutosave();
  }
  function doNew() {
    if (!codeEl) return;
    setEditor(DEFAULT_SRC, 'untitled.mfbs');
    currentPath = null;
    if (hasHost) hostCall('autosave', { content: codeEl.value, name: currentName }).catch(function () {});
    appendLog('[miles] new file: untitled.mfbs', 'wb-log-ice');
  }
  function toggleComment() {
    if (!codeEl) return;
    var val = codeEl.value;
    var a = val.lastIndexOf('\n', codeEl.selectionStart - 1) + 1;
    var b = val.indexOf('\n', codeEl.selectionEnd);
    if (b < 0) b = val.length;
    var lines = val.slice(a, b).split('\n');
    var allCommented = lines.every(function (l) { return l.trim() === '' || /^\s*#/.test(l); });
    var out = lines.map(function (l) {
      if (l.trim() === '') return l;
      return allCommented ? l.replace(/^(\s*)# ?/, '$1') : l.replace(/^(\s*)/, '$1# ');
    }).join('\n');
    codeEl.setRangeText(out, a, b, 'end');
    codeEl.focus(); renderGutter(); scheduleAutosave();
  }
  function scheduleAutosave() {
    if (!hasHost) return;
    if (autosaveTimer) clearTimeout(autosaveTimer);
    autosaveTimer = setTimeout(function () { hostCall('autosave', { content: codeEl.value, name: currentName }).catch(function () {}); }, 450);
  }
  function setBadge(mode, text) {
    var b = $('#mobile-exec-badge'); if (!b) return;
    var dot = b.querySelector('span:first-child'), label = b.querySelector('span:last-child');
    if (!dot || !label) return;
    if (mode === 'run') { dot.className = 'w-1.5 h-1.5 rounded-full bg-dark-tertiary'; label.textContent = text || 'RUNNING'; }
    else if (mode === 'err') { dot.className = 'w-1.5 h-1.5 rounded-full bg-signal-amber'; label.textContent = text || 'ERROR'; }
    else { dot.className = 'w-1.5 h-1.5 rounded-full bg-signal-amber'; label.textContent = text || 'HALTED'; }
  }

  // ---------------------------------------------------------------- Memory, XMAO, stats
  function updateMemory(mem) {
    var panel = $('#m-panel-regs'); if (!panel || !mem) return;
    var ramPct = Math.max(0.4, Math.min(100, mem.ram_used_kb / mem.ram_total_kb * 100));
    var flashPct = Math.max(0.4, Math.min(100, mem.flash_used_kb / mem.flash_total_kb * 100));
    var rows = (mem.rows || []).map(function (r) {
      return '<tr><td class="px-gutter-sm py-gutter-xs text-dark-on-surface"><span data-design-text-token="mono-sm">' + esc(r.region) + '</span></td>'
        + '<td class="px-gutter-sm py-gutter-xs ' + (r.accent === 'amber' ? 'text-signal-amber' : r.accent === 'ice' ? 'text-dark-tertiary' : 'text-dark-on-surface-variant') + '"><span data-design-text-token="mono-sm">' + esc(String(r.range).split('..')[0]) + '</span></td>'
        + '<td class="px-gutter-sm py-gutter-xs text-dark-on-surface-variant text-right"><span data-design-text-token="mono-sm">' + esc(r.used) + '</span></td></tr>';
    }).join('');
    panel.innerHTML = '<div class="grid grid-cols-2 gap-gutter-sm">'
      + '<div class="bg-dark-surface-container-low border border-dark-outline-variant rounded-md p-gutter-sm"><div class="flex items-center justify-between mb-1.5"><span class="text-label-sm text-dark-on-surface-variant">SRAM (RAM)</span><span class="font-mono text-mono-sm text-dark-tertiary tabular-nums">' + mem.ram_used_kb.toFixed(1) + ' / ' + mem.ram_total_kb + ' KB</span></div>'
      + '<div class="w-full h-1.5 bg-dark-surface-container-lowest rounded-sm overflow-hidden border border-dark-outline-variant"><div class="h-full bg-dark-tertiary transition-all duration-300" style="width:' + ramPct.toFixed(2) + '%;"></div></div></div>'
      + '<div class="bg-dark-surface-container-low border border-dark-outline-variant rounded-md p-gutter-sm"><div class="flex items-center justify-between mb-1.5"><span class="text-label-sm text-dark-on-surface-variant">Flash (ROM)</span><span class="font-mono text-mono-sm text-dark-on-surface tabular-nums">' + mem.flash_used_kb.toFixed(1) + ' KB / 2 MB</span></div>'
      + '<div class="w-full h-1.5 bg-dark-surface-container-lowest rounded-sm overflow-hidden border border-dark-outline-variant"><div class="h-full bg-dark-secondary transition-all duration-300" style="width:' + flashPct.toFixed(2) + '%;"></div></div></div></div>'
      + '<div class="border border-dark-outline-variant rounded-md overflow-hidden"><table class="w-full text-left border-collapse font-mono text-mono-sm tabular-nums">'
      + '<thead class="bg-dark-surface-container border-b border-dark-outline-variant"><tr><th class="px-gutter-sm py-gutter-xs text-label-sm text-dark-on-surface-variant">REGION</th><th class="px-gutter-sm py-gutter-xs text-label-sm text-dark-on-surface-variant">ADDR</th><th class="px-gutter-sm py-gutter-xs text-label-sm text-dark-on-surface-variant text-right">USED</th></tr></thead>'
      + '<tbody class="divide-y divide-dark-outline-variant">' + rows + '</tbody></table></div>'
      + '<div class="wb-muted" style="padding:4px 2px;">RAM and flash update after each run and build. Values come from the Rust VM and the embedded RP2040 runtime size.</div>';
  }
  var PIN_ORDER = ['D0', 'D1', 'D2', 'D3', 'D4', 'D5', 'D6', 'D7', 'D8', 'D9', 'D10'];
  var PIN_GPIO = { D0: 'GPIO26', D1: 'GPIO27', D2: 'GPIO28', D3: 'GPIO29', D4: 'GPIO6', D5: 'GPIO7', D6: 'GPIO0', D7: 'GPIO1', D8: 'GPIO2', D9: 'GPIO4', D10: 'GPIO3' };
  var lastPins = [];
  var phonePin = 'D0';
  function pinRoleValue(dir) {
    var d = String(dir || '').toUpperCase();
    if (d.indexOf('PWM') >= 0) return 'PWM';
    if (d.indexOf('ADC') >= 0) return 'ADC';
    if (d.indexOf('I2C') >= 0) return 'I2C';
    if (d.indexOf('SPI') >= 0) return 'SPI';
    if (d.indexOf('UART') >= 0) return 'UART';
    if (d.indexOf('OUT') >= 0) return 'OUT';
    if (d.indexOf('IN') >= 0) return 'IN';
    return 'HI-Z';
  }
  function syncPhonePin() {
    var label = $('#m-selected-pin'); if (!label) return;
    label.textContent = phonePin + ' · ' + (PIN_GPIO[phonePin] || '');
    var roleSel = $('#m-pin-role'); var toggle = $('#m-pin-toggle span');
    var p = (lastPins || []).filter(function (x) { return x.name === phonePin; })[0];
    if (!p) {
      if (roleSel) roleSel.value = 'HI-Z';
      if (toggle) toggle.textContent = 'Unused';
      return;
    }
    if (roleSel) roleSel.value = pinRoleValue(p.dir);
    if (toggle) toggle.textContent = p.value;
  }
  function updatePins(pins) {
    var tbody = $('#m-panel-xmao tbody'); if (!tbody) return;
    lastPins = pins || [];
    var by = {}; lastPins.forEach(function (p) { by[p.name] = p; });
    var names = PIN_ORDER.slice(); ['LEDR', 'LEDG', 'LEDB', 'NEOPIX'].forEach(function (n) { if (by[n]) names.push(n); });
    tbody.innerHTML = names.map(function (n, idx) {
      var p = by[n]; var active = !!p;
      return '<tr' + (active ? ' class="bg-dark-surface-container-low"' : '') + '>'
        + '<td class="px-gutter-md py-gutter-sm ' + (idx === 0 && active ? 'text-dark-tertiary' : active ? 'text-dark-on-surface' : 'text-dark-on-surface-variant') + '"><span data-design-text-token="mono-sm">' + esc(n) + '</span></td>'
        + '<td class="px-gutter-md py-gutter-sm ' + (active ? 'text-dark-on-surface' : 'text-dark-on-surface-variant') + '"><span data-design-text-token="mono-sm">' + esc(p ? p.dir : 'HI-Z') + '</span></td>'
        + '<td class="px-gutter-md py-gutter-sm ' + (active ? 'text-dark-tertiary' : 'text-dark-on-surface-variant') + ' text-right"><span data-design-text-token="mono-sm">' + esc(p ? (p.value + ' · ' + p.activity) : 'Unused') + '</span></td></tr>';
    }).join('');
    syncPhonePin();
  }
  function updateCycle(stats) {
    var c = $('#m-cycle');
    if (c && stats) c.textContent = 'FUNC ' + stats.total_functions + '/' + stats.budget;
  }

  // ---------------------------------------------------------------- Actions
  function logErrors(errors) {
    errLine = (errors[0] && errors[0].line) || 0; renderGutter();
    errors.forEach(function (d) {
      appendLog('[compile] ' + (d.file ? d.file + ':' : '') + 'line ' + d.line + ':' + d.col + ' ' + d.msg, 'wb-log-err');
    });
  }
  async function runSim() {
    if (!codeEl) return;
    setBadge('run', 'RUNNING'); setBadge('run', 'RUNNING');
    var btn = $('#m-btn-run'); if (btn) btn.style.opacity = '.7';
    try {
      if (!hasHost) { appendLog('[run] preview mode: install the APK to run real S6F0M bytecode.', 'wb-log-err'); setBadge('halt'); return; }
      var r = await hostCall('run', { content: codeEl.value, name: currentName, cycles: 2 });
      if (r.errors) { logErrors(r.errors); appendLog('[run] compile failed.', 'wb-log-err'); setBadge('err', 'ERROR'); return; }
      if (r.error) { appendLog('[run] ' + r.error, 'wb-log-err'); setBadge('err', 'ERROR'); return; }
      errLine = r.error_line || 0; renderGutter();
      var lines = String(r.log || '').replace(/\r\n/g, '\n').replace(/\n+$/, '').split('\n');
      if (lines.length === 1 && lines[0] === '') lines = [];
      lines.forEach(function (line) {
        var cls = 'text-dark-on-surface';
        if (line.indexOf('[hw]') === 0) cls = 'wb-log-dim';
        else if (line.toLowerCase().indexOf('error') >= 0) cls = 'wb-log-err';
        else if (line.indexOf('S6F0M') === 0) cls = 'wb-log-ice';
        appendLog(line, cls);
      });
      if (r.runtime_error) appendLog(r.runtime_error, 'wb-log-err');
      appendLog('[run] simulated ' + r.cycles + ' Pool pass(es) · ' + r.stats.total_functions + '/200 functions · ' + r.module_bytes + ' B bytecode · ' + r.memory.ram_used_kb.toFixed(1) + ' KB RAM', 'wb-log-ice');
      updateMemory(r.memory); updatePins(r.pins); updateCycle(r.stats);
      setBadge(r.runtime_error ? 'err' : 'halt', r.runtime_error ? 'ERROR' : 'HALTED');
    } catch (e) { appendLog('[run] ' + e.message, 'wb-log-err'); setBadge('err', 'ERROR'); }
    finally { if (btn) btn.style.opacity = ''; }
  }
  async function doOpen() {
    try {
      var r = await hostCall('open', {});
      if (!r || r.canceled) return;
      if (r.error) { appendLog('[open] ' + r.error, 'wb-log-err'); return; }
      currentPath = r.path || null; setEditor(r.content, r.name); appendLog('[miles] opened ' + (r.path || r.name), 'wb-log-dim');
    } catch (e) { appendLog('[open] ' + e.message, 'wb-log-err'); }
  }
  async function doSave(saveAs) {
    try {
      var r = await hostCall('save', { content: codeEl ? codeEl.value : '', name: currentName, saveAs: !!saveAs });
      if (!r || r.canceled) return;
      if (r.error) { appendLog('[save] ' + r.error, 'wb-log-err'); return; }
      currentPath = r.path || null; currentName = r.name; renderGutter(); appendLog('[miles] saved ' + currentName, 'wb-log-dim');
    } catch (e) { appendLog('[save] ' + e.message, 'wb-log-err'); }
  }
  async function saveLogs() {
    try {
      var r = await hostCall('save_logs', { content: uartLog ? uartLog.innerText : '', name: currentName.replace(/\.[^.]+$/, '') + '.log' });
      if (!r || r.canceled) return;
      if (r.error) appendLog('[logs] ' + r.error, 'wb-log-err'); else appendLog('[miles] logs saved ' + r.path, 'wb-log-dim');
    } catch (e) { appendLog('[logs] ' + e.message, 'wb-log-err'); }
  }
  async function doBuild() {
    var btn = $('#m-btn-run'); if (btn) btn.style.opacity = '.7';
    setBadge('run', 'BUILDING');
    try {
      var r = await hostCall('build', { content: codeEl ? codeEl.value : '', name: currentName });
      if (!r || r.canceled) { setBadge('halt'); return; }
      if (r.errors) { logErrors(r.errors); appendLog('[build] compile failed.', 'wb-log-err'); setBadge('err', 'ERROR'); return; }
      if (r.error) { appendLog('[build] ' + r.error, 'wb-log-err'); setBadge('err', 'ERROR'); return; }
      appendLog('[build] UF2 saved: ' + r.path + ' (' + r.bytes + ' bytes, ' + r.blocks + ' blocks)', 'wb-log-ice');
      appendLog('[build] Hold BOOT, plug USB, copy the .uf2 to RPI-RP2.', 'wb-log-dim');
      setBadge('halt');
    } catch (e) { appendLog('[build] ' + e.message, 'wb-log-err'); setBadge('err', 'ERROR'); }
    finally { if (btn) btn.style.opacity = ''; }
  }

  // ---------------------------------------------------------------- Boards / USB
  var boards = { xiao: [], all: [] };
  var serialOn = false, previewKind = 'cdc', serialTimer = null;
  function updateConnBadge() {
    var badge = $('#m-conn-badge'); if (!badge) return;
    var text = $('#m-conn-text');
    badge.classList.remove('is-xiao', 'is-boot', 'is-busy');
    if (serialOn) { badge.classList.add('is-xiao'); text.textContent = 'Serial connected'; return; }
    if (boards.xiao && boards.xiao.length) {
      var d = boards.xiao[0];
      if (d.kind === 'bootsel') { badge.classList.add('is-boot'); text.textContent = 'BOOTSEL · RPI-RP2'; }
      else { badge.classList.add('is-xiao'); text.textContent = 'XIAO connected'; }
    } else text.textContent = 'No XIAO found';
  }
  async function refreshBoards(show) {
    if (!hasHost) return;
    var b = $('#m-conn-badge'); if (b) b.classList.add('is-busy');
    try {
      var r = await hostCall('list_boards', {});
      boards = r || { xiao: [], all: [] };
      updateConnBadge(); if (show) showBoardsModal();
    } catch (e) { updateConnBadge(); }
  }
  function deviceRows(list, emptyText) {
    if (!list || !list.length) return '<div class="wb-muted">' + esc(emptyText) + '</div>';
    return '<div class="wb-list">' + list.map(function (d) {
      var tag = d.kind === 'bootsel' ? '<span class="wb-tag amber">BOOTSEL</span>' : d.kind === 'cdc' ? '<span class="wb-tag ice">SERIAL</span>' : '<span class="wb-tag">USB</span>';
      return '<div class="wb-fn-row"><div style="display:flex;align-items:center;justify-content:space-between;gap:8px;"><span class="sig">' + esc(d.name || d.product || 'USB device') + '</span>' + tag + '</div>'
        + '<span class="doc">' + esc([d.vid ? 'VID ' + d.vid : '', d.pid ? 'PID ' + d.pid : '', d.product || ''].filter(Boolean).join(' · ')) + '</span></div>';
    }).join('') + '</div>';
  }
  function showBoardsModal() {
    var body = '<p>XIAO RP2040 boards on all USB ports are detected automatically. Every connected USB device is listed here.</p>'
      + '<div style="font-family:\'JetBrains Mono\',monospace;font-size:11px;color:#93C5FD;margin:8px 0 6px;">XIAO RP2040</div>' + deviceRows(boards.xiao, 'No XIAO RP2040 detected. Use a USB OTG cable and check power.')
      + '<div style="font-family:\'JetBrains Mono\',monospace;font-size:11px;color:#94A3B8;margin:14px 0 6px;">ALL CONNECTED USB DEVICES</div>' + deviceRows(boards.all, 'No USB devices found.');
    openModal({ title: 'Boards & USB', subtitle: 'usb host · auto scan', body: body, actions: [
      { label: 'Refresh', onClick: function () { setTimeout(function () { refreshBoards(true); }, 180); } },
      { label: 'Serial Monitor', onClick: function () { setTimeout(showSerialModal, 120); } },
      { label: 'Close', primary: true }
    ] });
  }
  function showSerialModal() {
    var ports = (boards.xiao || []).filter(function (d) { return d.kind === 'cdc' && d.path; });
    var body = '<p>USB serial CDC at 115200 8N1. Works with XIAO CDC firmware (Arduino, MicroPython, CircuitPython). S6F0M v' + esc(BOOT.version) + ' UF2 firmware uses UART0 on D6/D7, so use a USB-UART adapter on D6/D7 for that build.</p>';
    if (serialOn) body += '<div class="wb-warn" style="margin-bottom:10px;">Connected. Runner tab shows live lines. Use the REPL box to send text.</div>';
    if (!ports.length) body += '<div class="wb-warn">No XIAO serial port found. Plug in the board and refresh.</div>';
    else body += '<div class="wb-list">' + ports.map(function (d) {
      return '<div class="wb-fn-row" style="flex-direction:row;align-items:center;justify-content:space-between;gap:8px;"><div><div class="sig">' + esc(d.name || 'XIAO serial') + '</div><div class="doc">USB CDC · 115200 8N1</div></div>'
        + '<button type="button" class="wb-btn small" data-conn-port="' + esc(d.path) + '">Connect</button></div>';
    }).join('') + '</div>';
    openModal({ title: 'Serial Monitor', subtitle: 'usb cdc · 115200', body: body, actions: [
      { label: 'Refresh', onClick: function () { setTimeout(function () { refreshBoards(false).then(showSerialModal); }, 100); } },
      { label: 'Disconnect', danger: true, onClick: async function () { await disconnectSerial(); } },
      { label: 'Close', primary: true }
    ] });
    $$('[data-conn-port]').forEach(function (b) {
      b.addEventListener('click', async function () {
        try { await connectSerial(b.getAttribute('data-conn-port')); b.textContent = 'Connected'; b.disabled = true; }
        catch (e) { appendLog('[serial] ' + e.message, 'wb-log-err'); }
      });
    });
  }
  async function connectSerial(path) {
    var r = await hostCall('serial_connect', { path: path, baud: 115200 });
    if (!r || !r.ok) throw new Error((r && r.error) || 'cannot open USB serial');
    serialOn = true; updateConnBadge(); appendLog('[serial] connected @ 115200 8N1', 'wb-log-ice'); pollSerial();
  }
  async function disconnectSerial() {
    if (!serialOn) return;
    serialOn = false; try { await hostCall('serial_disconnect', {}); } catch (e) {}
    updateConnBadge(); appendLog('[serial] disconnected', 'wb-log-amber');
  }
  async function pollSerial() {
    if (!serialOn || !hasHost) return;
    try {
      var r = await hostCall('serial_poll', {});
      if (r && r.lines && r.lines.length) r.lines.forEach(function (l) { appendLog(l, 'text-dark-on-surface'); });
      if (!r || !r.connected) { serialOn = false; updateConnBadge(); appendLog('[serial] port closed', 'wb-log-amber'); return; }
    } catch (e) { serialOn = false; updateConnBadge(); appendLog('[serial] read error: ' + e.message, 'wb-log-err'); return; }
    if (serialOn) serialTimer = setTimeout(pollSerial, 350);
  }
  function showWipeModal() {
    var xiao = boards.xiao || [];
    var cdc = xiao.filter(function (d) { return d.kind === 'cdc' && d.path; });
    var boot = xiao.filter(function (d) { return d.kind === 'bootsel'; });
    var body = '<p><strong style="color:#E2E8F0;">Wipe</strong> erases the full 2 MB RP2040 flash over PICOBOOT, then leaves the board in BOOTSEL so you can flash a new UF2.</p>'
      + '<div style="margin:8px 0 12px;"><div class="wb-kv"><span class="k">1 · Detect</span><span class="v">XIAO CDC or BOOTSEL over USB OTG</span></div>'
      + '<div class="wb-kv"><span class="k">2 · Erase</span><span class="v">512 sectors × 4 KB from 0x10000000</span></div>'
      + '<div class="wb-kv"><span class="k">3 · Flash</span><span class="v">copy a new .uf2 to RPI-RP2 from a computer</span></div></div>';
    if (!cdc.length && !boot.length) body += '<div class="wb-warn">No XIAO found. Connect it with a USB OTG cable. Hold BOOT while plugging in to enter BOOTSEL.</div>';
    if (boot.length) body += '<button type="button" class="wb-btn danger" id="wb-do-wipe-boot" style="width:100%;margin-top:4px;">Erase flash on BOOTSEL device</button>';
    if (cdc.length) body += '<div class="wb-list" style="margin-top:8px;">' + cdc.map(function (d) {
      return '<div class="wb-fn-row" style="flex-direction:row;align-items:center;justify-content:space-between;gap:8px;"><div><div class="sig">' + esc(d.name || 'XIAO CDC') + '</div><div class="doc">1200-baud touch, then PICOBOOT erase</div></div>'
        + '<button type="button" class="wb-btn small danger" data-wipe-port="' + esc(d.path) + '">Wipe</button></div>';
    }).join('') + '</div>';
    body += '<p style="margin-top:12px;">Wipe needs the USB permission pop-up. This action cannot be undone.</p>';
    openModal({ title: 'Wipe flash', subtitle: 'picoboot · erase 2 MB', body: body, actions: [
      { label: 'Refresh', onClick: function () { setTimeout(function () { refreshBoards(false).then(showWipeModal); }, 100); } },
      { label: 'Close', primary: true }
    ] });
    function runWipe(path, btn) {
      if (btn) { btn.disabled = true; btn.textContent = 'Erasing...'; }
      appendLog('[wipe] starting PICOBOOT erase...', 'wb-log-amber');
      hostCall('wipe', { path: path || '' }).then(function (r) {
        if (r && r.ok) { appendLog('[wipe] ' + r.message, 'wb-log-ice'); if (btn) btn.textContent = 'Erased'; }
        else { appendLog('[wipe] ' + ((r && (r.message || r.error)) || 'wipe failed'), 'wb-log-err'); if (btn) { btn.disabled = false; btn.textContent = 'Retry wipe'; } }
        setTimeout(function () { refreshBoards(false); }, 900);
      }).catch(function (e) { appendLog('[wipe] ' + e.message, 'wb-log-err'); if (btn) { btn.disabled = false; btn.textContent = 'Retry wipe'; } });
    }
    var bootBtn = $('#wb-do-wipe-boot'); if (bootBtn && boot.length) bootBtn.addEventListener('click', function () { runWipe(boot[0].path || '', bootBtn); });
    $$('[data-wipe-port]').forEach(function (b) { b.addEventListener('click', function () { runWipe(b.getAttribute('data-wipe-port'), b); }); });
  }

  // ---------------------------------------------------------------- Convert
  function openConvertModal() {
    var body = '<p>Convert an Arduino sketch or C++ library file into S6F0M. Supported subset: Wire register I2C, Serial print, pin/delay/analog helpers, local declarations, if/else, while and return. Unsupported code is skipped with warnings.</p>'
      + '<button type="button" class="wb-card" id="m-conv-file" style="width:100%;"><span class="wb-card-title">Choose .cpp / .h / .ino file</span><span class="wb-card-desc">The Rust converter runs on the phone.</span></button>';
    openModal({ title: 'Convert Library', subtitle: 'arduino / c++ -> s6f0m', body: body, actions: [{ label: 'Close', primary: true }] });
    $('#m-conv-file').addEventListener('click', function () {
      hostCall('convert', { mode: 'file' }).then(function (r) {
        if (!r || r.canceled) return;
        showConvertResult(r);
      }).catch(function (e) { appendLog('[convert] ' + e.message, 'wb-log-err'); });
    });
  }
  function showConvertResult(r) {
    if (!r) return;
    if (r.error) { openModal({ title: 'Convert Library', body: '<div class="wb-warn wb-err">' + esc(r.error) + '</div>', actions: [{ label: 'Close', primary: true }] }); return; }
    var warn = '';
    if (r.warnings && r.warnings.length) warn += '<div class="wb-warn" style="margin-bottom:8px;">Warnings: ' + esc(r.warnings.join(' · ')) + '</div>';
    if (r.skipped && r.skipped.length) warn += '<div class="wb-warn" style="margin-bottom:8px;">Skipped: ' + esc(r.skipped.join(' · ')) + '</div>';
    var body = '<p>' + (r.is_sketch ? 'Converted sketch ready for State/Pool.' : 'Converted Fog <code>' + esc(r.fog_name) + '</code> with ' + (r.converted ? r.converted.length : 0) + ' craft(s).') + '</p>'
      + (warn || '<div style="height:8px;"></div>') + '<pre class="wb-pre">' + esc(r.source) + '</pre>';
    var actions = [{ label: 'Insert', onClick: function () { setEditor(r.source, r.is_sketch ? 'sketch.mfbs' : r.fog_name + '.mfbs'); appendLog('[convert] inserted ' + (r.is_sketch ? 'sketch' : 'Fog ' + r.fog_name), 'wb-log-ice'); } }];
    if (!r.is_sketch) actions.push({ label: 'Save Fog', primary: true, onClick: async function () {
      try {
        var sr = await hostCall('save_fog', { name: r.fog_name, source: r.source });
        if (sr && sr.path) appendLog('[convert] saved ' + sr.path, 'wb-log-ice');
        else if (sr && sr.error) appendLog('[convert] ' + sr.error, 'wb-log-err');
      } catch (e) { appendLog('[convert] ' + e.message, 'wb-log-err'); }
    } });
    actions.push({ label: 'Close', primary: !r.is_sketch });
    openModal({ title: r.is_sketch ? 'Converted Sketch' : 'Converted Fog · ' + r.fog_name, subtitle: 's6f0m convert', body: body, actions: actions });
  }

  // ---------------------------------------------------------------- Functions / Docs
  var FN_GROUPS = [
    { name: 'GPIO', items: [['knot', 'knot(pin, mode)', 'Set pin mode: look, drive, rise, fall.', 'knot('], ['lume', 'lume(pin, on)', 'Digital write. on/1 = HIGH.', 'lume('], ['grab', 'grab(pin)', 'Digital read; returns 1 or 0.', 'grab('], ['flip', 'flip(pin)', 'Toggle a pin configured as drive.', 'flip('], ['blink', 'blink(pin, times, on_ms, off_ms)', 'Blocking blink.', 'blink(']] },
    { name: 'PWM & RGB', items: [['glow', 'glow(pin, percent)', 'Hardware PWM 0..100 on pins and RGB LED.', 'glow('], ['dim', 'dim(pin)', 'Set PWM pin to 0 percent.', 'dim('], ['fade', 'fade(pin, from, to, ms)', 'Blocking PWM fade.', 'fade('], ['tint', 'tint(r, g, b)', 'Set onboard RGB LED, each 0..100.', 'tint(']] },
    { name: 'Analog & Time', items: [['sense', 'sense(pin)', 'Raw 12-bit ADC 0..4095 on D0..D3.', 'sense('], ['volt', 'volt(pin)', 'ADC voltage in millivolts.', 'volt('], ['fever', 'fever()', 'On-die temperature in Celsius.', 'fever()'], ['rest', 'rest(ms)', 'Sleep in milliseconds.', 'rest('], ['tick', 'tick()', 'Milliseconds since boot.', 'tick()'], ['mote', 'mote()', 'Microseconds since boot.', 'mote()'], ['reboot', 'reboot()', 'Reset the microcontroller.', 'reboot()']] },
    { name: 'UART', items: [['yell', 'yell(value, ...)', 'Print values then newline.', 'yell('], ['uartopen', 'uartopen(tx, rx, baud)', 'UART0 on D6/D7.', 'uartopen('], ['uartput', 'uartput(byte)', 'Send one byte.', 'uartput('], ['uartget', 'uartget()', 'Read one byte or -1.', 'uartget()'], ['uarttext', 'uarttext(text)', 'Send text.', 'uarttext(']] },
    { name: 'I2C', items: [['wire', 'wire(sda, scl, hz)', 'Start software I2C (D4, D5 by default).', 'wire('], ['tell', 'tell(addr, byte, ...)', 'I2C write bytes.', 'tell('], ['fetch', 'fetch(addr, reg, count)', 'I2C register read list.', 'fetch('], ['hear', 'hear(addr, count)', 'Raw I2C read list.', 'hear('], ['ping', 'ping(addr)', 'I2C ACK check, 1 or 0.', 'ping('], ['sniff', 'sniff()', 'Scan I2C addresses 0x08..0x77.', 'sniff()']] },
    { name: 'SPI & NeoPixel', items: [['spinew', 'spinew(sck, miso, mosi, hz)', 'SPI0 on D8/D9/D10.', 'spinew('], ['spixfer', 'spixfer(byte)', 'Transfer one SPI byte.', 'spixfer(']] },
    { name: 'NeoPixel', items: [['neoset', 'neoset(pin, count)', 'WS2812 strip 1..64 pixels; NEOPIX powers NEOPWR.', 'neoset('], ['neopaint', 'neopaint(pin, index, r, g, b)', 'Set pixel RGB 0..255.', 'neopaint('], ['neoshow', 'neoshow(pin)', 'Latch the strip with WS2812 timing.', 'neoshow('], ['neoclear', 'neoclear(pin)', 'Clear pixels and show.', 'neoclear('], ['neobright', 'neobright(pin, percent)', 'Scale brightness 0..100.', 'neobright(']] },
    { name: 'Lists, Math', items: [['count', 'count(value)', 'Length of list or string.', 'count('], ['push', 'push(list, value)', 'Append a number.', 'push('], ['whole', 'whole(value)', 'Truncate toward zero.', 'whole('], ['real', 'real(value)', 'Convert to number.', 'real('], ['text', 'text(value)', 'Convert to text.', 'text('], ['bind', 'bind(value, low, high)', 'Clamp a number.', 'bind('], ['mix', 'mix(a, b, t)', 'Linear mix.', 'mix('], ['roll', 'roll(n)', 'Random integer 0..n-1.', 'roll('], ['sow', 'sow(seed)', 'Seed random.', 'sow('], ['root', 'root(x)', 'Square root.', 'root('], ['sine', 'sine(degrees)', 'Sine in degrees.', 'sine('], ['cosine', 'cosine(degrees)', 'Cosine in degrees.', 'cosine(']] }
  ];
  // Rows use [key, signature, doc, insert-text].
  var ALIAS_ITEMS = [
    ['start', 'Setup { ... } / Start { ... }', 'Runs once at startup. Same as State.', 'Setup {\n  \n}'],
    ['forever', 'Forever { ... }', 'Loops after Setup. Same as Pool.', 'Forever {\n  \n}'],
    ['let', 'let x = 0 / var x = 0', 'Declare a variable. Same as hold.', 'let '],
    ['fn', 'fn name() { ... }', 'Define a helper. Also func and def. Same as craft.', 'fn '],
    ['if', 'if cond { ... } else { ... }', 'Conditional with elif, else and otherwise.', 'if '],
    ['while', 'while cond { } / until cond { }', 'Loop while true, or until true.', 'while '],
    ['loop', 'loop { ... }', 'Repeat forever until break.', 'loop {\n  \n}'],
    ['repeat', 'repeat n as i { ... }', 'Repeat n times. Same as ring.', 'repeat '],
    ['break', 'break / continue', 'Leave or skip a loop. Same as halt / skip.', 'break'],
    ['return', 'return value', 'Leave a helper with a value. Same as give.', 'return '],
    ['onoff', 'on(pin) / off(pin)', 'Turn a pin on or off. Sets it to output automatically.', 'on('],
    ['write', 'write(pin, value) / read(pin)', 'Digital write and read. Same as lume and grab.', 'write('],
    ['mode', 'mode(pin, output)', 'Pin mode: input, output, pullup, pulldown.', 'mode('],
    ['print', 'print(...) / say(...)', 'Print to the console. Same as yell.', 'print('],
    ['sleep', 'wait(ms) / sleep(ms) / delay(ms)', 'Sleep in milliseconds. Same as rest.', 'sleep('],
    ['math', 'sin / cos / sqrt', 'Math helpers. Same as sine, cosine and root.', 'sin('],
    ['random', 'random(n) / seed(n)', 'Random 0..n-1 and seed. Same as roll and sow.', 'random('],
    ['values', 'true / false / yes / no / high / low', 'Truth words. high/yes/on = 1, low/no/off = 0.', 'high'],
    ['ops', '&& || ! x++ x--', 'C-style and, or, not, increment and decrement.', '&&'],
    ['pins', 'LED / NEOPIXEL', 'Short pin names: LED means LEDR, NEOPIXEL means NEOPIX.', 'LED'],
    ['comment', '// comment', 'Line comment. Same as #.', '// ']
  ];
  var FOG_ITEMS = [['use Halo', 'halo(pin, count, phase)', 'Built-in Fog helper for a rotating rainbow strip.', 'use Halo'], ['use Beacon', 'beacon(pin, times, on_ms, off_ms)', 'Built-in Fog helper to blink a pin.', 'use Beacon'], ['use Npxlm', 'pxlcolor("red") / pxlwrite(100, 0, 0)', 'NPXLM Fog: NeoPixel named colour and 0..100 brightness.', 'use Npxlm\npxlcolor("red")'], ['use Npxlm', 'pxlrgb(speed, seconds)', 'NPXLM Fog: NeoPixel hue rainbow, speed 1..10.', 'pxlrgb(5, 2)'], ['use Npxlm', 'pwmcolor("blue") / pwmwrite(80, 10, 50)', 'NPXLM Fog: onboard PWM RGB named colour and 0..100 brightness.', 'pwmcolor("blue")'], ['use Npxlm', 'pwmrgb(speed, seconds)', 'NPXLM Fog: onboard PWM RGB hue rainbow, speed 1..10.', 'pwmrgb(5, 2)'], ['use Npxlm', 'pxloff() / pwmoff()', 'NPXLM Fog: turn the NeoPixel or PWM RGB LED off.', 'pwmoff()']];
  function showFunctionGroup(groupName) {
    var body = $('#m-fn-body'); if (!body) return;
    $$('.wb-chip[data-fn-group]').forEach(function (c) { c.classList.toggle('active', c.getAttribute('data-fn-group') === groupName); });
    var items = [];
    if (groupName === 'Easy words') { items = ALIAS_ITEMS; }
    else if (groupName === 'Fogs') { FOG_ITEMS.forEach(function (f) { items.push(f); }); (BOOT.fogs || []).forEach(function (n) { items.push(['use ' + n, 'Fog ' + n, 'Fog from app fogs/' + n + '.fog.', 'use ' + n]); }); }
    else { var g = FN_GROUPS.filter(function (x) { return x.name === groupName; })[0]; items = g ? g.items : []; }
    body.innerHTML = '<div class="wb-muted" style="margin-bottom:8px;">Tap a row to insert it into the editor.</div><div class="wb-list">' + items.map(function (fn) {
      return '<button type="button" class="wb-fn-row" data-insert="' + esc(fn[3]) + '" style="text-align:left;cursor:pointer;"><span class="sig">' + esc(fn[1]) + '</span><span class="doc">' + esc(fn[2]) + '</span></button>';
    }).join('') + '</div>';
    $$('[data-insert]', body).forEach(function (row) { row.addEventListener('click', function () { insertSnippet(row.getAttribute('data-insert')); closeModal(); }); });
  }
  function showFunctionsModal() {
    var body = document.createElement('div');
    var groups = FN_GROUPS.map(function (g) { return g.name; }).concat(['Easy words', 'Fogs']);
    body.innerHTML = '<div class="wb-chips">' + groups.map(function (g) { return '<button type="button" class="wb-chip" data-fn-group="' + esc(g) + '">' + esc(g) + '</button>'; }).join('') + '</div><div id="m-fn-body"></div>';
    openModal({ title: 'Functions', subtitle: 'built-ins + Fogs', body: body, actions: [{ label: 'Close', primary: true }] });
    $$('.wb-chip[data-fn-group]', body).forEach(function (chip) { chip.addEventListener('click', function () { showFunctionGroup(chip.getAttribute('data-fn-group')); }); });
    showFunctionGroup('GPIO');
  }
  function showDocsModal() {
    var body = '<p>S6F0M compiles to its own bytecode (S6F1) and a direct-register RP2040 runtime. It does not generate C++, Arduino or Python.</p>'
      + '<div class="wb-kv"><span class="k">Program</span><span class="v">State { } runs once; Pool { } loops.</span></div>'
      + '<div class="wb-kv"><span class="k">Crafts</span><span class="v">craft name(a, b) { give value }</span></div>'
      + '<div class="wb-kv"><span class="k">Fogs</span><span class="v">Fog Name { craft fn(...) { ... } } · use Name</span></div>'
      + '<div class="wb-kv"><span class="k">Control</span><span class="v">hold/let x = 0 · when/if cond { } · while/during cond { } · ring/repeat n as i { } · give/return value</span></div>'
      + '<div class="wb-kv"><span class="k">Easy syntax</span><span class="v">Setup / Forever · print · sleep · on(pin) / off(pin) · && || ! · x++ · break / continue</span></div>'
      + '<div class="wb-kv"><span class="k">Pins</span><span class="v">D0..D10 · LEDR LEDG LEDB · NEOPIX · NEOPWR · look / drive / rise / fall</span></div>'
      + '<div class="wb-kv"><span class="k">D0..D3</span><span class="v">GPIO26..29 · ADC0..3 · PWM5A/5B/6A/6B</span></div>'
      + '<div class="wb-kv"><span class="k">D4 / D5</span><span class="v">GPIO6 / GPIO7 · software I2C SDA/SCL</span></div>'
      + '<div class="wb-kv"><span class="k">D6 / D7</span><span class="v">GPIO0 / GPIO1 · UART0 TX/RX 115200 8N1</span></div>'
      + '<div class="wb-kv"><span class="k">D8 / D9 / D10</span><span class="v">GPIO2 SCK · GPIO4 MISO · GPIO3 MOSI</span></div>'
      + '<div class="wb-kv"><span class="k">Onboard</span><span class="v">NEOPIX GPIO12 + NEOPWR GPIO11 · LEDR 17 · LEDG 16 · LEDB 25 (active-LOW)</span></div>'
      + '<div class="wb-kv"><span class="k">Limits</span><span class="v">200 functions · 48 globals · 12 lists × 32 · 1024 B strings · 264 KB RAM · 2 MB flash</span></div>'
      + '<p style="margin-top:10px;">Console is USB CDC 2e8a:000a and UART0 on D6/D7. Every S6F0M program supports 1200-baud BOOTSEL touch and sends startup RAM data.</p>';
    openModal({ title: 'Docs', subtitle: 's6f0m · xiao rp2040', body: body, actions: [{ label: 'Close', primary: true }] });
  }

  // ---------------------------------------------------------------- Shortcuts
  function showShortcutsModal() {
    var keys = [
      ['Ctrl + Enter / F5', 'Run simulation'],
      ['Ctrl + S', 'Save .mfbs'],
      ['Ctrl + Shift + S', 'Save As'],
      ['Ctrl + O', 'Open .mfbs'],
      ['Ctrl + N', 'New file'],
      ['Ctrl + B', 'Build UF2'],
      ['Ctrl + /', 'Toggle # comment'],
      ['Ctrl + R', 'Reset simulation and run'],
      ['Shift + F5 / F10', 'Halt / step (with a keyboard)'],
      ['F1', 'This shortcut list'],
      ['Esc', 'Close pop-up']
    ];
    var body = '<p>These keys work with a hardware or Bluetooth keyboard. The transport buttons work by touch on a phone.</p>'
      + '<div class="wb-list">' + keys.map(function (k) {
        return '<div class="wb-kv"><span class="k">' + esc(k[1]) + '</span><span class="v"><kbd class="wb-kbd">' + esc(k[0]) + '</kbd></span></div>';
      }).join('') + '</div>';
    openModal({ title: 'Keyboard Shortcuts', subtitle: 'phone workbench', body: body, actions: [{ label: 'Close', primary: true }] });
  }
  function handlePhoneShortcut(action) {
    switch (action) {
      case 'run': runSim(); break;
      case 'halt': { var h = $('#m-btn-halt'); if (h) h.click(); break; }
      case 'step': { var s = $('#m-btn-step'); if (s) s.click(); break; }
      case 'reset': { var r = $('#m-btn-reset'); if (r) r.click(); break; }
      case 'save': doSave(false); break;
      case 'save_as': doSave(true); break;
      case 'open': doOpen(); break;
      case 'new': doNew(); break;
      case 'build': doBuild(); break;
      case 'comment': toggleComment(); break;
      case 'shortcuts': showShortcutsModal(); break;
    }
  }
  window.__s6Shortcut = handlePhoneShortcut;
  window.addEventListener('keydown', function (e) {
    var mod = e.ctrlKey || e.metaKey;
    var k = (e.key || '').toLowerCase();
    if (e.key === 'F5') { e.preventDefault(); handlePhoneShortcut(e.shiftKey ? 'halt' : 'run'); return; }
    if (e.key === 'F10') { e.preventDefault(); handlePhoneShortcut('step'); return; }
    if (e.key === 'F1') { e.preventDefault(); handlePhoneShortcut('shortcuts'); return; }
    if (e.key === 'Escape' && activeModal) { closeModal(); return; }
    if (!mod || e.altKey) return;
    if (k === 's') { e.preventDefault(); e.stopPropagation(); handlePhoneShortcut(e.shiftKey ? 'save_as' : 'save'); }
    else if (k === 'o') { e.preventDefault(); e.stopPropagation(); handlePhoneShortcut('open'); }
    else if (k === 'n') { e.preventDefault(); e.stopPropagation(); handlePhoneShortcut('new'); }
    else if (k === 'enter') { e.preventDefault(); e.stopPropagation(); handlePhoneShortcut('run'); }
    else if (k === 'b') { e.preventDefault(); e.stopPropagation(); handlePhoneShortcut('build'); }
    else if (k === 'r') { e.preventDefault(); e.stopPropagation(); handlePhoneShortcut('reset'); }
    else if (k === '/') { e.preventDefault(); e.stopPropagation(); handlePhoneShortcut('comment'); }
  });

  // ---------------------------------------------------------------- Miles menu
  function openMilesMenu() {
    var items = [
      ['Open', 'folder_open', 'Open .mfbs file', doOpen],
      ['Save', 'save', 'Save to current file', function () { doSave(false); }],
      ['Save As', 'save_as', 'Choose a new .mfbs name', function () { doSave(true); }],
      ['Convert Library', 'transform', 'Arduino / C++ to S6F0M', openConvertModal],
      ['Save Logs', 'receipt_long', 'Export UART log', saveLogs],
      ['Boards & USB', 'usb', 'Detect XIAO and all USB devices', function () { refreshBoards(true); }],
      ['Serial Monitor', 'cable', 'Connect USB CDC serial', showSerialModal],
      ['Wipe', 'delete_sweep', 'Erase RP2040 flash', showWipeModal],
      ['Build UF2', 'memory', 'Compile and save a .uf2', doBuild],
      ['Functions', 'function', 'All built-ins and Fogs', showFunctionsModal],
      ['Shortcuts', 'keyboard', 'Keyboard shortcuts', showShortcutsModal],
      ['Docs', 'menu_book', 'Language and pin map', showDocsModal]
    ];
    var body = '<div class="wb-grid2">' + items.map(function (it, i) {
      return '<button type="button" class="wb-card" data-miles-idx="' + i + '"><span class="material-symbols-outlined" style="font-size:20px;color:#93C5FD;" aria-hidden="true">' + it[1] + '</span>'
        + '<span class="wb-card-title">' + esc(it[0]) + '</span><span class="wb-card-desc">' + esc(it[2]) + '</span></button>';
    }).join('') + '</div>';
    openModal({ title: 'Miles', subtitle: 'workbench actions', body: body, actions: [{ label: 'Close', primary: true }] });
    $$('[data-miles-idx]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        var fn = items[parseInt(btn.getAttribute('data-miles-idx'), 10)][3];
        closeModal();
        setTimeout(function () { fn(); }, 170);
      });
    });
  }
  function setupHeader() {
    var header = document.querySelector('header'); if (!header) return;
    var badge = $('#mobile-exec-badge');
    var right = document.createElement('div'); right.className = 'm-header-right';
    header.appendChild(right);
    var miles = document.createElement('button'); miles.type = 'button'; miles.id = 'm-btn-miles'; miles.setAttribute('aria-label', 'Open Miles menu');
    miles.innerHTML = '<span class="material-symbols-outlined" aria-hidden="true">menu</span><span>Miles</span>';
    miles.addEventListener('click', openMilesMenu);
    var conn = document.createElement('span'); conn.id = 'm-conn-badge'; conn.className = 'wb-badge'; conn.innerHTML = '<span class="wb-dot"></span><span id="m-conn-text">USB scan</span>';
    right.appendChild(miles); right.appendChild(conn); if (badge) right.appendChild(badge);
  }
  function setupTransport() {
    var run = $('#m-btn-run');
    if (run) { var nr = run.cloneNode(true); run.parentNode.replaceChild(nr, run); nr.addEventListener('click', runSim); }
    var halt = $('#m-btn-halt');
    if (halt) { var nh = halt.cloneNode(true); halt.parentNode.replaceChild(nh, halt); nh.addEventListener('click', function () { setBadge('halt'); appendLog('[halt] simulation stops after the current run', 'wb-log-amber'); }); }
    var step = $('#m-btn-step');
    if (step) { var ns = step.cloneNode(true); step.parentNode.replaceChild(ns, step); ns.addEventListener('click', function () { appendLog('[step] one VM instruction maps to one step-over in the simulator', 'wb-log-dim'); }); }
    var reset = $('#m-btn-reset');
    if (reset) { var nrst = reset.cloneNode(true); reset.parentNode.replaceChild(nrst, reset); nrst.addEventListener('click', function () { appendLog('[reset] simulator cleared', 'wb-log-dim'); runSim(); }); }
    var bp = $('.text-signal-amber[data-design-text-token="mono-sm"]');
    if (bp && bp.textContent.indexOf('BP1') === 0) { bp.id = 'm-bp-label'; bp.textContent = 'BP0 · ' + currentName; }
  }
  function setupRepl() {
    var old = $('#m-repl-input'); if (!old) return;
    var repl = old.cloneNode(true); old.parentNode.replaceChild(repl, old);
    repl.addEventListener('keydown', async function (e) {
      if (e.key !== 'Enter') return;
      var text = repl.value.trim(); if (!text) return;
      repl.value = ''; appendLog('s6f> ' + text, 'text-dark-on-surface');
      if (serialOn) { try { await hostCall('serial_write', { data: text + '\r\n' }); } catch (err) { appendLog('[serial] ' + err.message, 'wb-log-err'); } return; }
      if (text === 'help') appendLog('run, clear, boards, or connect Serial Monitor from Miles.', 'wb-log-dim');
      else if (text === 'clear') uartLog.innerHTML = '';
      else if (text === 'run') runSim();
      else if (text === 'boards') refreshBoards(true);
      else if (/^[-+*/().\d\s]+$/.test(text)) { try { appendLog('=> ' + String(Function('"use strict";return (' + text + ')')()), 'wb-log-ice'); } catch (err) { appendLog('=> syntax error', 'wb-log-err'); } }
      else appendLog('=> try help, run, clear, boards or a number expression.', 'wb-log-dim');
    });
  }

  function wireExtraUI() {
    $$('.m-pad[data-mpin]').forEach(function (pad) {
      pad.addEventListener('click', function () {
        phonePin = pad.getAttribute('data-mpin') || 'D0';
        syncPhonePin();
      });
    });
    var roleSel = $('#m-pin-role');
    if (roleSel) roleSel.addEventListener('change', function () { syncPhonePin(); });
  }

  async function boot() {
    setupHeader();
    if (hasHost) {
      try {
        var b = await hostCall('boot', {});
        BOOT = Object.assign(BOOT, b || {});
        currentName = BOOT.name || 'rgb.mfbs'; currentPath = BOOT.path || null;
      } catch (e) { appendLog('[boot] ' + e.message, 'wb-log-err'); }
    }
    currentName = BOOT.name || currentName;
    setupEditor();
    setupTransport();
    setupRepl();
    wireExtraUI();
    if (uartLog) uartLog.innerHTML = '';
    appendLog('[workbench] S6F0M Workbench v' + (BOOT.version || '0.1.0') + ' · ' + (hasHost ? 'Rust native core' : 'preview'), 'wb-log-ice');
    appendLog('[workbench] last edited file: ' + currentName, 'wb-log-dim');
    appendLog('[workbench] Run compiles and simulates with the Rust VM. Miles has Files, Build UF2, Boards, Serial, Wipe, Functions and Docs.', 'wb-log-dim');
    updatePins([]);
    refreshBoards(false);
    // Fill Memory, XMAO and pin status with real simulation data on launch.
    if (hasHost) runSim();
    setInterval(function () { if (hasHost && !activeModal && !serialOn) refreshBoards(false); }, 4000);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot); else boot();
})();
