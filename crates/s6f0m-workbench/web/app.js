/* S6F0M Workbench app layer: editor, .mfbs files, Rust host bridge, Miles menu, pop-ups. */
(function () {
  'use strict';

  var BOOT = window.__BOOT || { content: '', name: 'untitled.mfbs', path: null, version: '0.1.0', fogs: [] };
  var hasHost = !!(window.ipc && typeof window.ipc.postMessage === 'function');
  var $ = function (sel, root) { return (root || document).querySelector(sel); };
  var $$ = function (sel, root) { return Array.prototype.slice.call((root || document).querySelectorAll(sel)); };

  function esc(value) {
    return String(value == null ? '' : value)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;').replace(/'/g, '&#39;');
  }
  function baseName(path) {
    if (!path) return 'untitled.mfbs';
    var parts = String(path).split(/[\\/]/);
    return parts[parts.length - 1] || 'untitled.mfbs';
  }
  function withMfbs(name) {
    var n = String(name || 'untitled').trim() || 'untitled';
    return /\.mfbs$/i.test(n) ? n : n.replace(/\.[^.]+$/, '') + '.mfbs';
  }

  // ------------------------------------------------------------------ host bridge
  var seq = 0;
  var pending = new Map();
  function hostCall(cmd, data) {
    if (!hasHost) {
      return Promise.reject(new Error('Desktop host bridge is not available in this preview.'));
    }
    return new Promise(function (resolve, reject) {
      var id = ++seq;
      var timer = setTimeout(function () {
        if (pending.has(id)) { pending.delete(id); reject(new Error('Host timed out on ' + cmd)); }
      }, 300000);
      pending.set(id, { resolve: resolve, reject: reject, timer: timer });
      try {
        window.ipc.postMessage(JSON.stringify({ id: id, cmd: cmd, data: data || {} }));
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
    if (result && result.__error) entry.reject(new Error(result.__error));
    else entry.resolve(result);
  };
  window.__hostEvent = function (name, payload) {
    if (name === 'serial' && payload && payload.line) appendLog(payload.line, 'text-dark-on-surface');
  };

  // ------------------------------------------------------------------ UART log
  var uartLog = $('#uart-log');
  function appendLog(msg, cls) {
    if (!uartLog) return;
    var line = document.createElement('div');
    line.className = (cls || 'text-dark-on-surface') + (String(cls || '').indexOf('wb-log-') === 0 ? '' : '');
    line.setAttribute('data-design-text-token', 'mono-sm');
    line.textContent = msg;
    uartLog.appendChild(line);
    while (uartLog.children.length > 400) uartLog.removeChild(uartLog.firstChild);
    uartLog.scrollTop = uartLog.scrollHeight;
  }

  // ------------------------------------------------------------------ Modal system
  var activeModal = null;
  function closeModal() {
    if (!activeModal) return;
    var m = activeModal;
    activeModal = null;
    m.overlay.classList.remove('show');
    m.overlay.style.pointerEvents = 'none';
    var finish = function () { if (m.overlay.parentNode) m.overlay.parentNode.removeChild(m.overlay); };
    var reduce = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    if (reduce) finish(); else setTimeout(finish, 180);
    if (m.resolve) m.resolve(null);
  }
  function openModal(opts) {
    closeModal();
    return new Promise(function (resolve) {
      var overlay = document.createElement('div');
      overlay.className = 'wb-overlay';
      overlay.setAttribute('role', 'presentation');
      var modal = document.createElement('div');
      modal.className = 'wb-modal' + (opts.wide ? ' wide' : '');
      modal.setAttribute('role', 'dialog');
      modal.setAttribute('aria-modal', 'true');
      modal.setAttribute('aria-label', opts.title || 'S6F0M dialog');
      var head = document.createElement('div');
      head.className = 'wb-modal-head';
      head.innerHTML = '<div><div class="wb-modal-title">' + esc(opts.title || '') + '</div>'
        + (opts.subtitle ? '<div class="wb-modal-sub">' + esc(opts.subtitle) + '</div>' : '') + '</div>';
      var x = document.createElement('button');
      x.type = 'button'; x.className = 'wb-x'; x.setAttribute('aria-label', 'Close dialog');
      x.innerHTML = '<span class="material-symbols-outlined" aria-hidden="true">close</span>';
      x.addEventListener('click', closeModal);
      head.appendChild(x);

      var body = document.createElement('div');
      body.className = 'wb-modal-body';
      if (opts.body instanceof Node) body.appendChild(opts.body);
      else body.innerHTML = opts.body || '';

      var foot = document.createElement('div');
      foot.className = 'wb-modal-foot';
      var actions = opts.actions || [{ label: 'Close' }];
      actions.forEach(function (a) {
        var b = document.createElement('button');
        b.type = 'button';
        b.className = 'wb-btn' + (a.primary ? ' primary' : '') + (a.danger ? ' danger' : '') + (a.ghost ? ' ghost' : '') + (a.small ? ' small' : '');
        b.textContent = a.label;
        b.addEventListener('click', function () {
          var keep = false;
          try {
            if (typeof a.onClick === 'function') {
              var r = a.onClick();
              if (r === true) keep = true;
            }
          } catch (e) {
            appendLog('[ui] ' + e.message, 'wb-log-err');
          }
          if (!keep && !a.stay) closeModal();
        });
        foot.appendChild(b);
      });

      modal.appendChild(head);
      modal.appendChild(body);
      if (actions.length) modal.appendChild(foot);
      overlay.appendChild(modal);
      overlay.addEventListener('mousedown', function (e) { if (e.target === overlay) closeModal(); });
      document.body.appendChild(overlay);
      activeModal = { overlay: overlay, resolve: resolve };
      requestAnimationFrame(function () { requestAnimationFrame(function () { overlay.classList.add('show'); }); });
    });
  }
  document.addEventListener('keydown', function (e) {
    if (e.key !== 'Escape') return;
    if (activeModal) { closeModal(); return; }
    var drop = $('#miles-dropdown');
    if (drop && !drop.hasAttribute('hidden')) {
      drop.setAttribute('hidden', '');
      var mb = $('#btn-miles-menu');
      if (mb) mb.setAttribute('aria-expanded', 'false');
    }
  });

  // ------------------------------------------------------------------ Editor
  var codeHost = $('#code-lines');
  var codeEl = null;
  var gutterEl = null;
  var bps = new Set();
  var errLine = 0;
  var currentName = BOOT.name || 'untitled.mfbs';
  var currentPath = BOOT.path || null;
  var autosaveTimer = null;
  var previewKind = 'cdc';

  function setupEditor() {
    if (!codeHost) return;
    codeHost.innerHTML = '<div class="wb-editor">'
      + '<div class="wb-gutter" id="wb-gutter" aria-label="Line numbers and breakpoints"></div>'
      + '<textarea id="wb-code" spellcheck="false" autocomplete="off" autocapitalize="off" wrap="off" aria-label="S6F0M source code" placeholder="Write S6F0M code here..."></textarea>'
      + '</div>';
    gutterEl = $('#wb-gutter');
    codeEl = $('#wb-code');
    codeEl.value = BOOT.content || '';
    gutterEl.addEventListener('click', function (e) {
      var row = e.target.closest('.wb-ln');
      if (!row) return;
      var n = parseInt(row.getAttribute('data-line'), 10);
      if (!n) return;
      if (bps.has(n)) bps.delete(n); else bps.add(n);
      renderGutter();
      appendLog('[debug] breakpoint ' + (bps.has(n) ? 'set' : 'cleared') + ' at line ' + n, 'wb-log-dim');
    });
    codeEl.addEventListener('scroll', function () {
      if (gutterEl) gutterEl.scrollTop = codeEl.scrollTop;
    });
    codeEl.addEventListener('input', function () {
      renderGutter();
      scheduleAutosave();
    });
    codeEl.addEventListener('keydown', function (e) {
      if (e.key === 'Tab') {
        e.preventDefault();
        var s = codeEl.selectionStart, t = codeEl.selectionEnd;
        codeEl.setRangeText('  ', s, t, 'end');
        renderGutter();
        scheduleAutosave();
      }
    });
    updateHeader();
    renderGutter();
  }

  function lineCount() { return codeEl ? codeEl.value.split('\n').length : 0; }
  function renderGutter() {
    if (!gutterEl || !codeEl) return;
    var n = Math.max(1, lineCount());
    var html = '';
    for (var i = 1; i <= n; i++) {
      html += '<div class="wb-ln' + (bps.has(i) ? ' has-bp' : '') + (errLine === i ? ' is-err' : '')
        + '" data-line="' + i + '" title="Toggle breakpoint at line ' + i + '"><span class="wb-bp"></span><span>' + i + '</span></div>';
    }
    gutterEl.innerHTML = html;
    gutterEl.scrollTop = codeEl.scrollTop;
    var bpLabel = $('#bp-count');
    if (bpLabel) bpLabel.textContent = bps.size + ' BP';
  }
  function updateHeader() {
    var card = document.querySelector('article[data-component-id="card-outlined"]');
    if (!card) return;
    var spans = card.querySelectorAll('header span');
    if (spans[0]) spans[0].textContent = currentName;
    // BP label sits in the header on the right.
    var right = card.querySelector('header > span');
    if (right) { right.id = 'bp-count'; right.textContent = bps.size + ' BP'; }
  }
  function setEditor(content, name) {
    if (!codeEl) return;
    codeEl.value = content == null ? '' : String(content);
    currentName = name || withMfbs(currentName);
    bps.clear();
    errLine = 0;
    updateHeader();
    renderGutter();
    codeEl.scrollTop = 0;
    codeEl.scrollLeft = 0;
    codeEl.focus();
    codeEl.setSelectionRange(0, 0);
  }
  function insertSnippet(text) {
    if (!codeEl) return;
    var s = codeEl.selectionStart, t = codeEl.selectionEnd;
    codeEl.setRangeText(text, s, t, 'end');
    codeEl.focus();
    renderGutter();
    scheduleAutosave();
  }
  function doNew() {
    if (!codeEl) return;
    setEditor('State {\n  yell("S6F0M on XIAO RP2040")\n}\n\nPool {\n  rest(1000)\n}\n', 'untitled.mfbs');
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
    codeEl.focus();
    renderGutter();
    scheduleAutosave();
  }
  function scheduleAutosave() {
    if (!hasHost) return;
    if (autosaveTimer) clearTimeout(autosaveTimer);
    autosaveTimer = setTimeout(function () {
      hostCall('autosave', { content: codeEl.value, name: currentName }).catch(function () {});
    }, 450);
  }

  // ------------------------------------------------------------------ Memory, pins, stats
  function updateMemory(mem) {
    var panel = $('#panel-regs');
    if (!panel || !mem) return;
    var ramPct = Math.max(0.4, Math.min(100, (mem.ram_used_kb / mem.ram_total_kb) * 100));
    var flashPct = Math.max(0.4, Math.min(100, (mem.flash_used_kb / mem.flash_total_kb) * 100));
    var rows = (mem.rows || []).map(function (row) {
      return '<tr class="hover:bg-dark-surface-container-high">'
        + '<td class="px-gutter-md py-gutter-sm text-' + (row.accent === 'ice' ? 'dark-tertiary' : row.accent === 'amber' ? 'signal-amber' : 'dark-on-surface') + '"><span data-design-text-token="mono-sm">' + esc(row.region) + '</span></td>'
        + '<td class="px-gutter-md py-gutter-sm text-dark-on-surface"><span data-design-text-token="mono-sm">' + esc(row.range) + '</span></td>'
        + '<td class="px-gutter-md py-gutter-sm text-dark-on-surface-variant text-right"><span data-design-text-token="mono-sm">' + esc(row.used) + '</span></td></tr>';
    }).join('');
    panel.innerHTML = '<div class="p-gutter-md bg-dark-surface-container-lowest border-b border-dark-outline-variant grid grid-cols-2 gap-gutter-lg font-mono text-mono-sm tabular-nums">'
      + '<div class="flex flex-col gap-gutter-xs"><div class="flex items-center justify-between"><span class="text-dark-on-surface">SRAM (RAM)</span><span class="text-dark-tertiary" id="mem-ram-label">' + mem.ram_used_kb.toFixed(1) + ' / ' + mem.ram_total_kb + ' KB</span></div>'
      + '<div class="h-1 rounded-full bg-dark-surface-container-high overflow-hidden"><div class="h-full bg-dark-tertiary rounded-full transition-all duration-300 ease-state-change" id="mem-ram-bar" style="width:' + ramPct.toFixed(2) + '%;"></div></div></div>'
      + '<div class="flex flex-col gap-gutter-xs"><div class="flex items-center justify-between"><span class="text-dark-on-surface">Flash (ROM)</span><span class="text-dark-on-surface-variant" id="mem-flash-label">' + mem.flash_used_kb.toFixed(1) + ' KB / 2 MB</span></div>'
      + '<div class="h-1 rounded-full bg-dark-surface-container-high overflow-hidden"><div class="h-full bg-dark-secondary rounded-full transition-all duration-300 ease-state-change" id="mem-flash-bar" style="width:' + flashPct.toFixed(2) + '%;"></div></div></div></div>'
      + '<div data-component-id="table-compact" data-component-type="table" data-component-variant="compact" class="w-full wb-mem-table"><table class="w-full text-left border-collapse">'
      + '<thead class="bg-dark-surface-container border-b border-dark-outline-variant"><tr>'
      + '<th scope="col" class="px-gutter-md py-gutter-xs text-label-sm text-dark-on-surface-variant">REGION</th>'
      + '<th scope="col" class="px-gutter-md py-gutter-xs text-label-sm text-dark-on-surface-variant">ADDRESS RANGE</th>'
      + '<th scope="col" class="px-gutter-md py-gutter-xs text-label-sm text-dark-on-surface-variant text-right">USED / SIZE</th>'
      + '</tr></thead><tbody class="divide-y divide-dark-outline-variant font-mono text-mono-sm tabular-nums">' + rows + '</tbody></table></div>';
  }

  var PIN_ORDER = [
    ['D0', 'GPIO26'], ['D1', 'GPIO27'], ['D2', 'GPIO28'], ['D3', 'GPIO29'],
    ['D4', 'GPIO6'], ['D5', 'GPIO7'], ['D6', 'GPIO0'], ['D7', 'GPIO1'],
    ['D8', 'GPIO2'], ['D9', 'GPIO4'], ['D10', 'GPIO3']
  ];
  var lastPins = [];
  function pinRoleValue(dir) {
    var d = String(dir || '').toUpperCase();
    if (d.indexOf('PWM') >= 0) return 'PWM';
    if (d.indexOf('ADC') >= 0) return 'ADC';
    if (d.indexOf('I2C') >= 0) return 'I2C';
    if (d.indexOf('SPI') >= 0) return 'SPI';
    if (d.indexOf('UART') >= 0) return 'UART';
    if (d.indexOf('WS2812') >= 0 || d.indexOf('PIO') >= 0) return 'PIO0';
    if (d.indexOf('OUT') >= 0) return 'OUT';
    if (d.indexOf('IN') >= 0) return 'IN';
    return 'HI-Z';
  }
  function syncSelectedPin() {
    var label = $('#selected-pin-label');
    if (!label) return;
    var pinName = String(label.textContent || 'D0').split(/[\s·]/)[0] || 'D0';
    var p = (lastPins || []).filter(function (x) { return x.name === pinName; })[0];
    var roleSel = $('#pin-role-select');
    var toggle = $('#btn-pin-toggle span');
    if (!p) {
      if (roleSel) roleSel.value = 'HI-Z';
      if (toggle) toggle.textContent = 'Unused';
      return;
    }
    if (roleSel) roleSel.value = pinRoleValue(p.dir);
    if (toggle) toggle.textContent = p.value;
  }
  function updatePins(pins) {
    var tbody = $('#xmao-tbody');
    if (!tbody || !pins) return;
    lastPins = pins || [];
    var byName = {};
    lastPins.forEach(function (p) { byName[p.name] = p; });
    var names = PIN_ORDER.map(function (p) { return p[0]; });
    ['LEDR', 'LEDG', 'LEDB', 'NEOPIX'].forEach(function (n) { if (byName[n]) names.push(n); });
    var html = '';
    names.forEach(function (name) {
      var p = byName[name];
      var dir = p ? p.dir : 'HI-Z';
      var val = p ? p.value : 'LOW';
      var act = p ? p.activity : 'Floating / Unused';
      var active = !!p;
      html += '<tr data-xmao-pin="' + esc(name) + '" class="hover:bg-dark-surface-container-high">'
        + '<td class="px-gutter-md py-gutter-sm ' + (active ? 'text-dark-tertiary' : 'text-dark-on-surface') + '"><span data-design-text-token="mono-sm">' + esc(name) + '</span></td>'
        + '<td class="px-gutter-md py-gutter-sm text-dark-on-surface"><span data-design-text-token="mono-sm">' + esc(dir) + '</span></td>'
        + '<td class="px-gutter-md py-gutter-sm ' + (active ? 'text-dark-tertiary' : 'text-dark-on-surface-variant') + '"><span data-design-text-token="mono-sm">' + esc(val) + '</span></td>'
        + '<td class="px-gutter-md py-gutter-sm text-dark-on-surface-variant"><span data-design-text-token="mono-sm">' + esc(act) + '</span></td></tr>';
    });
    tbody.innerHTML = html;
    // Update the 3D pin callout roles for configured digital pins.
    PIN_ORDER.forEach(function (pair) {
      var p = byName[pair[0]];
      if (!p) return;
      var role = String(p.dir).indexOf('PWM') >= 0 ? 'PWM'
        : String(p.dir).indexOf('ADC') >= 0 ? 'ADC'
        : String(p.dir).indexOf('I2C') >= 0 ? 'I2C'
        : String(p.dir).indexOf('SPI') >= 0 ? 'SPI'
        : String(p.dir).indexOf('UART') >= 0 ? 'UART' : (String(p.dir).indexOf('OUT') >= 0 ? 'OUT' : 'IN');
      $$('.pin-chip[data-pin="' + pair[0] + '"] .pin-role').forEach(function (el) { el.textContent = role; });
    });
    syncSelectedPin();
  }
  function updateStats(stats) {
    var statsPanel = $('#panel-watch');
    if (statsPanel && stats) {
      var rows = [
        ['functions', stats.total_functions + ' / ' + stats.budget],
        ['API + Fog helpers', stats.api_functions + ' + ' + stats.fog_functions_used],
        ['program crafts', String(stats.program_crafts)],
        ['entry blocks', String(stats.entries)],
        ['VM functions', String(stats.vm_functions)],
        ['globals', String(stats.globals)],
        ['bytecode code', stats.code_bytes + ' B'],
        ['string data', stats.data_bytes + ' B']
      ];
      statsPanel.innerHTML = rows.map(function (r) {
        return '<div class="flex items-center justify-between py-gutter-xs border-b border-dark-outline-variant"><span class="text-dark-on-surface">' + esc(r[0]) + '</span><span class="text-dark-tertiary">' + esc(r[1]) + '</span></div>';
      }).join('');
    }
  }

  // ------------------------------------------------------------------ Lights panel
  var lightState = { target: 'rgb', index: 0, hue: 0, bright: 100, lights: null, timer: null, overrideActive: false };

  function hsvToRgb(h, s, v) {
    h = ((h % 360) + 360) % 360;
    s = Math.max(0, Math.min(1, s));
    v = Math.max(0, Math.min(1, v));
    var c = v * s;
    var x = c * (1 - Math.abs((h / 60) % 2 - 1));
    var m = v - c;
    var r = 0, g = 0, b = 0;
    if (h < 60) { r = c; g = x; }
    else if (h < 120) { r = x; g = c; }
    else if (h < 180) { g = c; b = x; }
    else if (h < 240) { g = x; b = c; }
    else if (h < 300) { r = x; b = c; }
    else { r = c; b = x; }
    return [Math.round((r + m) * 255), Math.round((g + m) * 255), Math.round((b + m) * 255)];
  }
  function rgbToHsv(r, g, b) {
    r /= 255; g /= 255; b /= 255;
    var max = Math.max(r, g, b), min = Math.min(r, g, b);
    var d = max - min;
    var h = 0;
    if (d > 0) {
      if (max === r) h = ((g - b) / d) % 6;
      else if (max === g) h = (b - r) / d + 2;
      else h = (r - g) / d + 4;
      h *= 60;
      if (h < 0) h += 360;
    }
    return { h: Math.round(h) % 360, s: max === 0 ? 0 : d / max, v: max };
  }
  function lightHex(rgb) {
    return '#' + rgb.map(function (c) {
      return ('0' + Math.max(0, Math.min(255, Math.round(c))).toString(16)).slice(-2);
    }).join('').toUpperCase();
  }
  function lightTargetExists(target) {
    if (target === 'rgb' || target === 'neo') return true;
    if (target !== 'pixel') return false;
    var strip = lightState.lights && lightState.lights.strip;
    return !!(strip && strip.active && strip.pixels && strip.pixels[lightState.index]);
  }
  function lightCurrentRGB() {
    var L = lightState.lights || {};
    if (lightState.target === 'pixel' && lightTargetExists('pixel')) {
      var px = L.strip.pixels[lightState.index];
      return [px.r, px.g, px.b];
    }
    if (lightState.target === 'neo') {
      var neo = L.neo || { r: 0, g: 0, b: 0 };
      return [neo.r, neo.g, neo.b];
    }
    var rgb = L.rgb || { r: 0, g: 0, b: 0 };
    return [Math.round(rgb.r * 2.55), Math.round(rgb.g * 2.55), Math.round(rgb.b * 2.55)];
  }
  function lightTargetName() {
    if (lightState.target === 'pixel' && lightTargetExists('pixel')) return 'Strip LED ' + (lightState.index + 1);
    if (lightState.target === 'neo') return 'Onboard NeoPixel';
    return 'Onboard RGB';
  }
  function selectLightTarget(v) {
    if (v === 'neo') { lightState.target = 'neo'; lightState.index = 0; }
    else if (v === 'rgb') { lightState.target = 'rgb'; lightState.index = 0; }
    else if (v && v.indexOf('pixel:') === 0) { lightState.target = 'pixel'; lightState.index = parseInt(v.split(':')[1], 10) || 0; }
    lightState.overrideActive = false;
    syncLightSlidersFromState();
    renderLights();
  }
  function renderLightPreview() {
    var chip = $('#light-preview-chip');
    var label = $('#light-preview-label');
    var rgb = (lightState.overrideActive || !lightState.lights) ? hsvToRgb(lightState.hue, 1, lightState.bright / 100) : lightCurrentRGB();
    if (chip) {
      chip.style.background = 'rgb(' + rgb[0] + ',' + rgb[1] + ',' + rgb[2] + ')';
      chip.style.boxShadow = '0 0 12px rgba(' + rgb[0] + ',' + rgb[1] + ',' + rgb[2] + ',0.65)';
    }
    if (label) label.textContent = lightTargetName() + ' · ' + lightHex(rgb) + ' · ' + Math.round(lightState.hue) + '°';
  }
  function syncLightSlidersFromState() {
    if (!lightState.lights) return;
    var rgb = lightCurrentRGB();
    var hsv = rgbToHsv(rgb[0], rgb[1], rgb[2]);
    lightState.hue = hsv.h;
    lightState.bright = Math.round(hsv.v * 100);
    renderLightPreview();
  }
  function ensureLightsUI() {
    var panel = $('#panel-pio');
    if (!panel || $('#light-target')) return;
    panel.innerHTML = '<div class="wb-lights">'
      + '<div class="flex items-center gap-gutter-sm">'
      + '<span class="text-dark-on-surface-variant">LED</span>'
      + '<select id="light-target" aria-label="Select LED" class="wb-light-select"></select>'
      + '<span id="light-swatches" class="wb-light-swatches"></span>'
      + '</div>'
      + '<div class="flex items-center gap-gutter-sm">'
      + '<span class="w-10 text-dark-on-surface-variant">Hue</span>'
      + '<input id="light-hue" class="wb-range wb-hue" type="range" min="0" max="359" step="1" value="0" aria-label="LED hue">'
      + '<span id="light-hue-val" class="w-10 text-right text-dark-tertiary">0°</span>'
      + '</div>'
      + '<div class="flex items-center gap-gutter-sm">'
      + '<span class="w-10 text-dark-on-surface-variant">Light</span>'
      + '<input id="light-bright" class="wb-range" type="range" min="0" max="100" step="1" value="100" aria-label="LED brightness">'
      + '<span id="light-bright-val" class="w-10 text-right text-dark-tertiary">100%</span>'
      + '</div>'
      + '<div class="flex items-center gap-gutter-sm py-gutter-xs border-t border-b border-dark-outline-variant">'
      + '<span id="light-preview-chip" class="wb-light-chip" aria-hidden="true"></span>'
      + '<span id="light-preview-label" class="text-dark-on-surface">Onboard RGB</span>'
      + '</div>'
      + '<div id="light-info" class="text-dark-on-surface-variant"></div>'
      + '<div class="flex items-center justify-between gap-gutter-sm">'
      + '<span id="light-live-status" class="text-dark-tertiary font-mono text-mono-sm">Preview only</span>'
      + '<button id="light-resume" type="button" class="px-gutter-sm py-gutter-xs rounded-sm bg-dark-surface-container-high border border-dark-outline-variant text-dark-on-surface-variant text-label-sm">Follow program</button>'
      + '</div>'
      + '</div>';
    var sel = $('#light-target');
    sel.addEventListener('change', function () { selectLightTarget(sel.value); });
    $('#light-resume').addEventListener('click', function () { resumeBoardProgram(); });
    $('#light-hue').addEventListener('input', function () {
      lightState.hue = parseInt(this.value, 10) || 0;
      lightState.overrideActive = true;
      renderLights();
      queueLightApply();
    });
    $('#light-bright').addEventListener('input', function () {
      lightState.bright = parseInt(this.value, 10) || 0;
      lightState.overrideActive = true;
      renderLights();
      queueLightApply();
    });
    $('#light-swatches').addEventListener('click', function (e) {
      var b = e.target.closest('[data-light-target]');
      if (!b) return;
      selectLightTarget(b.getAttribute('data-light-target'));
    });
  }
  function renderLights() {
    ensureLightsUI();
    var sel = $('#light-target');
    if (!sel) return;
    if (!lightTargetExists(lightState.target)) { lightState.target = 'rgb'; lightState.index = 0; }
    var L = lightState.lights || {};
    var strip = L.strip && L.strip.active ? L.strip : null;
    var opts = ['<option value="rgb">Onboard RGB</option>', '<option value="neo">Onboard NeoPixel</option>'];
    if (strip) {
      for (var i = 0; i < strip.count; i++) opts.push('<option value="pixel:' + i + '">Strip LED ' + (i + 1) + '</option>');
    }
    sel.innerHTML = opts.join('');
    sel.value = lightState.target === 'pixel' ? 'pixel:' + lightState.index : lightState.target;
    var sw = '';
    var rgb = L.rgb || { r: 0, g: 0, b: 0 };
    sw += '<button type="button" data-light-target="rgb" title="Onboard RGB" class="wb-light-swatch' + (lightState.target === 'rgb' ? ' active' : '') + '" style="background:rgb(' + Math.round(rgb.r * 2.55) + ',' + Math.round(rgb.g * 2.55) + ',' + Math.round(rgb.b * 2.55) + ')"></button>';
    var neo = L.neo || { r: 0, g: 0, b: 0 };
    sw += '<button type="button" data-light-target="neo" title="Onboard NeoPixel" class="wb-light-swatch' + (lightState.target === 'neo' ? ' active' : '') + '" style="background:rgb(' + neo.r + ',' + neo.g + ',' + neo.b + ')"></button>';
    if (strip) {
      strip.pixels.forEach(function (px, idx) {
        sw += '<button type="button" data-light-target="pixel:' + idx + '" title="Strip LED ' + (idx + 1) + '" class="wb-light-swatch' + (lightState.target === 'pixel' && lightState.index === idx ? ' active' : '') + '" style="background:rgb(' + px.r + ',' + px.g + ',' + px.b + ')"></button>';
      });
    }
    var swEl = $('#light-swatches');
    if (swEl) swEl.innerHTML = sw;
    var hueEl = $('#light-hue'), brEl = $('#light-bright');
    if (hueEl) hueEl.value = lightState.hue;
    if (brEl) brEl.value = lightState.bright;
    var hv = $('#light-hue-val'), bv = $('#light-bright-val');
    if (hv) hv.textContent = Math.round(lightState.hue) + '°';
    if (bv) bv.textContent = Math.round(lightState.bright) + '%';
    var info = $('#light-info');
    if (info) {
      info.innerHTML = 'Two LEDs are onboard: RGB (LEDR / LEDG / LEDB PWM) and NeoPixel (NEOPIX). Select one, then drag Hue or Light — the preview changes live and the command goes to the XIAO when its CDC port is connected.'
        + (strip ? ' A strip of ' + strip.count + ' WS2812 LED' + (strip.count === 1 ? '' : 's') + ' on ' + esc(strip.pin) + ' is active (brightness ' + strip.bright + '%).' : '');
    }
    renderLightPreview();
  }
  function queueLightApply() {
    if (!hasHost) return;
    if (lightState.timer) return;
    var run = function () { lightState.timer = 0; applyLightOverride(); };
    lightState.timer = setTimeout(run, 16);
  }
  var lightSeq = 0;
  async function applyLightOverride() {
    if (!hasHost || !codeEl) return;
    var mine = ++lightSeq;
    var target = lightState.target === 'pixel' ? 'pixel' : (lightState.target === 'neo' ? 'neo' : 'rgb');
    var payload = {
      content: codeEl.value,
      name: currentName,
      cycles: 1,
      light: {
        target: target,
        index: lightState.index,
        hue: lightState.hue,
        sat: 100,
        bright: lightState.bright
      }
    };
    try {
      var r = await hostCall('run', payload);
      if (mine < lightSeq) return;
      if (!r || r.errors || r.error) return;
      if (r.lights) lightState.lights = r.lights;
      if (r.pins) updatePins(r.pins);
      renderLights();
      queueLiveLight();
    } catch (e) { /* keep the local preview if the host is busy */ }
  }
  function currentLightRGB255(target) {
    var L = lightState.lights || {};
    if (target === 'neo' && L.neo) return [Math.round(L.neo.r), Math.round(L.neo.g), Math.round(L.neo.b)];
    if (target === 'rgb' && L.rgb) return [Math.round(L.rgb.r * 2.55), Math.round(L.rgb.g * 2.55), Math.round(L.rgb.b * 2.55)];
    return null;
  }
  function queueLiveLight() {
    if (!hasHost) return;
    if (lightState.liveTimer) return;
    lightState.liveTimer = setTimeout(function () {
      lightState.liveTimer = 0;
      sendLiveLight();
    }, 45);
  }
  async function sendLiveLight() {
    var target = lightState.target === 'neo' ? 'neo' : (lightState.target === 'rgb' ? 'rgb' : null);
    var st = $('#light-live-status');
    if (!target) {
      if (st) st.textContent = 'Strip LED: preview only';
      return;
    }
    var rgb = currentLightRGB255(target);
    if (!rgb) return;
    try {
      var r = await hostCall('light_live', { target: target, r: rgb[0], g: rgb[1], b: rgb[2] });
      if (!st) return;
      if (r && r.ok) {
        st.textContent = 'Live on XIAO · ' + r.path;
        st.style.color = '#93C5FD';
      } else {
        st.textContent = 'Preview only · connect XIAO CDC for live LED';
        st.style.color = '';
      }
    } catch (e) {
      if (st) st.textContent = 'Preview only';
    }
  }
  async function resumeBoardProgram() {
    if (!hasHost) return;
    try {
      var r = await hostCall('light_resume', {});
      if (r && r.ok) {
        appendLog('[lights] XIAO program resumed on ' + r.path, 'wb-log-dim');
        var st = $('#light-live-status');
        if (st) { st.textContent = 'Program running on XIAO'; st.style.color = ''; }
      } else {
        appendLog('[lights] ' + ((r && r.error) || 'no XIAO CDC port'), 'wb-log-dim');
      }
    } catch (e) { /* ignore */ }
  }
  function updateLights(lights) {
    lightState.lights = lights || { rgb: { r: 0, g: 0, b: 0 }, neo: { r: 0, g: 0, b: 0 }, strip: null };
    lightState.overrideActive = false;
    if (!lightTargetExists(lightState.target)) { lightState.target = 'rgb'; lightState.index = 0; }
    syncLightSlidersFromState();
    renderLights();
  }

  function setRunBusy(busy) {
    var btn = $('#btn-flash-run');
    if (!btn) return;
    btn.style.opacity = busy ? '.7' : '';
    btn.style.pointerEvents = busy ? 'none' : '';
  }

  // ------------------------------------------------------------------ Host actions
  async function doOpen() {
    try {
      var r = await hostCall('open', {});
      if (!r || r.canceled) return;
      if (r.error) { appendLog('[open] ' + r.error, 'wb-log-err'); return; }
      currentPath = r.path;
      setEditor(r.content, r.name);
      appendLog('[miles] opened ' + r.path, 'wb-log-dim');
    } catch (e) { appendLog('[open] ' + e.message, 'wb-log-err'); }
  }
  async function doSave(saveAs) {
    try {
      var r = await hostCall('save', { content: codeEl ? codeEl.value : '', name: currentName, saveAs: !!saveAs });
      if (!r || r.canceled) return;
      if (r.error) { appendLog('[save] ' + r.error, 'wb-log-err'); return; }
      currentPath = r.path;
      currentName = r.name;
      updateHeader();
      appendLog('[miles] saved ' + r.path, 'wb-log-dim');
    } catch (e) { appendLog('[save] ' + e.message, 'wb-log-err'); }
  }
  async function saveLogs() {
    try {
      var r = await hostCall('save_logs', {
        content: uartLog ? uartLog.innerText : '',
        name: currentName.replace(/\.[^.]+$/, '') + '.log'
      });
      if (!r || r.canceled) return;
      if (r.error) { appendLog('[logs] ' + r.error, 'wb-log-err'); return; }
      appendLog('[miles] logs saved ' + r.path, 'wb-log-dim');
    } catch (e) { appendLog('[logs] ' + e.message, 'wb-log-err'); }
  }
  async function doBuild() {
    setRunBusy(true);
    try {
      var r = await hostCall('build', { content: codeEl ? codeEl.value : '', name: currentName });
      if (!r || r.canceled) return;
      if (r.errors) {
        errLine = (r.errors[0] && r.errors[0].line) || 0;
        renderGutter();
        r.errors.forEach(function (d) {
          appendLog('[compile] ' + (d.file ? d.file + ':' : '') + 'line ' + d.line + ': col ' + d.col + ': ' + d.msg, 'wb-log-err');
        });
        return;
      }
      if (r.error) { appendLog('[build] ' + r.error, 'wb-log-err'); return; }
      appendLog('[build] UF2 written: ' + r.path + ' (' + r.bytes + ' bytes, ' + r.blocks + ' blocks, family 0xE48BFF56)', 'wb-log-ice');
      appendLog('[build] Click Flash & Run to upload over USB (auto BOOTSEL by 1200-baud touch), or use Miles > Flash to XIAO.', 'wb-log-dim');
      appendLog('[build] Console: USB CDC 2e8a:000a 115200 + UART0 on D6/TX and D7/RX 115200 8N1.', 'wb-log-dim');
    } catch (e) { appendLog('[build] ' + e.message, 'wb-log-err'); }
    finally { setRunBusy(false); }
  }

  async function flashToBoard() {
    if (!hasHost || !codeEl) return;
    setRunBusy(true);
    appendLog('[flash] build UF2 → 1200-baud touch → wait for RPI-RP2 → copy…', 'wb-log-ice');
    try {
      var r = await hostCall('flash', { content: codeEl.value, name: currentName });
      if (!r) return;
      if (r.errors) {
        errLine = (r.errors[0] && r.errors[0].line) || 0;
        renderGutter();
        r.errors.forEach(function (d) {
          appendLog('[compile] ' + (d.file ? d.file + ':' : '') + 'line ' + d.line + ': col ' + d.col + ': ' + d.msg, 'wb-log-err');
        });
        return;
      }
      if (r.error) {
        appendLog('[flash] ' + r.error, 'wb-log-err');
        if (r.built) appendLog('[flash] UF2 saved at ' + r.built, 'wb-log-dim');
        return;
      }
      if (r.ok && r.flashed) {
        if (r.touched) appendLog('[flash] 1200-baud touch on ' + r.touched + ' → BOOTSEL active', 'wb-log-dim');
        else appendLog('[flash] RPI-RP2 was already active', 'wb-log-dim');
        appendLog('[flash] copied ' + r.bytes + ' bytes to ' + r.dest + ' · board reboots into S6F0M', 'wb-log-ice');
        appendLog('[flash] every S6F0M program has a hidden USB link: 1200-baud touch = BOOTSEL and startup RAM/serial data.', 'wb-log-dim');
        setTimeout(function () { refreshBoards(false); }, 2500);
      }
    } catch (e) { appendLog('[flash] ' + e.message, 'wb-log-err'); }
    finally { setRunBusy(false); }
  }

  async function runSim() {
    if (!codeEl) return;
    setRunBusy(true);
    try {
      var r = await hostCall('run', { content: codeEl.value, name: currentName, cycles: 2 });
      if (!r) return;
      if (r.errors) {
        errLine = (r.errors[0] && r.errors[0].line) || 0;
        renderGutter();
        r.errors.forEach(function (d) {
          appendLog('[compile] line ' + d.line + ':' + d.col + ' ' + d.msg, 'wb-log-err');
        });
        appendLog('[run] compile failed - fix the errors above.', 'wb-log-err');
        return;
      }
      if (r.error) { appendLog('[run] ' + r.error, 'wb-log-err'); return; }
      errLine = r.error_line || 0;
      renderGutter();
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
      appendLog('[run] simulated ' + r.cycles + ' Pool pass(es) · ' + r.stats.total_functions + '/200 functions · ' + r.module_bytes + ' B module · ' + r.memory.ram_used_kb.toFixed(1) + ' KB RAM', 'wb-log-ice');
      updateMemory(r.memory);
      updatePins(r.pins);
      updateStats(r.stats);
      updateLights(r.lights);
      // Keep the BP line indicator close to the first breakpoint.
      if (bps.size) {
        var firstBp = Math.min.apply(null, Array.from(bps));
        appendLog('[dbg] breakpoint armed at line ' + firstBp + ' (simulation runs to completion)', 'wb-log-amber');
      }
    } catch (e) { appendLog('[run] ' + e.message, 'wb-log-err'); }
    finally { setRunBusy(false); }
  }

  // ------------------------------------------------------------------ Boards / USB
  var boards = { xiao: [], all: [] };
  var serialOn = false;

  function boardBadge() {
    var left = document.querySelector('header > div');
    if (!left) return;
    var badge = $('#wb-conn-badge');
    if (!badge) {
      badge = document.createElement('span');
      badge.id = 'wb-conn-badge';
      badge.className = 'wb-badge';
      badge.innerHTML = '<span class="wb-dot"></span><span id="wb-conn-text">USB scan</span>';
      left.appendChild(badge);
    }
    var text = $('#wb-conn-text');
    badge.classList.remove('is-xiao', 'is-boot', 'is-busy');
    if (boards.xiao && boards.xiao.length) {
      var d = boards.xiao[0];
      if (d.kind === 'bootsel') { badge.classList.add('is-boot'); text.textContent = 'BOOTSEL · RPI-RP2'; }
      else { badge.classList.add('is-xiao'); text.textContent = 'XIAO · ' + (d.path || 'USB'); }
    } else {
      text.textContent = 'No XIAO found';
    }
  }
  async function refreshBoards(show) {
    if (!hasHost) return;
    var badge = $('#wb-conn-badge');
    if (badge) badge.classList.add('is-busy');
    try {
      var r = await hostCall('list_boards', {});
      boards = r || { xiao: [], all: [] };
      boardBadge();
      if (show) showBoardsModal();
    } catch (e) {
      boardBadge();
    }
  }
  function deviceRows(list, emptyText) {
    if (!list || !list.length) return '<div class="wb-muted">' + esc(emptyText) + '</div>';
    return '<div class="wb-list">' + list.map(function (d) {
      var tag = d.kind === 'bootsel' ? '<span class="wb-tag amber">BOOTSEL</span>'
        : d.kind === 'cdc' ? '<span class="wb-tag ice">SERIAL</span>' : '<span class="wb-tag">USB</span>';
      return '<div class="wb-fn-row"><div style="display:flex;align-items:center;justify-content:space-between;gap:8px;">'
        + '<span class="sig">' + esc(d.name || d.path || 'USB device') + '</span>' + tag + '</div>'
        + '<span class="doc">' + esc([d.vid ? 'VID ' + d.vid : '', d.pid ? 'PID ' + d.pid : '', d.path || '', d.product || ''].filter(Boolean).join(' · ')) + '</span></div>';
    }).join('') + '</div>';
  }
  function showBoardsModal() {
    var body = '<p>XIAO RP2040 boards are detected automatically on every USB port. All connected USB devices are listed below.</p>'
      + '<div style="font-family:\'JetBrains Mono\',monospace;font-size:11px;color:#93C5FD;margin:10px 0 6px;">XIAO RP2040</div>'
      + deviceRows(boards.xiao, 'No XIAO RP2040 detected. Check the USB cable, or hold BOOT while plugging in.')
      + '<div style="font-family:\'JetBrains Mono\',monospace;font-size:11px;color:#94A3B8;margin:16px 0 6px;">ALL CONNECTED USB DEVICES</div>'
      + deviceRows(boards.all, 'No USB devices found.');
    openModal({
      title: 'Boards & USB', subtitle: 'seeed studio xiao rp2040 · usb scan', body: body, wide: true,
      actions: [
        { label: 'Refresh', onClick: function () { setTimeout(function () { refreshBoards(true); }, 180); } },
        { label: 'Serial Monitor', onClick: function () { setTimeout(showSerialModal, 120); } },
        { label: 'Close', primary: true }
      ]
    });
  }
  function showSerialModal() {
    var xiao = boards.xiao || [];
    var serialPorts = xiao.filter(function (d) { return d.kind === 'cdc' && d.path; });
    var body = '<p>115200 8N1 on USB CDC (2e8a:000a, /dev/ttyACM0) and UART0 (D6/TX, D7/RX). S6F0M v' + esc(BOOT.version) + ' firmware sends its console and startup RAM/telemetry over USB serial. A 1200-baud touch reboots into BOOTSEL automatically.</p>';
    if (serialOn) body += '<div class="wb-warn" style="margin-bottom:10px;">Connected · UART log is receiving live serial lines. Type in the Runner REPL to send text.</div>';
    if (!serialPorts.length) {
      body += '<div class="wb-warn">No serial port found. Plug in a XIAO RP2040 and refresh the board scan.</div>';
    } else {
      body += '<div class="wb-list">' + serialPorts.map(function (d) {
        return '<div class="wb-fn-row" style="flex-direction:row;align-items:center;justify-content:space-between;gap:10px;">'
          + '<div><div class="sig">' + esc(d.path) + '</div><div class="doc">' + esc((d.product || 'XIAO RP2040') + ' · 115200 8N1') + '</div></div>'
          + '<button type="button" class="wb-btn small" data-connect-port="' + esc(d.path) + '">Connect</button></div>';
      }).join('') + '</div>';
    }
    openModal({
      title: 'Serial Monitor', subtitle: 'uart0 · usb cdc · 115200', body: body, wide: true,
      actions: [
        { label: 'Refresh', onClick: function () { setTimeout(function () { refreshBoards(false).then(showSerialModal); }, 100); } },
        { label: 'Disconnect', danger: true, onClick: async function () { await disconnectSerial(); } },
        { label: 'Close', primary: true }
      ]
    });
    $$('[data-connect-port]').forEach(function (b) {
      b.addEventListener('click', async function () {
        var path = b.getAttribute('data-connect-port');
        try {
          await connectSerial(path);
          b.textContent = 'Connected';
          b.disabled = true;
        } catch (e) { appendLog('[serial] ' + e.message, 'wb-log-err'); }
      });
    });
  }
  async function connectSerial(path) {
    var r = await hostCall('serial_connect', { path: path, baud: 115200 });
    if (!r || !r.ok) throw new Error((r && r.error) || 'cannot open port');
    serialOn = true;
    appendLog('[serial] connected ' + path + ' @ 115200 8N1', 'wb-log-ice');
    pollSerial();
  }
  async function disconnectSerial() {
    if (!serialOn) return;
    serialOn = false;
    try { await hostCall('serial_disconnect', {}); } catch (e) {}
    appendLog('[serial] disconnected', 'wb-log-amber');
  }
  async function pollSerial() {
    if (!serialOn || !hasHost) return;
    try {
      var r = await hostCall('serial_poll', {});
      if (r && r.lines && r.lines.length) r.lines.forEach(function (l) { appendLog(l, 'text-dark-on-surface'); });
      if (!r || !r.connected) {
        serialOn = false;
        appendLog('[serial] port closed', 'wb-log-amber');
        return;
      }
    } catch (e) {
      serialOn = false;
      appendLog('[serial] read error: ' + e.message, 'wb-log-err');
      return;
    }
    if (serialOn) setTimeout(pollSerial, 300);
  }

  function showWipeModal() {
    var xiao = boards.xiao || [];
    var ports = xiao.filter(function (d) { return d.kind === 'cdc' && d.path; });
    var boot = xiao.some(function (d) { return d.kind === 'bootsel'; });
    var body = '<p><strong style="color:#E2E8F0;">Wipe</strong> means erase the RP2040 flash and program a new image. On this desktop app the safe flow is: put the board into BOOTSEL, then copy a UF2 to the RPI-RP2 drive.</p>'
      + '<div class="wb-list" style="margin:10px 0 12px;">'
      + '<div class="wb-kv"><span class="k">1 · Enter BOOTSEL</span><span class="v">1200-baud touch or hold BOOT + plug USB</span></div>'
      + '<div class="wb-kv"><span class="k">2 · Flash image</span><span class="v">copy .uf2 to RPI-RP2 (erases flash)</span></div>'
      + '<div class="wb-kv"><span class="k">3 · Reboot</span><span class="v">drive disappears and the board restarts</span></div>'
      + '</div>';
    if (boot) body += '<div class="wb-warn" style="margin-bottom:10px;">BOOTSEL device detected. RPI-RP2 drive is ready.</div>';
    else if (!ports.length) body += '<div class="wb-warn" style="margin-bottom:10px;">No XIAO serial port found. Hold BOOT while plugging in the board, then use "Copy UF2 to RPI-RP2".</div>';
    else body += '<div class="wb-list">' + ports.map(function (d) {
      return '<div class="wb-fn-row" style="flex-direction:row;align-items:center;justify-content:space-between;gap:10px;">'
        + '<div><div class="sig">' + esc(d.path) + '</div><div class="doc">' + esc(d.product || 'XIAO RP2040') + '</div></div>'
        + '<button type="button" class="wb-btn small danger" data-touch-port="' + esc(d.path) + '">1200-baud BOOTSEL</button></div>';
    }).join('') + '</div>';
    openModal({
      title: 'Wipe / BOOTSEL', subtitle: 'flash erase & reprogram', body: body, wide: true,
      actions: [
        { label: 'Copy UF2 to RPI-RP2', primary: true, onClick: async function () {
          try {
            var r = await hostCall('bootsel_flash', {});
            if (r && r.canceled) return;
            if (r && r.error) { appendLog('[wipe] ' + r.error, 'wb-log-err'); return; }
            appendLog('[wipe] copied ' + r.file + ' -> ' + r.mount + ' (' + r.bytes + ' bytes). The drive will reboot automatically.', 'wb-log-ice');
          } catch (e) { appendLog('[wipe] ' + e.message, 'wb-log-err'); }
        } },
        { label: 'Close', primary: true }
      ]
    });
    $$('[data-touch-port]').forEach(function (b) {
      b.addEventListener('click', async function () {
        var path = b.getAttribute('data-touch-port');
        appendLog('[wipe] sending 1200-baud touch to ' + path + ' ...', 'wb-log-dim');
        try {
          var r = await hostCall('wipe', { path: path });
          if (r && r.message) appendLog('[wipe] ' + r.message, r.ok ? 'wb-log-ice' : 'wb-log-err');
          setTimeout(function () { refreshBoards(false); }, 900);
        } catch (e) { appendLog('[wipe] ' + e.message, 'wb-log-err'); }
      });
    });
  }

  // ------------------------------------------------------------------ Converter
  function openConvertModal() {
    var body = '<p>Convert Arduino / C++ sources into S6F0M. The converter supports a practical subset: Wire register I2C, Serial print, pin/delay/analog helpers, local declarations, if/else, while and return.</p>'
      + '<div class="wb-grid2">'
      + '<button type="button" class="wb-card clickable" id="wb-conv-file" style="text-align:left;border:1px solid #252A34;">'
      + '<span class="wb-card-title">Convert C++ file</span><span class="wb-card-desc">Pick a .cpp, .h or .ino file.</span></button>'
      + '<button type="button" class="wb-card clickable" id="wb-conv-folder" style="text-align:left;border:1px solid #252A34;">'
      + '<span class="wb-card-title">Convert library folder</span><span class="wb-card-desc">Pick a folder of .h/.cpp files or a sketch folder.</span></button>'
      + '</div><p style="margin-top:12px;">Unsupported classes and arbitrary C++ are skipped with warnings, never silently guessed.</p>';
    openModal({
      title: 'Convert Library', subtitle: 'arduino / c++ -> s6f0m fog', body: body,
      actions: [{ label: 'Close', primary: true }]
    });
    $('#wb-conv-file').addEventListener('click', async function () {
      var r = await hostCall('convert', { mode: 'file' });
      if (r && r.canceled) return;
      showConvertResult(r);
    });
    $('#wb-conv-folder').addEventListener('click', async function () {
      var r = await hostCall('convert', { mode: 'folder' });
      if (r && r.canceled) return;
      showConvertResult(r);
    });
  }
  function showConvertResult(r) {
    if (!r) return;
    if (r.error) {
      openModal({ title: 'Convert Library', body: '<div class="wb-warn wb-err">' + esc(r.error) + '</div>', actions: [{ label: 'Close', primary: true }] });
      return;
    }
    var warn = '';
    if (r.warnings && r.warnings.length) warn += '<div class="wb-warn" style="margin-bottom:8px;">Warnings: ' + esc(r.warnings.join(' · ')) + '</div>';
    if (r.skipped && r.skipped.length) warn += '<div class="wb-warn" style="margin-bottom:8px;">Skipped: ' + esc(r.skipped.join(' · ')) + '</div>';
    var info = '<p>' + (r.is_sketch ? 'Converted sketch ready for State/Pool.' : 'Converted Fog <code>' + esc(r.fog_name) + '</code> with ' + (r.converted ? r.converted.length : 0) + ' craft(s).') + '</p>';
    var body = info + (warn || '<div style="height:8px;"></div>') + '<pre class="wb-pre">' + esc(r.source) + '</pre>';
    var actions = [
      { label: 'Insert into editor', onClick: function () { setEditor(r.source, r.is_sketch ? 'sketch.mfbs' : r.fog_name + '.mfbs'); appendLog('[miles] inserted converted ' + (r.is_sketch ? 'sketch' : 'Fog ' + r.fog_name), 'wb-log-ice'); } },
      { label: 'Close', primary: true }
    ];
    if (!r.is_sketch) {
      actions.splice(1, 0, { label: 'Save Fog to fogs/', primary: true, onClick: async function () {
        var sr = await hostCall('save_fog', { name: r.fog_name, source: r.source });
        if (sr && sr.path) appendLog('[convert] saved ' + sr.path, 'wb-log-ice');
        else if (sr && sr.error) appendLog('[convert] ' + sr.error, 'wb-log-err');
      } });
    }
    openModal({ title: r.is_sketch ? 'Converted Sketch' : 'Converted Fog · ' + r.fog_name, subtitle: 's6f0m convert', body: body, wide: true, actions: actions });
  }

  // ------------------------------------------------------------------ Functions, Docs
  var ALIAS_ITEMS = [
    ['start', 'Setup { ... } / Start { ... }', 'Runs once at startup. Same as State.', 'Setup {\n  \n}'],
    ['forever', 'Forever { ... }', 'Loops after Setup. Same as Pool.', 'Forever {\n  \n}'],
    ['let', 'let x = 0 / var x = 0', 'Declare a variable. Same as hold.', 'let '],
    ['fn', 'fn name(a, b) { ... }', 'Define a helper. Also func and def. Same as craft.', 'fn '],
    ['if', 'if cond { ... } else { ... }', 'Conditional with elif, else and otherwise.', 'if '],
    ['while', 'while cond { ... }', 'Loop while true. until cond loops while false.', 'while '],
    ['loop', 'loop { ... }', 'Repeat forever until break.', 'loop {\n  \n}'],
    ['repeat', 'repeat n as i { ... }', 'Repeat n times. Same as ring.', 'repeat '],
    ['break', 'break / continue', 'Leave or skip a loop. Same as halt / skip.', 'break'],
    ['return', 'return value', 'Leave a helper with a value. Same as give.', 'return '],
    ['onoff', 'on(pin) / off(pin)', 'Turn a pin on or off. Sets the pin to output automatically.', 'on('],
    ['write', 'write(pin, value) / read(pin)', 'Digital write and read. Same as lume and grab.', 'write('],
    ['mode', 'mode(pin, output)', 'Pin mode: input, output, pullup, pulldown. Also look, drive, rise, fall.', 'mode('],
    ['print', 'print(...) / say(...)', 'Print to the console. Same as yell.', 'print('],
    ['sleep', 'wait(ms) / sleep(ms) / delay(ms)', 'Sleep in milliseconds. Same as rest.', 'sleep('],
    ['math', 'sin(x) / cos(x) / sqrt(x)', 'Math helpers. Same as sine, cosine and root.', 'sin('],
    ['random', 'random(n) / seed(n)', 'Random 0..n-1 and seed. Same as roll and sow.', 'random('],
    ['values', 'true false yes no on off high low', 'Truth words. true/on/yes/high = 1. false/off/no/low = 0.', 'high'],
    ['ops', '&& || ! x++ x--', 'C-style and, or, not, increment and decrement.', '&&'],
    ['pins', 'LED / NEOPIXEL', 'Short pin names: LED means LEDR, NEOPIXEL means NEOPIX.', 'LED'],
    ['comment', '// comment', 'Line comment. Same as #.', '// ']
  ];
  var FN_GROUPS = [
    { name: 'GPIO', items: [
      ['knot', 'knot(pin, mode)', 'Set pin mode: look, drive, rise (pull-up) or fall (pull-down).', 'knot('],
      ['lume', 'lume(pin, on)', 'Digital write. on/1 = HIGH, off/0 = LOW. Onboard LEDs use logical levels.', 'lume('],
      ['grab', 'grab(pin)', 'Digital read; returns 1 or 0.', 'grab('],
      ['flip', 'flip(pin)', 'Toggle a pin configured as drive.', 'flip('],
      ['blink', 'blink(pin, times, on_ms, off_ms)', 'Blocking blink; configures the pin as drive.', 'blink(']
    ]},
    { name: 'PWM & RGB', items: [
      ['glow', 'glow(pin, percent)', 'Hardware PWM on an edge pin or onboard RGB pin, 0..100.', 'glow('],
      ['dim', 'dim(pin)', 'Set a PWM pin to 0 percent.', 'dim('],
      ['fade', 'fade(pin, from, to, ms)', 'Blocking PWM fade between two percentages.', 'fade('],
      ['tint', 'tint(r, g, b)', 'Set the onboard 3-in-1 RGB LED with PWM, each 0..100.', 'tint(']
    ]},
    { name: 'Analog & Timing', items: [
      ['sense', 'sense(pin)', 'Raw 12-bit ADC value (0..4095) on D0..D3.', 'sense('],
      ['volt', 'volt(pin)', 'ADC pin voltage in millivolts (0..3300).', 'volt('],
      ['fever', 'fever()', 'RP2040 on-die temperature in degrees Celsius.', 'fever()'],
      ['rest', 'rest(ms)', 'Sleep for milliseconds (fractions allowed).', 'rest('],
      ['tick', 'tick()', 'Milliseconds since boot.', 'tick()'],
      ['mote', 'mote()', 'Microseconds since boot.', 'mote()'],
      ['reboot', 'reboot()', 'Reset the microcontroller.', 'reboot()']
    ]},
    { name: 'UART', items: [
      ['yell', 'yell(value, ...)', 'Print values separated by spaces, then a newline.', 'yell('],
      ['uartopen', 'uartopen(tx, rx, baud)', 'Configure UART0. XIAO pins must be TX=D6 and RX=D7.', 'uartopen('],
      ['uartput', 'uartput(byte)', 'Send one byte on UART0.', 'uartput('],
      ['uartget', 'uartget()', 'Read one UART0 byte without blocking; -1 when empty.', 'uartget()'],
      ['uarttext', 'uarttext(text)', 'Send a string on UART0.', 'uarttext(']
    ]},
    { name: 'I2C', items: [
      ['wire', 'wire(sda, scl, hz)', 'Start software I2C on two pins, e.g. wire(D4, D5, 100k).', 'wire('],
      ['tell', 'tell(addr, byte, ...)', 'I2C write bytes to a 7-bit address.', 'tell('],
      ['fetch', 'fetch(addr, reg, count)', 'I2C register read; returns a list of bytes.', 'fetch('],
      ['hear', 'hear(addr, count)', 'Raw I2C read; returns a list of bytes.', 'hear('],
      ['ping', 'ping(addr)', 'Return 1 when an I2C device acknowledges its address.', 'ping('],
      ['sniff', 'sniff()', 'Scan I2C addresses 0x08..0x77; returns a list of replies.', 'sniff()']
    ]},
    { name: 'SPI & NeoPixel', items: [
      ['spinew', 'spinew(sck, miso, mosi, hz)', 'Start SPI0 on D8=SCK, D9=MISO, D10=MOSI.', 'spinew('],
      ['spixfer', 'spixfer(byte)', 'Transfer one SPI byte and return the received byte.', 'spixfer(']
    ]},
    { name: 'NeoPixel', items: [
      ['neoset', 'neoset(pin, count)', 'Create a WS2812 strip (1..64 pixels). NEOPIX also powers NEOPWR.', 'neoset('],
      ['neopaint', 'neopaint(pin, index, r, g, b)', 'Set one pixel in RAM, RGB 0..255.', 'neopaint('],
      ['neoshow', 'neoshow(pin)', 'Send the strip buffer with WS2812 timing.', 'neoshow('],
      ['neoclear', 'neoclear(pin)', 'Clear all pixels and show immediately.', 'neoclear('],
      ['neobright', 'neobright(pin, percent)', 'Scale strip brightness, 0..100, at neoshow time.', 'neobright(']
    ]},
    { name: 'Lists, Math', items: [
      ['count', 'count(value)', 'Length of a list or string.', 'count('],
      ['push', 'push(list, value)', 'Append a number to a list.', 'push('],
      ['whole', 'whole(value)', 'Truncate a number toward zero.', 'whole('],
      ['real', 'real(value)', 'Convert a value to number.', 'real('],
      ['text', 'text(value)', 'Convert a value to short-lived text.', 'text('],
      ['bind', 'bind(value, low, high)', 'Clamp a number to the low..high range.', 'bind('],
      ['mix', 'mix(a, b, t)', 'Linear mix: a + (b - a) * t.', 'mix('],
      ['roll', 'roll(n)', 'Random integer from 0 to n-1.', 'roll('],
      ['sow', 'sow(seed)', 'Seed the random generator.', 'sow('],
      ['root', 'root(x)', 'Square root.', 'root('],
      ['sine', 'sine(degrees)', 'Sine of an angle in degrees, -1..1.', 'sine('],
      ['cosine', 'cosine(degrees)', 'Cosine of an angle in degrees, -1..1.', 'cosine(']
    ]}
  ];
  var FOG_ITEMS = [
    ['use Halo', 'halo(pin, count, phase)', 'Built-in Fog helper. Paints a rotating rainbow on a WS2812 strip.', 'use Halo'],
    ['use Beacon', 'beacon(pin, times, on_ms, off_ms)', 'Built-in Fog helper. Blinks a pin a number of times.', 'use Beacon'],
    ['use Npxlm', 'pxlcolor(name)', 'NPXLM Fog (NeoPixel). Named colour: red, green, blue, white, yellow, purple, cyan, orange.', 'use Npxlm\npxlcolor("red")'],
    ['use Npxlm', 'pxlwrite(r, g, b)', 'NPXLM Fog (NeoPixel). Onboard NeoPixel brightness 0..100 for red, green and blue.', 'pxlwrite(100, 0, 0)'],
    ['use Npxlm', 'pxlraw(r, g, b)', 'NPXLM Fog (NeoPixel). Raw 0..255 frame to the onboard NeoPixel.', 'pxlraw(255, 128, 0)'],
    ['use Npxlm', 'pxlshow(pin, r, g, b)', 'NPXLM Fog (NeoPixel). Raw 0..255 frame to a strip set up with neoset or pxlpin.', 'pxlshow(NEOPIX, 0, 255, 0)'],
    ['use Npxlm', 'pxloff()', 'NPXLM Fog (NeoPixel). Turn the onboard NeoPixel off.', 'pxloff()'],
    ['use Npxlm', 'pxlpin(power, data)', 'NPXLM Fog (NeoPixel). Power pin HIGH, wait 1 ms, set up one pixel, clear it.', 'pxlpin(NEOPWR, NEOPIX)'],
    ['use Npxlm', 'pxlrgb(speed, seconds)', 'NPXLM Fog (NeoPixel). Hue rainbow for seconds; speed 1 (slow) to 10 (fast).', 'pxlrgb(5, 2)'],
    ['use Npxlm', 'pwmcolor(name)', 'NPXLM Fog (PWM RGB). Named colour on the onboard common-anode RGB LED.', 'pwmcolor("blue")'],
    ['use Npxlm', 'pwmwrite(r, g, b)', 'NPXLM Fog (PWM RGB). Onboard RGB LED brightness 0..100 for red, green and blue.', 'pwmwrite(80, 10, 50)'],
    ['use Npxlm', 'pwmoff()', 'NPXLM Fog (PWM RGB). Turn the onboard PWM RGB LED off.', 'pwmoff()'],
    ['use Npxlm', 'pwmrgb(speed, seconds)', 'NPXLM Fog (PWM RGB). Hue rainbow for seconds; speed 1 (slow) to 10 (fast).', 'pwmrgb(5, 2)'],
    ['use Npxlm', 'pwmcustom(rpin, gpin, bpin, r, g, b)', 'NPXLM Fog (PWM RGB). External common-anode PWM pins; brightness 0..100.', 'pwmcustom(D0, D1, D2, 100, 0, 0)']
  ];
  function showFunctionGroup(groupName) {
    var body = $('#wb-fn-body');
    if (!body) return;
    $$('.wb-chip[data-fn-group]').forEach(function (c) { c.classList.toggle('active', c.getAttribute('data-fn-group') === groupName); });
    var items = [];
    if (groupName === 'Easy words') {
      items = ALIAS_ITEMS;
    } else if (groupName === 'Fogs') {
      FOG_ITEMS.forEach(function (f) { items.push(f); });
      (BOOT.fogs || []).forEach(function (name) { items.push(['use ' + name, 'Fog ' + name, 'Project Fog from fogs/' + name + '.fog. Call its lowercase crafts, e.g. ' + name.toLowerCase() + '.', 'use ' + name]); });
    } else {
      var g = FN_GROUPS.filter(function (x) { return x.name === groupName; })[0];
      items = g ? g.items : [];
    }
    var count = FN_GROUPS.reduce(function (n, g) { return n + g.items.length; }, 0);
    var summary = groupName === 'Fogs' ? items.length + ' Fog helpers' : groupName === 'Easy words' ? items.length + ' easy words and aliases' : items.length + ' of ' + count + ' built-ins';
    body.innerHTML = '<div class="wb-muted" style="margin-bottom:8px;">Showing ' + summary + '. Click a row to insert it into the editor.</div>'
      + '<div class="wb-list">' + items.map(function (fn) {
        return '<button type="button" class="wb-fn-row" data-insert="' + esc(fn[3]) + '" style="text-align:left;cursor:pointer;">'
          + '<span class="sig">' + esc(fn[1]) + '</span><span class="doc">' + esc(fn[2]) + '</span></button>';
      }).join('') + '</div>';
    $$('[data-insert]', body).forEach(function (row) {
      row.addEventListener('click', function () { insertSnippet(row.getAttribute('data-insert')); closeModal(); });
    });
  }
  function showFunctionsModal() {
    var groups = FN_GROUPS.map(function (g) { return g.name; }).concat(['Easy words', 'Fogs']);
    var body = document.createElement('div');
    body.innerHTML = '<div class="wb-chips">' + groups.map(function (name) {
      return '<button type="button" class="wb-chip" data-fn-group="' + esc(name) + '">' + esc(name) + '</button>';
    }).join('') + '</div><div id="wb-fn-body"></div>';
    openModal({
      title: 'Functions', subtitle: '62/200 used by a normal program · 46 built-ins + 14 Fog helpers + State/Pool', body: body, wide: true,
      actions: [{ label: 'Close', primary: true }]
    });
    $$('.wb-chip[data-fn-group]', body).forEach(function (chip) {
      chip.addEventListener('click', function () { showFunctionGroup(chip.getAttribute('data-fn-group')); });
    });
    showFunctionGroup('GPIO');
  }
  function showDocsModal() {
    var body = '<p>S6F0M is a small language for the Seeed Studio XIAO RP2040. It compiles to its own bytecode (S6F1) and a direct-register RP2040 runtime; it does not generate C++, Arduino or Python.</p>'
      + '<div class="wb-grid2" style="margin-bottom:12px;">'
      + '<div class="wb-card"><span class="wb-card-title">Program shape</span><span class="wb-card-desc"><code>State { }</code> runs once at startup. <code>Pool { }</code> loops after State. Numbers are f32; true/false are 1/0. Use <code>craft name(a, b) { give value }</code> for one-word helpers.</span></div>'
      + '<div class="wb-card"><span class="wb-card-title">Fogs</span><span class="wb-card-desc"><code>Fog Name { craft fn(...) { ... } }</code> defines a library. Use <code>use Name</code>. Built-in Fogs: Halo, Beacon, Npxlm (NPXLM NeoPixel + PWM RGB library). External Fogs live in <code>fogs/Name.fog</code>.</span></div>'
      + '<div class="wb-card"><span class="wb-card-title">Control</span><span class="wb-card-desc"><code>hold x = 0</code> declares a variable. <code>when cond { }</code> is if. <code>while cond { }</code> loops. <code>ring n as i { }</code> counts from 0. <code>give value</code> returns. <code>use Name</code> loads a Fog.</span></div>'
      + '<div class="wb-card"><span class="wb-card-title">Pins</span><span class="wb-card-desc"><code>D0..D10</code>, <code>LEDR</code>, <code>LEDG</code>, <code>LEDB</code>, <code>NEOPIX</code>, <code>NEOPWR</code>. Modes: <code>look</code>, <code>drive</code>, <code>rise</code>, <code>fall</code>. LED pins are active-LOW and use logical levels.</span></div>'
      + '<div class="wb-card"><span class="wb-card-title">Easy syntax</span><span class="wb-card-desc"><code>Setup</code>/<code>Forever</code>, <code>let</code>, <code>fn</code>, <code>if</code>/<code>elif</code>/<code>otherwise</code>, <code>while</code>/<code>until</code>/<code>loop</code>/<code>repeat</code>, <code>break</code>/<code>continue</code>/<code>return</code>, <code>on(pin)</code>/<code>off(pin)</code>, <code>print</code>, <code>sleep</code>, <code>&&</code>, <code>||</code>, <code>x++</code>. Open Functions → Easy words for all aliases.</span></div>'
      + '</div>'
      + '<div class="wb-kv"><span class="k">D0 / A0</span><span class="v">GPIO26 · ADC0 · PWM5A</span></div>'
      + '<div class="wb-kv"><span class="k">D1 / A1</span><span class="v">GPIO27 · ADC1 · PWM5B</span></div>'
      + '<div class="wb-kv"><span class="k">D2 / A2</span><span class="v">GPIO28 · ADC2 · PWM6A</span></div>'
      + '<div class="wb-kv"><span class="k">D3 / A3</span><span class="v">GPIO29 · ADC3 · PWM6B</span></div>'
      + '<div class="wb-kv"><span class="k">D4 / SDA</span><span class="v">GPIO6 · software I2C default</span></div>'
      + '<div class="wb-kv"><span class="k">D5 / SCL</span><span class="v">GPIO7 · software I2C default</span></div>'
      + '<div class="wb-kv"><span class="k">D6 / TX · D7 / RX</span><span class="v">GPIO0 / GPIO1 · UART0 115200 8N1 console</span></div>'
      + '<div class="wb-kv"><span class="k">D8 / D9 / D10</span><span class="v">GPIO2 SCK · GPIO4 MISO · GPIO3 MOSI</span></div>'
      + '<div class="wb-kv"><span class="k">Onboard</span><span class="v">NEOPIX GPIO12 + NEOPWR GPIO11 · LEDR 17 · LEDG 16 · LEDB 25 (active-LOW)</span></div>'
      + '<div class="wb-kv"><span class="k">Limits</span><span class="v">200 functions · 48 globals · 12 lists x 32 · 1024 B strings · 264 KB RAM · 2 MB flash</span></div>'
      + '<p style="margin-top:12px;">S6F0M v' + esc(BOOT.version) + ' firmware includes USB CDC 2e8a:000a at 115200 and UART0 on D6/D7. Every program also reacts to a 1200-baud touch by rebooting into BOOTSEL and sends startup RAM/serial data. Click Flash & Run to upload over USB.</p>';
    openModal({ title: 'Docs', subtitle: 's6f0m language + xiao rp2040', body: body, wide: true, actions: [{ label: 'Close', primary: true }] });
  }

  // ------------------------------------------------------------------ REPL
  function setupRepl() {
    var old = $('#runner-repl-input');
    if (!old) return;
    var repl = old.cloneNode(true);
    old.parentNode.replaceChild(repl, old);
    repl.addEventListener('keydown', async function (e) {
      if (e.key !== 'Enter') return;
      var text = repl.value.trim();
      if (!text) return;
      repl.value = '';
      appendLog('s6f> ' + text, 'text-dark-on-surface');
      if (serialOn) {
        try { await hostCall('serial_write', { data: text + '\r\n' }); }
        catch (err) { appendLog('[serial] ' + err.message, 'wb-log-err'); }
        return;
      }
      if (text === 'help') {
        appendLog('run, clear, mem, pins, boards, or connect Serial Monitor from Miles to send UART text.', 'wb-log-dim');
      } else if (text === 'clear') {
        uartLog.innerHTML = '';
      } else if (text === 'run') {
        runSim();
      } else if (text === 'boards') {
        refreshBoards(true);
      } else if (text === 'mem' || text === 'pins') {
        appendLog('Run the program first to refresh the Memory and XMAO tabs.', 'wb-log-dim');
      } else if (/^[-+*/().\d\s]+$/.test(text)) {
        try { appendLog('=> ' + String(Function('"use strict";return (' + text + ')')()), 'wb-log-ice'); }
        catch (err) { appendLog('=> syntax error', 'wb-log-err'); }
      } else {
        appendLog('=> unknown command. Try help, run, mem, pins or a numeric expression.', 'wb-log-dim');
      }
    });
  }

  // ------------------------------------------------------------------ Original buttons and tabs
  function wireTransport() {
    var run = $('#btn-flash-run');
    if (run) {
      var newRun = run.cloneNode(true);
      run.parentNode.replaceChild(newRun, run);
      newRun.addEventListener('click', async function () {
        await runSim();
        if (!hasHost) return;
        if (boards.xiao && boards.xiao.length) {
          await flashToBoard();
        } else {
          await refreshBoards(false);
          if (boards.xiao && boards.xiao.length) await flashToBoard();
          else appendLog('[run] simulation only — no XIAO detected. Hold BOOT while plugging USB, or use Miles > Boards & USB.', 'wb-log-dim');
        }
      });
    }
    if (run) { newRun.title = 'Flash to XIAO and run simulation (Ctrl+Enter / F5 runs simulation only)'; newRun.setAttribute('aria-keyshortcuts', 'Control+Enter F5'); }
    var halt = $('#btn-halt');
    if (halt) {
      var newHalt = halt.cloneNode(true);
      halt.parentNode.replaceChild(newHalt, halt);
      newHalt.addEventListener('click', doHalt);
      newHalt.title = 'Halt (Shift+F5)';
      newHalt.setAttribute('aria-keyshortcuts', 'Shift+F5');
    }
    var step = $('#btn-step-over');
    if (step) {
      var newStep = step.cloneNode(true);
      step.parentNode.replaceChild(newStep, step);
      newStep.addEventListener('click', doStep);
      newStep.title = 'Step (F10)';
      newStep.setAttribute('aria-keyshortcuts', 'F10');
    }
    var reset = $('#btn-reset');
    if (reset) {
      var newReset = reset.cloneNode(true);
      reset.parentNode.replaceChild(newReset, reset);
      newReset.addEventListener('click', doReset);
      newReset.title = 'Reset simulation and run (Ctrl+R)';
      newReset.setAttribute('aria-keyshortcuts', 'Control+R');
    }
    var clear = $('#btn-clear-uart');
    if (clear) {
      var newClear = clear.cloneNode(true);
      clear.parentNode.replaceChild(newClear, clear);
      newClear.addEventListener('click', function () { if (uartLog) uartLog.innerHTML = ''; });
    }
  }

  // ------------------------------------------------------------------ Miles menu
  var EXTRA_ITEMS = [
    ['sep', '', ''],
    ['Boards & USB', 'usb', 'Boards & USB'],
    ['Serial Monitor', 'cable', 'Serial Monitor'],
    ['Wipe / BOOTSEL', 'delete_sweep', 'Wipe / BOOTSEL'],
    ['sep', '', ''],
    ['Flash to XIAO', 'bolt', 'Flash to XIAO'],
    ['Build UF2', 'memory', 'Build UF2'],
    ['Functions', 'function', 'Functions'],
    ['Shortcuts', 'keyboard', 'Shortcuts'],
    ['Docs', 'menu_book', 'Docs']
  ];
  function showShortcutsModal() {
    var keys = [
      ['Ctrl + Enter', 'Run simulation'],
      ['F5', 'Run simulation'],
      ['Shift + F5', 'Halt'],
      ['F10', 'Step'],
      ['Ctrl + R', 'Reset simulation and run'],
      ['Ctrl + S', 'Save .mfbs'],
      ['Ctrl + Shift + S', 'Save As'],
      ['Ctrl + O', 'Open .mfbs'],
      ['Ctrl + N', 'New file'],
      ['Ctrl + B', 'Build UF2'],
      ['Ctrl + /', 'Toggle # comment'],
      ['F1', 'This shortcut list'],
      ['Esc', 'Close pop-up or menu']
    ];
    var body = '<div class="wb-list">' + keys.map(function (k) {
      return '<div class="wb-kv"><span class="k">' + esc(k[1]) + '</span><span class="v"><kbd class="wb-kbd">' + esc(k[0]) + '</kbd></span></div>';
    }).join('') + '</div><p style="margin-top:12px;">Editors and text boxes keep typing. Shortcuts also work inside the code editor.</p>';
    openModal({ title: 'Keyboard Shortcuts', subtitle: 'desktop workbench', body: body, actions: [{ label: 'Close', primary: true }] });
  }

  function setupMiles() {
    var drop = $('#miles-dropdown');
    if (!drop) return;
    // Strip Stitch placeholder listeners and add the full menu.
    $$('.miles-item', drop).forEach(function (b) { b.replaceWith(b.cloneNode(true)); });
    EXTRA_ITEMS.forEach(function (entry) {
      if (entry[0] === 'sep') {
        var sep = document.createElement('div');
        sep.className = 'miles-sep';
        drop.appendChild(sep);
        return;
      }
      var btn = document.createElement('button');
      btn.type = 'button'; btn.setAttribute('role', 'menuitem');
      btn.setAttribute('data-miles-action', entry[0]);
      btn.className = 'miles-item w-full flex items-center gap-gutter-sm px-gutter-sm py-gutter-xs rounded-sm text-left text-dark-on-surface font-label text-label-lg hover:bg-dark-surface-container transition-colors duration-state-change';
      btn.innerHTML = '<span class="material-symbols-outlined text-title-md text-dark-on-surface-variant" aria-hidden="true">' + entry[1] + '</span>'
        + '<span data-design-text-token="label-lg">' + esc(entry[2]) + '</span>';
      drop.appendChild(btn);
    });
    drop.addEventListener('click', function (e) {
      var item = e.target.closest('.miles-item');
      if (!item) return;
      var action = item.getAttribute('data-miles-action');
      drop.setAttribute('hidden', '');
      var mb = $('#btn-miles-menu');
      if (mb) mb.setAttribute('aria-expanded', 'false');
      switch (action) {
        case 'Open': doOpen(); break;
        case 'Save': doSave(false); break;
        case 'Save As': doSave(true); break;
        case 'Convert Library': openConvertModal(); break;
        case 'Save Logs': saveLogs(); break;
        case 'Boards & USB': refreshBoards(true); break;
        case 'Serial Monitor': showSerialModal(); break;
        case 'Wipe / BOOTSEL': showWipeModal(); break;
        case 'Flash to XIAO': flashToBoard(); break;
        case 'Build UF2': doBuild(); break;
        case 'Functions': showFunctionsModal(); break;
        case 'Shortcuts': showShortcutsModal(); break;
        case 'Docs': showDocsModal(); break;
      }
    });
    // Show shortcut hints on menu rows that have one.
    var hints = { Open: 'Ctrl+O', Save: 'Ctrl+S', 'Save As': 'Ctrl+Shift+S', 'Build UF2': 'Ctrl+B', Shortcuts: 'F1' };
    $$('.miles-item', drop).forEach(function (item) {
      var act = item.getAttribute('data-miles-action');
      if (hints[act] && !item.querySelector('.wb-menu-sub')) {
        var span = document.createElement('span');
        span.className = 'wb-menu-sub'; span.textContent = hints[act]; item.appendChild(span);
      }
    });
  }

  function wireExtraUI() {
    // Toolbar shortcut button next to Miles.
    var milesBtn = $('#btn-miles-menu');
    if (milesBtn && !$('#btn-shortcuts')) {
      var kb = document.createElement('button');
      kb.type = 'button'; kb.id = 'btn-shortcuts'; kb.title = 'Keyboard shortcuts (F1)';
      kb.setAttribute('aria-label', 'Keyboard shortcuts');
      kb.className = milesBtn.className + ' px-gutter-sm';
      kb.innerHTML = '<span class="material-symbols-outlined text-title-md" aria-hidden="true">keyboard</span>';
      kb.addEventListener('click', function () { showShortcutsModal(); });
      milesBtn.parentNode.insertBefore(kb, milesBtn);
    }
    // Keep the pin configurator in sync with live simulation values.
    $$('.pin-chip[data-pin], .xiao-pad[data-pin]').forEach(function (el) {
      el.addEventListener('click', function () { setTimeout(syncSelectedPin, 0); });
    });
  }

  // ------------------------------------------------------------------ Keyboard shortcuts
  function doHalt() {
    appendLog('[halt] simulation stops after the current run; Core0 state kept', 'wb-log-amber');
  }
  function doStep() {
    appendLog('[step] step-over maps to one VM instruction in the simulator', 'wb-log-dim');
  }
  function doReset() {
    appendLog('[reset] simulator state cleared; breakpoints kept', 'wb-log-dim');
    runSim();
  }
  function handleShortcut(action) {
    switch (action) {
      case 'run': runSim(); break;
      case 'halt': doHalt(); break;
      case 'step': doStep(); break;
      case 'reset': doReset(); break;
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
  window.__hostRaised = function () {
    appendLog('[workbench] window raised from a second launch', 'wb-log-dim');
    var el = codeEl || $('#wb-code');
    if (el) el.focus();
  };
  window.addEventListener('keydown', function (e) {
    var mod = e.ctrlKey || e.metaKey;
    var k = (e.key || '').toLowerCase();
    if (e.key === 'F5') { e.preventDefault(); handleShortcut(e.shiftKey ? 'halt' : 'run'); return; }
    if (e.key === 'F10') { e.preventDefault(); handleShortcut('step'); return; }
    if (e.key === 'F1') { e.preventDefault(); handleShortcut('shortcuts'); return; }
    if (!mod || e.altKey) return;
    if (k === 's') { e.preventDefault(); e.stopPropagation(); handleShortcut(e.shiftKey ? 'save_as' : 'save'); }
    else if (k === 'o') { e.preventDefault(); e.stopPropagation(); handleShortcut('open'); }
    else if (k === 'n') { e.preventDefault(); e.stopPropagation(); handleShortcut('new'); }
    else if (k === 'enter') { e.preventDefault(); e.stopPropagation(); handleShortcut('run'); }
    else if (k === 'b') { e.preventDefault(); e.stopPropagation(); handleShortcut('build'); }
    else if (k === 'r') { e.preventDefault(); e.stopPropagation(); handleShortcut('reset'); }
    else if (k === '/') { e.preventDefault(); e.stopPropagation(); handleShortcut('comment'); }
  });

  // ------------------------------------------------------------------ Boot
  function boot() {
    setupEditor();
    setupMiles();
    wireTransport();
    setupRepl();
    wireExtraUI();
    var startTab = (BOOT && BOOT.tab) || '';
    var tabMap = { memory: 'tab-regs', stats: 'tab-watch', lights: 'tab-pio', xmao: 'tab-xmao' };
    if (tabMap[startTab]) {
      var tabBtn = $('#' + tabMap[startTab]);
      if (tabBtn) tabBtn.click();
    }
    if (uartLog) uartLog.innerHTML = '';
    appendLog('[workbench] S6F0M Workbench v' + BOOT.version + ' · ' + (hasHost ? 'Rust host connected' : 'preview mode'), 'wb-log-ice');
    appendLog('[workbench] last edited file: ' + currentName + (currentPath ? ' · ' + currentPath : ''), 'wb-log-dim');
    appendLog('[workbench] Ctrl+Enter run · Ctrl+S save · Ctrl+O open · Ctrl+B build UF2 · F1 shortcuts. Miles has Boards, Serial, Wipe, Build UF2, Functions, Shortcuts and Docs.', 'wb-log-dim');
    // Apply default empty memory/pins state so the tabs are coherent before first run.
    updatePins([]);
    updateLights(null);
    refreshBoards(false);
    // Run one simulation so Memory, Stats, Lights and XMAO show real data at once.
    runSim();
    setInterval(function () { if (hasHost && !activeModal) refreshBoards(false); }, 5000);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot);
  else boot();
})();
