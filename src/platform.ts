// Tauri sets this at build time. The browser harness exercises the Windows UI.
export const windowsClient = (import.meta.env.TAURI_ENV_PLATFORM ?? 'windows') === 'windows';
