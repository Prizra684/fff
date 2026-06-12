window.__TAURI_ISOLATION_HOOK__ = (payload) => {
  return payload;
};

window.addEventListener("message", async (event) => {
  if (event.data && event.data.type === "TAURI_IPC_REQUEST") {
    const { cmd, args, callbackId } = event.data;

    try {
      // Вызываем команду Rust
      const result = await window.__TAURI__.core.invoke(cmd, args);

      // Возвращаем результат обратно в главное окно мессенджера
      event.source.postMessage({
        type: "TAURI_IPC_RESPONSE",
        callbackId: callbackId,
        success: true,
        data: result
      }, "*");
    } catch (error) {
      event.source.postMessage({
        type: "TAURI_IPC_RESPONSE",
        callbackId: callbackId,
        success: false,
        error: error.toString()
      }, "*");
    }
  }
});
