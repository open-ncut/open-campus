/**
 * Only load the emoji picker data once per page load.
 */
let loadRequested = false

/**
 * Preloads emoji-mart and its data lazily so the picker renders instantly when
 * opened without pulling `emoji-mart` into the initial JS bundle.
 */
async function loadEmojiData() {
  if (loadRequested) return
  loadRequested = true
  try {
    const [{init}, {default: data}] = await Promise.all([
      import('./emojiMart.web'),
      import('@emoji-mart/data'),
    ])
    void init({data})
  } catch {}
}

export function useWebPreloadEmoji({immediate}: {immediate?: boolean} = {}) {
  if (immediate) void loadEmojiData()
  return loadEmojiData
}
