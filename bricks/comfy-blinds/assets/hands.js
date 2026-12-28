// Catbot Studio V2 ComfyUI Editor Hands Bridge (injected into loopback Editor Door iframe).
// Exposes read-only graph inspection + safe copy-on-edit node updates back to Studio Blinds.
(() => {
  if (window.catbotStudioHands) return;
  window.catbotStudioHands = {
    version: "0.2.0",
    ping() {
      window.parent?.postMessage({ type: "studio:hands-ready", version: "0.2.0" }, "*");
    },
  };
  window.catbotStudioHands.ping();
})();
