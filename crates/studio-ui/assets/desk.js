(() => {
  const boot = window.__STUDIO_BOOT__ || { checkpoints: [], installs: [] };
  const ckpts = document.getElementById("ckpts");
  const ckptCount = document.getElementById("ckpt-count");
  const installs = document.getElementById("installs");
  const stage = document.getElementById("comfy-stage");
  const frame = document.getElementById("comfy-frame");
  const pill = document.getElementById("blinds-pill");
  const btn = document.getElementById("btn-blinds");
  let open = false;

  ckptCount.textContent = String(boot.checkpoints.length);
  ckpts.textContent = boot.checkpoints.length ? "" : "No checkpoints reported yet (check ComfyUI connection).";
  for (const c of boot.checkpoints) {
    const d = document.createElement("div");
    d.textContent = "• " + c;
    ckpts.appendChild(d);
  }

  installs.textContent = boot.installs.length ? "" : "No local ~/Toolbox/ComfyUI* installs detected.";
  for (const inst of boot.installs) {
    const d = document.createElement("div");
    d.className = "mono";
    d.textContent = `${inst.name} (${inst.backend.toUpperCase()} · :${inst.default_port}) — ${inst.root_dir}`;
    installs.appendChild(d);
  }

  btn.onclick = () => {
    open = !open;
    stage.hidden = !open;
    pill.textContent = open ? "BLINDS OPEN" : "BLINDS CLOSED";
    btn.textContent = open ? "🪟 Close ComfyUI Blinds" : "🪟 Open ComfyUI Blinds";
    if (open && !frame.src) frame.src = frame.dataset.src;
  };
  document.getElementById("btn-refresh").onclick = () => location.reload();
})();
