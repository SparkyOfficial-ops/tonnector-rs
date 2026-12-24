(() => {
  const state = {
    wallet: null,
    wallets: [],
    sessions: [],
    requests: [],
    policy: null,
    chaos: null,
    frames: [],
    emulationEnabled: false,
  };

  const $ = (id) => document.getElementById(id);

  function toast(msg) {
    const el = $('toast');
    el.textContent = msg;
    el.classList.add('show');
    clearTimeout(toast._t);
    toast._t = setTimeout(() => el.classList.remove('show'), 2200);
  }

  function esc(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  async function api(path, opts = {}) {
    const res = await fetch(path, {
      headers: { 'Content-Type': 'application/json' },
      ...opts,
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
    return data;
  }

  function renderWallet() {
    if (!state.wallet) return;
    $('addr-friendly').textContent = state.wallet.addressNonBounceable;
    $('addr-raw').textContent = state.wallet.addressRaw;
    $('wallet-seqno').textContent = state.wallet.seqno;
    $('version-select').value = state.wallet.version;
    $('network-select').value = state.wallet.network;

    const sel = $('wallet-select');
    sel.innerHTML = state.wallets
      .map(
        (w) =>
          `<option value="${esc(w.id)}" ${w.id === state.wallet.id ? 'selected' : ''}>${esc(w.label)} (${esc(w.version)})</option>`
      )
      .join('');
  }

  function renderSessions() {
    const list = $('sessions-list');
    const active = state.sessions.filter((s) => s.active);
    $('sessions-count').textContent = String(active.length);
    if (!state.sessions.length) {
      list.className = 'list empty-state';
      list.textContent = 'No dApp sessions yet.';
      return;
    }
    list.className = 'list';
    list.innerHTML = state.sessions
      .map(
        (s) => `
      <div class="session-item">
        <div>
          <div class="session-name">${esc(s.manifest?.name || s.domain)} ${
            s.active
              ? '<span class="badge ok">active</span>'
              : '<span class="badge subtle">closed</span>'
          }</div>
          <div class="session-sub">${esc(s.domain)} · ${esc(s.dappClientId.slice(0, 12))}…</div>
        </div>
        ${
          s.active
            ? `<button class="btn danger sm" data-disconnect="${esc(s.dappClientId)}">Disconnect</button>`
            : ''
        }
      </div>`
      )
      .join('');

    list.querySelectorAll('[data-disconnect]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        try {
          await api(`/api/v1/sessions/${btn.dataset.disconnect}/disconnect`, { method: 'POST' });
          toast('Session disconnected');
        } catch (e) {
          toast(`Error: ${e.message}`);
        }
      });
    });
  }

  function renderDecodedPayload(p) {
    if (!p || p.kind === 'empty') return '<span class="badge subtle">empty payload</span>';
    switch (p.kind) {
      case 'text_comment':
        return `<span class="badge ok">TEXT COMMENT</span> <span class="v">"${esc(p.text)}"</span>`;
      case 'jetton_transfer':
        return `
          <span class="badge">TEP-74 JETTON TRANSFER</span>
          <div class="kv">
            <span class="k">Amount (units)</span><span class="v">${esc(p.amount)}</span>
            <span class="k">Query ID</span><span class="v">${esc(p.queryId)}</span>
            <span class="k">Destination</span><span class="v">${esc(p.destination?.nonBounceable || p.destination?.raw || '—')}</span>
            <span class="k">Forward TON</span><span class="v">${esc(p.forwardTonAmount)} nano</span>
            ${p.forwardPayload ? `<span class="k">Forward Payload</span><span class="v">${renderDecodedPayload(p.forwardPayload)}</span>` : ''}
          </div>`;
      case 'jetton_burn':
        return `
          <span class="badge warn">TEP-74 JETTON BURN</span>
          <div class="kv">
            <span class="k">Amount (units)</span><span class="v">${esc(p.amount)}</span>
            <span class="k">Query ID</span><span class="v">${esc(p.queryId)}</span>
          </div>`;
      case 'nft_transfer':
        return `
          <span class="badge">TEP-62 NFT TRANSFER</span>
          <div class="kv">
            <span class="k">New Owner</span><span class="v">${esc(p.newOwner?.nonBounceable || p.newOwner?.raw || '—')}</span>
            <span class="k">Forward TON</span><span class="v">${esc(p.forwardAmount)} nano</span>
          </div>`;
      case 'stonfi_swap':
        return `
          <span class="badge">STON.fi SWAP (${esc(p.version)})</span>
          <div class="kv">
            <span class="k">Opcode</span><span class="v">${esc(p.opcode)}</span>
            <span class="k">Min Out</span><span class="v">${esc(p.minOut || '—')}</span>
            <span class="k">To Address</span><span class="v">${esc(p.toAddress?.nonBounceable || '—')}</span>
          </div>`;
      case 'dedust_swap':
        return `
          <span class="badge">DeDust SWAP (${esc(p.variant)})</span>
          <div class="kv">
            <span class="k">Opcode</span><span class="v">${esc(p.opcode)}</span>
            <span class="k">Pool</span><span class="v">${esc(p.poolAddress?.bounceable || '—')}</span>
            <span class="k">Limit</span><span class="v">${esc(p.limit || '—')}</span>
          </div>`;
      case 'invalid_boc':
        return `<span class="badge danger">INVALID BoC</span> <span>${esc(p.error)}</span>`;
      default:
        return `
          <span class="badge subtle">UNKNOWN ${esc(p.opcode || '(no opcode)')}</span>
          <pre class="code-block">${esc(JSON.stringify(p.tree, null, 2))}</pre>`;
    }
  }

  function statusBadge(status) {
    if (status === 'pending') return '<span class="badge warn">PENDING</span>';
    if (status === 'approved') return '<span class="badge ok">APPROVED</span>';
    return '<span class="badge danger">REJECTED</span>';
  }

  function renderRequests() {
    const list = $('requests-list');
    const pending = state.requests.filter((r) => r.status === 'pending').length;
    $('pending-count').textContent = String(pending);

    if (!state.requests.length) {
      list.className = 'requests-list empty-state';
      list.innerHTML =
        'Waiting for TonConnect requests… Connect a dApp via <code>/wallets-list.json</code> or paste a <code>tc://</code> link.';
      return;
    }

    list.className = 'requests-list';
    list.innerHTML = state.requests
      .map((req) => {
        let detailsHtml = '';
        if (req.connect) {
          detailsHtml = `
            <div class="kv">
              <span class="k">Manifest URL</span><span class="v">${esc(req.connect.manifestUrl)}</span>
              <span class="k">Domain</span><span class="v">${esc(req.connect.domain)}</span>
              <span class="k">ton_proof</span><span class="v">${req.connect.tonProofPayload ? esc(req.connect.tonProofPayload) : 'not requested'}</span>
            </div>`;
        } else if (req.transaction) {
          const tx = req.transaction;
          const warn = tx.validUntilWarning
            ? `<div class="warning-banner">⚠ ${esc(tx.validUntilWarning)}</div>`
            : '';
          const msgs = tx.messages
            .map(
              (m, idx) => `
              <div class="msg-box">
                <div class="msg-top">
                  <strong>Message #${idx + 1} ${m.hasStateInit ? '<span class="badge subtle">+ StateInit</span>' : ''}</strong>
                  <span class="ton-amount">${esc(m.amountTon)} TON</span>
                </div>
                <div class="kv">
                  <span class="k">To (Friendly)</span><span class="v">${esc(m.bounceable ? m.addressBounceable : m.addressNonBounceable)}</span>
                  <span class="k">To (Raw)</span><span class="v">${esc(m.addressRaw)}</span>
                </div>
                <div style="margin-top:8px">${renderDecodedPayload(m.decoded)}</div>
              </div>`
            )
            .join('');
          detailsHtml = `${warn}${msgs}`;
        } else if (req.signData) {
          detailsHtml = `
            <div class="kv">
              <span class="k">Variant</span><span class="v">${esc(req.signData.variant)}</span>
              <span class="k">Preview</span><span class="v">${esc(req.signData.preview)}</span>
            </div>`;
        }

        const actions =
          req.status === 'pending'
            ? `<div class="actions-bar">
                <button class="btn ok" data-approve="${esc(req.id)}">Approve</button>
                <button class="btn danger" data-reject="${esc(req.id)}" data-code="300">Reject (300)</button>
                <button class="btn secondary" data-reject="${esc(req.id)}" data-code="400">Not Supported (400)</button>
              </div>`
            : req.signedBoc && state.emulationEnabled
              ? `<div class="actions-bar">
                  <button class="btn secondary sm" data-emulate="${esc(req.signedBoc)}">Dry-Run Emulate BoC</button>
                </div>`
              : '';

        return `
          <article class="req-card ${req.status === 'pending' ? 'pending' : ''}">
            <div class="req-header">
              <div>
                <div class="req-title">${esc(req.summary)}</div>
                <div class="req-meta">${esc(req.kind)} · id=${esc(req.id.slice(0, 8))} · ${new Date(req.createdAt).toLocaleTimeString()}</div>
              </div>
              ${statusBadge(req.status)}
            </div>
            ${detailsHtml}
            ${actions}
          </article>`;
      })
      .join('');

    list.querySelectorAll('[data-approve]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        try {
          await api(`/api/v1/requests/${btn.dataset.approve}/approve`, { method: 'POST', body: '{}' });
          toast('Request approved');
        } catch (e) {
          toast(`Error: ${e.message}`);
        }
      });
    });

    list.querySelectorAll('[data-reject]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        try {
          await api(`/api/v1/requests/${btn.dataset.reject}/reject`, {
            method: 'POST',
            body: JSON.stringify({ code: Number(btn.dataset.code || 300), message: 'Rejected in Web UI' }),
          });
          toast('Request rejected');
        } catch (e) {
          toast(`Error: ${e.message}`);
        }
      });
    });

    list.querySelectorAll('[data-emulate]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        try {
          const res = await api('/api/v1/emulate', {
            method: 'POST',
            body: JSON.stringify({ boc: btn.dataset.emulate }),
          });
          toast(`Emulation (${res.provider}): ${res.success ? 'SUCCESS' : 'FAILED'} (exit=${res.exitCode ?? '?'})`);
        } catch (e) {
          toast(`Emulation error: ${e.message}`);
        }
      });
    });
  }

  function upsertRequest(req) {
    const idx = state.requests.findIndex((r) => r.id === req.id);
    if (idx >= 0) state.requests[idx] = req;
    else state.requests.unshift(req);
    renderRequests();
  }

  function connectWs() {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/v1/ws`);
    const pill = $('ws-status');

    ws.onopen = () => {
      pill.className = 'ws-pill live';
      pill.innerHTML = '<span class="dot"></span><span>Live WS</span>';
    };

    ws.onclose = () => {
      pill.className = 'ws-pill offline';
      pill.innerHTML = '<span class="dot"></span><span>Reconnecting…</span>';
      setTimeout(connectWs, 1500);
    };

    ws.onmessage = (ev) => {
      const msg = JSON.parse(ev.data);
      switch (msg.event) {
        case 'snapshot':
          state.wallet = msg.wallet;
          state.wallets = msg.wallets || [];
          state.sessions = msg.sessions || [];
          state.requests = msg.requests || [];
          state.policy = msg.policy;
          state.chaos = msg.chaos;
          state.frames = msg.frames || [];
          renderWallet();
          renderSessions();
          renderRequests();
          if (window.__tonnectorRenderExtras) window.__tonnectorRenderExtras();
          break;
        case 'request_created':
        case 'request_updated':
          upsertRequest(msg.request);
          break;
        case 'session_connected':
          state.sessions = [msg.session, ...state.sessions.filter((s) => s.dappClientId !== msg.session.dappClientId)];
          renderSessions();
          break;
        case 'session_disconnected':
          state.sessions = state.sessions.map((s) =>
            s.dappClientId === msg.dappClientId ? { ...s, active: false } : s
          );
          renderSessions();
          break;
        case 'wallet_changed':
          state.wallet = msg.wallet;
          renderWallet();
          break;
        case 'policy_changed':
          state.policy = msg.policy;
          if (window.__tonnectorRenderExtras) window.__tonnectorRenderExtras();
          break;
        case 'chaos_changed':
          state.chaos = msg.chaos;
          if (window.__tonnectorRenderExtras) window.__tonnectorRenderExtras();
          break;
        case 'bridge_frame':
          state.frames.unshift(msg.frame);
          if (state.frames.length > 200) state.frames.pop();
          if (window.__tonnectorRenderExtras) window.__tonnectorRenderExtras();
          break;
      }
    };
  }

  async function init() {
    try {
      const status = await api('/api/v1/status');
      $('app-version').textContent = `v${status.version}`;
      $('bridge-url').textContent = status.urls.bridge;
      state.emulationEnabled = Boolean(status.emulationEnabled);
    } catch (_) {}

    const syncWalletSelection = async () => {
      try {
        const w = await api('/api/v1/wallets/select', {
          method: 'POST',
          body: JSON.stringify({
            walletId: $('wallet-select').value,
            version: $('version-select').value,
            network: $('network-select').value,
          }),
        });
        state.wallet = w;
        renderWallet();
        toast(`Switched to ${w.label} (${w.version} / ${w.network})`);
      } catch (e) {
        toast(`Switch error: ${e.message}`);
      }
    };

    $('wallet-select').addEventListener('change', syncWalletSelection);
    $('version-select').addEventListener('change', syncWalletSelection);
    $('network-select').addEventListener('change', syncWalletSelection);

    connectWs();
  }

  window.__tonnectorState = state;
  window.__tonnectorApi = api;
  window.__tonnectorToast = toast;
  window.__tonnectorEsc = esc;
  init();
})();

(() => {
  const $ = (id) => document.getElementById(id);
  const state = window.__tonnectorState;
  const api = window.__tonnectorApi;
  const toast = window.__tonnectorToast;
  const esc = window.__tonnectorEsc;

  function renderPolicyAndChaos() {
    if (state.policy) {
      $('policy-connect').value = state.policy.connect;
      $('policy-tx').value = state.policy.tx;
      $('policy-sign').value = state.policy.signData;
      $('policy-reject-code').value = state.policy.rejectCode;
      const count = (state.policy.scripted || []).length;
      $('scripted-count').textContent = `${count} scripted`;
    }
    if (state.chaos) {
      $('chaos-latency').value = state.chaos.latencyMs;
      $('chaos-corrupt-proof').checked = Boolean(state.chaos.corruptTonProof);
      const active =
        state.chaos.latencyMs > 0 ||
        state.chaos.corruptTonProof ||
        state.chaos.dropSseProbability > 0 ||
        state.chaos.forceErrorCode != null;
      const badge = $('chaos-badge');
      badge.textContent = active ? 'ACTIVE' : 'OFF';
      badge.className = active ? 'badge danger' : 'badge subtle';
    }
  }

  function renderFrames() {
    const list = $('frames-list');
    $('frames-count').textContent = String(state.frames.length);
    if (!state.frames.length) {
      list.className = 'frames-list empty-state';
      list.textContent = 'No bridge frames captured yet.';
      return;
    }
    list.className = 'frames-list';
    list.innerHTML = state.frames
      .map(
        (f) => `
        <div class="frame-row">
          <div>
            <strong>#${esc(f.eventId)}</strong>
            ${f.topic ? `<span class="badge subtle">${esc(f.topic)}</span>` : ''}
            <span>${esc(f.from.slice(0, 10))}… → ${esc(f.to.slice(0, 10))}…</span>
            <span style="color:var(--muted)">(${esc(f.bytesLen)}B, ttl ${esc(f.ttlSecs)}s)</span>
          </div>
          <span style="color:var(--muted)">${new Date(f.timestamp).toLocaleTimeString()}</span>
        </div>`
      )
      .join('');
  }

  window.__tonnectorRenderExtras = () => {
    renderPolicyAndChaos();
    renderFrames();
  };

  // Tab switching
  document.querySelectorAll('.tab').forEach((tab) => {
    tab.addEventListener('click', () => {
      document.querySelectorAll('.tab').forEach((t) => t.classList.remove('active'));
      document.querySelectorAll('.tab-content').forEach((c) => c.classList.remove('active'));
      tab.classList.add('active');
      const target = document.getElementById(`tab-${tab.dataset.tab}`);
      if (target) target.classList.add('active');
    });
  });

  // Copyable address/bridge pills
  document.querySelectorAll('.copyable').forEach((el) => {
    el.addEventListener('click', async () => {
      const text = el.textContent.trim();
      if (!text || text === '—') return;
      try {
        await navigator.clipboard.writeText(text);
        toast('Copied to clipboard');
      } catch (_) {}
    });
  });

  // Manual tc:// or universal link connect
  $('manual-connect-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const uri = $('connect-uri-input').value.trim();
    if (!uri) return;
    try {
      await api('/api/v1/connect', { method: 'POST', body: JSON.stringify({ uri }) });
      $('connect-uri-input').value = '';
      toast('Connect request opened');
    } catch (err) {
      toast(`Invalid URI: ${err.message}`);
    }
  });

  // Save Policy
  $('save-policy-btn').addEventListener('click', async () => {
    try {
      await api('/api/v1/policy', {
        method: 'POST',
        body: JSON.stringify({
          connect: $('policy-connect').value,
          tx: $('policy-tx').value,
          signData: $('policy-sign').value,
          rejectCode: Number($('policy-reject-code').value || 300),
        }),
      });
      toast('Policy updated');
    } catch (err) {
      toast(`Policy error: ${err.message}`);
    }
  });

  // Save Chaos
  $('save-chaos-btn').addEventListener('click', async () => {
    try {
      await api('/api/v1/chaos', {
        method: 'POST',
        body: JSON.stringify({
          latencyMs: Number($('chaos-latency').value || 0),
          corruptTonProof: $('chaos-corrupt-proof').checked,
        }),
      });
      toast('Chaos settings updated');
    } catch (err) {
      toast(`Chaos error: ${err.message}`);
    }
  });

  // Force drop all SSE
  $('drop-sse-btn').addEventListener('click', async () => {
    try {
      const res = await api('/api/v1/chaos/drop-sse', { method: 'POST', body: '{}' });
      toast(`Dropped ${res.droppedStreams} SSE stream(s)`);
    } catch (err) {
      toast(`Error: ${err.message}`);
    }
  });
})();
