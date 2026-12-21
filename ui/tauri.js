// The only access to the Tauri global. It is read on use, so that the tests can import the modules without a page.

export function invoke(command, args) {
  return window.__TAURI__.core.invoke(command, args);
}

export function createChannel(onMessage) {
  const channel = new window.__TAURI__.core.Channel();
  channel.onmessage = onMessage;
  return channel;
}

/** A command rejects with `{code, message}`. Tauri itself rejects with a string. */
export function errorMessage(error) {
  return error?.message ?? String(error);
}

const SETTINGS_CODES = new Set(["invalidUrl", "missingUrl", "missingPlexToken", "missingTmdbKey",
  "plexUnauthorized", "tmdbUnauthorized"]);

/** True if the user corrects the error in Settings. */
export function needsSettings(code) {
  return SETTINGS_CODES.has(code);
}
