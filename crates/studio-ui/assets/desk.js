(() => {
  const base = location.pathname.replace(/\/desk\/?$/, "");
  const api = async (path, opt = {}) => {
    const r = await fetch(base + path, opt);
    const data = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(data.error || `HTTP ${r.status}`);
    return data;
  };
  const post = (path, body) => api(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  const put = (path, body) => api(path, { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  const $ = (id) => document.getElementById(id);

  // Sync Dark / Light theme cleanly with parent Catbot V2 window.
  function syncTheme() {
    try {
      const parentTheme = parent !== window ? parent.document.documentElement.getAttribute("data-theme") : null;
      if (parentTheme) document.documentElement.setAttribute("data-theme", parentTheme);
    } catch { /* cross-origin safe */ }
  }
  syncTheme();
  try {
    if (parent !== window) {
      new MutationObserver(syncTheme).observe(parent.document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    }
  } catch { /* ignore */ }

  const state = {
    room: sessionStorage.getItem("catbot_studio_v2_room") || "front",
    blindsOpen: false,
    runtime: null,
    models: null,
    workflows: [],
    activeWorkflow: null,
    renders: [],
    selectedRender: 0,
    battles: [],
    battleOptions: null,
    battleLoaded: false,
    busy: false,
    producerNote: "Blinds closed · tell me what we're making or press Make it.",
    aspect: [1024, 1024],
    voiceA: "comfy_workflow",
    voiceB: "comfy_workflow",
  };

  function fmtBytes(n) {
    if (!n) return "0 B";
    const u = ["B", "KB", "MB", "GB", "TB"];
    let i = 0; let v = n;
    while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
    return `${v.toFixed(v >= 10 ? 1 : 2)} ${u[i]}`;
  }

  function setStatus(msg) {
    state.producerNote = msg;
    const el = $("producer-strip-msg");
    if (el) el.textContent = msg;
  }

  function setRoom(next) {
    state.room = next;
    try { sessionStorage.setItem("catbot_studio_v2_room", next); } catch {}
    document.querySelectorAll(".room-tab").forEach((b) => {
      const on = b.dataset.room === next;
      b.classList.toggle("active", on);
      b.setAttribute("aria-selected", String(on));
    });
    const isDesk = next === "image" || next === "video";
    $("room-front").hidden = next !== "front";
    $("room-sound").hidden = next !== "sound";
    $("room-workflows").hidden = next !== "workflows";
    $("room-setup").hidden = next !== "setup";
    $("desk-wrap").classList.toggle("away", !isDesk);
    $("btn-blinds").hidden = !isDesk;
    if (isDesk) {
      ensureComfyIframe();
      $("desk-mode-pill").textContent = next === "video" ? "VIDEO DESK" : "IMAGE DESK";
    }
    if (next === "workflows") drawWorkflows();
    if (next === "setup") drawSetup();
    if (next === "sound") drawSound();
    if (next === "front") drawFront();
  }

  function ensureComfyIframe() {
    const f = $("comfy-frame");
    if (!f || f.dataset.loaded) return;
    f.src = base + "/comfy-door/";
    f.dataset.loaded = "1";
  }

  function setBlinds(open) {
    state.blindsOpen = open;
    $("desk-glass").classList.toggle("blinds-open", open);
    $("btn-blinds").textContent = open ? "🪟 Close Blinds" : "🪟 Open Blinds";
    $("open-hud").hidden = !open;
    if (open) ensureComfyIframe();
  }

  async function refreshAll() {
    const [rt, md, wf, rn, bt, bopt] = await Promise.all([
      api("/api/runtime").catch(() => null),
      api("/api/models").catch(() => null),
      api("/api/workflows").catch(() => ({ workflows: [] })),
      api("/api/renders").catch(() => ({ renders: [] })),
      api("/api/battles").catch(() => ({ battles: [] })),
      api("/api/battles/options").catch(() => null),
    ]);
    state.runtime = rt;
    state.models = md;
    state.workflows = wf.workflows || [];
    state.renders = rn.renders || [];
    state.battles = bt.battles || [];
    if (bopt) {
      state.battleOptions = bopt;
      populateBattleControls(!state.battleLoaded);
      state.battleLoaded = true;
    }
    if (!state.activeWorkflow && state.workflows.length) state.activeWorkflow = state.workflows[0];

    const anyUp = (rt?.installs || []).some((i) => i.online);
    const dot = $("setup-dot");
    dot.className = `health-dot ${anyUp ? "ok" : "warn"}`;
    $("top-status-pill").textContent = anyUp ? "COMFYUI READY" : "COMFYUI OFFLINE";
    $("top-status-pill").className = `pill ${anyUp ? "pill-ok" : "pill-warn"}`;

    populateDeskPickers();
    drawFront();
    drawRenders();
    drawWorkflows();
    drawSetup();
    drawSound();
  }

  function populateDeskPickers() {
    const ckptSel = $("desk-ckpt");
    const localModels = state.models?.models || [];
    const ckpts = [...new Set([
      ...(state.runtime?.live_checkpoints || []),
      ...localModels.filter((m) => m.kind === "checkpoint").map((m) => m.name),
    ])];
    const diffModels = [...new Set([
      ...(state.runtime?.live_diffusion_models || []),
      ...localModels.filter((m) => m.kind === "diffusion_model").map((m) => m.name),
    ])].filter((name) => !name.toLowerCase().includes("acestep"));

    const allSelectable = [...ckpts, ...diffModels];
    const prev = ckptSel.value;
    ckptSel.textContent = "";
    if (!allSelectable.length) {
      const o = document.createElement("option");
      o.value = "";
      o.textContent = "No models detected (open 📦 Models)";
      ckptSel.appendChild(o);
    } else {
      const addGroup = (label, list) => {
        if (!list.length) return;
        const g = document.createElement("optgroup");
        g.label = label;
        for (const c of list) {
          const o = document.createElement("option");
          o.value = c;
          o.textContent = c;
          g.appendChild(o);
        }
        ckptSel.appendChild(g);
      };
      addGroup("Checkpoints", ckpts);
      addGroup("Diffusion / UNet Models", diffModels);
      if (prev && allSelectable.includes(prev)) ckptSel.value = prev;
    }

    const wfSel = $("desk-wf");
    const prevWf = wfSel.value;
    wfSel.textContent = "";
    for (const w of state.workflows) {
      const o = document.createElement("option");
      o.value = w.path;
      o.textContent = `${w.name}${w.is_copy ? " (copy)" : ""}`;
      wfSel.appendChild(o);
    }
    if (prevWf) wfSel.value = prevWf;
  }

  function drawFront() {
    const inProg = $("front-inprogress");
    const saved = $("front-saved");
    inProg.textContent = "";
    saved.textContent = "";
    const activeWfs = state.workflows.slice(0, 4);
    if (!activeWfs.length) {
      inProg.innerHTML = `<div class="muted">No workflows loaded yet. Open Image or Workflows to begin.</div>`;
    } else {
      for (const w of activeWfs) {
        const btn = document.createElement("button");
        btn.className = "wf-row-btn";
        btn.innerHTML = `<strong>${w.name}</strong><span class="mono">${w.node_count} nodes${w.is_copy ? " · Studio copy" : " · original"}</span>`;
        btn.onclick = () => { state.activeWorkflow = w; setRoom("image"); };
        inProg.appendChild(btn);
      }
    }
    if (!state.renders.length) {
      saved.innerHTML = `<div class="muted">Finished renders appear here and in your Catbot V2 Generations card.</div>`;
    } else {
      for (const r of state.renders.slice(0, 4)) {
        const btn = document.createElement("button");
        btn.className = "wf-row-btn";
        btn.innerHTML = `<strong>${r.title || "Render"}</strong><span class="mono">${r.checkpoint || "ComfyUI"} · score ${r.score ?? "—"}</span>`;
        btn.onclick = () => { state.selectedRender = state.renders.indexOf(r); setRoom("image"); drawRenders(); };
        saved.appendChild(btn);
      }
    }
  }

  function drawRenders() {
    const frame = $("render-frame");
    const strip = $("filmstrip");
    const badge = $("critic-pill");
    const actions = $("render-actions");
    strip.textContent = "";
    if (!state.renders.length) {
      frame.innerHTML = `<div class="stack" style="text-align:center;padding:18px"><strong>Ready on the Desk</strong><span class="muted">Describe what you want on the left and press <b>Make it</b>, or open the Blinds to inspect ComfyUI live.</span></div>`;
      badge.textContent = "AWAITING RENDER";
      badge.className = "pill";
      actions.hidden = true;
      return;
    }
    const idx = Math.min(state.selectedRender, state.renders.length - 1);
    const cur = state.renders[idx];
    frame.innerHTML = `<img src="${base}/api/renders/${encodeURIComponent(cur.file_name)}" alt="${cur.title || "Studio render"}" />`;
    const ok = cur.passed !== false;
    badge.textContent = cur.score != null ? `${ok ? "✓" : "⚠"} CRITIC ${Math.round(cur.score * 100)}%` : "✓ RENDERED";
    badge.className = `pill ${ok ? "pill-ok" : "pill-warn"}`;
    $("critic-note").textContent = cur.summary || `${cur.checkpoint || "ComfyUI"} · ${cur.width || 1024}×${cur.height || 1024}`;
    actions.hidden = false;
    $("btn-dl-render").href = `${base}/api/renders/${encodeURIComponent(cur.file_name)}`;
    $("btn-dl-render").download = cur.file_name;

    state.renders.forEach((r, i) => {
      const b = document.createElement("button");
      b.className = `film-thumb ${i === idx ? "active" : ""}`;
      b.title = r.title || r.file_name;
      b.innerHTML = `<img src="${base}/api/renders/${encodeURIComponent(r.file_name)}" alt="" loading="lazy" />`;
      b.onclick = () => { state.selectedRender = i; drawRenders(); };
      strip.appendChild(b);
    });
  }

  async function runMakeIt(seedOverride = null) {
    if (state.busy) return;
    const prompt = $("desk-prompt").value.trim();
    if (!prompt) {
      setStatus("Enter a prompt first before pressing Make it.");
      return;
    }
    state.busy = true;
    $("btn-make").disabled = true;
    $("btn-stop").disabled = false;
    $("desk-prog").classList.add("busy");
    setStatus("Running workflow on ComfyUI + local Qwen3-VL Visual Critic…");
    try {
      const r = await post("/api/desk/make", {
        title: prompt.slice(0, 48),
        prompt,
        negative_prompt: $("desk-neg").value.trim(),
        checkpoint: $("desk-ckpt").value || null,
        width: state.aspect[0],
        height: state.aspect[1],
        steps: Number($("desk-steps").value) || 20,
        cfg: Number($("desk-cfg").value) || 6.5,
        max_iterations: Number($("desk-rounds").value) || 1,
        seed: seedOverride,
        job_kind: state.room === "video" ? "video" : "image",
      });
      setStatus(r.message || "Render complete!");
      await refreshAll();
      state.selectedRender = 0;
      drawRenders();
    } catch (e) {
      setStatus("Render failed: " + e.message);
    } finally {
      state.busy = false;
      $("btn-make").disabled = false;
      $("btn-stop").disabled = true;
      $("desk-prog").classList.remove("busy");
    }
  }

  function drawWorkflows() {
    const list = $("wf-list");
    const canvas = $("wf-canvas");
    const insp = $("wf-inspector");
    list.textContent = "";
    for (const w of state.workflows) {
      const b = document.createElement("button");
      b.className = `wf-row-btn ${state.activeWorkflow?.path === w.path ? "active" : ""}`;
      b.innerHTML = `<div class="row"><strong>${w.read_only ? "🔒 " : ""}${w.name}</strong><span class="pill ${w.missing_models?.length ? "pill-warn" : "pill-ok"}">${w.missing_models?.length ? `${w.missing_models.length} missing` : `${w.node_count} nodes`}</span></div><span class="mono">${w.is_copy ? "Studio copy" : "Read-only original (copy-on-edit)"}</span>`;
      b.onclick = () => { state.activeWorkflow = w; loadWorkflowDetail(w); drawWorkflows(); };
      list.appendChild(b);
    }
    if (!state.workflows.length) {
      list.innerHTML = `<div class="muted">No workflows found. Import a .json or ComfyUI .png above.</div>`;
      canvas.innerHTML = `<div class="muted">Select or import a workflow to inspect its nodes.</div>`;
      insp.innerHTML = `<div class="muted">Copy-on-edit: originals are never modified.</div>`;
      return;
    }
    if (state.activeWorkflow && !state.activeWorkflow._graph) {
      loadWorkflowDetail(state.activeWorkflow);
    }
  }

  async function loadWorkflowDetail(wf) {
    try {
      const d = await api(`/api/workflows/read?path=${encodeURIComponent(wf.path)}`);
      wf._graph = d.graph;
      wf._controls = d.controls || [];
      renderWorkflowCanvas(wf);
    } catch (e) {
      $("wf-canvas").textContent = "Could not load workflow: " + e.message;
    }
  }

  function renderWorkflowCanvas(wf) {
    const canvas = $("wf-canvas");
    const insp = $("wf-inspector");
    const nodes = Object.entries(wf._graph?.nodes || {});
    canvas.innerHTML = "";
    const grid = document.createElement("div");
    grid.style.cssText = "display:grid;grid-template-columns:repeat(auto-fill,minmax(210px,1fr));gap:10px;";
    for (const [nid, node] of nodes) {
      const c = document.createElement("div");
      c.className = "card";
      c.style.padding = "9px 10px";
      const rows = Object.entries(node.inputs || {}).map(([k, v]) => {
        const isLink = Array.isArray(v);
        const val = isLink ? `← node #${v[0]}[${v[1]}]` : String(v).slice(0, 44);
        const missing = (wf.missing_models || []).includes(String(v));
        return `<div class="row"><span class="mono">${k}</span><span class="mono" style="color:${missing ? "var(--warn)" : isLink ? "var(--accent-2)" : "var(--accent)"}">${val}</span></div>`;
      }).join("");
      c.innerHTML = `<div class="row"><strong>#${nid} ${node.class_type}</strong></div>${rows}`;
      grid.appendChild(c);
    }
    canvas.appendChild(grid);

    insp.innerHTML = "";
    const controls = wf._controls || [];
    const form = document.createElement("form");
    form.className = "stack";
    const inputs = {};
    for (const ctrl of controls) {
      const f = document.createElement("div");
      f.className = "field";
      const l = document.createElement("label");
      l.textContent = `${ctrl.label} (#${ctrl.node_id})`;
      const inp = ctrl.kind === "prompt" || ctrl.kind === "negative" ? document.createElement("textarea") : document.createElement("input");
      if (inp.tagName === "TEXTAREA") inp.rows = 2; else inp.type = ctrl.kind === "number" ? "number" : "text";
      inp.value = ctrl.value ?? "";
      inputs[ctrl.key] = { el: inp, kind: ctrl.kind };
      f.append(l, inp);
      form.appendChild(f);
    }
    const saveBtn = document.createElement("button");
    saveBtn.type = "submit";
    saveBtn.className = "btn btn-accent";
    saveBtn.textContent = "💾 Save as Studio Copy (Copy-on-Edit)";
    form.appendChild(saveBtn);
    form.onsubmit = async (e) => {
      e.preventDefault();
      const values = {};
      for (const [k, { el, kind }] of Object.entries(inputs)) {
        values[k] = kind === "number" ? Number(el.value) : el.value;
      }
      saveBtn.disabled = true;
      try {
        const res = await post("/api/workflows/copy-edit", { source_path: wf.path, values });
        setStatus(`Saved copy ${res.copy_path} (original untouched).`);
        await refreshAll();
      } catch (err) {
        setStatus("Copy-edit failed: " + err.message);
      } finally {
        saveBtn.disabled = false;
      }
    };
    insp.appendChild(form);
  }

  let managedPollTimer = null;

  function ensureManagedPoll(running) {
    if (running && !managedPollTimer) {
      managedPollTimer = setInterval(async () => {
        try {
          const st = await api("/api/runtime/managed/status");
          if (state.runtime && state.runtime.managed) {
            state.runtime.managed.progress = st.progress;
          }
          drawSetup();
          if (st.progress?.state !== "running") {
            clearInterval(managedPollTimer);
            managedPollTimer = null;
            await refreshAll();
          }
        } catch { /* ignore transient poll */ }
      }, 2000);
    } else if (!running && managedPollTimer) {
      clearInterval(managedPollTimer);
      managedPollTimer = null;
    }
  }

  function drawSetup() {
    const rt = state.runtime;
    const studioBox = $("setup-studio-gpus");
    const extBox = $("setup-external-gpus");
    const managedBox = $("setup-managed");
    const routeBox = $("setup-routing");
    const connBox = $("setup-connected-list");
    if (!studioBox || !extBox) return;
    studioBox.textContent = "";
    extBox.textContent = "";
    if (!rt) {
      studioBox.innerHTML = `<div class="muted">Checking ComfyUI runtimes…</div>`;
      return;
    }
    const installs = rt.installs || [];
    const connected = rt.connected || [];
    const studioInstalls = installs.filter((i) => i.studio_owned);
    const externalInstalls = installs.filter((i) => !i.studio_owned);
    const anyUp = installs.some((i) => i.online) || connected.some((c) => c.online);
    $("setup-health-pill").textContent = anyUp ? "READY" : "NEEDS SETUP";
    $("setup-health-pill").className = `pill ${anyUp ? "pill-ok" : "pill-warn"}`;
    $("setup-health-note").textContent = `${studioInstalls.length} Studio-managed · ${externalInstalls.length} discovered on PC · ${connected.length} custom connected · OOM-isolated (oom_score_adj=700) · Loopback 127.0.0.1 only.`;

    const mg = rt.managed || {};
    const prog = mg.progress || { state: "idle", step: 0, total_steps: 6, step_label: "", log: [] };
    const isInstalling = prog.state === "running";
    ensureManagedPoll(isInstalling);

    const routing = rt.routing || { image_install: "studio-comfy-rocm", video_install: "studio-comfy-rocm", audio_install: "studio-comfy-cuda", idle_stop_minutes: 15 };

    // TOP: Studio's Own Managed ComfyUI controls + GPU slot cards
    if (managedBox) {
      managedBox.textContent = "";
      if (mg.base_dir) {
        const pathEl = document.createElement("div");
        pathEl.className = "mono";
        pathEl.textContent = `Studio ComfyUI ${mg.comfy_version || "v0.48.2"} shared library: ${mg.base_dir}`;
        managedBox.appendChild(pathEl);
      }
      if (mg.toolbox_models_dir) {
        const shareRow = document.createElement("label");
        shareRow.className = "row-start";
        shareRow.style.cursor = "pointer";
        const cb = document.createElement("input");
        cb.type = "checkbox";
        cb.checked = mg.share_toolbox_models !== false;
        cb.onchange = async () => {
          try {
            await put("/api/runtime/managed/share-models", { enabled: cb.checked });
            if (state.runtime?.managed) state.runtime.managed.share_toolbox_models = cb.checked;
            setStatus(cb.checked ? "Linked ~/Toolbox/ComfyUI/models into Studio's ComfyUI." : "Unlinked ~/Toolbox/ComfyUI/models.");
          } catch (e) { setStatus(e.message); }
        };
        const txt = document.createElement("span");
        txt.innerHTML = `Share existing models from <code class="mono">${mg.toolbox_models_dir}</code> (zero disk duplication)`;
        shareRow.append(cb, txt);
        managedBox.appendChild(shareRow);
      }
      if (prog.state && prog.state !== "idle") {
        const statusEl = document.createElement("div");
        statusEl.className = "mono";
        statusEl.textContent = `[${prog.step}/${prog.total_steps}] ${prog.step_label || prog.state}`;
        managedBox.appendChild(statusEl);
        if (prog.log && prog.log.length) {
          const pre = document.createElement("pre");
          pre.className = "mono";
          pre.style.cssText = "margin:0;padding:8px 10px;max-height:140px;overflow:auto;background:rgba(0,0,0,0.35);border:1px solid var(--border);border-radius:8px;font-size:11px;white-space:pre-wrap;";
          pre.textContent = prog.log.slice(-20).join("\n");
          managedBox.appendChild(pre);
          pre.scrollTop = pre.scrollHeight;
        }
      }
    }

    // Studio's own per-GPU cards (always visible at top so Moo can install/start/stop directly!)
    const managedSlots = [
      { id: "studio-comfy-rocm", backend: "rocm", cardClass: "gpu-card-amd", title: "🔴 AMD ROCm (16 GB) — Studio ComfyUI", port: 3925 },
      { id: "studio-comfy-cuda", backend: "cuda", cardClass: "gpu-card-nvidia", title: "🟢 NVIDIA CUDA (8 GB) — Studio ComfyUI", port: 3921 },
      { id: "studio-comfy-cpu", backend: "cpu", cardClass: "", title: "🖥 CPU Fallback — Studio ComfyUI", port: 3920 },
    ];
    for (const slot of managedSlots) {
      const inst = studioInstalls.find((i) => i.id === slot.id);
      const card = document.createElement("div");
      card.className = `card ${slot.cardClass}`;
      card.innerHTML = `
        <div class="row">
          <strong>${slot.title}</strong>
          <span class="pill ${inst?.online ? "pill-ok" : inst ? "pill-warn" : ""}">${inst?.online ? `ONLINE :${slot.port}` : inst ? `INSTALLED :${slot.port}` : `NOT INSTALLED :${slot.port}`}</span>
        </div>
        <div class="mono">${inst ? `${inst.comfy_version ? `ComfyUI v${inst.comfy_version}` : "Ready to start"} · Studio-owned` : `Install Studio's own isolated ComfyUI ${mg.comfy_version || "v0.48.2"} for this card`}</div>
      `;
      const row = document.createElement("div");
      row.className = "row-start";
      if (!inst) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "btn btn-accent btn-sm";
        btn.disabled = isInstalling;
        btn.textContent = `⬇ Install & Run (:${slot.port})`;
        btn.onclick = async () => {
          btn.disabled = true;
          try {
            await post("/api/runtime/managed/install", { backend: slot.backend, share_toolbox_models: mg.share_toolbox_models !== false });
            await refreshAll();
          } catch (e) { setStatus(e.message); btn.disabled = false; }
        };
        row.appendChild(btn);
      } else {
        if (!inst.online) {
          const start = document.createElement("button");
          start.type = "button";
          start.className = "btn btn-accent btn-sm";
          start.textContent = "▶ Start";
          start.onclick = async () => {
            start.disabled = true;
            try { await post(`/api/runtime/${encodeURIComponent(inst.id)}/start`, {}); await refreshAll(); } catch (e) { setStatus(e.message); }
          };
          row.appendChild(start);
        } else if (inst.managed_by_studio) {
          const stop = document.createElement("button");
          stop.type = "button";
          stop.className = "btn btn-danger btn-sm";
          stop.textContent = "■ Stop";
          stop.onclick = async () => {
            stop.disabled = true;
            await post(`/api/runtime/${encodeURIComponent(inst.id)}/stop`, {});
            await refreshAll();
          };
          row.appendChild(stop);
        }
        const reinstall = document.createElement("button");
        reinstall.type = "button";
        reinstall.className = "btn btn-sm";
        reinstall.disabled = isInstalling;
        reinstall.textContent = "↻ Repair / Reinstall";
        reinstall.onclick = async () => {
          reinstall.disabled = true;
          try {
            await post("/api/runtime/managed/install", { backend: slot.backend, share_toolbox_models: mg.share_toolbox_models !== false });
            await refreshAll();
          } catch (e) { setStatus(e.message); reinstall.disabled = false; }
        };
        row.appendChild(reinstall);
      }
      card.appendChild(row);
      studioBox.appendChild(card);
    }

    // Build unified target list for Job-to-GPU Routing (Studio-owned first, then external/connected)
    const allTargets = [
      ...studioInstalls.map((i) => ({ id: i.id, label: `★ ${i.name} (:${i.default_port})` })),
      ...externalInstalls.map((i) => ({ id: i.id, label: `Existing: ${i.name} (${i.backend.toUpperCase()} :${i.default_port})` })),
      ...connected.map((c) => ({ id: c.id, label: `Connected: ${c.name} (${c.url})` })),
    ];

    routeBox.textContent = "";
    for (const [key, label] of [["image_install", "Image Desk jobs"], ["video_install", "Video Desk jobs"], ["audio_install", "Sound / Rap Battle jobs"]]) {
      const r = document.createElement("div");
      r.className = "row";
      const lbl = document.createElement("span");
      lbl.textContent = label;
      const sel = document.createElement("select");
      for (const t of allTargets) {
        const o = document.createElement("option");
        o.value = t.id;
        o.textContent = t.label;
        sel.appendChild(o);
      }
      if (allTargets.some((t) => t.id === routing[key])) {
        sel.value = routing[key];
      } else if (allTargets.length) {
        sel.value = allTargets[0].id;
      }
      sel.onchange = async () => {
        routing[key] = sel.value;
        await put("/api/runtime/routing", routing);
        await refreshAll();
      };
      r.append(lbl, sel);
      routeBox.appendChild(r);
    }
    $("setup-idle").value = String(routing.idle_stop_minutes ?? 15);
    $("setup-idle").onchange = async (e) => {
      routing.idle_stop_minutes = Number(e.target.value) || 0;
      await put("/api/runtime/routing", routing);
    };

    // DOWN BELOW: Discovered already-installed ComfyUI copies on this PC
    if (!externalInstalls.length) {
      extBox.innerHTML = `<div class="muted">No external ComfyUI folders found in ~/Toolbox or ~.</div>`;
    } else {
      for (const inst of externalInstalls) {
        const card = document.createElement("div");
        card.className = `card ${inst.backend === "amd" ? "gpu-card-amd" : "gpu-card-nvidia"}`;
        const gpuLabel = inst.backend === "amd" ? "🔴 AMD 16 GB" : "🟢 NVIDIA 8 GB";
        card.innerHTML = `
          <div class="row">
            <strong>${gpuLabel} — ${inst.name}</strong>
            <span class="pill ${inst.online ? "pill-ok" : "pill-warn"}">${inst.online ? `ONLINE :${inst.default_port}` : `STOPPED :${inst.default_port}`}</span>
          </div>
          <div class="mono">${inst.root_dir}</div>
          <div class="mono">${inst.comfy_version ? `ComfyUI v${inst.comfy_version}` : "Not responding"}${inst.managed_by_studio ? " · Started by Studio" : inst.online ? " · Already running" : ""}</div>
        `;
        const row = document.createElement("div");
        row.className = "row-start";
        if (!inst.online) {
          const start = document.createElement("button");
          start.type = "button";
          start.className = "btn btn-sm";
          start.textContent = "▶ Start";
          start.onclick = async () => {
            start.disabled = true;
            try { await post(`/api/runtime/${encodeURIComponent(inst.id)}/start`, {}); await refreshAll(); } catch (e) { setStatus(e.message); }
          };
          row.appendChild(start);
        } else if (inst.managed_by_studio) {
          const stop = document.createElement("button");
          stop.type = "button";
          stop.className = "btn btn-danger btn-sm";
          stop.textContent = "■ Stop";
          stop.onclick = async () => {
            stop.disabled = true;
            await post(`/api/runtime/${encodeURIComponent(inst.id)}/stop`, {});
            await refreshAll();
          };
          row.appendChild(stop);
        }
        const useBtn = document.createElement("button");
        useBtn.type = "button";
        useBtn.className = "btn btn-sm";
        useBtn.textContent = "⚡ Use as Default";
        useBtn.onclick = async () => {
          routing.image_install = inst.id;
          routing.video_install = inst.id;
          await put("/api/runtime/routing", routing);
          await refreshAll();
        };
        row.appendChild(useBtn);
        card.appendChild(row);
        extBox.appendChild(card);
      }
    }

    // DOWN BELOW: Custom connected already-running ComfyUI addresses
    if (connBox) {
      connBox.textContent = "";
      for (const ep of connected) {
        const row = document.createElement("div");
        row.className = "row";
        row.innerHTML = `<div><strong>${ep.name}</strong> <span class="mono">${ep.url}</span> <span class="pill ${ep.online ? "pill-ok" : "pill-warn"}">${ep.online ? `ONLINE${ep.comfy_version ? ` v${ep.comfy_version}` : ""}` : "OFFLINE"}</span></div>`;
        const actions = document.createElement("div");
        actions.className = "row-start";
        const useBtn = document.createElement("button");
        useBtn.type = "button";
        useBtn.className = "btn btn-sm";
        useBtn.textContent = "⚡ Use";
        useBtn.onclick = async () => {
          routing.image_install = ep.id;
          routing.video_install = ep.id;
          await put("/api/runtime/routing", routing);
          await refreshAll();
        };
        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn btn-danger btn-sm";
        delBtn.textContent = "✕";
        delBtn.onclick = async () => {
          await api(`/api/runtime/connect/${encodeURIComponent(ep.id)}`, { method: "DELETE" });
          await refreshAll();
        };
        actions.append(useBtn, delBtn);
        row.appendChild(actions);
        connBox.appendChild(row);
      }
    }
  }

  function fillSelect(el, items, currentValue) {
    if (!el) return;
    const prev = currentValue !== undefined ? currentValue : el.value;
    el.textContent = "";
    for (const item of items) {
      const o = document.createElement("option");
      if (typeof item === "string") {
        o.value = item;
        o.textContent = item;
      } else {
        o.value = item.id;
        o.textContent = item.label || item.name || item.id;
      }
      el.appendChild(o);
    }
    if (prev && [...el.options].some((o) => o.value === prev)) {
      el.value = prev;
    }
  }

  function populateVoiceModelsForSeat(seat) {
    const opt = state.battleOptions;
    if (!opt) return;
    const src = seat === "a" ? state.voiceA : state.voiceB;
    const sel = $(seat === "a" ? "rap-vmodel-a" : "rap-vmodel-b");
    const list = src === "voice_studio" ? (opt.voicestudio_models || []) : (opt.comfy_voice_models || []);
    const savedVal = seat === "a" ? opt.setup?.rapper_a?.voice_model : opt.setup?.rapper_b?.voice_model;
    const current = sel.value || savedVal;
    fillSelect(sel, list, current);
  }

  function populateBattleControls(applySaved) {
    const opt = state.battleOptions;
    if (!opt) return;
    const roster = opt.roster || [];
    const aiList = opt.ai_models?.length ? opt.ai_models : ["qwen3-vl:4b-instruct"];
    const beatList = opt.comfy_voice_models || [];
    const setup = opt.setup || {};

    const presetOpts = [
      ...roster.map((r) => ({ id: r.id, label: `${r.name} (${r.gender})` })),
      { id: "custom", label: "Custom Rapper" },
    ];
    fillSelect($("rap-preset-a"), presetOpts, applySaved ? (setup.rapper_a?.preset_id || "ace") : undefined);
    fillSelect($("rap-preset-b"), presetOpts, applySaved ? (setup.rapper_b?.preset_id || "duchess") : undefined);
    fillSelect($("battle-producer-ai"), aiList, applySaved ? setup.producer_model : undefined);
    fillSelect($("rap-ai-a"), aiList, applySaved ? setup.rapper_a?.ai_model : undefined);
    fillSelect($("rap-ai-b"), aiList, applySaved ? setup.rapper_b?.ai_model : undefined);
    fillSelect($("battle-beat-model"), beatList, applySaved ? setup.beat_model : undefined);

    if (applySaved && setup.rapper_a && setup.rapper_b) {
      $("battle-theme").value = setup.theme || "Local Dual-GPU vs The Cloud";
      $("battle-rounds").value = String(setup.rounds || 1);
      $("battle-bars").value = String(setup.bars_per_verse || 12);
      $("battle-bpm").value = String(setup.bpm || 92);
      $("battle-key").value = setup.musical_key || "C minor";
      $("battle-style-tags").value = setup.style_tags || "";
      $("battle-roast-notes").value = setup.roast_notes || "";

      $("rap-name-a").value = setup.rapper_a.name || "Ace";
      $("rap-gender-a").value = setup.rapper_a.voice_gender || "male";
      $("rap-voice-a").value = setup.rapper_a.voice_name || "";
      $("rap-persona-a").value = setup.rapper_a.persona || "";
      state.voiceA = setup.rapper_a.voice_source || "comfy_workflow";

      $("rap-name-b").value = setup.rapper_b.name || "Duchess";
      $("rap-gender-b").value = setup.rapper_b.voice_gender || "female";
      $("rap-voice-b").value = setup.rapper_b.voice_name || "";
      $("rap-persona-b").value = setup.rapper_b.persona || "";
      state.voiceB = setup.rapper_b.voice_source || "comfy_workflow";

      document.querySelectorAll("[data-voice-a]").forEach((x) => x.classList.toggle("active", x.dataset.voiceA === state.voiceA));
      document.querySelectorAll("[data-voice-b]").forEach((x) => x.classList.toggle("active", x.dataset.voiceB === state.voiceB));
    }

    populateVoiceModelsForSeat("a");
    populateVoiceModelsForSeat("b");
    if (applySaved && setup.rapper_a?.voice_model && [...$("rap-vmodel-a").options].some((o) => o.value === setup.rapper_a.voice_model)) {
      $("rap-vmodel-a").value = setup.rapper_a.voice_model;
    }
    if (applySaved && setup.rapper_b?.voice_model && [...$("rap-vmodel-b").options].some((o) => o.value === setup.rapper_b.voice_model)) {
      $("rap-vmodel-b").value = setup.rapper_b.voice_model;
    }
  }

  function applyRosterPreset(seat, presetId) {
    const p = (state.battleOptions?.roster || []).find((r) => r.id === presetId);
    if (!p) return;
    $(seat === "a" ? "rap-name-a" : "rap-name-b").value = p.name;
    $(seat === "a" ? "rap-gender-a" : "rap-gender-b").value = p.gender;
    $(seat === "a" ? "rap-voice-a" : "rap-voice-b").value = p.vocal_style;
    $(seat === "a" ? "rap-persona-a" : "rap-persona-b").value = p.persona;
    drawSound();
  }

  function collectBattleSpec() {
    return {
      id: "setup",
      theme: $("battle-theme").value.trim() || "Local Dual-GPU vs The Cloud",
      producer_model: $("battle-producer-ai").value || "",
      beat_model: $("battle-beat-model").value || "acestep_v1.5_xl_turbo_bf16.safetensors",
      rounds: Number($("battle-rounds").value) || 1,
      bars_per_verse: Number($("battle-bars").value) || 12,
      bpm: Number($("battle-bpm").value) || 92,
      musical_key: $("battle-key").value || "C minor",
      style_tags: $("battle-style-tags").value.trim(),
      roast_notes: $("battle-roast-notes").value.trim(),
      rapper_a: {
        preset_id: $("rap-preset-a").value || "custom",
        name: $("rap-name-a").value.trim() || "Ace",
        persona: $("rap-persona-a").value.trim(),
        color: "coral",
        ai_model: $("rap-ai-a").value || "",
        voice_source: state.voiceA,
        voice_model: $("rap-vmodel-a").value || "",
        voice_gender: $("rap-gender-a").value || "male",
        voice_name: $("rap-voice-a").value.trim(),
      },
      rapper_b: {
        preset_id: $("rap-preset-b").value || "custom",
        name: $("rap-name-b").value.trim() || "Duchess",
        persona: $("rap-persona-b").value.trim(),
        color: "purple",
        ai_model: $("rap-ai-b").value || "",
        voice_source: state.voiceB,
        voice_model: $("rap-vmodel-b").value || "",
        voice_gender: $("rap-gender-b").value || "female",
        voice_name: $("rap-voice-b").value.trim(),
      },
    };
  }

  function computeBattleWarning(spec) {
    const a = spec.rapper_a;
    const b = spec.rapper_b;
    if (
      a.voice_source === b.voice_source &&
      a.voice_model.toLowerCase() === b.voice_model.toLowerCase() &&
      a.voice_name &&
      a.voice_name.toLowerCase() === b.voice_name.toLowerCase()
    ) {
      return `⚠ ${a.name} and ${b.name} share the exact same voice profile and will sound much alike.`;
    }
    const isAce = (m) => /ace[-_]?step/i.test(m || "");
    if (
      a.voice_source === "comfy_workflow" &&
      b.voice_source === "comfy_workflow" &&
      isAce(a.voice_model) &&
      isAce(b.voice_model) &&
      a.voice_gender === b.voice_gender
    ) {
      const kind = a.voice_gender === "female" ? "woman's" : "man's";
      return `⚠ ${a.name} and ${b.name} will sound much alike: ACE-Step has about one ${kind} rap voice. Pair Male vs Female, or switch one seat to VoiceStudio / a voice LoRA.`;
    }
    return "";
  }

  function drawSound() {
    const spec = collectBattleSpec();
    const warnEl = $("battle-warn");
    const warnMsg = computeBattleWarning(spec);
    warnEl.textContent = warnMsg;
    warnEl.hidden = !warnMsg;

    const out = $("battle-output");
    out.textContent = "";
    if (!state.battles.length) {
      out.innerHTML = `<div class="muted">Customize your Producer AI, Writer AIs, and Voice Generator Models above, then press <b>Start Rap Battle</b>.</div>`;
      return;
    }
    const latest = state.battles[0];
    const sp = latest.spec || {};
    const ra = sp.rapper_a || {};
    const rb = sp.rapper_b || {};
    const card = document.createElement("div");
    card.className = "card stack";
    const hookHtml = (latest.hook && latest.hook.length)
      ? `<div class="card" style="background:rgba(45,212,191,0.06);border-color:rgb(var(--c-glow)/0.3)"><div class="row"><strong>🎛 Shared Hook (Producer: ${sp.producer_model || "local"})</strong><span class="mono">${sp.bpm || 92} BPM · ${sp.musical_key || "C minor"} · Beat: ${sp.beat_model || "ACE-Step"}</span></div><div style="white-space:pre-wrap;margin-top:6px">${latest.hook.join("\n")}</div></div>`
      : "";
    card.innerHTML = `
      <div class="row">
        <strong>🎤 ${sp.theme || "Rap Battle"}</strong>
        <div class="stage-pips">
          <span class="stage-pip done">1. Session</span>
          <span class="stage-pip done">2. Pass the Mic</span>
          <span class="stage-pip ${latest.stage === "done" ? "done" : ""}">3. Voice Specs</span>
          <span class="stage-pip ${latest.stage === "done" ? "done" : ""}">4. Ready</span>
        </div>
      </div>
      ${latest.syllable_report ? `<div class="mono">${latest.syllable_report}</div>` : ""}
      ${hookHtml}
      <div class="verses-grid">
        <div class="card rapper-card" style="--seat:var(--identity-coral)">
          <div class="row"><strong>${ra.name || "Rapper A"}</strong><span class="pill">${ra.ai_model || "local"}</span></div>
          <div class="mono">Voice: ${ra.voice_source === "voice_studio" ? "VoiceStudio" : "ComfyUI"} · ${ra.voice_model || "ACE-Step"} (${ra.voice_gender || "male"})</div>
          <div style="white-space:pre-wrap;margin-top:6px">${(latest.verse_a || []).join("\n")}</div>
        </div>
        <div class="card rapper-card" style="--seat:var(--identity-purple)">
          <div class="row"><strong>${rb.name || "Rapper B"}</strong><span class="pill">${rb.ai_model || "local"}</span></div>
          <div class="mono">Voice: ${rb.voice_source === "voice_studio" ? "VoiceStudio" : "ComfyUI"} · ${rb.voice_model || "ACE-Step"} (${rb.voice_gender || "female"})</div>
          <div style="white-space:pre-wrap;margin-top:6px">${(latest.verse_b || []).join("\n")}</div>
        </div>
      </div>`;
    out.appendChild(card);
  }

  async function openModelsModal() {
    $("models-modal").hidden = false;
    const data = await api("/api/models").catch(() => ({ models: [], downloads: [], free_disk_bytes: 0 }));
    state.models = data;
    $("models-disk").textContent = data.free_disk_bytes ? `Free disk: ${fmtBytes(data.free_disk_bytes)}` : "";
    const installed = $("models-installed");
    installed.textContent = "";
    for (const m of (data.models || []).slice(0, 40)) {
      const row = document.createElement("div");
      row.className = "row";
      row.innerHTML = `<div><strong>${m.name}</strong> <span class="pill">${m.kind}</span></div><div class="row-start"><span class="mono">${fmtBytes(m.size_bytes)}</span><span class="pill ${m.fit_16gb === "fits_comfortably" ? "pill-ok" : "pill-warn"}">16G:${m.fit_16gb.replace("_", " ")}</span></div>`;
      installed.appendChild(row);
    }
    if (!(data.models || []).length) installed.innerHTML = `<div class="muted">No local models found yet.</div>`;

    const dlBox = $("models-downloads");
    dlBox.textContent = "";
    for (const d of (data.downloads || [])) {
      const row = document.createElement("div");
      row.className = "row";
      const info = document.createElement("div");
      info.innerHTML = `<strong>${d.file_name}</strong> <span class="mono">${fmtBytes(d.size_bytes)}</span>`;
      const kindSel = document.createElement("select");
      for (const k of ["checkpoint", "diffusion_model", "lora", "vae", "text_encoder", "control_net", "clip", "upscaler"]) {
        const o = document.createElement("option"); o.value = k; o.textContent = k; kindSel.appendChild(o);
      }
      kindSel.value = d.guessed_kind;
      const btn = document.createElement("button");
      btn.className = "btn btn-accent btn-sm";
      btn.textContent = "+ Copy to ComfyUI";
      btn.onclick = async () => {
        btn.disabled = true;
        try {
          await post("/api/models/import-local", { file_name: d.file_name, kind: kindSel.value });
          btn.textContent = "✓ Imported";
          await refreshAll();
        } catch (e) { btn.textContent = e.message; }
      };
      const right = document.createElement("div");
      right.className = "row-start";
      right.append(kindSel, btn);
      row.append(info, right);
      dlBox.appendChild(row);
    }
    if (!(data.downloads || []).length) dlBox.innerHTML = `<div class="muted">No .safetensors files in ~/Downloads.</div>`;
  }

  // ---- Wire static listeners ----
  document.querySelectorAll(".room-tab").forEach((b) => { b.onclick = () => setRoom(b.dataset.room); });
  document.querySelectorAll(".arc-portal").forEach((b) => { b.onclick = () => setRoom(b.dataset.go); });
  $("btn-blinds").onclick = () => setBlinds(!state.blindsOpen);
  $("btn-hud-close").onclick = () => setBlinds(false);
  $("btn-hud-make").onclick = () => runMakeIt();
  $("btn-make").onclick = () => runMakeIt();
  $("btn-stop").onclick = () => post("/tools/stop", {}).then(() => setStatus("Stop requested."));
  $("btn-more-like").onclick = () => runMakeIt(Math.floor(Math.random() * 2147483000));
  $("btn-change-this").onclick = () => { $("desk-prompt").focus(); setStatus("Adjust your prompt on the left and press Make it."); };
  $("btn-models").onclick = openModelsModal;
  $("btn-models-close").onclick = () => { $("models-modal").hidden = true; };
  $("btn-refresh").onclick = refreshAll;

  document.querySelectorAll("[data-aspect]").forEach((b) => {
    b.onclick = () => {
      document.querySelectorAll("[data-aspect]").forEach((x) => x.classList.remove("active"));
      b.classList.add("active");
      state.aspect = b.dataset.aspect.split("x").map(Number);
    };
  });

  $("front-form").onsubmit = async (e) => {
    e.preventDefault();
    const text = $("front-input").value.trim();
    if (!text) return;
    $("front-reply").hidden = false;
    $("front-reply").textContent = "Thinking of ideas…";
    try {
      const r = await post("/api/producer/say", { text });
      $("front-reply").textContent = r.reply;
      if (r.suggested_prompt) $("desk-prompt").value = r.suggested_prompt;
    } catch (err) {
      $("front-reply").textContent = "Producer error: " + err.message;
    }
  };

  $("desk-pic-input").onchange = async (e) => {
    const f = e.target.files?.[0];
    if (!f) return;
    const buf = new Uint8Array(await f.arrayBuffer());
    let bin = "";
    for (let i = 0; i < buf.length; i++) bin += String.fromCharCode(buf[i]);
    try {
      const r = await post("/api/input-picture", { name: f.name, content_base64: btoa(bin) });
      setStatus(`Handed '${r.file_name}' to ComfyUI input/ (never overwrites).`);
    } catch (err) { setStatus("Picture upload failed: " + err.message); }
    e.target.value = "";
  };

  $("wf-import-input").onchange = async (e) => {
    const f = e.target.files?.[0];
    if (!f) return;
    const buf = new Uint8Array(await f.arrayBuffer());
    let bin = "";
    for (let i = 0; i < buf.length; i++) bin += String.fromCharCode(buf[i]);
    try {
      const r = await post("/api/workflows/import", { name: f.name, content_base64: btoa(bin) });
      setStatus(`Imported workflow '${r.name}' (${r.node_count} nodes).`);
      await refreshAll();
    } catch (err) { setStatus("Import failed: " + err.message); }
    e.target.value = "";
  };

  $("hf-search-form").onsubmit = async (e) => {
    e.preventDefault();
    const q = $("hf-query").value.trim();
    if (!q) return;
    const box = $("hf-results");
    box.textContent = "Searching Hugging Face (SFW filtered)…";
    try {
      const r = await api(`/api/models/hf-search?q=${encodeURIComponent(q)}`);
      box.textContent = "";
      for (const item of (r.results || [])) {
        const d = document.createElement("div");
        d.className = "row";
        d.innerHTML = `<a href="https://huggingface.co/${item.id}" target="_blank" rel="noopener" style="color:var(--accent)">${item.id}</a><span class="mono">⬇ ${item.downloads || 0}</span>`;
        box.appendChild(d);
      }
      if (!(r.results || []).length) box.textContent = "No safe ComfyUI matches found.";
    } catch (err) { box.textContent = "Search failed: " + err.message; }
  };

  document.querySelectorAll("[data-voice-a]").forEach((b) => {
    b.onclick = () => {
      state.voiceA = b.dataset.voiceA;
      document.querySelectorAll("[data-voice-a]").forEach((x) => x.classList.toggle("active", x === b));
      populateVoiceModelsForSeat("a");
      drawSound();
    };
  });
  document.querySelectorAll("[data-voice-b]").forEach((b) => {
    b.onclick = () => {
      state.voiceB = b.dataset.voiceB;
      document.querySelectorAll("[data-voice-b]").forEach((x) => x.classList.toggle("active", x === b));
      populateVoiceModelsForSeat("b");
      drawSound();
    };
  });
  $("rap-preset-a").onchange = (e) => applyRosterPreset("a", e.target.value);
  $("rap-preset-b").onchange = (e) => applyRosterPreset("b", e.target.value);
  for (const id of ["rap-voice-a", "rap-voice-b", "rap-name-a", "rap-name-b"]) {
    $(id).oninput = drawSound;
  }
  for (const id of ["rap-gender-a", "rap-gender-b", "rap-vmodel-a", "rap-vmodel-b"]) {
    $(id).onchange = drawSound;
  }

  $("btn-battle-save").onclick = async () => {
    const btn = $("btn-battle-save");
    btn.disabled = true;
    try {
      await put("/api/battles/setup", collectBattleSpec());
      btn.textContent = "✓ Saved";
      setTimeout(() => { btn.textContent = "💾 Save Setup"; }, 1400);
    } catch (e) {
      setStatus("Could not save battle setup: " + e.message);
    } finally {
      btn.disabled = false;
    }
  };

  $("btn-battle-start").onclick = async () => {
    const btn = $("btn-battle-start");
    btn.disabled = true;
    btn.textContent = "🎤 Running Session & Writing Bars…";
    try {
      await post("/api/battles/start", collectBattleSpec());
      await refreshAll();
    } catch (e) {
      $("battle-output").textContent = "Battle failed: " + e.message;
    } finally {
      btn.disabled = false;
      btn.textContent = "▶ Start Rap Battle";
    }
  };

  if ($("setup-connect-form")) {
    $("setup-connect-form").onsubmit = async (e) => {
      e.preventDefault();
      const url = $("connect-url").value.trim();
      if (!url) return;
      try {
        await post("/api/runtime/connect", {
          url,
          name: $("connect-name").value.trim(),
          backend: $("connect-backend").value,
        });
        $("connect-url").value = "";
        $("connect-name").value = "";
        await refreshAll();
      } catch (err) {
        setStatus("Connect failed: " + err.message);
      }
    };
  }

  setRoom(state.room);
  refreshAll();
})();
