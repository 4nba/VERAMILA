(() => {
  const { invoke } = window.__TAURI__.core;
  const $ = (sel) => document.querySelector(sel);

  const MODES = [
    { id: 'dpi', label: 'DPI', hint: 'zapret + WinDivert: прямой обход без туннеля (нужен UAC)' },
    { id: 'hybrid', label: 'Гибрид', hint: 'mihomo (AI/прокси) + zapret DPI для прямого трафика (нужен UAC)' },
    { id: 'awg', label: 'WARP AWG', hint: 'mihomo + AmneziaWG 3.1: полный туннель через системный прокси' },
    { id: 'masque', label: 'MASQUE', hint: 'mihomo + Cloudflare WARP MASQUE (H3/H2): резерв, когда режут UDP' },
  ];

  const CANARY_META = [
    { id: 'gemini', name: 'Gemini', sub: 'gemini.google.com' },
    { id: 'openai', name: 'OpenAI API', sub: 'api.openai.com · 200/401 = ок, 403 = гео-блок' },
    { id: 'youtube', name: 'YouTube', sub: 'youtube.com' },
    { id: 'discord', name: 'Discord', sub: 'discord.com' },
    { id: 'github', name: 'GitHub', sub: 'github.com' },
  ];

  let data = null;
  let selectedMode = localStorage.getItem('mila.mode') || 'awg';
  let busy = false;
  let settingsLoaded = false;
  let lastLogsText = '';

  function modeMeta(id) {
    return MODES.find((m) => m.id === id) || { id, label: id, hint: '' };
  }

  function buildModes() {
    const wrap = $('#modes');
    wrap.innerHTML = '';
    for (const m of MODES) {
      const b = document.createElement('button');
      b.className = 'mode-pill' + (m.soon ? ' soon' : '');
      b.dataset.mode = m.id;
      b.textContent = m.label;
      b.title = m.hint;
      b.addEventListener('click', () => {
        if (busy || m.soon) return;
        selectedMode = m.id;
        localStorage.setItem('mila.mode', selectedMode);
        render();
      });
      wrap.appendChild(b);
    }
  }

  function syncSettingsForm() {
    if (!data || settingsLoaded) return;
    settingsLoaded = true;
    const sel = $('#setStrategy');
    sel.innerHTML = '';
    for (const p of data.profiles || []) {
      const o = document.createElement('option');
      o.value = p.id;
      o.textContent = p.name + ' (' + p.id + ')';
      sel.appendChild(o);
    }
    sel.value = data.settings.dpi_strategy;
    $('#setPort').value = data.settings.mihomo_port;
    $('#setMasqueSni').value = data.settings.masque_sni || 'www.apple.com';
    $('#setProxyDomains').value = (data.settings.proxy_domains || []).join('\n');
    $('#setDirectDomains').value = (data.settings.direct_domains || []).join('\n');
    $('#setProxyApps').value = (data.settings.proxy_processes || []).join('\n');
    $('#setDirectApps').value = (data.settings.direct_processes || []).join('\n');
    $('#setTun').checked = !!data.settings.tun;
    $('#setAutostart').checked = !!data.settings.autostart;
    if (MODES.some((m) => m.id === data.settings.mode && !m.soon)) {
      selectedMode = data.settings.mode;
    }
  }

  function renderCanaries() {
    const wrap = $('#canaries');
    wrap.innerHTML = '';
    const list = (data && data.canaries) || [];
    for (const meta of CANARY_META) {
      const c = list.find((x) => x.id === meta.id);
      const row = document.createElement('div');
      row.className = 'canary-row' + (c ? '' : ' pending');

      const dot = document.createElement('span');
      dot.className = 'dot' + (c ? (c.ok ? ' ok' : ' fail') : '');

      const name = document.createElement('div');
      name.className = 'canary-name';
      name.textContent = meta.name;
      const sub = document.createElement('small');
      sub.textContent = meta.sub;
      name.appendChild(sub);

      const via = document.createElement('span');
      via.className = 'via' + (c && c.via === 'proxy' ? ' proxy' : '');
      via.textContent = c ? (c.via === 'proxy' ? 'через прокси' : 'напрямую') : '—';

      const code = document.createElement('span');
      code.className = 'canary-code';
      code.textContent = c ? (c.status != null ? 'HTTP ' + c.status : 'нет ответа') : '';

      const ms = document.createElement('span');
      ms.className = 'canary-ms';
      ms.textContent = c ? c.ms + ' мс' : '';

      row.append(dot, name, via, code, ms);
      if (c && c.note) row.title = c.note;
      wrap.appendChild(row);
    }
  }

  function render() {
    if (!data) return;
    if (!MODES.some((m) => m.id === selectedMode && !m.soon)) selectedMode = 'awg';
    syncSettingsForm();

    const st = data.status;
    const connected = st === 'connected';
    const starting = st === 'starting' || st === 'stopping' || busy;
    const failed = st === 'error' && !busy;

    // mode pills
    document.querySelectorAll('.mode-pill').forEach((b) => {
      b.classList.toggle('active', b.dataset.mode === selectedMode);
    });

    // orb
    const orb = $('#orb');
    orb.classList.toggle('orb--on', connected && !busy);
    orb.classList.toggle('orb--busy', starting);
    orb.classList.toggle('orb--err', failed && !connected);
    orb.disabled = busy;
    $('#orbLabel').textContent = starting ? '···' : connected ? 'ВЫКЛ' : 'ВКЛ';

    // status texts
    const titles = {
      stopped: 'Отключено',
      starting: 'Подключение…',
      stopping: 'Остановка…',
      connected: 'Подключено · ' + modeMeta(data.mode).label,
      error: 'Ошибка',
    };
    $('#statusTitle').textContent = titles[st] || st;
    $('#statusDetail').textContent = data.detail || '';

    const chip = $('#statusChip');
    chip.className = 'chip ' + (connected ? 'chip-ok' : starting ? 'chip-busy' : failed ? 'chip-err' : 'chip-idle');
    chip.textContent = connected ? 'Подключено' : starting ? 'Подключение…' : failed ? 'Ошибка' : 'Отключено';

    // error + issues
    const errBox = $('#errorBox');
    if (data.error) {
      errBox.textContent = data.error;
      errBox.classList.remove('hidden');
    } else {
      errBox.classList.add('hidden');
    }
    const issues = $('#issues');
    if (data.runtime_issues && data.runtime_issues.length) {
      issues.textContent = 'Проблемы окружения: ' + data.runtime_issues.join('; ');
      issues.classList.remove('hidden');
    } else {
      issues.classList.add('hidden');
    }

    // TUN toggle availability (wintun.dll staged or not)
    const tunBox = $('#setTun');
    const tunOk = data.tun_available !== false;
    tunBox.disabled = !tunOk;
    tunBox.parentElement.title = tunOk
      ? 'TUN перехватывает весь системный трафик через Wintun и не трогает системный прокси. Нужен UAC (mihomo запускается через mila-dpi.exe).'
      : 'Нет runtime\\mihomo\\wintun.dll — выполните scripts\\prepare-runtime.ps1';

    // canaries / autopilot buttons
    $('#btnCanaries').disabled = !connected || busy;
    $('#btnAutopick').disabled = busy || starting;
    $('#btnCheckUpdates').disabled = busy || starting;
    $('#btnUpdateEngines').disabled = busy || starting;
    $('#btnAutopick').textContent = st === 'starting' && data.mode === 'dpi' && /Автопилот/i.test(data.detail || '') ? 'Подбираю…' : 'Автопилот DPI';
    $('#canariesAt').textContent = data.canaries_at ? 'обновлено в ' + data.canaries_at : '';
    renderCanaries();

    // egress
    const eg = data.egress;
    const hasEg = eg && !eg.error && (eg.ip || eg.loc);
    $('#egIp').textContent = hasEg ? (eg.ip || '—') : '—';
    $('#egLoc').textContent = hasEg ? [eg.loc, eg.colo].filter(Boolean).join(' · ') || '—' : '—';
    $('#egWarp').textContent = hasEg ? (eg.warp || '—') : '—';
    const egChip = $('#egressChip');
    if (hasEg) {
      egChip.textContent = 'egress ' + [eg.loc, eg.colo].filter(Boolean).join(' · ');
      egChip.className = 'chip ' + (eg.loc && eg.loc !== 'RU' ? 'chip-ok' : 'chip-muted');
    } else {
      egChip.textContent = 'egress —';
      egChip.className = 'chip chip-muted';
    }

    // telegram sidecar
    const tg = data.tg || {};
    const tgAvailable = data.tg_available !== false;
    const tgBtn = $('#btnTg');
    tgBtn.disabled = busy || !tgAvailable;
    tgBtn.classList.toggle('on', !!tg.running);
    tgBtn.textContent = tg.running ? 'Выключить' : 'Включить';
    const tgLink = $('#tgLink');
    if (tg.running) {
      $('#tgStatus').textContent = 'работает на 127.0.0.1:' + tg.port + ' · секрет …' + (tg.secret_tail || '');
      tgLink.textContent = tg.link || '';
      tgLink.classList.remove('hidden');
    } else {
      $('#tgStatus').textContent = tgAvailable
        ? 'остановлен' + (tg.last_error ? ' · ' + tg.last_error : '')
        : 'tg-ws-proxy.exe не найден (запустите prepare-runtime.ps1)';
      tgLink.classList.add('hidden');
    }

    // logs
    const text = (data.logs || []).join('\n');
    if (text !== lastLogsText) {
      const el = $('#logs');
      const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
      el.textContent = text;
      if (nearBottom || lastLogsText === '') el.scrollTop = el.scrollHeight;
      lastLogsText = text;
    }
  }

  async function refresh() {
    try {
      data = await invoke('get_state');
      render();
    } catch (e) {
      console.error('get_state failed', e);
    }
  }

  async function onOrbClick() {
    if (busy || !data) return;
    if (data.status === 'connected') {
      busy = true;
      render();
      try {
        data = await invoke('disconnect');
      } catch (e) {
        console.error('disconnect failed', e);
      } finally {
        busy = false;
        render();
        refresh();
      }
      return;
    }
    busy = true;
    render();
    try {
      data = await invoke('connect', { mode: selectedMode });
      localStorage.setItem('mila.mode', selectedMode);
      render();
      try {
        data = await invoke('run_canaries');
      } catch (e) {
        console.error('canaries failed', e);
      }
    } catch (e) {
      console.error('connect failed', e);
    } finally {
      busy = false;
      render();
      await refresh();
    }
  }

  async function onCanariesClick() {
    if (busy || !data || data.status !== 'connected') return;
    busy = true;
    render();
    try {
      data = await invoke('run_canaries');
    } catch (e) {
      console.error('canaries failed', e);
    } finally {
      busy = false;
      render();
      await refresh();
    }
  }

  async function onAutopickClick() {
    if (busy || !data) return;
    busy = true;
    render();
    try {
      data = await invoke('autopick_dpi');
      render();
      try {
        data = await invoke('run_canaries');
      } catch (e) {
        console.error('canaries failed', e);
      }
    } catch (e) {
      console.error('autopick failed', e);
    } finally {
      busy = false;
      render();
      await refresh();
    }
  }

  async function onTgClick() {
    if (busy || !data) return;
    const enable = !(data.tg && data.tg.running);
    busy = true;
    render();
    try {
      data = await invoke('set_tg', { enabled: enable });
    } catch (e) {
      console.error('set_tg failed', e);
      alert('Telegram-прокси: ' + e);
    } finally {
      busy = false;
      render();
      await refresh();
    }
  }

  function parseDomainList(text) {
    return String(text || '')
      .split(/[\s,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);
  }

  function parseAppList(text) {
    // Process names may contain spaces ("my app.exe"), so split only on lines/commas/semicolons.
    return String(text || '')
      .split(/[\n,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);
  }

  async function onCheckUpdatesClick() {
    if (busy || !data) return;
    busy = true;
    render();
    try {
      data = await invoke('check_updates');
    } catch (e) {
      console.error('check_updates failed', e);
      alert('Проверка обновлений: ' + e);
    } finally {
      busy = false;
      render();
      await refresh();
    }
  }

  async function onUpdateEnginesClick() {
    if (busy || !data) return;
    busy = true;
    render();
    try {
      data = await invoke('update_engines');
      render();
    } catch (e) {
      console.error('update_engines failed', e);
      alert('Обновление движков: ' + e);
    } finally {
      busy = false;
      render();
      await refresh();
    }
  }

  async function onSaveClick() {
    if (!data) return;
    const settings = {
      ...data.settings,
      mode: selectedMode,
      dpi_strategy: $('#setStrategy').value || data.settings.dpi_strategy,
      mihomo_port: parseInt($('#setPort').value, 10) || data.settings.mihomo_port,
      masque_sni: ($('#setMasqueSni').value || '').trim() || data.settings.masque_sni,
      proxy_domains: parseDomainList($('#setProxyDomains').value),
      direct_domains: parseDomainList($('#setDirectDomains').value),
      proxy_processes: parseAppList($('#setProxyApps').value),
      direct_processes: parseAppList($('#setDirectApps').value),
      tun: !!$('#setTun').checked,
      autostart: !!$('#setAutostart').checked,
    };
    const btn = $('#btnSave');
    try {
      data = await invoke('save_settings', { settings });
      render();
      const old = btn.textContent;
      btn.textContent = 'Сохранено ✓';
      setTimeout(() => {
        btn.textContent = old;
      }, 1400);
    } catch (e) {
      alert('Не удалось сохранить настройки: ' + e);
    }
  }

  window.addEventListener('DOMContentLoaded', () => {
    buildModes();
    $('#orb').addEventListener('click', onOrbClick);
    $('#btnCanaries').addEventListener('click', onCanariesClick);
    $('#btnAutopick').addEventListener('click', onAutopickClick);
    $('#btnTg').addEventListener('click', onTgClick);
    $('#btnSave').addEventListener('click', onSaveClick);
    $('#btnCheckUpdates').addEventListener('click', onCheckUpdatesClick);
    $('#btnUpdateEngines').addEventListener('click', onUpdateEnginesClick);
    refresh();
    setInterval(refresh, 1300);
  });
})();
