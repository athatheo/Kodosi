(() => {
  const dark = matchMedia("(prefers-color-scheme: dark)");
  const look = () => ({ scheme: dark.matches ? "dark" : "light" });

  async function show(views) {
    const { invoke, Channel } = window.__TAURI__.core;
    let receive = () => {};
    const frames = new Channel();
    frames.onmessage = (frame) => receive(new Uint8Array(frame));
    const kind = await invoke("open", { frames });
    const element = document.body.appendChild(document.createElement("div"));
    element.style.height = "100vh";
    const view = views.mount(element, { kind, theme: look() });
    dark.addEventListener("change", () => view.restyle(look()));
    const headers = { "x-document-channel": String(frames.id) };
    let sent = Promise.resolve();
    let connected = true;
    view.attach({
      send(frame) {
        sent = sent.then(async () => {
          if (!connected) return;
          try {
            await invoke("send", frame, { headers });
          } catch (error) {
            connected = false;
            view.detach();
            console.error(error);
          }
        });
      },
      onMessage(handler) {
        receive = handler;
      },
    });
  }

  Object.defineProperty(window, "documentView", {
    configurable: true,
    set(views) {
      Object.defineProperty(window, "documentView", { value: views, writable: true });
      show(views).catch((problem) => {
        document.body.textContent = String(problem);
      });
    },
  });
})();
